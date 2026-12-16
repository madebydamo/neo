pub(crate) mod access;
mod access_geo;
mod access_map;
mod access_ports;
mod activation;
pub(crate) mod agent_tools;
mod branches;
mod changes;
pub(crate) mod guides;
mod helpers;
mod host_devices;
mod icons;
mod locks;
mod nix_repair;
mod oauth;
mod pages;
mod power;
mod prefs;
pub(crate) mod privacy;
mod proposals;
mod resources;
mod save;
mod secrets;
mod settings_file;
mod snapshots;
mod ssh;
mod units;
mod ws;

use rocket::routes;

pub fn routes() -> Vec<rocket::Route> {
    routes![
        pages::site_webmanifest,
        icons::service_icon,
        pages::index,
        pages::nav_services,
        prefs::sidebar_get,
        prefs::sidebar_put,
        prefs::sidebar_delete,
        // Configuration shell + HTMX partials.
        pages::configuration,
        pages::configuration_services,
        pages::configuration_settings,
        pages::configuration_versioning,
        pages::configuration_option,
        pages::configuration_core,
        guides::configuration_guides,
        guides::configuration_guide,
        privacy::configuration_privacy,
        access::configuration_access,
        access::access_set,
        access::access_geo,
        access::access_geo_set,
        proposals::proposal_card,
        proposals::proposal_save,
        proposals::proposal_apply,
        proposals::proposal_reject,
        proposals::proposal_page,
        agent_tools::mcp,
        agent_tools::mcp_get,
        helpers::run_helper,
        oauth::run_oauth,
        host_devices::list_host_devices,
        save::save_service,
        save::save_core_section,
        changes::changes_action_bar,
        changes::changes_summary,
        changes::revert_settings,
        changes::apply_settings,
        changes::flake_inputs,
        changes::flake_update_json,
        changes::flake_update,
        branches::versioning_tree,
        branches::versioning_services,
        branches::versioning_diff,
        branches::versioning_activate,
        branches::versioning_gen_switch,
        power::versioning_gen_boot,
        power::system_reboot,
        power::system_restart_required,
        power::system_boot_id,
        power::system_poweroff,
        branches::versioning_note,
        activation::op_monitor,
        locks::locks_state,
        nix_repair::nix_repair_start,
        units::unit_action,
        units::container_update,
        units::clear_appdata,
        units::services_status,
        snapshots::service_snapshots,
        snapshots::service_snapshot_create,
        snapshots::service_snapshot_restore,
        snapshots::versioning_zfs,
        snapshots::versioning_zfs_snapshot,
        snapshots::versioning_zfs_restore,
        snapshots::versioning_zfs_reboot,
        snapshots::versioning_zfs_cancel,
        snapshots::versioning_zfs_dismiss,
        snapshots::versioning_zfs_apps,
        snapshots::versioning_zfs_verb,
        snapshots::versioning_zfs_comment_form,
        snapshots::versioning_zfs_comment,
        snapshots::service_snapshot_verb,
        snapshots::service_snapshot_comment_form,
        snapshots::service_snapshot_comment,
        units::sse_logs,
        resources::resources_snapshot,
        ws::ws_status,
        ws::ws_op,
        ssh::ssh_public_key_card,
        ssh::ssh_regenerate,
        secrets::secrets_card,
        secrets::secrets_split,
        secrets::secrets_enable,
        secrets::secrets_disable,
        secrets::secrets_rekey,
        settings_file::download_settings,
        settings_file::upload_settings,
    ]
}

#[cfg(test)]
mod tests {
    #[rocket::async_test]
    async fn routes_do_not_collide() {
        let rocket = rocket::build()
            .mount("/", super::routes())
            .mount("/", crate::commands::web::chat::routes())
            .mount("/", crate::commands::web::backup_store::routes());
        if let Err(e) = rocket.ignite().await {
            assert!(
                !matches!(e.kind(), rocket::error::ErrorKind::Collisions(_)),
                "{e}"
            );
        }
    }
}
