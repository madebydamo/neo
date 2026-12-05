//! SSH keys the UI shows and rotates: the homeserver key and the machine git key.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use crate::commands::web::locks::{system_lock_attr, LockMode};
use crate::commands::web::util::{escape_html, proc};
use crate::utils::command::{env_or, sudo_command};

pub struct KeySpec {
    /// URL segment and DOM id suffix.
    pub id: &'static str,
    title: &'static str,
    hint: &'static str,
    confirm: &'static str,
    key_path: &'static str,
    /// Activation runs the same script with `ensure`.
    script: &'static str,
    script_env: &'static str,
    /// Root-owned key: rotate through `sudo -n`.
    sudo: bool,
}

const KEYS: &[KeySpec] = &[
    KeySpec {
        id: "homeserver",
        title: "Homeserver SSH public key",
        hint: "Authorize this key on remotes (e.g. backup targets).",
        confirm: "Rotate the homeserver SSH key? Remotes (e.g. backup) must be re-authorized with the new public key.",
        key_path: "/home/homeserver/.ssh/id_ed25519",
        script: "/run/current-system/sw/bin/neo-homeserver-ssh-key",
        script_env: "NEO_HOMESERVER_SSH_KEY_CMD",
        sudo: false,
    },
    KeySpec {
        id: "git",
        title: "Git SSH public key",
        hint: "Add this key to your git forge (account SSH key or per-repo deploy key) for private plugins and Hermes. Hosts: core.git.knownHosts.",
        confirm: "Rotate the git SSH key? Forges must be re-authorized with the new public key.",
        key_path: "/var/lib/neo/git/id_ed25519",
        script: "/run/current-system/sw/bin/neo-git-ssh-key",
        script_env: "NEO_GIT_SSH_KEY_CMD",
        sudo: true,
    },
];

pub fn spec(id: &str) -> Option<&'static KeySpec> {
    KEYS.iter().find(|k| k.id == id)
}

/// The key in use: core.git.useHostKey points git at a copy of the host key,
/// published in /etc/neo/git/key (nix/modules/core/git.nix).
fn key_path(spec: &KeySpec) -> String {
    if spec.id == "git" {
        if let Ok(p) = fs::read_to_string(env_or("NEO_GIT_KEY_FILE", "/etc/neo/git/key")) {
            let p = p.trim();
            if !p.is_empty() {
                return p.to_string();
            }
        }
    }
    spec.key_path.to_string()
}

fn read_public_key(pub_path: &str) -> Result<String, String> {
    let path = Path::new(pub_path);
    if !path.is_file() {
        return Err(format!(
            "SSH public key not found at {pub_path} (activation may not have run yet)"
        ));
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("read {pub_path}: {e}"))?;
    let key = raw.trim().to_string();
    if key.is_empty() {
        return Err("SSH public key file is empty".into());
    }
    Ok(key)
}

