//! Load and merge settings.toml (baked defaults + operator file).

use anyhow::{Context, Result};
use std::path::Path;
use toml_edit::{DocumentMut, Item, Table};

/// The settings file in a config repo.
pub const FILE: &str = "settings.toml";

/// Read and parse a settings.toml.
pub fn load(path: &Path) -> Result<DocumentMut> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    text.parse()
        .with_context(|| format!("parse {}", path.display()))
}

/// Write a settings.toml the one way every writer does: keys sorted (stable
/// diffs, the order web saves use) and replaced atomically (the web UI and
/// evaluations read it concurrently).
pub fn save(path: &Path, doc: &mut DocumentMut) -> Result<()> {
    super::toml_sort::sort_document_alphabetically(doc);
    super::fsutil::write_atomic(path, doc.to_string().as_bytes(), None)
}

/// Load baked default settings (if any) and overlay the user file at `path`.
pub fn load_or_default_settings(path: &Path) -> Result<DocumentMut> {
    let default_str = baked_default_settings()?;
    let mut doc = if !default_str.is_empty() {
        default_str.parse().context("parse default TOML")?
    } else {
        DocumentMut::new()
    };
    if path.exists() {
        merge_into(&mut doc, &load(path)?);
    }
    Ok(doc)
}

/// Nix installs point `DEFAULT_SETTINGS_PATH` at a store file so changing
/// those defaults does not rebuild the crate. `option_env!` remains the
/// fallback for a binary compiled with the toml inlined.
fn baked_default_settings() -> Result<String> {
    match std::env::var("DEFAULT_SETTINGS_PATH") {
        Ok(path) if !path.is_empty() => std::fs::read_to_string(&path)
            .with_context(|| format!("read baked default settings from {path}")),
        _ => Ok(option_env!("DEFAULT_SETTINGS_TOML")
            .unwrap_or("")
            .to_string()),
    }
}

/// The item at a dotted path, e.g. `&["core", "ssh", "authorizedKeys"]`.
pub fn item_at<'a>(doc: &'a DocumentMut, path: &[&str]) -> Option<&'a Item> {
    let mut item = doc.as_item();
    for p in path {
        item = item.get(p)?;
    }
    Some(item)
}

pub fn str_at<'a>(doc: &'a DocumentMut, path: &[&str]) -> Option<&'a str> {
    item_at(doc, path)?.as_str()
}

pub fn bool_at(doc: &DocumentMut, path: &[&str]) -> Option<bool> {
    item_at(doc, path)?.as_bool()
}

/// The table at `key`, created (or replacing a value that is no table) if needed.
pub fn ensure_table<'a>(parent: &'a mut Table, key: &str) -> &'a mut Table {
    let item = parent.entry(key).or_insert(Item::None);
    if !item.is_table() {
        *item = Item::Table(Table::new());
    }
    match item {
        Item::Table(t) => t,
        _ => unreachable!("replaced by a table above"),
    }
}

/// `[disko] enabled`: Neo partitions the disks (instead of a layout made by hand).
pub fn disko_enabled(doc: &DocumentMut) -> bool {
    bool_at(doc, &["disko", "enabled"]).unwrap_or(false)
}

/// Disko with the ZFS layout (`disko.filesystem`, default `zfs`): pool,
/// snapshots and ZFS backups. `ext4` is one plain filesystem.
pub fn disko_zfs(doc: &DocumentMut) -> bool {
    disko_enabled(doc) && str_at(doc, &["disko", "filesystem"]).unwrap_or("zfs") == "zfs"
}

/// Every entry of `core.ssh.authorizedKeys`.
pub fn authorized_keys(doc: &DocumentMut) -> Vec<&str> {
    strings_at(doc, &["core", "ssh", "authorizedKeys"])
}

/// The strings of an array setting (empty when unset).
pub fn strings_at<'a>(doc: &'a DocumentMut, path: &[&str]) -> Vec<&'a str> {
    item_at(doc, path).map(str_array).unwrap_or_default()
}

