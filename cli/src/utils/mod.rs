//! Shared helpers; `crate::commands` holds only subcommand entry points.

pub mod backup;
pub mod bins;
pub mod channel;
pub mod command;
pub mod docker_ledger;
pub mod flake_lock;
pub mod fsutil;
pub mod generation;
pub mod locks;
pub mod ops;
pub mod plugins;
pub mod profile;
pub mod secrets_store;
pub mod secrets_yaml;
pub mod settings;
pub mod ssh;
pub mod stdio_tee;
pub mod swag_stage;
pub mod template;
pub mod term;
pub mod text;
pub mod time;
pub mod toml_sort;

pub(crate) fn default_true() -> bool {
    true
}
