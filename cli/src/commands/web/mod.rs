use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::runtime::Runtime;
use tokio::sync::broadcast;

use rocket::fs::FileServer;
use rocket_dyn_templates::Template;

mod action_bar;
pub(crate) mod agent;
mod backup_store;
pub(crate) mod chat;
mod diff;
mod git;
pub(crate) mod guides;
mod helper_exec;
mod host_devices;
mod icons;
mod locks;
mod navigator;
pub(crate) mod nix;
mod nix_repair;
mod ops;
mod panes;
mod plugins;
mod power;
mod proposals;
mod redact;
mod resources;
mod routes;
mod secrets_card;
pub(crate) mod settings;
mod ssh;
mod trigger;
mod types;
mod units;
mod util;
mod version_tree;
mod zfs;

use action_bar::start_action_bar_watcher;
use locks::start_lock_watcher;
use routes::routes;
use types::AppConfig;

pub fn web(settings_path: PathBuf, nix_cmd: &str, config_path: &str) -> Result<()> {
    // A plain path (not git+file), so the next getFlake sees unsaved changes; absolute
    // for expressions like (/. + configDir).
    let neo_input_for_eval = std::fs::canonicalize(config_path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| config_path.to_string());

    let rt = Runtime::new().context("create runtime")?;
    let template_dir = util::template_dir();
    let static_dir = util::static_dir();
    rt.block_on(async move {
        let busy = Arc::new(AtomicBool::new(true));
        let pending = Arc::new(AtomicBool::new(true));
        let (unit_tx, _unit_rx) = broadcast::channel::<String>(128);
        let eval = nix::EvalPool::new(
            nix_cmd,
            &neo_input_for_eval,
            busy.clone(),
            pending.clone(),
            unit_tx.clone(),
        )
        .context("prepare nix evaluations")?;
        eval.start();
        let icons = eval.icons();
        let app_config = Arc::new(AppConfig {
            settings_path,
            eval,
            eval_busy: busy,
            eval_pending: pending,
            unit_updates: unit_tx,
            pulls_in_flight: Default::default(),
            clear_appdata_in_flight: Default::default(),
            unit_status: Default::default(),
            resources: Arc::new(resources::ResourceSampler::default()),
        });
        eprintln!(
            "web: config dir {} settings {:?}",
            neo_input_for_eval, app_config.settings_path
        );

        start_action_bar_watcher(app_config.clone());
        start_lock_watcher(app_config.clone());

        let widgets_dir = PathBuf::from(&template_dir).join("options/widgets");
        mount_static_assets(rocket::build(), &static_dir, &widgets_dir)
            .manage(icons)
            .manage::<chat::Host>(Arc::new(chat::NeoHost(app_config.clone())))
            .manage(app_config)
            .attach(Template::fairing())
            .attach(backup_store::PortalSite)
            .configure(rocket::Config::figment().merge(("template_dir", template_dir)))
            .mount("/", routes())
            .mount("/", chat::routes())
            .mount("/", backup_store::routes())
            .launch()
            .await
            .context("rocket launch")?;
        Ok(())
    })
}

/// Both FileServers are catch-alls at rank 10: the nested `/static/widgets` needs a lower
/// rank, or Rocket refuses to launch with "collisions detected".
fn mount_static_assets(
    rocket: rocket::Rocket<rocket::Build>,
    static_dir: impl AsRef<std::path::Path>,
    widgets_dir: impl AsRef<std::path::Path>,
) -> rocket::Rocket<rocket::Build> {
    rocket
        .mount("/static", FileServer::from(static_dir.as_ref()))
        .mount(
            "/static/widgets",
            FileServer::from(widgets_dir.as_ref()).rank(9),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rocket::http::Status;
    use rocket::local::blocking::Client;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_asset_dirs() -> (PathBuf, PathBuf) {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("neo-web-static-{}-{}", std::process::id(), n));
        let static_dir = root.join("static");
        let widgets_dir = root.join("widgets");
        fs::create_dir_all(&static_dir).unwrap();
        fs::create_dir_all(&widgets_dir).unwrap();
        fs::write(static_dir.join("option_form.js"), "/* option form */\n").unwrap();
        fs::write(widgets_dir.join("registry.js"), "/* NeoWidgets */\n").unwrap();
        (static_dir, widgets_dir)
    }

    #[test]
    fn widget_js_is_served_without_route_collisions() {
        let (static_dir, widgets_dir) = temp_asset_dirs();
        let rocket = mount_static_assets(rocket::build(), &static_dir, &widgets_dir);
        let client = Client::tracked(rocket).expect("static FileServers must not collide");

        let widget = client.get("/static/widgets/registry.js").dispatch();
        assert_eq!(widget.status(), Status::Ok);
        assert!(
            widget.into_string().unwrap().contains("NeoWidgets"),
            "widget FileServer should serve colocated registry.js"
        );

        let form = client.get("/static/option_form.js").dispatch();
        assert_eq!(form.status(), Status::Ok);
        assert!(form.into_string().unwrap().contains("option form"));
    }
}
