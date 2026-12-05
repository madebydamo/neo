use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use rocket::response::content::RawHtml;

use super::super::nix::EvalPool;
use super::super::resources::ResourceSampler;
use super::super::units::UnitStatusCache;
use super::super::util::InFlightSet;
use crate::utils::secrets_store::Store;

#[derive(Clone)]
pub struct AppConfig {
    pub settings_path: PathBuf,
    pub eval: Arc<EvalPool>,
    /// Pages wait for an evaluation: navbar spinner.
    pub eval_busy: Arc<AtomicBool>,
    /// A settings change is evaluated in the background.
    pub eval_pending: Arc<AtomicBool>,
    /// OOB fragments for every `/ws/status` client.
    pub unit_updates: tokio::sync::broadcast::Sender<String>,
    pub pulls_in_flight: Arc<InFlightSet>,
    pub clear_appdata_in_flight: Arc<InFlightSet>,
    pub unit_status: Arc<UnitStatusCache>,
    pub resources: Arc<ResourceSampler>,
}

impl AppConfig {
    #[cfg(test)]
    pub fn for_tests(settings_path: PathBuf) -> Self {
        let dir = settings_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();
        Self {
            eval: EvalPool::for_tests(&dir),
            settings_path,
            eval_busy: Default::default(),
            eval_pending: Default::default(),
            unit_updates: tokio::sync::broadcast::channel(1).0,
            pulls_in_flight: Default::default(),
            clear_appdata_in_flight: Default::default(),
            unit_status: Default::default(),
            resources: Default::default(),
        }
    }

    pub fn config_dir(&self) -> PathBuf {
        self.settings_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn broadcast(&self, fragment: String) {
        let _ = self.unit_updates.send(fragment);
    }

    pub fn broadcast_all(&self, fragments: &[&str]) -> RawHtml<String> {
        for f in fragments {
            self.broadcast(f.to_string());
        }
        RawHtml(fragments.concat())
    }

    pub fn secrets_store(&self) -> Store {
        Store::new(self.config_dir())
    }
}
