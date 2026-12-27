use toml_edit::{DocumentMut, Item};

const PROFILE_LOCAL: &str = "local";
pub const PROFILE_SERVER: &str = "server";

fn normalize_profile_arg(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" => None,
        "local" | "cli" | "neo-cli" => Some(PROFILE_LOCAL),
        "server" => Some(PROFILE_SERVER),
        _ => {
            crate::say_warn_err!(
                "unknown profile/section {raw:?} — expected local|server (using auto)"
            );
            None
        }
    }
}

pub fn resolve_profile(
    profile_flag: &str,
    section_flag: &str,
    etc_settings_exists: bool,
) -> String {
    if let Some(p) = normalize_profile_arg(profile_flag) {
        return p.to_string();
    }
    if let Some(p) = normalize_profile_arg(section_flag) {
        return p.to_string();
    }
    if etc_settings_exists {
        PROFILE_SERVER.to_string()
    } else {
        PROFILE_LOCAL.to_string()
    }
}

pub const DEFAULT_NEO_INPUT: &str = "github:madebydamo/neo";

pub const DEFAULT_VOLUMES_ROOT: &str = "/var/neo";
pub const DEFAULT_CONFIG_REL: &str = "DATA/AppData/configuration";
/// [`DEFAULT_VOLUMES_ROOT`]/[`DEFAULT_CONFIG_REL`] (checked by a test).
const DEFAULT_SERVER_CONFIG_PATH: &str = "/var/neo/DATA/AppData/configuration";

const DEFAULT_TEMPLATE: &str = "github:madebydamo/neo#homeserver";

pub fn neo_cli_get<'a>(doc: &'a DocumentMut, profile: &str, key: &str) -> Option<&'a str> {
    profile_str(doc, profile, key).or_else(|| shared_str(doc, key))
}

fn non_empty_str(item: &Item) -> Option<&str> {
    item.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn profile_str<'a>(doc: &'a DocumentMut, profile: &str, key: &str) -> Option<&'a str> {
    non_empty_str(doc.get("neo-cli")?.get(profile)?.get(key)?)
}

fn shared_str<'a>(doc: &'a DocumentMut, key: &str) -> Option<&'a str> {
    non_empty_str(doc.get("neo-cli")?.get(key)?)
}

/// A flake ref that only exists on the machine that has this checkout.
pub fn is_local_flake_ref(raw: &str) -> bool {
    let base = flake_base(raw);
    is_path(base) || LOCAL_SCHEMES.iter().any(|p| base.starts_with(p))
}

/// Longest first: `git+file://` before `git+file:`.
const LOCAL_SCHEMES: [&str; 5] = ["git+file://", "git+file:", "path:", "file://", "file:"];

fn flake_base(raw: &str) -> &str {
    raw.trim().split('#').next().unwrap_or("").trim()
}

fn is_path(s: &str) -> bool {
    s.starts_with('/') || s.starts_with("./") || s.starts_with("../")
}

fn local_flake_dir(raw: &str) -> Option<String> {
    let base = flake_base(raw);
    let path = LOCAL_SCHEMES
        .iter()
        .find_map(|p| base.strip_prefix(p))
        .unwrap_or(base);
    is_path(path).then(|| path.to_string())
}

fn template_from_neo_input(input: &str) -> String {
    let input = input.trim();
    if input.is_empty() {
        return DEFAULT_TEMPLATE.to_string();
    }
    if let Some(dir) = local_flake_dir(input) {
        return format!("{dir}#homeserver");
    }
    if input.contains('#') {
        input.to_string()
    } else {
        format!("{input}#homeserver")
    }
}

/// A shared value that points at a local checkout is not used for the server profile.
/// When no custom `neoInput` is set, the release channel (`services.system-updater.channel`)
/// selects the branch on `github:madebydamo/neo`.
fn resolve_neo_input(doc: &DocumentMut, profile: &str) -> String {
    if let Some(v) = profile_str(doc, profile, "neoInput") {
        if v != DEFAULT_NEO_INPUT {
            return v.to_string();
        }
    }
    if let Some(v) = shared_str(doc, "neoInput") {
        if !(profile == PROFILE_SERVER && is_local_flake_ref(v)) && v != DEFAULT_NEO_INPUT {
            return v.to_string();
        }
    }
    crate::utils::channel::neo_input_for_channel(crate::utils::channel::channel_of(doc)).to_string()
}

