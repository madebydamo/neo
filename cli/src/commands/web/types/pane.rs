use serde::{Deserialize, Serialize};

use super::eval_error::EvalErrorUi;
use super::schema::OptionSchema;

/// Rich presentation metadata for a service (shown in the option pane header).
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

/// Upstream license (`mkServiceMeta.license`), linked in the pane.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ServiceLicense {
    pub spdx: String,
    pub url: String,
    /// False labels the service "Not fully open source".
    #[serde(default = "super::default_true", rename = "openSource")]
    pub open_source: bool,
    #[serde(default)]
    pub note: String,
}

/// Set when Neo no longer supports the service (`mkServiceMeta.deprecated`).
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

/// Runtime unit for a service's status/logs/control pane section.
#[derive(Serialize, Clone, Debug)]
pub struct RuntimeUnit {
    pub name: String,
    /// True for docker-* units (or units backed by the containers registry); these get a manual docker update (pull) button.
    pub is_container: bool,
    /// Timer-backed oneshot (`systemdTimers`): inactive between runs is healthy.
    pub is_timer: bool,
    /// Built with `lib.neo.mkSetupService` (unitConfig.X-Neo-Setup): runs once
    /// after its containers; "done" once it succeeded.
    pub is_setup: bool,
}

/// One settings section in the option pane: "General" (ungrouped options,
/// always open) followed by collapsible `ui.group` sections ordered by rank.
#[derive(Serialize, Clone, Debug, Default)]
pub struct OptionSection {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Image URL (`mkGroup.icon`, published store files as `/service-icons/…`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// SVG icon drawn as a mask in the theme text colour instead of as an image.
    pub icon_tint: bool,
    /// False for General (rendered open, no collapse chrome).
    pub collapsible: bool,
    pub options: Vec<OptionSchema>,
    /// Names of options flagged `ui.summary` (chips on the collapsed header).
    pub summary: Vec<String>,
}

/// Context for the per-service option pane (includes both the form fields and rich intro metadata).
#[derive(Serialize, Clone)]
pub struct OptionPaneContext {
    pub service: String,
    pub meta: Option<ServiceMeta>,
    pub options: Vec<OptionSchema>,
    /// `options` split into General + collapsible groups for rendering.
    pub sections: Vec<OptionSection>,
    /// Pre-serialized JSON for the Alpine form (the options array only).
    pub options_json: String,
    /// Endpoint for save POST (e.g. /save/foo or /save-core/bar)
    pub save_endpoint: String,
    /// Whether this pane was loaded from the core grid (affects which back button is shown)
    pub is_core: bool,
    #[serde(flatten)]
    pub eval_error: EvalErrorUi,
    /// Systemd units (without .service) declared for this neo service (for status/logs/control UI).
    pub units: Vec<RuntimeUnit>,
    /// `neo-<service>.target` when this service has a group target. Controls for it
    /// sit on the runtime-units frame; the target is not one of `units`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_unit: Option<String>,
    /// Current container name -> image map for this service (from containers registry; editable in form).
    pub containers: std::collections::HashMap<String, String>,
    /// Host path of this service's appdata directory (from mkAppdata); enables Clear appdata in the UI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appdata: Option<String>,
    /// Global AppData volume root (`neo.core.volumes.appdata`); used to validate clear-appdata paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appdata_root: Option<String>,
    /// Plugin flake URLs that declare this service (empty on core panes).
    pub plugins: Vec<super::services::ServicePlugin>,
    /// Configured plugins + owned service names (for the pluginList widget).
    pub plugin_inventory_json: String,
    /// Guides that use this service (strip under the pane header).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<crate::commands::web::guides::Guide>,
    /// Assistant chat available: shows "Ask for help".
    pub assistant: bool,
    /// Evaluation this pane comes from (client refresh after the next one).
    pub eval: super::EvalMark,
}
