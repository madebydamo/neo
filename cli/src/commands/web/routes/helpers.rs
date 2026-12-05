//! Run a declared option helper and return a value to fill in the form.
use std::path::Path;
use std::sync::Arc;

use rocket::http::Status;
use rocket::serde::json::Json;
use rocket::{post, State};
use serde::{Deserialize, Serialize};

use crate::commands::web::helper_exec::{parse_helper_value, run_helper_script};
use crate::commands::web::panes::load_options;
use crate::commands::web::types::{AppConfig, OptionHelper, OptionSchema};
use crate::commands::web::util::JsonError;

/// Where to apply a helper result in nested option forms. The client also sends `key`
/// (attrsOf entry), which serde ignores.
#[derive(Deserialize, Default)]
pub struct HelperApplyTarget {
    index: Option<usize>,
    field: Option<String>,
}

#[derive(Deserialize)]
pub struct HelperRunRequest {
    service: String,
    option: String,
    #[serde(default)]
    is_core: bool,
    #[serde(default)]
    target: Option<HelperApplyTarget>,
    #[serde(default)]
    inputs: serde_json::Map<String, serde_json::Value>,
}

#[derive(Serialize)]
pub struct HelperRunResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    apply: Option<String>,
}

/// The helper and the type kind of the option, or of `target.field` inside it.
fn find_helper<'a>(
    options: &'a [OptionSchema],
    option: &str,
    target: &Option<HelperApplyTarget>,
) -> Option<(&'a OptionHelper, &'a str)> {
    let opt = options.iter().find(|o| o.name == option)?;
    match target.as_ref().and_then(|t| t.field.as_deref()) {
        Some(field) => {
            let fields = opt.r#type.elem.as_ref()?.fields.as_ref()?;
            let f = fields.iter().find(|f| f.name == field)?;
            Some((f.helper.as_ref()?, f.r#type.kind.as_str()))
        }
        None => Some((opt.helper.as_ref()?, opt.r#type.kind.as_str())),
    }
}

fn validate_inputs(
    helper: &OptionHelper,
    inputs: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    let declared: std::collections::HashSet<&str> =
        helper.inputs.iter().map(|i| i.name.as_str()).collect();
    for k in inputs.keys() {
        if !declared.contains(k.as_str()) {
            return Err(format!("unknown input: {k}"));
        }
    }
    for inp in &helper.inputs {
        let val = inputs.get(&inp.name);
        let empty = match val {
            None => true,
            Some(serde_json::Value::Null) => true,
            Some(serde_json::Value::String(s)) => s.is_empty(),
            Some(_) => false,
        };
        if inp.required && empty {
            return Err(format!("{} is required", inp.label));
        }
        if inp.name == "username" {
            if let Some(serde_json::Value::String(u)) = val {
                if u.contains(':') {
                    return Err("username must not contain ':'".into());
                }
            }
        }
    }
    Ok(())
}

fn has_password_input(helper: &OptionHelper) -> bool {
    helper.inputs.iter().any(|i| i.input_type == "password")
}

fn require(cond: bool, msg: &str) -> Result<(), String> {
    if cond {
        Ok(())
    } else {
        Err(msg.into())
    }
}

fn value_ok_for_kind(
    kind: &str,
    apply: &str,
    value: &serde_json::Value,
    element_set: bool,
) -> Result<(), String> {
    let scalar = value.is_string() || value.is_number() || value.is_boolean();
    match (kind, apply) {
        ("listOf", "append") => require(scalar, "append value must be a scalar"),
        // Filling one list row via target.index: the value is the element type.
        ("listOf", "set") if element_set => require(scalar, "list element value must be a scalar"),
        ("listOf", "set") => require(value.is_array(), "set on listOf requires an array value"),
        ("str" | "path", _) | ("nullOr", _) => require(value.is_string(), "value must be a string"),
        ("int" | "port", _) => require(value.as_i64().is_some(), "value must be an integer"),
        ("float", _) => require(value.as_f64().is_some(), "value must be a number"),
        ("bool", _) => require(value.is_boolean(), "value must be a boolean"),
        _ => require(value.is_string(), "value type not accepted for this field"),
    }
}

#[post("/helper/run", data = "<body>")]
pub async fn run_helper(
    config: &State<Arc<AppConfig>>,
    body: Json<HelperRunRequest>,
) -> Result<Json<HelperRunResponse>, JsonError> {
    let req = body.into_inner();
    if req.service.is_empty() || req.option.is_empty() {
        return Err(JsonError::new(
            Status::BadRequest,
            "service and option are required",
        ));
    }

    let options = load_options(config, req.is_core, &req.service)
        .await
        .map_err(|e| JsonError::new(Status::ServiceUnavailable, e))?;
    let (helper, kind) = find_helper(&options, &req.option, &req.target)
        .ok_or_else(|| JsonError::new(Status::NotFound, "no helper on this option"))?;

    if helper.kind != "button" && helper.kind != "form" {
        return Err(JsonError::new(
            Status::InternalServerError,
            "invalid helper kind",
        ));
    }
    if helper.apply != "set" && helper.apply != "append" {
        return Err(JsonError::new(
            Status::InternalServerError,
            "invalid helper apply mode",
        ));
    }
    if helper.script.is_empty() {
        return Err(JsonError::new(
            Status::InternalServerError,
            "helper has no script",
        ));
    }

    validate_inputs(helper, &req.inputs)
        .map_err(|e| JsonError::new(Status::UnprocessableEntity, e))?;

    let script_path = Path::new(&helper.script);
    // Security invariant: executable path only from server-side schema.
    if !script_path.is_absolute() {
        return Err(JsonError::new(
            Status::InternalServerError,
            "invalid helper script path",
        ));
    }

    let stdin = serde_json::Value::Object(req.inputs.clone()).to_string();
    let passwordish = has_password_input(helper);
    let env_extra = [
        ("NEO_HELPER_ID", helper.id.as_str()),
        ("NEO_HELPER_SERVICE", req.service.as_str()),
        ("NEO_HELPER_OPTION", req.option.as_str()),
    ];

    let result = run_helper_script(script_path, &stdin, &env_extra)
        .await
        .map_err(|e| {
            eprintln!("web: helper {} failed to start: {e:#}", helper.id);
            JsonError::new(Status::InternalServerError, "Helper failed to start")
        })?;

    if result.timed_out {
        eprintln!("web: helper {} timed out", helper.id);
        return Err(JsonError::new(Status::GatewayTimeout, "Helper timed out"));
    }

    if result.exit_code != 0 {
        // Exit 127 = command not found; safe to surface without leaking secrets.
        if result.exit_code == 127 {
            eprintln!(
                "web: helper {} exited 127 (tool missing on PATH): {}",
                helper.id,
                result
                    .stderr
                    .chars()
                    .take(200)
                    .collect::<String>()
                    .replace('\n', " ")
            );
            return Err(JsonError::new(
                Status::UnprocessableEntity,
                "Helper tool not found on server PATH (need htpasswd/mkpasswd and jq; set NEO_HELPER_PATH or activate neo-web)",
            ));
        }
        if passwordish {
            eprintln!(
                "web: helper {} exited {} (password helper; stderr suppressed)",
                helper.id, result.exit_code
            );
            return Err(JsonError::new(
                Status::UnprocessableEntity,
                format!("Helper failed (exit {})", result.exit_code),
            ));
        }
        let snippet: String = result.stderr.chars().take(512).collect();
        eprintln!(
            "web: helper {} exited {}: {}",
            helper.id,
            result.exit_code,
            snippet.replace('\n', " ")
        );
        let msg = if snippet.trim().is_empty() {
            format!("Helper failed (exit {})", result.exit_code)
        } else {
            snippet.trim().to_string()
        };
        return Err(JsonError::new(Status::UnprocessableEntity, msg));
    }

    let value = parse_helper_value(&result.stdout).map_err(|e| {
        eprintln!("web: helper {} bad output: {e:#}", helper.id);
        JsonError::new(
            Status::InternalServerError,
            "Helper produced invalid output",
        )
    })?;

    let element_set = req
        .target
        .as_ref()
        .is_some_and(|t| t.index.is_some() && t.field.is_none());
    value_ok_for_kind(kind, &helper.apply, &value, element_set)
        .map_err(|e| JsonError::new(Status::UnprocessableEntity, e))?;

    Ok(Json(HelperRunResponse {
        ok: true,
        value: Some(value),
        apply: Some(helper.apply.clone()),
    }))
}
