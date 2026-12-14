use anyhow::{bail, Result};
use std::process::{Command, Stdio};

use crate::utils::backup::store_ssh::{ssh_g, SshG};
use crate::utils::ssh::{key_body, Login};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    Alive,
    Foreign,
    Silent,
    Unchecked,
}

impl Verdict {
    pub(super) fn refuses(&self) -> bool {
        matches!(self, Verdict::Alive | Verdict::Unchecked)
    }
}

pub(super) fn decide(scanned: &[String], recorded: Option<&str>) -> Verdict {
    let keys: Vec<String> = scanned
        .iter()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let _host = w.next()?;
            let kind = w.next()?;
            let body = w.next()?;
            Some(format!("{kind} {body}"))
        })
        .collect();
    if keys.is_empty() {
        return Verdict::Silent;
    }
    match recorded {
        None => Verdict::Alive,
        Some(r) if keys.iter().any(|k| *k == key_body(r)) => Verdict::Alive,
        Some(_) => Verdict::Foreign,
    }
}

fn destination(spec: &str) -> String {
    let login = Login::new(spec, None, false);
    match &login.port {
        Some(_) => format!("ssh://{}", login.spec()),
        None => login.user_host,
    }
}

fn target(g: &SshG, spec: &str) -> Result<(String, u16)> {
    if g.proxy_jump.is_some() || g.proxy_command.is_some() {
        bail!("{spec} is reached through a jump host or a ProxyCommand, which ssh-keyscan cannot use: pass --original with an address it reaches directly, or --force");
    }
    Ok((g.hop.hostname.clone(), g.hop.port))
}

fn keyscan(host: &str, port: u16) -> Vec<String> {
    Command::new("ssh-keyscan")
        .args(["-T", "10", "-t", "ed25519", "-p", &port.to_string(), host])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn check(original: Option<&str>, recorded: Option<&str>) -> Result<Verdict> {
    let Some(spec) = original else {
        return Ok(Verdict::Unchecked);
    };
    let g = ssh_g(&destination(spec))?;
    let (host, port) = target(&g, spec)?;
    println!("Checking whether the original answers at {host}:{port} …");
    Ok(decide(&keyscan(&host, port), recorded))
}

pub(super) fn explain(v: &Verdict, original: Option<&str>, force: bool) -> Result<()> {
    let at = original.unwrap_or("-");
    match (v, force) {
        (Verdict::Alive, false) => bail!(
            "the original still answers at {at} with its own host key: two copies would fight over the tunnel, the VPN and the backups. Stop it first, or pass --force"
        ),
        (Verdict::Unchecked, false) => bail!(
            "there is no address to check whether the original still runs: pass --original LOGIN, or --force"
        ),
        (Verdict::Alive, true) => {
            crate::say_warn!("The original still answers at {at}; going on because of --force.")
        }
        (Verdict::Unchecked, true) => {
            crate::say_warn!("Not checked whether the original still runs; going on because of --force.")
        }
        (Verdict::Foreign, _) => println!(
            "  Another host key answers at {at}: that is not the original. Going on."
        ),
        (Verdict::Silent, _) => println!("  The original does not answer at {at}."),
    }
    if force && v.refuses() {
        println!("  Risks while both run: the edge flips the tunnel between them, both use the same Tailscale and NetBird identity, and both write the same backups.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOriginalKey";

    fn scan(key: &str) -> Vec<String> {
        vec![
            "# wohlen:22 SSH-2.0-OpenSSH_9.9".to_string(),
            format!("wohlen {key}"),
        ]
    }

    #[test]
    fn its_own_key_is_alive() {
        assert_eq!(
            decide(&scan(KEY), Some(&format!("{KEY} root@wohlen"))),
            Verdict::Alive
        );
    }

    #[test]
    fn a_foreign_key_is_not_the_original() {
        let other = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOtherKey";
        assert_eq!(decide(&scan(other), Some(KEY)), Verdict::Foreign);
        assert!(!Verdict::Foreign.refuses());
    }

    #[test]
    fn any_answer_counts_without_a_recorded_key() {
        assert_eq!(decide(&scan(KEY), None), Verdict::Alive);
    }

    #[test]
    fn no_answer_is_silent() {
        assert_eq!(
            decide(&["# wohlen:22 SSH-2.0".into()], Some(KEY)),
            Verdict::Silent
        );
        assert_eq!(decide(&[], None), Verdict::Silent);
    }

    #[test]
    fn force_lets_it_go_on() {
        assert!(explain(&Verdict::Alive, Some("wohlen"), false).is_err());
        assert!(explain(&Verdict::Unchecked, None, false).is_err());
        assert!(explain(&Verdict::Alive, Some("wohlen"), true).is_ok());
        assert!(explain(&Verdict::Silent, Some("wohlen"), false).is_ok());
    }

    #[test]
    fn ports_reach_ssh_g_as_a_uri() {
        assert_eq!(
            destination("root@127.0.0.1:2222"),
            "ssh://root@127.0.0.1:2222"
        );
        assert_eq!(destination("wohlen"), "wohlen");
        let g = SshG {
            proxy_jump: Some("edge".into()),
            ..Default::default()
        };
        assert!(target(&g, "wohlen").is_err());
    }
}
