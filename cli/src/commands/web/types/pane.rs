use serde::{Deserialize, Serialize};

use super::eval_error::EvalErrorUi;
use super::schema::OptionSchema;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ServiceMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub tagline: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub replaces: Vec<String>,
    #[serde(default)]
    pub privacy: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "projectUrl")]
    pub project_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "githubUrl")]
    pub github_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "releaseUrl")]
    pub release_url: Option<String>,
    #[serde(default)]
    pub screenshots: Vec<ServiceScreenshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<ServiceLicense>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<ServiceDeprecation>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ServiceLicense {
    pub spdx: String,
    pub url: String,
    #[serde(default = "crate::utils::default_true", rename = "openSource")]
    pub open_source: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ServiceDeprecation {
    pub reason: String,
    pub instead: String,
    #[serde(default)]
    pub alternatives: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ServiceScreenshot {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct RuntimeUnit {
    pub name: String,
    pub is_container: bool,
    /// Inactive between runs is healthy.
    pub is_timer: bool,
    /// `lib.neo.mkSetupService`: "done" once it succeeded.
    pub is_setup: bool,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct OptionSection {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub icon_tint: bool,
    pub collapsible: bool,
    pub options: Vec<OptionSchema>,
    pub summary: Vec<String>,
}

#[derive(Serialize, Clone)]
pub struct OptionPaneContext {
    pub service: String,
    pub meta: Option<ServiceMeta>,
    pub options: Vec<OptionSchema>,
    pub sections: Vec<OptionSection>,
    pub options_json: String,
    pub save_endpoint: String,
    pub pane_url: String,
    pub is_core: bool,
    #[serde(flatten)]
    pub eval_error: EvalErrorUi,
    pub units: Vec<RuntimeUnit>,
    /// `neo-<service>.target`; not one of `units`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_unit: Option<String>,
    pub containers: std::collections::HashMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appdata: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appdata_root: Option<String>,
    pub plugins: Vec<super::services::ServicePlugin>,
    pub plugin_inventory_json: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<crate::commands::web::guides::Guide>,
    pub assistant: bool,
    pub eval: super::EvalMark,
}
