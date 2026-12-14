use anyhow::{Context, Result};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::command::nix_command;

pub const FILE: &str = "flake.lock";

pub fn relock(config_path: &str, nix_cmd: &str) -> Result<()> {
    let out = nix_command(nix_cmd)
        .current_dir(config_path)
        .args(["flake", "metadata", "--json"])
        .output()
        .with_context(|| format!("run {nix_cmd} flake metadata"))?;
    if !out.status.success() {
        crate::say_warn!(
            "could not lock the inputs of {config_path}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        return Ok(());
    }
    let meta: Value = serde_json::from_slice(&out.stdout).context("parse nix flake metadata")?;
    let path = Path::new(config_path).join(FILE);
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(());
    };
    let mut lock: Value =
        serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    let stale = drop_stale(&mut lock, &meta["locks"]);
    if stale.is_empty() {
        return Ok(());
    }
    fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&lock)?))
        .with_context(|| format!("write {}", path.display()))?;
    crate::say_warn!(
        "{FILE} leaves out {}: Nix cannot lock a local checkout with uncommitted changes, so it is read again on every build. Commit them and build again to lock it at that commit.",
        stale.join(", ")
    );
    Ok(())
}

fn root_inputs(lock: &Value) -> Option<&Map<String, Value>> {
    let root = lock["root"].as_str().unwrap_or("root");
    lock["nodes"][root]["inputs"].as_object()
}

fn source<'a>(lock: &'a Value, input: &'a Value) -> &'a Value {
    match input.as_str() {
        Some(node) => &lock["nodes"][node]["original"],
        None => input,
    }
}

pub fn drop_stale(lock: &mut Value, fresh: &Value) -> Vec<String> {
    let Some(inputs) = root_inputs(lock) else {
        return Vec::new();
    };
    let wanted = root_inputs(fresh);
    let stale: Vec<String> = inputs
        .iter()
        .filter(|(name, input)| {
            let now = wanted.and_then(|w| w.get(name.as_str()));
            now.is_none_or(|n| source(fresh, n) != source(lock, input))
        })
        .map(|(name, _)| name.clone())
        .collect();
    if stale.is_empty() {
        return stale;
    }
    let root = lock["root"].as_str().unwrap_or("root").to_string();
    if let Some(inputs) = lock["nodes"][&root]["inputs"].as_object_mut() {
        for name in &stale {
            inputs.remove(name);
        }
    }
    let reachable = reachable(lock, &root);
    if let Some(nodes) = lock["nodes"].as_object_mut() {
        nodes.retain(|name, _| reachable.contains(name));
    }
    stale
}

fn reachable(lock: &Value, root: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![root.to_string()];
    while let Some(node) = todo.pop() {
        if !seen.insert(node.clone()) {
            continue;
        }
        if let Some(inputs) = lock["nodes"][&node]["inputs"].as_object() {
            todo.extend(
                inputs
                    .values()
                    .filter_map(|v| v.as_str().map(str::to_string)),
            );
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lock(neo: Value) -> Value {
        json!({
            "nodes": {
                "neo": {
                    "inputs": { "crane": "crane", "nixpkgs": ["nixpkgs"] },
                    "locked": { "type": "github", "owner": "madebydamo", "repo": "neo", "rev": "abc" },
                    "original": neo
                },
                "crane": { "locked": { "type": "github" }, "original": { "type": "github", "owner": "ipetkov", "repo": "crane" } },
                "nixpkgs": { "locked": { "type": "github" }, "original": { "type": "github", "owner": "NixOS", "repo": "nixpkgs" } },
                "plugin-x": {
                    "inputs": { "neo": ["neo"], "nixpkgs": ["nixpkgs"] },
                    "locked": { "type": "github" },
                    "original": { "type": "github", "owner": "me", "repo": "x" }
                },
                "root": { "inputs": { "neo": "neo", "nixpkgs": "nixpkgs", "plugin-x": "plugin-x" } }
            },
            "root": "root",
            "version": 7
        })
    }

    fn github() -> Value {
        json!({ "type": "github", "owner": "madebydamo", "repo": "neo" })
    }

    fn checkout() -> Value {
        json!({ "type": "git", "url": "file:/home/me/neo" })
    }

    #[test]
    fn an_input_flake_nix_moved_elsewhere_leaves_the_lock() {
        let mut l = lock(github());
        let stale = drop_stale(&mut l, &lock(checkout()));
        assert_eq!(stale, ["neo"]);
        let nodes = l["nodes"].as_object().unwrap();
        assert!(!nodes.contains_key("neo") && !nodes.contains_key("crane"));
        assert!(nodes.contains_key("nixpkgs") && nodes.contains_key("plugin-x"));
        assert!(l["nodes"]["root"]["inputs"].get("neo").is_none());
    }

    #[test]
    fn a_matching_lock_stays() {
        let mut l = lock(checkout());
        let before = l.clone();
        assert!(drop_stale(&mut l, &lock(checkout())).is_empty());
        assert_eq!(l, before);
    }

    #[test]
    fn an_input_gone_from_flake_nix_leaves_the_lock() {
        let mut l = lock(github());
        let mut fresh = lock(github());
        fresh["nodes"]["root"]["inputs"]
            .as_object_mut()
            .unwrap()
            .remove("plugin-x");
        assert_eq!(drop_stale(&mut l, &fresh), ["plugin-x"]);
        assert!(l["nodes"].get("plugin-x").is_none());
    }
}
