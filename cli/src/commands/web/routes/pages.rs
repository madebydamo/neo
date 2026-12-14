use std::path::PathBuf;
use std::sync::Arc;

use rocket::http::ContentType;
use rocket::{get, State};
use rocket_dyn_templates::{Metadata, Template};

use crate::commands::web::guides::{core_url, service_url};
use crate::commands::web::icons::IconSet;
use crate::commands::web::navigator;
use crate::commands::web::panes::load_pane;
use crate::commands::web::routes::branches::branches_template;
use crate::commands::web::types::{
    AppConfig, ConfigurationPageContext, IndexContext, NavigatorContext,
};
use crate::commands::web::util::Htmx;

/// FileServer has no `.webmanifest` MIME type.
#[get("/site.webmanifest")]
pub fn site_webmanifest() -> Option<(ContentType, String)> {
    let path = PathBuf::from(crate::commands::web::util::static_dir()).join("manifest.json");
    let body = std::fs::read_to_string(path).ok()?;
    Some((ContentType::new("application", "manifest+json"), body))
}

/// No evaluation: services load via `/nav-services`.
#[get("/")]
pub fn index() -> Template {
    Template::render(
        "index",
        NavigatorContext {
            theme: "light".to_string(),
            ..Default::default()
        },
    )
}

/// The running generation's build-time file; evaluation only when it is absent.
#[get("/nav-services")]
pub async fn nav_services(config: &State<Arc<AppConfig>>, icons: &State<Arc<IconSet>>) -> Template {
    if let Some(data) = navigator::from_build_file(icons) {
        return Template::render("nav_services", data);
    }
    Template::render("nav_services", config.eval.navigator().await)
}

pub(super) async fn configuration_shell(
    config: &State<Arc<AppConfig>>,
    initial_content_url: &str,
    initial_tab: &str,
    initial_detail: Option<String>,
    initial_content_html: Option<String>,
) -> Template {
    let ctx = {
        let services = config.eval.services().await;
        let theme = config.eval.theme().await;
        ConfigurationPageContext {
            theme,
            eval_error: services.eval_error,
            eval_status_html: config.eval.status_html(false),
            initial_content_url: initial_content_url.to_string(),
            initial_tab: initial_tab.to_string(),
            initial_detail,
            initial_content_html,
            assistant: crate::commands::web::agent::available(),
            guides: services.guides,
            vm_copy: vm_copy_banner(&config.settings_path),
        }
    };
    Template::render("configuration", ctx)
}

fn vm_copy_banner(settings_path: &std::path::Path) -> Option<String> {
    use crate::utils::settings::{bool_at, str_at};
    let doc = crate::utils::settings::load(settings_path).ok()?;
    if bool_at(&doc, &["core", "vmCopy", "enabled"]) != Some(true) {
        return None;
    }
    let name = str_at(&doc, &["core", "hostname"]).unwrap_or("this server");
    let mut text = match str_at(&doc, &["core", "vmCopy", "vmHost"]).filter(|h| !h.is_empty()) {
        Some(host) => format!("This is a copy of {name} running as a VM on {host}."),
        None => format!("This is a copy of {name} running as a VM."),
    };
    if bool_at(&doc, &["core", "vmCopy", "backups"]) != Some(true) {
        text.push_str(" Backups are off until you turn on Back up from this copy.");
    }
    Some(text)
}

/// Where a page sits in the configuration shell.
pub(super) struct ShellSlot<'a> {
    pub url: &'a str,
    pub tab: &'a str,
    pub detail: Option<String>,
}

/// `template` as an HTMX partial, else the full shell with it rendered in.
pub(super) async fn page_or_partial<C: serde::Serialize>(
    config: &State<Arc<AppConfig>>,
    htmx: Htmx,
    meta: &Metadata<'_>,
    template: &'static str,
    ctx: C,
    slot: ShellSlot<'_>,
) -> Template {
    if htmx.is_htmx() {
        return Template::render(template, ctx);
    }
    let html = meta.render(template, &ctx).map(|(_, h)| h);
    configuration_shell(config, slot.url, slot.tab, slot.detail, html).await
}

