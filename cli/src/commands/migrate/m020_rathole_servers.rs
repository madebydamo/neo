use toml_edit::{DocumentMut, Item, Table};

use super::KeyRename;
use crate::utils::settings::{ensure_table, item_at, str_at};

const FIELDS: [&str; 6] = [
    "remoteAddr",
    "port",
    "name",
    "token",
    "certificateOnly",
    "extraServices",
];

/// Move the single tunnel server to `services.rathole.servers.primary`.
pub(crate) fn migrate(doc: &mut DocumentMut) -> &'static [KeyRename] {
    let has_servers = item_at(doc, &["services", "rathole", "servers"])
        .and_then(Item::as_table_like)
        .is_some_and(|t| !t.is_empty());
    let has_single = str_at(doc, &["services", "rathole", "remoteAddr"])
        .is_some_and(|addr| !addr.trim().is_empty());
    if has_servers || !has_single {
        return &[];
    }
    let rathole = ensure_table(ensure_table(doc.as_table_mut(), "services"), "rathole");
    let mut primary = Table::new();
    for key in FIELDS {
        if let Some(value) = rathole.remove(key) {
            primary.insert(key, value);
        }
    }
    let servers = ensure_table(rathole, "servers");
    servers.set_implicit(true);
    servers.insert("primary", Item::Table(primary));
    &[(
        "services.rathole.token",
        "services.rathole.servers.primary.token",
    )]
}

#[cfg(test)]
mod tests {
    use super::super::{apply_migrations, get_applied, migrate as run};
    use crate::utils::fsutil::TempDir;
    use crate::utils::secrets_yaml::{lookup, read_plain, Node};
    use crate::utils::settings::load;
    use std::fs;
    use toml_edit::DocumentMut;

    const ID: &str = "020-rathole-servers";

    fn migrated(raw: &str) -> DocumentMut {
        let mut doc: DocumentMut = raw.parse().unwrap();
        assert!(apply_migrations(&mut doc));
        doc.to_string().parse().unwrap()
    }

    #[test]
    fn migration_020_moves_the_single_server_into_primary() {
        let doc = migrated(
            r#"
[services.rathole]
enabled = true
isWeb = true
remoteAddr = "edge.example.com"
port = 2333
name = "home"
token = "tok"
certificateOnly = true

[services.rathole.extraServices.gitea_ssh]
localAddr = "127.0.0.1:2222"
"#,
        );
        let r = doc["services"]["rathole"].as_table().unwrap();
        let mut left: Vec<&str> = r.iter().map(|(k, _)| k).collect();
        left.sort();
        assert_eq!(left, ["enabled", "isWeb", "servers"]);
        let primary = &r["servers"]["primary"];
        assert_eq!(primary["remoteAddr"].as_str(), Some("edge.example.com"));
        assert_eq!(primary["port"].as_integer(), Some(2333));
        assert_eq!(primary["name"].as_str(), Some("home"));
        assert_eq!(primary["token"].as_str(), Some("tok"));
        assert_eq!(primary["certificateOnly"].as_bool(), Some(true));
        assert_eq!(
            primary["extraServices"]["gitea_ssh"]["localAddr"].as_str(),
            Some("127.0.0.1:2222")
        );
    }

    #[test]
    fn migration_020_reads_an_inline_table() {
        let doc = migrated(
            "[services]\nrathole = { enabled = true, remoteAddr = \"edge\", name = \"home\", extraServices = { ssh = { localAddr = \"127.0.0.1:22\" } } }\n",
        );
        let r = &doc["services"]["rathole"];
        assert_eq!(r["enabled"].as_bool(), Some(true));
        let primary = &r["servers"]["primary"];
        assert_eq!(primary["name"].as_str(), Some("home"));
        assert_eq!(
            primary["extraServices"]["ssh"]["localAddr"].as_str(),
            Some("127.0.0.1:22")
        );
    }

    #[test]
    fn migration_020_leaves_servers_and_unset_tunnels_alone() {
        for raw in [
            "[services.rathole]\nremoteAddr = \"old\"\nname = \"home\"\n\n[services.rathole.servers.edge2]\nremoteAddr = \"new\"\n",
            "[services.rathole]\nenabled = false\nname = \"home\"\n",
            "[services.rathole]\nremoteAddr = \"\"\n",
            "[services.dufs]\nenabled = true\n",
        ] {
            let before: DocumentMut = raw.parse().unwrap();
            let rathole = |d: &DocumentMut| {
                d["services"].get("rathole").map(|r| r.to_string())
            };
            assert_eq!(rathole(&migrated(raw)), rathole(&before), "{raw}");
        }
    }

    #[test]
    fn migration_020_is_idempotent() {
        let mut doc: DocumentMut = "[services.rathole]\nremoteAddr = \"edge\"\n"
            .parse()
            .unwrap();
        assert!(super::migrate(&mut doc).len() == 1);
        let once = doc.to_string();
        assert!(super::migrate(&mut doc).is_empty());
        assert_eq!(doc.to_string(), once);
    }

    #[test]
    fn migration_020_moves_the_token_in_secrets_yaml() {
        let dir = TempDir::new("neo-migrate-rathole").unwrap();
        let settings = dir.join("settings.toml");
        let secrets = dir.join("secrets.yaml");
        fs::write(
            &settings,
            "[services.rathole]\nremoteAddr = \"edge\"\nname = \"home\"\n",
        )
        .unwrap();
        fs::write(
            &secrets,
            "services:\n  dufs:\n    password: \"keep\"\n  rathole:\n    token: \"tok\"\n",
        )
        .unwrap();
        let config = settings.parent().unwrap().to_str().unwrap();
        for _ in 0..2 {
            run(config, &settings, false).unwrap();
            let tree = read_plain(&secrets).unwrap();
            let at = |p: &str| lookup(&tree, &p.split('.').collect::<Vec<_>>()).cloned();
            assert_eq!(at("services.rathole.token"), None);
            assert_eq!(
                at("services.rathole.servers.primary.token"),
                Some(Node::Leaf("tok".into()))
            );
            assert_eq!(
                at("services.dufs.password"),
                Some(Node::Leaf("keep".into()))
            );
        }
        let doc = load(&settings).unwrap();
        assert_eq!(
            doc["services"]["rathole"]["servers"]["primary"]["name"].as_str(),
            Some("home")
        );
    }

    #[test]
    fn migration_020_waits_when_the_encrypted_token_cannot_be_moved() {
        let dir = TempDir::new("neo-migrate-rathole").unwrap();
        let settings = dir.join("settings.toml");
        let secrets = dir.join("secrets.sops.yaml");
        let locked = "services:\n  rathole:\n    token: ENC[x]\nsops:\n  mac: none\n";
        fs::write(&settings, "[services.rathole]\nremoteAddr = \"edge\"\n").unwrap();
        fs::write(&secrets, locked).unwrap();
        let config = settings.parent().unwrap().to_str().unwrap();
        run(config, &settings, false).unwrap();
        let doc = load(&settings).unwrap();
        assert_eq!(
            doc["services"]["rathole"]["remoteAddr"].as_str(),
            Some("edge")
        );
        assert!(doc["services"]["rathole"].get("servers").is_none());
        let applied = get_applied(&doc);
        assert!(applied.len() > 10 && !applied.iter().any(|id| id == ID));
        assert_eq!(fs::read_to_string(&secrets).unwrap(), locked);
    }
}
