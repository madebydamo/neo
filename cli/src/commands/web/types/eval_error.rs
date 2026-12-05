use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct EvalErrorUi {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
    #[serde(default)]
    pub can_store_repair: bool,
    #[serde(default)]
    pub can_flake_update: bool,
}

/// docs/design/eval-latency.md §7. `provisional`: settings were laid over it since.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvalMark {
    pub gen: u64,
    pub provisional: bool,
}

impl EvalErrorUi {
    pub fn message(msg: impl Into<String>) -> Self {
        Self {
            error: Some(msg.into()),
            ..Default::default()
        }
    }
}
