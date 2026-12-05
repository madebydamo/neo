use std::collections::{BTreeMap, HashMap};

use super::registry::{
    NixExtractor, EXTRACT_ACCESS, EXTRACT_GUIDES, EXTRACT_NEO_THEME, EXTRACT_OPTION_INDEX,
    EXTRACT_PLUGIN_INVENTORY, EXTRACT_PRIVACY, EXTRACT_PROXIED_SERVICES, EXTRACT_SECRET_PATHS,
    EXTRACT_SERVICES, EXTRACT_SERVICE_OPTIONS,
};
use super::repl::NixEvaluator;
use super::sections::{build_sections, humanize_path, label_options};
use crate::commands::web::guides::GuidesExtract;
use crate::commands::web::navigator;
use crate::commands::web::plugins::{attach_service_plugin_badges, plugin_badges, plugin_filters};
use crate::commands::web::routes::access::AccessReport;
use crate::commands::web::routes::privacy::PrivacyExtract;
use crate::commands::web::types::{
    EvalErrorUi, ExtractedServiceGroups, IndexContext, NavigatorContext, OptionPaneContext,
    OptionSchema, OptionType, PluginInventoryEntry, RuntimeUnit, ServiceMeta,
};
use crate::commands::web::util::{escape_nix_string, service_name_ok};

