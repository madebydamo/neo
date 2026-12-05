use serde::{Deserialize, Serialize};

use super::eval_error::EvalErrorUi;

#[derive(Serialize, Deserialize, Clone)]
pub struct Service {
    pub name: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<i64>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub description: String,
    /// Meta tagline, else the first line of the description.
    #[serde(default)]
    pub tagline: String,
    #[serde(default)]
    pub replaces: Vec<String>,
    #[serde(default)]
    pub deprecated: bool,
    /// Empty for core services.
    #[serde(default, rename = "pluginIds")]
    pub plugin_ids: Vec<String>,
    #[serde(default)]
    pub plugins: Vec<ServicePlugin>,
    #[serde(default)]
    pub units: Vec<String>,
    #[serde(default)]
    pub timers: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ServicePlugin {
    pub id: String,
    pub url: String,
    pub display: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ServiceCategoryGroup {
    pub name: String,
    pub services: Vec<Service>,
    #[serde(default, rename = "hasEnabled")]
    pub has_enabled: bool,
    #[serde(default, rename = "hasDisabled")]
    pub has_disabled: bool,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct PluginInventoryEntry {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub services: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ExtractedServiceGroups {
    #[serde(default)]
    pub groups: Vec<ServiceCategoryGroup>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default, rename = "pluginInventory")]
    pub plugin_inventory: Vec<PluginInventoryEntry>,
    #[serde(default = "super::default_true", rename = "guidesEnabled")]
    pub guides_enabled: bool,
}

#[derive(Serialize, Default, Clone)]
pub struct IndexContext {
    pub groups: Vec<ServiceCategoryGroup>,
    pub categories: Vec<String>,
    pub plugin_filters: Vec<ServicePlugin>,
    pub theme: String,
    pub guides: bool,
    #[serde(flatten)]
    pub eval_error: EvalErrorUi,
    pub eval: super::EvalMark,
}

#[derive(Serialize)]
pub struct ConfigurationPageContext {
    pub theme: String,
    #[serde(flatten)]
    pub eval_error: EvalErrorUi,
    pub eval_status_html: String,
    /// Loaded into `#config-content` unless `initial_content_html` is set.
    pub initial_content_url: String,
    pub initial_tab: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_content_html: Option<String>,
    pub assistant: bool,
    pub guides: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProxiedService {
    pub name: String,
    pub subdomain: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub initials: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tagline: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<i64>,
    #[serde(default = "super::default_true", rename = "iframeCompatible")]
    pub iframe_compatible: bool,
    #[serde(default)]
    pub units: Vec<String>,
    #[serde(default)]
    pub timers: Vec<String>,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct NavigatorContext {
    pub domain: Option<String>,
    #[serde(default)]
    pub hostname: String,
    pub services: Vec<ProxiedService>,
    #[serde(default)]
    pub theme: String,
    #[serde(flatten)]
    pub eval_error: EvalErrorUi,
}