/// The key script's `rotate` (rm + ensure), as activation would.
pub fn rotate_key(spec: &KeySpec) -> Result<String, String> {
    if key_path(spec) != spec.key_path {
        return Err("git uses the machine host key (core.git.useHostKey); turn that off for a separate, rotatable key".into());
    }
    let pub_path = format!("{}.pub", spec.key_path);
    let script = env_or(spec.script_env, spec.script);
    if Path::new(&script).is_file() {
        let out = if spec.sudo {
            sudo_command().args([&script, "rotate"]).output()
        } else {
            Command::new(&script).arg("rotate").output()
        }
        .map_err(|e| format!("run {script} rotate: {e}"))?;
        proc::check(out, &format!("{script} rotate"))?;
        return read_public_key(&pub_path);
    }
    if spec.sudo {
        return Err(format!("{script} not found; activate first"));
    }

    // Fallback when the script is not on the running system yet (dev / pre-activate).
    let _ = fs::remove_file(spec.key_path);
    let _ = fs::remove_file(&pub_path);
    if let Some(parent) = Path::new(spec.key_path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let out = Command::new("ssh-keygen")
        .args([
            "-t",
            "ed25519",
            "-N",
            "",
            "-f",
            spec.key_path,
            "-C",
            spec.id,
        ])
        .output()
        .map_err(|e| {
            format!("ssh-keygen failed ({e}); install/activate so {script} is available")
        })?;
    proc::check(out, "ssh-keygen")?;
    let _ = fs::set_permissions(spec.key_path, fs::Permissions::from_mode(0o600));
    let _ = fs::set_permissions(&pub_path, fs::Permissions::from_mode(0o644));
    read_public_key(&pub_path)
}

const KEY_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" class="w-5 h-5" aria-hidden="true"><circle cx="8" cy="15" r="4"/><path d="M11 12l8.5-8.5M16.5 7l2.5 2.5M14.5 9l2 2"/></svg>"#;

/// The key's card: the public key (`Ok`) or why there is none yet.
fn card_html(spec: &KeySpec, key: Result<&str, &str>) -> String {
    let key_path = key_path(spec);
    let path = escape_html(&format!("{key_path}.pub"));
    let title = escape_html(spec.title);
    let id = spec.id;
    let lk = system_lock_attr(LockMode::Shared);
    let regenerate = format!(
        r##"hx-post="/ssh/{id}/regenerate"
        hx-target="#ssh-pubkey-card-{id}"
        hx-swap="outerHTML""##
    );
    let (frame, icon, body, actions, after) = match key {
        Ok(key) => {
            let hint = if key_path != spec.key_path {
                "This is the machine's SSH host key (core.git.useHostKey): add it to your git forge. It also decrypts the secrets, so it is not rotated here."
            } else {
                spec.hint
            };
            (
                "border-base-300 bg-base-100",
                "bg-base-200 text-base-content/70",
                format!(
                    r#"<div class="text-xs text-base-content/60">{} <span class="font-mono text-base-content/45 break-all">{path}</span></div>"#,
                    escape_html(hint)
                ),
                format!(
                    r#"<div class="flex items-center gap-1.5 shrink-0">
      <button type="button" class="btn btn-sm btn-ghost" data-neo-copy="ssh-pubkey-value-{id}">Copy</button>
      <button type="button" class="btn btn-sm btn-soft btn-warning"{lk}
        {regenerate}
        hx-confirm="{}">
        Regenerate
      </button>
    </div>"#,
                    escape_html(spec.confirm)
                ),
                format!(
                    r#"
  <pre id="ssh-pubkey-value-{id}" class="mt-3 text-[11px] leading-relaxed font-mono bg-base-200 border border-base-300 px-3 py-2 rounded-field overflow-x-auto whitespace-pre-wrap break-all">{}</pre>"#,
                    escape_html(key)
                ),
            )
        }
        Err(msg) => (
            "border-warning/40 bg-warning/5",
            "bg-warning/15 text-warning",
            format!(
                r#"<p class="text-xs text-base-content/70 mt-0.5">{}</p>
      <p class="text-xs text-base-content/50 mt-0.5">Expected at <span class="font-mono">{path}</span> after activation.</p>"#,
                escape_html(msg)
            ),
            format!(
                r#"<button type="button" class="btn btn-sm btn-primary shrink-0"{lk}
      {regenerate}>
      Generate
    </button>"#
            ),
            String::new(),
        ),
    };
    format!(
        r#"<div id="ssh-pubkey-card-{id}" class="rounded-box border {frame} p-4">
  <div class="flex flex-wrap items-start gap-3">
    <span class="w-9 h-9 shrink-0 rounded-xl {icon} flex items-center justify-center">{KEY_ICON}</span>
    <div class="min-w-[12rem] flex-1">
      <div class="font-semibold text-sm">{title}</div>
      {body}
    </div>
    {actions}
  </div>{after}
</div>"#
    )
}

pub fn card(spec: &KeySpec) -> String {
    let key = read_public_key(&format!("{}.pub", key_path(spec)));
    card_html(spec, key.as_deref().map_err(String::as_str))
}

pub fn rotated_card(spec: &KeySpec, rotated: Result<String, String>) -> String {
    match rotated {
        Ok(k) => card_html(spec, Ok(&k)),
        Err(msg) => card_html(spec, Err(&format!("Regenerate failed: {msg}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_ids_resolve_and_unknown_is_rejected() {
        assert_eq!(
            spec("git").map(|s| s.key_path),
            Some("/var/lib/neo/git/id_ed25519")
        );
        assert!(spec("homeserver").is_some_and(|s| !s.sudo));
        assert!(spec("../etc").is_none());
    }

    #[test]
    fn cards_use_per_key_dom_ids() {
        let git = spec("git").unwrap();
        let html = card_html(git, Ok("ssh-ed25519 AAAA neo-git@x"));
        assert!(html.contains(r#"id="ssh-pubkey-card-git""#));
        assert!(html.contains(r#"hx-post="/ssh/git/regenerate""#));
        assert!(html.contains("ssh-pubkey-value-git"));
    }
}