/// A shared template that is a local path is not used on the server.
pub fn resolve_template(doc: &DocumentMut, profile: &str) -> String {
    if let Some(v) = profile_str(doc, profile, "template") {
        return v.to_string();
    }
    if profile_str(doc, profile, "neoInput").is_some_and(|v| v != DEFAULT_NEO_INPUT) {
        return template_from_neo_input(&resolve_neo_input(doc, profile));
    }
    if let Some(v) = shared_str(doc, "template") {
        if !(profile == PROFILE_SERVER && is_local_flake_ref(v)) {
            return v.to_string();
        }
    }
    template_from_neo_input(&resolve_neo_input(doc, profile))
}

pub fn set_profile_str(doc: &mut DocumentMut, profile: &str, key: &str, value: &str) {
    use toml_edit::Table;
    let cli = doc.entry("neo-cli").or_insert(Item::Table(Table::new()));
    let Some(cli_tbl) = cli.as_table_mut() else {
        return;
    };
    let prof = cli_tbl.entry(profile).or_insert(Item::Table(Table::new()));
    let Some(prof_tbl) = prof.as_table_mut() else {
        return;
    };
    prof_tbl.insert(key, toml_edit::value(value));
}

pub fn resolve_config_path(doc: &DocumentMut, profile: &str) -> String {
    if let Some(p) = neo_cli_get(doc, profile, "configPath") {
        return p.to_string();
    }
    if profile == PROFILE_SERVER {
        DEFAULT_SERVER_CONFIG_PATH.to_string()
    } else {
        "./build".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_path_is_inside_the_default_root() {
        assert_eq!(
            DEFAULT_SERVER_CONFIG_PATH,
            format!("{DEFAULT_VOLUMES_ROOT}/{DEFAULT_CONFIG_REL}")
        );
    }

    fn doc(raw: &str) -> DocumentMut {
        raw.parse().unwrap()
    }

    #[test]
    fn server_ignores_shared_local_checkout() {
        let doc = doc(r#"
[neo-cli]
neoInput = "git+file:/home/damo/Documents/projects/homeserver/neo"
template = "/home/damo/Documents/projects/homeserver/neo#homeserver"

[neo-cli.local]
configPath = "/home/damo/Documents/projects/homeserver/neo/build"
neoInput = "git+file:/home/damo/Documents/projects/homeserver/neo"
template = "/home/damo/Documents/projects/homeserver/neo#homeserver"
"#);
        assert_eq!(resolve_neo_input(&doc, PROFILE_SERVER), DEFAULT_NEO_INPUT);
        assert_eq!(resolve_template(&doc, PROFILE_SERVER), DEFAULT_TEMPLATE);
        assert_eq!(
            resolve_neo_input(&doc, PROFILE_LOCAL),
            "git+file:/home/damo/Documents/projects/homeserver/neo"
        );
        assert_eq!(
            resolve_template(&doc, PROFILE_LOCAL),
            "/home/damo/Documents/projects/homeserver/neo#homeserver"
        );
    }

    #[test]
    fn server_neo_input_override_wins() {
        let doc = doc(r#"
[neo-cli.server]
neoInput = "github:example/neo"
"#);
        assert_eq!(
            resolve_neo_input(&doc, PROFILE_SERVER),
            "github:example/neo"
        );
        assert_eq!(
            resolve_template(&doc, PROFILE_SERVER),
            "github:example/neo#homeserver"
        );
    }

    #[test]
    fn git_file_input_becomes_directory_template() {
        assert_eq!(
            template_from_neo_input("git+file:/srv/neo"),
            "/srv/neo#homeserver"
        );
        assert_eq!(
            template_from_neo_input("github:madebydamo/neo"),
            DEFAULT_TEMPLATE
        );
    }

    #[test]
    fn release_channel_selects_branch_unless_custom_input_overrides() {
        let stable = doc("[services.system-updater]\nchannel = \"stable\"\n");
        assert_eq!(
            resolve_neo_input(&stable, PROFILE_SERVER),
            "github:madebydamo/neo/stable"
        );
        assert_eq!(
            resolve_template(&stable, PROFILE_SERVER),
            "github:madebydamo/neo/stable#homeserver"
        );

        let dev = doc(
            "[services.system-updater]\nchannel = \"dev\"\n[neo-cli.server]\nneoInput = \"github:madebydamo/neo\"\n",
        );
        assert_eq!(
            resolve_neo_input(&dev, PROFILE_SERVER),
            "github:madebydamo/neo/dev"
        );

        let fork = doc(
            "[services.system-updater]\nchannel = \"stable\"\n[neo-cli.server]\nneoInput = \"github:example/neo\"\n",
        );
        assert_eq!(
            resolve_neo_input(&fork, PROFILE_SERVER),
            "github:example/neo"
        );
    }
}
