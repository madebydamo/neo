//! External program paths. A `*_BINARY_PATH` env var always wins.
//! Without it, `system_tool` uses the NixOS system profile when it has the
//! program: a systemd unit's PATH is a closed list, so a bare name fails there.
//! sudo and sops come from PATH: the profile's sudo is not the setuid wrapper
//! (`/run/wrappers/bin`), and sops is no system package. The interactive CLI
//! takes nix from PATH ([`NIX_CLI`]): a shell, `nix run` and the installer bring their own.

use std::path::Path;

use super::command::env_or;

const SYSTEM_PROFILE_BIN: &str = "/run/current-system/sw/bin";

pub const NIX_CLI: &str = "nix";

pub const SUDO_CLI: &str = "sudo";

fn system_tool(var: &str, name: &str) -> String {
    let system = format!("{SYSTEM_PROFILE_BIN}/{name}");
    let fallback = if Path::new(&system).exists() {
        system.as_str()
    } else {
        name
    };
    env_or(var, fallback)
}

pub fn docker() -> String {
    system_tool("DOCKER_BINARY_PATH", "docker")
}

pub fn zfs() -> String {
    system_tool("ZFS_BINARY_PATH", "zfs")
}

pub fn journalctl() -> String {
    system_tool("JOURNALCTL_BINARY_PATH", "journalctl")
}

/// nix for long-running services (the web UI); the CLI uses [`NIX_CLI`].
pub fn nix() -> String {
    system_tool("NIX_BINARY_PATH", "nix")
}

pub fn systemctl() -> String {
    system_tool("SYSTEMCTL_BINARY_PATH", "systemctl")
}

pub fn nix_store(nix: &str) -> String {
    Path::new(nix)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("nix-store"))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "nix-store".to_string())
}

pub fn sudo() -> String {
    env_or("SUDO_BINARY_PATH", SUDO_CLI)
}

pub fn sops() -> String {
    env_or("SOPS_BINARY_PATH", "sops")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_tool_prefers_env_then_profile_then_path() {
        // Unset and empty variables fall through.
        let var = "NEO_BINS_TEST_UNSET_VARIABLE";
        let missing = system_tool(var, "neo-no-such-program");
        assert_eq!(missing, "neo-no-such-program");
        let sh = system_tool(var, "sh");
        if Path::new("/run/current-system/sw/bin/sh").exists() {
            assert_eq!(sh, "/run/current-system/sw/bin/sh");
        } else {
            assert_eq!(sh, "sh");
        }
        // PATH is set for every test run.
        assert_ne!(system_tool("PATH", "sh"), "sh");
    }
}
