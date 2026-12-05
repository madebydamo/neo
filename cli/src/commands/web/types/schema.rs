use serde::{Deserialize, Serialize};

fn default_generate_label() -> String {
    "Generate".to_string()
}

fn default_apply_set() -> String {
    "set".to_string()
}

fn default_extract_identity() -> String {
    "identity".to_string()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct HelperInput {
    pub name: String,
    #[serde(rename = "type")]
    pub input_type: String,
    #[serde(default)]
    pub label: String,
    #[serde(default = "crate::utils::default_true")]
    pub required: bool,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OptionHelper {
    #[serde(default)]
    pub id: String,
    pub kind: String,
    #[serde(default = "default_generate_label")]
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_apply_set")]
    pub apply: String,
    /// Trusted only after server-side schema resolve.
    #[serde(default)]
    pub script: String,
    #[serde(default)]
    pub inputs: Vec<HelperInput>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OptionUiKeysFrom {
    pub option: String,
    #[serde(default = "default_extract_identity")]
    pub extract: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OptionUiMode {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub active: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "listLabel")]
    pub list_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "hintEmpty")]
    pub hint_empty: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "hintFilled"
    )]
    pub hint_filled: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OptionUiSave {
    #[serde(default, rename = "pruneEmptyEntries")]
    pub prune_empty_entries: bool,
    #[serde(default, rename = "omitIfEmpty")]
    pub omit_if_empty: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OptionUiGroup {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub rank: i64,
}

/// nix/lib/ui.nix.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OptionUi {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<OptionUiGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub summary: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "choiceLabels"
    )]
    pub choice_labels: Option<std::collections::BTreeMap<String, String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "visibleWhen"
    )]
    pub visible_when: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "keysFrom")]
    pub keys_from: Option<OptionUiKeysFrom>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<Vec<OptionUiMode>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save: Option<OptionUiSave>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "emptyHint")]
    pub empty_hint: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "entryLabel"
    )]
    pub entry_label: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "choiceEmptyHint"
    )]
    pub choice_empty_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<Vec<serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OptionUiOauth>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "emptyMeans"
    )]
    pub empty_means: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct OptionInherits {
    pub path: String,
    #[serde(default)]
    pub label: String,
    #[serde(
        default,
        rename = "fromModule",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub from_module: bool,
    #[serde(default)]
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OptionUiOauth {
    #[serde(default)]
    pub script: String,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "runAs")]
    pub run_as: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OptionType {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elem: Option<Box<OptionType>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<OptionSchema>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    /// Nix enums are not always strings (`types.enum [0 1 2]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<ChoiceItem>>,
}

impl OptionType {
    /// The type inside any `nullOr` wrappers.
    pub fn non_null(&self) -> &OptionType {
        match (self.kind.as_str(), self.elem.as_deref()) {
            ("nullOr", Some(e)) => e.non_null(),
            _ => self,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ChoiceItem {
    pub value: serde_json::Value,
    pub label: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OptionSchema {
    pub name: String,
    #[serde(rename = "type")]
    pub r#type: OptionType,
    #[serde(rename = "typeLabel")]
    pub type_label: String,
    #[serde(default)]
    pub default: serde_json::Value,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<serde_json::Value>,
    #[serde(default)]
    pub internal: bool,
    #[serde(default, rename = "readOnly")]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<serde_json::Value>,
    #[serde(default)]
    #[serde(rename = "defaultDisplay")]
    pub default_display: String,
    #[serde(default)]
    #[serde(rename = "currentDisplay")]
    pub current_display: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper: Option<OptionHelper>,
    #[serde(default)]
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<OptionUi>,
    /// attrsOf of submodules: field defaults per entry; the form drops fields equal to them on save.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "entryDefaults"
    )]
    pub entry_defaults: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherits: Option<OptionInherits>,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub crumb: String,
    #[serde(
        default,
        skip_serializing_if = "String::is_empty",
        rename = "visibleWhen"
    )]
    pub visible_when: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_values_keep_integer_members() {
        let t: OptionType = serde_json::from_value(serde_json::json!({
            "kind": "enum",
            "values": [0, 1, 2]
        }))
        .expect("integer enum members");
        assert_eq!(
            t.values,
            Some(vec![
                serde_json::json!(0),
                serde_json::json!(1),
                serde_json::json!(2)
            ])
        );
    }

    #[test]
    fn enum_values_keep_string_members() {
        let t: OptionType = serde_json::from_value(serde_json::json!({
            "kind": "enum",
            "values": ["auto", "bulk"]
        }))
        .expect("string enum members");
        assert_eq!(
            t.values,
            Some(vec![serde_json::json!("auto"), serde_json::json!("bulk")])
        );
    }

    #[test]
    fn disko_schema_deserializes_survive_int_enum() {
        let schema: OptionSchema = serde_json::from_value(serde_json::json!({
            "name": "",
            "type": {
                "kind": "submodule",
                "fields": [{
                    "name": "folders",
                    "type": {
                        "kind": "attrsOf",
                        "elem": {
                            "kind": "submodule",
                            "fields": [{
                                "name": "survive",
                                "type": { "kind": "enum", "values": [0, 1, 2] },
                                "typeLabel": "enum",
                                "default": 0,
                                "description": "How many disks may die before this folder is lost."
                            }]
                        }
                    },
                    "typeLabel": "attrs of submodule",
                    "default": {},
                    "description": ""
                }]
            },
            "typeLabel": "submodule",
            "default": {},
            "description": "Disko configuration",
            "ui": { "widget": "storageLayout" }
        }))
        .expect("disko schema");

        let survive = &schema.r#type.fields.as_ref().unwrap()[0]
            .r#type
            .elem
            .as_ref()
            .unwrap()
            .fields
            .as_ref()
            .unwrap()[0];
        assert_eq!(survive.name, "survive");
        assert_eq!(
            survive.r#type.values.as_ref().unwrap()[0],
            serde_json::json!(0)
        );
    }
}