pub fn str_array(item: &Item) -> Vec<&str> {
    item.as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default()
}

/// The host key recorded in `core.secrets.hostKey`.
pub fn recorded_host_key(doc: &DocumentMut) -> Option<&str> {
    str_at(doc, &["core", "secrets", "hostKey"])
}

fn merge_into(base: &mut DocumentMut, overlay: &DocumentMut) {
    for (k, v) in overlay.iter() {
        match v {
            toml_edit::Item::Table(t) => {
                if let Some(b) = base.get_mut(k).and_then(|x| x.as_table_mut()) {
                    for (ik, iv) in t.iter() {
                        // Nested profile tables (local/server): merge keys, do not replace whole table.
                        if let (Some(bt), Some(ot)) =
                            (b.get_mut(ik).and_then(|x| x.as_table_mut()), iv.as_table())
                        {
                            for (nk, nv) in ot.iter() {
                                bt.insert(nk, nv.clone());
                            }
                        } else {
                            b.insert(ik, iv.clone());
                        }
                    }
                } else {
                    base.insert(k, toml_edit::Item::Table(t.clone()));
                }
            }
            _ => {
                base.insert(k, v.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigates_dotted_paths() {
        let doc: DocumentMut = "[a.b]\ns = \"x\"\nt = true\n".parse().unwrap();
        assert_eq!(str_at(&doc, &["a", "b", "s"]), Some("x"));
        assert_eq!(bool_at(&doc, &["a", "b", "t"]), Some(true));
        assert_eq!(str_at(&doc, &["a", "b", "t"]), None);
        assert!(item_at(&doc, &["a", "nope", "s"]).is_none());
    }

    #[test]
    fn save_sorts_and_load_reads_back() {
        let dir = crate::utils::fsutil::TempDir::new("neo-settings-test").unwrap();
        let path = dir.join(FILE);
        let mut doc: DocumentMut = "[z]\nb = 1\na = 2\n[a]\nx = 1\n".parse().unwrap();
        save(&path, &mut doc).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.find("[a]").unwrap() < text.find("[z]").unwrap(),
            "{text}"
        );
        assert!(
            text.find("a = 2").unwrap() < text.find("b = 1").unwrap(),
            "{text}"
        );
        let back = load(&path).unwrap();
        assert_eq!(back["z"]["b"].as_integer(), Some(1));
    }

    #[test]
    fn load_names_the_file_on_errors() {
        let dir = crate::utils::fsutil::TempDir::new("neo-settings-test").unwrap();
        let path = dir.join(FILE);
        let err = format!("{:#}", load(&path).unwrap_err());
        assert!(err.contains("read ") && err.contains(FILE), "{err}");
        std::fs::write(&path, "not = = toml").unwrap();
        let err = format!("{:#}", load(&path).unwrap_err());
        assert!(err.contains("parse "), "{err}");
    }

    #[test]
    fn ensure_table_creates_and_replaces() {
        let mut doc: DocumentMut = "a = 1\n[b]\nkeep = 2\n".parse().unwrap();
        ensure_table(doc.as_table_mut(), "a");
        assert!(doc["a"].is_table());
        ensure_table(doc.as_table_mut(), "b");
        assert_eq!(doc["b"]["keep"].as_integer(), Some(2));
        ensure_table(doc.as_table_mut(), "c");
        assert!(doc["c"].is_table());
    }

    #[test]
    fn disko_layouts() {
        let doc = |t: &str| t.parse::<DocumentMut>().unwrap();
        assert!(!disko_zfs(&doc("")));
        assert!(disko_zfs(&doc("[disko]\nenabled = true\n")));
        assert!(!disko_zfs(&doc(
            "[disko]\nenabled = false\nfilesystem = \"zfs\"\n"
        )));
        let ext4 = doc("[disko]\nenabled = true\nfilesystem = \"ext4\"\n");
        assert!(disko_enabled(&ext4) && !disko_zfs(&ext4));
    }
}