async fn configuration_services_body(config: &State<Arc<AppConfig>>, htmx: Htmx) -> Template {
    if htmx.is_htmx() {
        Template::render("services_grid", config.eval.services().await)
    } else {
        configuration_shell(config, "/configuration", "services", None, None).await
    }
}

/// Canonical services URL (breadcrumb, logo); configuration_core.js reads it.
#[get("/configuration")]
pub async fn configuration(config: &State<Arc<AppConfig>>, htmx: Htmx) -> Template {
    configuration_services_body(config, htmx).await
}

#[get("/configuration/services")]
pub async fn configuration_services(config: &State<Arc<AppConfig>>, htmx: Htmx) -> Template {
    configuration_services_body(config, htmx).await
}

#[get("/configuration/settings")]
pub async fn configuration_settings(config: &State<Arc<AppConfig>>, htmx: Htmx) -> Template {
    if htmx.is_htmx() {
        Template::render("core_grid", IndexContext::default())
    } else {
        configuration_shell(config, "/configuration/settings", "settings", None, None).await
    }
}

#[get("/configuration/versioning")]
pub async fn configuration_versioning(config: &State<Arc<AppConfig>>, htmx: Htmx) -> Template {
    if htmx.is_htmx() {
        branches_template()
    } else {
        configuration_shell(
            config,
            "/configuration/versioning",
            "versioning",
            None,
            None,
        )
        .await
    }
}

#[get("/configuration/option/<service>")]
pub async fn configuration_option(
    config: &State<Arc<AppConfig>>,
    service: &str,
    htmx: Htmx,
    meta: Metadata<'_>,
) -> Template {
    let mut pane = load_pane(config, false, service).await;
    pane.guides = super::guides::guides_for_service(config, service).await;
    pane.assistant = crate::commands::web::agent::available();
    let url = service_url(service);
    let slot = ShellSlot {
        url: &url,
        tab: "services",
        detail: Some(service.to_string()),
    };
    page_or_partial(config, htmx, &meta, "option_pane", pane, slot).await
}

#[get("/configuration/core/<section>")]
pub async fn configuration_core(
    config: &State<Arc<AppConfig>>,
    section: &str,
    htmx: Htmx,
    meta: Metadata<'_>,
) -> Template {
    let pane = load_pane(config, true, section).await;
    let url = core_url(section);
    let slot = ShellSlot {
        url: &url,
        tab: "settings",
        detail: Some(section.to_string()),
    };
    page_or_partial(config, htmx, &meta, "option_pane", pane, slot).await
}

#[cfg(test)]
mod tests {
    use super::vm_copy_banner;
    use crate::utils::fsutil::TempDir;

    #[test]
    fn a_vm_copy_says_so() {
        let t = TempDir::new("neo-vm-banner").unwrap();
        let p = t.join("settings.toml");
        std::fs::write(&p, "[core]\nhostname = \"wohlen\"\n").unwrap();
        assert_eq!(vm_copy_banner(&p), None);
        std::fs::write(
            &p,
            "[core]\nhostname = \"wohlen\"\n\n[core.vmCopy]\nenabled = true\nvmHost = \"brugg\"\n",
        )
        .unwrap();
        assert_eq!(
            vm_copy_banner(&p).as_deref(),
            Some(
                "This is a copy of wohlen running as a VM on brugg. \
                 Backups are off until you turn on Back up from this copy."
            )
        );
        std::fs::write(
            &p,
            "[core]\nhostname = \"wohlen\"\n\n[core.vmCopy]\nenabled = true\nbackups = true\n",
        )
        .unwrap();
        assert_eq!(
            vm_copy_banner(&p).as_deref(),
            Some("This is a copy of wohlen running as a VM.")
        );
    }
}
