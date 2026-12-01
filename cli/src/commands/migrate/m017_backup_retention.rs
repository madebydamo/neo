use toml_edit::{DocumentMut, Item};

/// The flat `keep = N` (the newest N backups) of a backup destination became a
/// progressive retention (`keepHourly` … `keepYearly`). A `keep` someone set
/// becomes `keepDaily`: the backup runs once a day by default, so the same days
/// stay covered, and the weekly and monthly backups come on top.
pub(super) fn migrate(doc: &mut DocumentMut) {
    let Some(dests) = doc
        .get_mut("services")
        .and_then(|t| t.get_mut("backup"))
        .and_then(|t| t.get_mut("destinations"))
        .and_then(Item::as_table_like_mut)
    else {
        return;
    };
    for (_, dest) in dests.iter_mut() {
        let Some(dest) = dest.as_table_like_mut() else {
            continue;
        };
        let Some(keep) = dest.remove("keep") else {
            continue;
        };
        if dest.get("keepDaily").is_none() && keep.as_integer().is_some() {
            dest.insert("keepDaily", keep);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::apply_migrations;
    use toml_edit::DocumentMut;

    #[test]
    fn migration_017_turns_keep_into_keep_daily() {
        let mut doc: DocumentMut = r#"
[services.backup.destinations.brugg]
format = "encrypted"
keep = 30

[services.backup.destinations.usb]
format = "zfs"
keep = 5
keepDaily = 9

[services.backup.destinations.plain]
format = "files"
"#
        .parse()
        .unwrap();
        assert!(apply_migrations(&mut doc));
        let d = &doc["services"]["backup"]["destinations"];
        assert!(d["brugg"].get("keep").is_none());
        assert_eq!(d["brugg"]["keepDaily"].as_integer(), Some(30));
        assert!(d["usb"].get("keep").is_none());
        assert_eq!(d["usb"]["keepDaily"].as_integer(), Some(9));
        assert!(d["plain"].get("keepDaily").is_none());
    }

    #[test]
    fn migration_017_moves_a_keep_from_the_old_flat_layout() {
        let mut doc: DocumentMut = "[services.backup]\nhost = \"b\"\nkeep = 20\n"
            .parse()
            .unwrap();
        apply_migrations(&mut doc);
        let main = &doc["services"]["backup"]["destinations"]["main"];
        assert!(main.get("keep").is_none());
        assert_eq!(main["keepDaily"].as_integer(), Some(20));
    }
}