pub(crate) fn value_to_display(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPane {
    meta: Option<ServiceMeta>,
    options: Vec<OptionSchema>,
    #[serde(default)]
    units: Vec<String>,
    #[serde(default)]
    timers: Vec<String>,
    #[serde(default)]
    setup_units: Vec<String>,
    #[serde(default)]
    group_unit: Option<String>,
    #[serde(default)]
    containers: HashMap<String, String>,
    #[serde(default)]
    appdata: Option<String>,
    #[serde(default)]
    appdata_root: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    plugin_ids: Vec<String>,
    #[serde(default)]
    plugin_inventory: Vec<PluginInventoryEntry>,
}

fn save_endpoint(name: &str, is_core: bool) -> String {
    if is_core {
        format!("/save-core/{name}")
    } else {
        format!("/save/{name}")
    }
}

fn pane_url(name: &str, is_core: bool) -> String {
    if is_core {
        format!("/configuration/core/{name}")
    } else {
        crate::commands::web::guides::service_url(name)
    }
}

fn map_units(
    units: Vec<String>,
    timers: &[String],
    setup: &[String],
    containers: &HashMap<String, String>,
) -> Vec<RuntimeUnit> {
    units
        .into_iter()
        .map(|name| {
            let is_container = name.starts_with("docker-") || containers.contains_key(&name);
            let is_timer = timers.contains(&name);
            let is_setup = setup.contains(&name);
            RuntimeUnit {
                name,
                is_container,
                is_timer,
                is_setup,
            }
        })
        .collect()
}

fn enrich_type(t: &mut OptionType) {
    if let Some(fields) = t.fields.as_mut() {
        enrich_options(fields);
    }
    if let Some(elem) = t.elem.as_mut() {
        enrich_type(elem);
    }
}

fn enrich_options(opts: &mut [OptionSchema]) {
    for o in opts.iter_mut() {
        o.default_display = value_to_display(&o.default);
        o.current_display = o.current.as_ref().map(value_to_display).unwrap_or_default();
        enrich_type(&mut o.r#type);
    }
}

fn rename_scalar_core_option(section: &str, opts: &mut [OptionSchema]) {
    let scalar_sections = [
        "timeZone",
        "uid",
        "gid",
        "hostname",
        "hashedLinuxPassword",
        "plugins",
    ];
    if scalar_sections.contains(&section) && opts.len() == 1 && opts[0].name.is_empty() {
        opts[0].name = section.to_string();
    }
}

impl NixEvaluator {
    /// Run an extractor that only takes the bound flake (`<load_name> { neoFlake = f; }`).
    async fn query_extractor<T: serde::de::DeserializeOwned>(
        &mut self,
        extractor: &NixExtractor,
    ) -> anyhow::Result<T> {
        let inner = format!("{} {{ neoFlake = {}; }}", extractor.load_name, self.flake());
        self.query_json(&inner).await
    }

    pub async fn extract_services(&mut self) -> anyhow::Result<IndexContext> {
        let mut extracted = self
            .query_extractor::<ExtractedServiceGroups>(&EXTRACT_SERVICES)
            .await?;
        let inventory = extracted.plugin_inventory.clone();
        for group in &mut extracted.groups {
            attach_service_plugin_badges(&mut group.services, &inventory);
            for service in &mut group.services {
                self.icons.link(&mut service.icon);
            }
        }
        Ok(IndexContext {
            groups: extracted.groups,
            categories: extracted.categories,
            plugin_filters: plugin_filters(&inventory),
            guides: extracted.guides_enabled,
            ..Default::default()
        })
    }

    /// A service pane, or with `is_core` a core section's.
    pub async fn extract_pane(
        &mut self,
        is_core: bool,
        name: &str,
    ) -> anyhow::Result<OptionPaneContext> {
        let what = if is_core { "section" } else { "service" };
        if !service_name_ok(name) {
            let mut pane = error_pane_for(name, is_core);
            pane.eval_error = EvalErrorUi::message(format!("Invalid {what} name for nix extract"));
            return Ok(pane);
        }

        let inner = format!(
            r#"{} {{ neoFlake = {}; {what} = "{}"; }}"#,
            EXTRACT_SERVICE_OPTIONS.load_name,
            self.flake(),
            escape_nix_string(name)
        );
        let raw: RawPane = self.query_json(&inner).await?;
        let mut opts = raw.options;
        enrich_options(&mut opts);
        if is_core {
            rename_scalar_core_option(name, &mut opts);
        }
        label_options(&mut opts);
        let mut sections = build_sections(&opts);
        for section in &mut sections {
            section.icon_tint = self.icons.link_tinted(&mut section.icon);
        }
        let options_json = serde_json::to_string(&opts).unwrap_or_else(|_| "[]".to_string());
        let units = map_units(raw.units, &raw.timers, &raw.setup_units, &raw.containers);
        let mut meta = raw.meta;
        if let Some(meta) = meta.as_mut() {
            self.icons.link(&mut meta.icon);
        }
        let plugins = plugin_badges(&raw.plugin_ids, &raw.plugin_inventory);
        let plugin_inventory_json =
            serde_json::to_string(&raw.plugin_inventory).unwrap_or_else(|_| "[]".to_string());
        Ok(OptionPaneContext {
            meta,
            options: opts,
            sections,
            options_json,
            eval_error: raw.error.map(EvalErrorUi::message).unwrap_or_default(),
            units,
            group_unit: raw.group_unit.filter(|u| !u.is_empty()),
            containers: raw.containers,
            appdata: raw.appdata.filter(|p| !p.is_empty()),
            appdata_root: raw.appdata_root.filter(|p| !p.is_empty()),
            plugins,
            plugin_inventory_json,
            ..error_pane_for(name, is_core)
        })
    }

    pub async fn extract_proxied_services(&mut self) -> anyhow::Result<NavigatorContext> {
        let mut ctx: NavigatorContext = self.query_extractor(&EXTRACT_PROXIED_SERVICES).await?;
        navigator::finish(&mut ctx, &self.icons);
        Ok(ctx)
    }

    pub async fn extract_neo_theme(&mut self) -> anyhow::Result<String> {
        self.query_extractor(&EXTRACT_NEO_THEME).await
    }

    /// Service name → plugin instance ids that declare it.
    pub async fn extract_plugin_owners(&mut self) -> anyhow::Result<HashMap<String, Vec<String>>> {
        #[derive(serde::Deserialize)]
        struct RawOwners {
            #[serde(default)]
            owners: HashMap<String, Vec<String>>,
        }
        let raw: RawOwners = self.query_extractor(&EXTRACT_PLUGIN_INVENTORY).await?;
        Ok(raw.owners)
    }

    /// Settings paths of every secret option ("*" = any attrsOf key).
    pub async fn extract_secret_paths(&mut self) -> anyhow::Result<Vec<Vec<String>>> {
        #[derive(serde::Deserialize)]
        struct RawPaths {
            #[serde(default)]
            paths: Vec<Vec<String>>,
        }
        let raw: RawPaths = self.query_extractor(&EXTRACT_SECRET_PATHS).await?;
        Ok(raw.paths)
    }

    pub async fn extract_privacy(&mut self) -> anyhow::Result<PrivacyExtract> {
        let mut raw: PrivacyExtract = self.query_extractor(&EXTRACT_PRIVACY).await?;
        for c in &mut raw.categories {
            c.icon_tint = self.icons.link_tinted(&mut c.icon);
            for s in &mut c.services {
                self.icons.link(&mut s.icon);
            }
        }
        Ok(raw)
    }

    pub async fn extract_access(&mut self) -> anyhow::Result<AccessReport> {
        let mut raw: AccessReport = self.query_extractor(&EXTRACT_ACCESS).await?;
        for a in &mut raw.apps {
            self.icons.link(&mut a.icon);
        }
        Ok(raw)
    }

    /// Labels without `ui.label` are humanized like the option pane's.
    pub async fn extract_option_index(&mut self) -> anyhow::Result<OptionIndex> {
        let mut raw: OptionIndex = self.query_extractor(&EXTRACT_OPTION_INDEX).await?;
        for e in raw
            .services
            .values_mut()
            .flatten()
            .chain(raw.core.iter_mut())
        {
            if e.label.as_deref().is_none_or(str::is_empty) {
                e.label = Some(humanize_path(&e.path));
            }
        }
        Ok(raw)
    }

    pub async fn extract_guides(&mut self) -> anyhow::Result<GuidesExtract> {
        let mut raw: GuidesExtract = self.query_extractor(&EXTRACT_GUIDES).await?;
        for g in &mut raw.guides {
            self.icons.link(&mut g.icon);
            for s in g.services.iter_mut().chain(g.optional.iter_mut()) {
                self.icons.link(&mut s.icon);
            }
        }
        Ok(raw)
    }
}

/// An empty pane that only carries an error banner.
pub(crate) fn error_pane_for(name: &str, is_core: bool) -> OptionPaneContext {
    OptionPaneContext {
        service: name.to_string(),
        meta: None,
        options: vec![],
        sections: vec![],
        options_json: "[]".to_string(),
        save_endpoint: save_endpoint(name, is_core),
        pane_url: pane_url(name, is_core),
        is_core,
        eval_error: EvalErrorUi::default(),
        units: vec![],
        group_unit: None,
        containers: HashMap::new(),
        appdata: None,
        appdata_root: None,
        plugins: vec![],
        plugin_inventory_json: "[]".to_string(),
        guides: vec![],
        assistant: false,
        eval: Default::default(),
    }
}

/// One setting in [`OptionIndex`]: `path` is relative to its service (or core).
#[derive(serde::Deserialize, serde::Serialize, Clone, Debug, Default)]
pub struct OptionIndexEntry {
    pub path: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub secret: bool,
    /// `ui.group` id (own or inherited), e.g. `access`, `advanced`.
    #[serde(default)]
    pub group: Option<String>,
}

/// `extract_option_index.nix`: settings per service plus core.
#[derive(serde::Deserialize, serde::Serialize, Clone, Debug, Default)]
pub struct OptionIndex {
    #[serde(default)]
    pub services: BTreeMap<String, Vec<OptionIndexEntry>>,
    #[serde(default)]
    pub core: Vec<OptionIndexEntry>,
}
