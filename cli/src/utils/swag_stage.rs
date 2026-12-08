//! Pre-switch SWAG certificate staging.
//!
//! Before switching a system whose SWAG certificate parameters changed (domain,
//! subdomains, extra domains, onlySubdomains or certProvider), we start a
//! temporary `swag-staging` container on a clean copy of only `dhparams.pem`
//! and (when the provider is unchanged) `etc/letsencrypt/accounts/`. Because
//! live certificates and `.donoteditthisfile.conf` are never copied into
//! staging, `swag-staging` never revokes the running server's certificate.
//!
//! While `swag-staging` validates over ACME HTTP-01, the running `swag`
//! container keeps serving HTTPS (port 443) uninterrupted and proxies only
//! `/.well-known/acme-challenge/` (port 80) to `swag-staging:80` over the
//! shared Docker network. If `swag` is not running yet, `swag-staging` binds
//! `localHttpPort:80` directly.
//!
//! On success, the staged `etc/letsencrypt`, `keys` and `.donoteditthisfile.conf`
//! are promoted into SWAG's appdata so the subsequent switch only runs `swag-config`
//! to reload nginx live with the new certificate and vhosts (zero downtime). On failure,
//! activation aborts before touching git branches, the system profile, or any running service.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use super::bins;
use super::command::check_output;

pub const SPEC_FILENAME: &str = "neo-swag-spec.json";
const STAGING_CONTAINER: &str = "swag-staging";
const STAGING_DIR_NAME: &str = ".neo-cert-staging";
const DEFAULT_TIMEOUT_SECS: u64 = 180;
/// Minimum remaining lifetime (seconds) for an existing cert to count as valid.
const MIN_VALID_SECS: u64 = 86_400;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwagCertSpec {
    pub domain: String,
    #[serde(default)]
    pub subdomains: Vec<String>,
    #[serde(default)]
    pub extra_domains: Vec<String>,
    #[serde(default = "default_true")]
    pub only_subdomains: bool,
    pub cert_provider: String,
    #[serde(default)]
    pub email: Option<String>,
    pub image: String,
    pub appdata: String,
    pub local_http_port: u16,
    pub shared_network: String,
    pub uid: u32,
    pub gid: u32,
    pub time_zone: String,
}

fn default_true() -> bool {
    true
}

impl SwagCertSpec {
    pub fn load_from_toplevel(toplevel: &Path) -> Result<Option<Self>> {
        let path = toplevel.join(SPEC_FILENAME);
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("read SWAG cert spec {}", path.display()))?;
        let spec: Self = serde_json::from_str(&raw)
            .with_context(|| format!("parse SWAG cert spec {}", path.display()))?;
        if spec.domain.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(spec))
    }

    pub fn url_lower(&self) -> String {
        self.domain.trim().to_ascii_lowercase()
    }

    pub fn subdomains_csv(&self) -> String {
        self.subdomains
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn extra_domains_csv(&self) -> String {
        self.extra_domains
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn only_subdomains_str(&self) -> &'static str {
        if self.only_subdomains {
            "true"
        } else {
            "false"
        }
    }

    pub fn cert_provider_lower(&self) -> String {
        self.cert_provider.trim().to_ascii_lowercase()
    }

    pub fn email_lower(&self) -> String {
        self.email
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    }

    /// Exact SAN list that `linuxserver/docker-swag` requests for this spec.
    pub fn expected_domains(&self) -> Vec<String> {
        let url = self.url_lower();
        let subs: Vec<String> = self
            .subdomains
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut push = |d: String| {
            if !d.is_empty() && seen.insert(d.clone()) {
                out.push(d);
            }
        };

        if subs.is_empty() || !self.only_subdomains {
            push(url.clone());
        }
        for sub in subs {
            if sub == "wildcard" {
                push(format!("*.{url}"));
            } else {
                push(format!("{sub}.{url}"));
            }
        }
        for extra in &self.extra_domains {
            let e = extra.trim().to_ascii_lowercase();
            if !e.is_empty() {
                push(e);
            }
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CertIssueKind {
    Dns,
    Connection,
    Unauthorized,
    RateLimit,
    Provider,
    Timeout,
    Other,
}

impl CertIssueKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Dns => "DNS",
            Self::Connection => "Port 80 / Firewall",
            Self::Unauthorized => "Wrong server",
            Self::RateLimit => "Rate limit",
            Self::Provider => "Certificate provider",
            Self::Timeout => "Timed out",
            Self::Other => "Certificate",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertIssue {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    pub kind: CertIssueKind,
    pub label: String,
    pub detail: String,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertStageError {
    pub summary: String,
    pub provider: String,
    pub domains: Vec<String>,
    pub issues: Vec<CertIssue>,
}

impl std::fmt::Display for CertStageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "{}", self.summary)?;
        for issue in &self.issues {
            if let Some(d) = &issue.domain {
                writeln!(f, "  - {} [{}]: {}", d, issue.label, issue.detail)?;
            } else {
                writeln!(f, "  - [{}]: {}", issue.label, issue.detail)?;
            }
            writeln!(f, "    Fix: {}", issue.hint)?;
        }
        Ok(())
    }
}

impl std::error::Error for CertStageError {}

#[derive(Debug, PartialEq, Eq)]
pub enum StageOutcome {
    /// SWAG is disabled, has no domain, or Docker is not running yet.
    NotApplicable(String),
    /// Existing live certificate already covers the target parameters and SANs.
    AlreadyValid,
    /// Staged a new certificate and promoted it into SWAG's appdata.
    Staged,
}

/// Run pre-switch certificate staging for the built system toplevel.
///
/// Returns `Ok(StageOutcome)` when the switch may proceed, or `Err(CertStageError)`
/// (wrapped in `anyhow::Error` so callers can downcast for structured UI output)
/// when certificate issuance failed and the switch must abort.
pub fn stage_for_toplevel(toplevel: &Path) -> Result<StageOutcome> {
    let Some(spec) = SwagCertSpec::load_from_toplevel(toplevel)? else {
        return Ok(StageOutcome::NotApplicable(
            "SWAG disabled or no domain set".into(),
        ));
    };

    let expected = spec.expected_domains();
    if expected.is_empty() {
        return Ok(StageOutcome::NotApplicable(
            "no certificate domains configured".into(),
        ));
    }

    let docker = bins::docker();
    if !docker_daemon_ready(&docker) {
        println!("SWAG certificate pre-flight: Docker daemon not reachable — skipping");
        return Ok(StageOutcome::NotApplicable("Docker not running".into()));
    }

    let appdata = Path::new(&spec.appdata);
    let existing_params = read_donotedit_conf(appdata);
    if params_match_spec(existing_params.as_ref(), &spec)
        && live_cert_covers_domains(appdata, &docker, &expected)
    {
        println!(
            "SWAG certificate already covers all {} domain(s) ({}) — skipping pre-flight",
            expected.len(),
            spec.cert_provider_lower()
        );
        return Ok(StageOutcome::AlreadyValid);
    }

    println!(
        "=== Pre-flight SWAG certificate staging ({}, {} domain(s)) ===",
        spec.cert_provider_lower(),
        expected.len()
    );
    for d in &expected {
        println!("  • {d}");
    }

    // Fast public DNS pre-check (1.1.1.1 / 8.8.8.8): catches missing DNS records
    // in <1s with exact domain errors instead of waiting minutes for ZeroSSL to
    // time out, and avoids burning ACME rate limits on typos. Best-effort: if
    // public resolvers are unreachable, we fall through to swag-staging.
    let dns_issues = precheck_public_dns(&expected);
    if !dns_issues.is_empty() {
        let err = CertStageError {
            summary: "Could not get HTTPS certificates because DNS is not configured for one or more domains — activation stopped, your server was not changed.".into(),
            provider: spec.cert_provider_lower(),
            domains: expected.clone(),
            issues: dns_issues,
        };
        return Err(err.into());
    }

    ensure_image_present(&docker, &spec.image)?;

    let live_running = container_running(&docker, "swag");
    // Reuse the existing ACME account for Let's Encrypt (avoids account-creation
    // rate limits). Never reuse for ZeroSSL: SWAG always fetches fresh EAB creds
    // when fullchain.pem is absent, which conflicts with a pre-existing account.
    let reuse_accounts = spec.cert_provider_lower() == "letsencrypt"
        && existing_params
            .as_ref()
            .and_then(|p| p.get("ORIGCERTPROVIDER"))
            .is_some_and(|p| p.eq_ignore_ascii_case("letsencrypt"));

    let mut guard = StagingGuard::new(docker.clone(), appdata.to_path_buf(), spec.image.clone());
    guard.cleanup_stale_container();
    seed_staging_dir(&docker, &spec, reuse_accounts)?;

    if live_running {
        println!(
            "Live SWAG is running: keeping HTTPS (443) up and forwarding port 80 ACME challenges to {STAGING_CONTAINER}"
        );
        guard.install_live_acme_proxy()?;
    } else {
        println!(
            "Live SWAG is not running: starting {STAGING_CONTAINER} directly on port {}",
            spec.local_http_port
        );
    }

    start_staging_container(&docker, &spec, live_running)?;

    let timeout = staging_timeout();
    let watch = watch_staging_logs(&docker, timeout);

    let result = match watch.status {
        WatchStatus::Succeeded => {
            match verify_staged_cert_in_container(&docker, &expected) {
                Ok(()) => {
                    println!(
                        "✓ Staged certificate verified for all {} domain(s)",
                        expected.len()
                    );
                    // Stop staging container and restore live SWAG before promoting files.
                    guard.stop_container();
                    guard.restore_live_nginx();
                    promote_staged_certs(&docker, &spec)?;
                    guard.disarm_cleanup();
                    println!(
                        "✓ Promoted new certificate into {} — ready to switch",
                        spec.appdata
                    );
                    Ok(StageOutcome::Staged)
                }
                Err(reason) => {
                    let err = CertStageError {
                        summary: "Staged certificate did not cover all expected domains — activation stopped, your server was not changed.".into(),
                        provider: spec.cert_provider_lower(),
                        domains: expected.clone(),
                        issues: vec![CertIssue {
                            domain: None,
                            kind: CertIssueKind::Other,
                            label: CertIssueKind::Other.label().into(),
                            detail: reason,
                            hint: "Check the activation output above for details from Certbot.".into(),
                        }],
                    };
                    Err(err.into())
                }
            }
        }
        WatchStatus::Failed => {
            let extra_log = read_staging_certbot_log(&docker, &spec);
            let combined = format!("{}\n{}", watch.logs, extra_log);
            let err = diagnose_cert_failure(&combined, &spec, &expected, false);
            Err(err.into())
        }
        WatchStatus::TimedOut => {
            let extra_log = read_staging_certbot_log(&docker, &spec);
            let combined = format!("{}\n{}", watch.logs, extra_log);
            let err = diagnose_cert_failure(&combined, &spec, &expected, true);
            Err(err.into())
        }
    };

    drop(guard);
    result
}

fn staging_timeout() -> Duration {
    let secs = std::env::var("NEO_SWAG_STAGE_TIMEOUT")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n >= 10)
        .unwrap_or(DEFAULT_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

#[derive(Debug, PartialEq, Eq)]
enum PublicDnsOutcome {
    HasAddress,
    NxDomain,
    NoAddress,
    Inconclusive,
}

/// Parse full `dig` output (`+noall +comments +answer`) for an `A` or `AAAA` query.
fn parse_dig_response(output: &str, rr_type: &str) -> PublicDnsOutcome {
    let mut status: Option<&str> = None;
    let mut has_address = false;
    let mut in_answer = false;

    for raw in output.lines() {
        let line = raw.trim();
        if let Some(idx) = line.find("status:") {
            let rest = &line[idx + "status:".len()..];
            let code = rest
                .trim_start()
                .split(|c: char| c == ',' || c.is_ascii_whitespace())
                .next()
                .unwrap_or("");
            if !code.is_empty() {
                status = Some(code);
            }
        }
        if line.starts_with(";; ANSWER SECTION:") {
            in_answer = true;
            continue;
        }
        if line.starts_with(";;") {
            in_answer = false;
            continue;
        }
        if in_answer && !line.is_empty() {
            // Standard dig answer columns: <name> <ttl> IN <type> <rdata>
            let mut cols = line.split_whitespace();
            let (_name, _ttl, _class, ty) = (cols.next(), cols.next(), cols.next(), cols.next());
            if ty.is_some_and(|t| t.eq_ignore_ascii_case(rr_type)) {
                has_address = true;
            }
        }
    }

    match status {
        Some("NXDOMAIN") => PublicDnsOutcome::NxDomain,
        Some("NOERROR") => {
            if has_address {
                PublicDnsOutcome::HasAddress
            } else {
                PublicDnsOutcome::NoAddress
            }
        }
        _ => PublicDnsOutcome::Inconclusive,
    }
}

fn dig_query(resolver: &str, domain: &str, rr_type: &str) -> PublicDnsOutcome {
    let Ok(out) = Command::new("dig")
        .args([
            &format!("@{resolver}"),
            "+time=2",
            "+tries=1",
            "+noall",
            "+comments",
            "+answer",
            domain,
            rr_type,
        ])
        .output()
    else {
        return PublicDnsOutcome::Inconclusive;
    };
    if !out.status.success() {
        return PublicDnsOutcome::Inconclusive;
    }
    parse_dig_response(&String::from_utf8_lossy(&out.stdout), rr_type)
}

fn check_domain_public_dns(domain: &str) -> Option<CertIssue> {
    if domain.starts_with("*.") {
        return None;
    }
    for resolver in ["1.1.1.1", "8.8.8.8"] {
        let a = dig_query(resolver, domain, "A");
        if a == PublicDnsOutcome::HasAddress {
            return None;
        }
        if a == PublicDnsOutcome::Inconclusive {
            continue;
        }
        let aaaa = dig_query(resolver, domain, "AAAA");
        if aaaa == PublicDnsOutcome::HasAddress {
            return None;
        }
        if aaaa == PublicDnsOutcome::Inconclusive {
            continue;
        }
        let detail = if a == PublicDnsOutcome::NxDomain && aaaa == PublicDnsOutcome::NxDomain {
            format!(
                "Public DNS ({resolver}) returned NXDOMAIN for {domain} — no DNS record exists."
            )
        } else {
            format!("Public DNS ({resolver}) found no A or AAAA address records for {domain}.")
        };
        return Some(CertIssue {
            domain: Some(domain.to_string()),
            kind: CertIssueKind::Dns,
            label: CertIssueKind::Dns.label().into(),
            detail,
            hint: format!(
                "Add an A/AAAA (or CNAME) DNS record pointing {domain} to your server's public IP or your streamproxy edge."
            ),
        });
    }
    None
}

fn precheck_public_dns(domains: &[String]) -> Vec<CertIssue> {
    // Check in parallel so even 20+ domains finish in ~0.3s.
    std::thread::scope(|s| {
        let handles: Vec<_> = domains
            .iter()
            .map(|d| s.spawn(move || check_domain_public_dns(d)))
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok().flatten())
            .collect()
    })
}

fn docker_daemon_ready(docker: &str) -> bool {
    Command::new(docker)
        .arg("info")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn container_running(docker: &str, name: &str) -> bool {
    Command::new(docker)
        .args(["inspect", "-f", "{{.State.Running}}", name])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|s| s.trim() == "true")
}

fn ensure_image_present(docker: &str, image: &str) -> Result<()> {
    let exists = Command::new(docker)
        .args(["image", "inspect", image])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if exists {
        return Ok(());
    }
    println!("Pulling SWAG image {image} for certificate pre-flight…");
    let status = Command::new(docker)
        .args(["pull", image])
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .with_context(|| format!("docker pull {image}"))?;
    if !status.success() {
        bail!("failed to pull SWAG image {image} ({status})");
    }
    Ok(())
}

/// Parse `/config/.donoteditthisfile.conf` (space-separated `KEY="VAL"` tokens).
pub fn parse_donotedit_conf(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            continue;
        }
        let key = raw[key_start..i].to_string();
        i += 1; // skip '='
        let val = if i < bytes.len() && bytes[i] == b'"' {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let s = raw[start..i].to_string();
            if i < bytes.len() {
                i += 1;
            }
            s
        } else {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            raw[start..i].to_string()
        };
        if !key.is_empty() {
            map.insert(key, val);
        }
    }
    map
}

fn read_donotedit_conf(appdata: &Path) -> Option<HashMap<String, String>> {
    for name in [".donoteditthisfile.conf", "donoteditthisfile.conf"] {
        if let Ok(raw) = fs::read_to_string(appdata.join(name)) {
            return Some(parse_donotedit_conf(&raw));
        }
    }
    None
}

pub fn params_match_spec(existing: Option<&HashMap<String, String>>, spec: &SwagCertSpec) -> bool {
    let Some(map) = existing else {
        return false;
    };
    let get = |k: &str| {
        map.get(k)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default()
    };
    get("ORIGURL") == spec.url_lower()
        && get("ORIGSUBDOMAINS") == spec.subdomains_csv()
        && get("ORIGONLY_SUBDOMAINS") == spec.only_subdomains_str()
        && get("ORIGEXTRA_DOMAINS") == spec.extra_domains_csv()
        && get("ORIGVALIDATION") == "http"
        && get("ORIGCERTPROVIDER") == spec.cert_provider_lower()
        && get("ORIGSTAGING").is_empty()
        && get("ORIGDNSPLUGIN").is_empty()
        && get("ORIGCERT_PROFILE").is_empty()
}

fn live_cert_covers_domains(appdata: &Path, docker: &str, expected: &[String]) -> bool {
    let cert_path = appdata.join("keys/letsencrypt/fullchain.pem");
    if !cert_path.exists() {
        return false;
    }
    // Try host `openssl` first; fall back to `docker exec swag openssl` if host lacks openssl.
    let output = Command::new("openssl")
        .args([
            "x509",
            "-in",
            &cert_path.to_string_lossy(),
            "-noout",
            "-checkend",
            &MIN_VALID_SECS.to_string(),
            "-ext",
            "subjectAltName",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .or_else(|| {
            Command::new(docker)
                .args([
                    "exec",
                    "swag",
                    "openssl",
                    "x509",
                    "-in",
                    "/config/keys/letsencrypt/fullchain.pem",
                    "-noout",
                    "-checkend",
                    &MIN_VALID_SECS.to_string(),
                    "-ext",
                    "subjectAltName",
                ])
                .output()
                .ok()
                .filter(|o| o.status.success())
        });
    let Some(out) = output else {
        return false;
    };
    let sans = parse_openssl_sans(&String::from_utf8_lossy(&out.stdout));
    expected.iter().all(|d| sans.contains(d))
}

fn verify_staged_cert_in_container(docker: &str, expected: &[String]) -> Result<(), String> {
    // Give init-certbot-config a moment to finish creating keys/cert.{crt,key} symlinks
    // after logging "New certificate generated; starting nginx".
    for _ in 0..20 {
        let ready = Command::new(docker)
            .args([
                "exec",
                STAGING_CONTAINER,
                "sh",
                "-c",
                "[ -L /config/keys/cert.crt ] && [ -f /config/keys/letsencrypt/fullchain.pem ] && [ -f /config/.donoteditthisfile.conf ]",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    let out = Command::new(docker)
        .args([
            "exec",
            STAGING_CONTAINER,
            "openssl",
            "x509",
            "-in",
            "/config/keys/letsencrypt/fullchain.pem",
            "-noout",
            "-checkend",
            &MIN_VALID_SECS.to_string(),
            "-ext",
            "subjectAltName",
        ])
        .output()
        .map_err(|e| format!("could not inspect staged certificate: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "staged certificate is missing or expired".into()
        } else {
            format!("staged certificate check failed: {stderr}")
        });
    }
    let sans = parse_openssl_sans(&String::from_utf8_lossy(&out.stdout));
    let missing: Vec<&str> = expected
        .iter()
        .filter(|d| !sans.contains(d.as_str()))
        .map(|s| s.as_str())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "staged certificate is missing domain(s): {}",
            missing.join(", ")
        ));
    }
    Ok(())
}

/// Extract lowercased `DNS:<name>` entries from `openssl x509 -ext subjectAltName`.
pub fn parse_openssl_sans(output: &str) -> HashSet<String> {
    let mut sans = HashSet::new();
    for part in output.split([',', '\n', '\r']) {
        let trimmed = part.trim();
        if let Some(dns) = trimmed
            .strip_prefix("DNS:")
            .or_else(|| trimmed.strip_prefix("dns:"))
        {
            let host = dns.trim().to_ascii_lowercase();
            if !host.is_empty() {
                sans.insert(host);
            }
        }
    }
    sans
}

/// Seed `${appdata}/.neo-cert-staging` with ONLY `dhparams.pem` and (when provider
/// is unchanged) `etc/letsencrypt/accounts/`. Never copies live certs or
/// `.donoteditthisfile.conf` so `swag-staging` never revokes the live certificate.
fn seed_staging_dir(docker: &str, spec: &SwagCertSpec, reuse_accounts: bool) -> Result<()> {
    fs::create_dir_all(&spec.appdata)
        .with_context(|| format!("ensure SWAG appdata directory {}", spec.appdata))?;
    let script = format!(
        "set -eu\n\
         rm -rf /live/{STAGING_DIR_NAME}\n\
         mkdir -p /live/{STAGING_DIR_NAME}/nginx /live/{STAGING_DIR_NAME}/etc/letsencrypt\n\
         if [ -f /live/nginx/dhparams.pem ]; then\n\
           cp -a /live/nginx/dhparams.pem /live/{STAGING_DIR_NAME}/nginx/dhparams.pem\n\
         fi\n\
         if [ \"$REUSE_ACCOUNTS\" = 1 ] && [ -d /live/etc/letsencrypt/accounts ]; then\n\
           cp -a /live/etc/letsencrypt/accounts /live/{STAGING_DIR_NAME}/etc/letsencrypt/accounts\n\
         fi"
    );
    let out = Command::new(docker)
        .args([
            "run",
            "--rm",
            "--entrypoint",
            "sh",
            "-e",
            &format!("REUSE_ACCOUNTS={}", if reuse_accounts { "1" } else { "0" }),
            "-v",
            &format!("{}:/live", spec.appdata),
            &spec.image,
            "-c",
            &script,
        ])
        .output()
        .context("seed SWAG staging directory")?;
    check_output(out, "seed SWAG staging directory")?;
    Ok(())
}

/// Atomically promote staged `etc/letsencrypt`, `keys` and `.donoteditthisfile.conf`
/// into live SWAG appdata and fix ownership.
fn promote_staged_certs(docker: &str, spec: &SwagCertSpec) -> Result<()> {
    let script = format!(
        "set -eu\n\
         stage=/live/{STAGING_DIR_NAME}\n\
         [ -d \"$stage/etc/letsencrypt/live\" ]\n\
         [ -e \"$stage/keys/letsencrypt/fullchain.pem\" ]\n\
         [ -f \"$stage/.donoteditthisfile.conf\" ]\n\
         mkdir -p /live/etc\n\
         rm -rf /live/etc/letsencrypt.pre-stage /live/keys.pre-stage\n\
         if [ -d /live/etc/letsencrypt ]; then mv /live/etc/letsencrypt /live/etc/letsencrypt.pre-stage; fi\n\
         if [ -d /live/keys ]; then mv /live/keys /live/keys.pre-stage; fi\n\
         if mv \"$stage/etc/letsencrypt\" /live/etc/letsencrypt && mv \"$stage/keys\" /live/keys; then\n\
           cp -a \"$stage/.donoteditthisfile.conf\" /live/.donoteditthisfile.conf.tmp\n\
           mv -f /live/.donoteditthisfile.conf.tmp /live/.donoteditthisfile.conf\n\
           rm -f /live/donoteditthisfile.conf\n\
           chown -R \"$NEO_UID:$NEO_GID\" /live/etc/letsencrypt /live/keys /live/.donoteditthisfile.conf\n\
           rm -rf /live/etc/letsencrypt.pre-stage /live/keys.pre-stage \"$stage\"\n\
         else\n\
           if [ -d /live/etc/letsencrypt.pre-stage ] && [ ! -d /live/etc/letsencrypt ]; then mv /live/etc/letsencrypt.pre-stage /live/etc/letsencrypt; fi\n\
           if [ -d /live/keys.pre-stage ] && [ ! -d /live/keys ]; then mv /live/keys.pre-stage /live/keys; fi\n\
           exit 1\n\
         fi"
    );
    let out = Command::new(docker)
        .args([
            "run",
            "--rm",
            "--entrypoint",
            "sh",
            "-e",
            &format!("NEO_UID={}", spec.uid),
            "-e",
            &format!("NEO_GID={}", spec.gid),
            "-v",
            &format!("{}:/live", spec.appdata),
            &spec.image,
            "-c",
            &script,
        ])
        .output()
        .context("promote staged SWAG certificates")?;
    check_output(out, "promote staged SWAG certificates")?;
    Ok(())
}

fn read_staging_certbot_log(docker: &str, spec: &SwagCertSpec) -> String {
    let out = Command::new(docker)
        .args([
            "run",
            "--rm",
            "--entrypoint",
            "sh",
            "-v",
            &format!("{}:/live:ro", spec.appdata),
            &spec.image,
            "-c",
            &format!(
                "tail -n 120 /live/{STAGING_DIR_NAME}/log/letsencrypt/letsencrypt.log 2>/dev/null || true"
            ),
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => String::new(),
    }
}

fn start_staging_container(docker: &str, spec: &SwagCertSpec, live_running: bool) -> Result<()> {
    let staging_dir = Path::new(&spec.appdata).join(STAGING_DIR_NAME);
    let mut cmd = Command::new(docker);
    cmd.args(["run", "-d", "--name", STAGING_CONTAINER]);
    if live_running {
        cmd.args(["--network", &spec.shared_network]);
    } else {
        cmd.args(["-p", &format!("{}:80", spec.local_http_port)]);
    }
    cmd.args([
        "-v",
        &format!("{}:/config", staging_dir.display()),
        "-e",
        &format!("PUID={}", spec.uid),
        "-e",
        &format!("PGID={}", spec.gid),
        "-e",
        &format!("TZ={}", spec.time_zone),
        "-e",
        &format!("URL={}", spec.url_lower()),
        "-e",
        &format!("SUBDOMAINS={}", spec.subdomains_csv()),
        "-e",
        &format!("EXTRA_DOMAINS={}", spec.extra_domains_csv()),
        "-e",
        &format!("ONLY_SUBDOMAINS={}", spec.only_subdomains_str()),
        "-e",
        "VALIDATION=http",
        "-e",
        &format!("CERTPROVIDER={}", spec.cert_provider_lower()),
        "-e",
        &format!("EMAIL={}", spec.email_lower()),
        "-e",
        "DOCKER_MODS=",
        "-e",
        "DISABLE_F2B=true",
        &spec.image,
    ]);
    let out = cmd.output().context("start swag-staging container")?;
    check_output(out, "start swag-staging container")?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum WatchStatus {
    Succeeded,
    Failed,
    TimedOut,
}

struct WatchResult {
    status: WatchStatus,
    logs: String,
}

fn watch_staging_logs(docker: &str, timeout: Duration) -> WatchResult {
    let Ok(mut child) = Command::new(docker)
        .args(["logs", "-f", STAGING_CONTAINER])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return WatchResult {
            status: WatchStatus::Failed,
            logs: "failed to follow swag-staging logs".into(),
        };
    };

    let (tx, rx) = mpsc::channel::<String>();
    let spawn_reader = |reader: Option<Box<dyn std::io::Read + Send>>, tx: mpsc::Sender<String>| {
        std::thread::spawn(move || {
            if let Some(r) = reader {
                for line in BufReader::new(r).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            }
        })
    };
    let stdout = child
        .stdout
        .take()
        .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>);
    let stderr = child
        .stderr
        .take()
        .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>);
    let _t1 = spawn_reader(stdout, tx.clone());
    let _t2 = spawn_reader(stderr, tx);

    let deadline = Instant::now() + timeout;
    let mut logs = String::new();

    let status = loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break WatchStatus::TimedOut;
        };
        let wait = remaining.min(Duration::from_secs(2));
        match rx.recv_timeout(wait) {
            Ok(line) => {
                println!("[{STAGING_CONTAINER}] {line}");
                logs.push_str(&line);
                logs.push('\n');
                if line.contains("New certificate generated; starting nginx")
                    || line.contains("Certificate exists; parameters unchanged; starting nginx")
                    || line.contains("Server ready")
                {
                    break WatchStatus::Succeeded;
                }
                if line.contains("ERROR: Cert does not exist!")
                    || line.contains("Unable to retrieve EAB credentials from ZeroSSL")
                    || line.contains("e-mail address has not been entered")
                {
                    break WatchStatus::Failed;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !container_running(docker, STAGING_CONTAINER) {
                    // Drain any buffered lines briefly before exiting.
                    while let Ok(line) = rx.try_recv() {
                        println!("[{STAGING_CONTAINER}] {line}");
                        logs.push_str(&line);
                        logs.push('\n');
                    }
                    break WatchStatus::Failed;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break WatchStatus::Failed;
            }
        }
    };

    let _ = child.kill();
    let _ = child.wait();

    WatchResult { status, logs }
}

/// Ensures `swag-staging`, live SWAG's `acme-challenge.conf`, and `.neo-cert-staging`
/// are always cleaned up on early exit, error, or panic.
struct StagingGuard {
    docker: String,
    appdata: PathBuf,
    image: String,
    /// Original file contents to restore (`None` means the file did not exist before).
    saved_files: Vec<(PathBuf, Option<String>)>,
    live_nginx_modified: bool,
    clean_staging_dir: bool,
}

impl StagingGuard {
    fn new(docker: String, appdata: PathBuf, image: String) -> Self {
        Self {
            docker,
            appdata,
            image,
            saved_files: Vec::new(),
            live_nginx_modified: false,
            clean_staging_dir: true,
        }
    }

    fn cleanup_stale_container(&self) {
        let _ = Command::new(&self.docker)
            .args(["rm", "-f", STAGING_CONTAINER])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    fn stop_container(&self) {
        self.cleanup_stale_container();
    }

    fn disarm_cleanup(&mut self) {
        self.clean_staging_dir = false;
    }

    fn save_and_write(&mut self, path: PathBuf, content: &str) -> Result<()> {
        let prev = fs::read_to_string(&path).ok();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, content).with_context(|| format!("write {}", path.display()))?;
        self.saved_files.push((path, prev));
        Ok(())
    }

    /// Point live SWAG's `/.well-known/acme-challenge/` at `http://swag-staging:80`
    /// and reload nginx (zero HTTPS downtime). Also handles one-time upgrades from
    /// older generations whose `site-confs` do not yet include `acme-challenge.conf`.
    fn install_live_acme_proxy(&mut self) -> Result<()> {
        let acme_conf = self.appdata.join("nginx/acme-challenge.conf");
        let proxy_snippet = format!(
            "## Temporary Neo pre-switch ACME HTTP-01 handoff to {STAGING_CONTAINER}\n\
             resolver 127.0.0.11 valid=5s ipv6=off;\n\
             set $neo_acme_staging http://{STAGING_CONTAINER}:80;\n\
             proxy_pass $neo_acme_staging;\n\
             proxy_set_header Host $host;\n\
             proxy_set_header X-Real-IP $remote_addr;\n"
        );
        self.save_and_write(acme_conf, &proxy_snippet)?;
        self.live_nginx_modified = true;

        // Legacy upgrade support: patch site-confs that don't yet include acme-challenge.conf.
        let site_confs = self.appdata.join("nginx/site-confs");
        if let Ok(entries) = fs::read_dir(&site_confs) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("conf") {
                    continue;
                }
                let Ok(body) = fs::read_to_string(&path) else {
                    continue;
                };
                if let Some(patched) = patch_legacy_site_conf(&body) {
                    self.save_and_write(path, &patched)?;
                }
            }
        }

        // Verify and reload live SWAG before starting swag-staging so port 80 is ready immediately.
        let test = Command::new(&self.docker)
            .args([
                "exec",
                "swag",
                "nginx",
                "-c",
                "/config/nginx/nginx.conf",
                "-t",
            ])
            .output()
            .context("test live SWAG nginx config for ACME handoff")?;
        if !test.status.success() {
            self.restore_live_nginx();
            check_output(test, "test live SWAG nginx config for ACME handoff")?;
        }
        let reload = Command::new(&self.docker)
            .args([
                "exec",
                "swag",
                "nginx",
                "-c",
                "/config/nginx/nginx.conf",
                "-s",
                "reload",
            ])
            .output()
            .context("reload live SWAG nginx for ACME handoff")?;
        if !reload.status.success() {
            self.restore_live_nginx();
            check_output(reload, "reload live SWAG nginx for ACME handoff")?;
        }
        Ok(())
    }

    fn restore_live_nginx(&mut self) {
        if !self.live_nginx_modified {
            return;
        }
        self.live_nginx_modified = false;
        for (path, prev) in self.saved_files.drain(..).rev() {
            match prev {
                Some(content) => {
                    let _ = fs::write(&path, content);
                }
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        if container_running(&self.docker, "swag") {
            let _ = Command::new(&self.docker)
                .args([
                    "exec",
                    "swag",
                    "nginx",
                    "-c",
                    "/config/nginx/nginx.conf",
                    "-s",
                    "reload",
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    fn remove_staging_dir(&self) {
        let dir = self.appdata.join(STAGING_DIR_NAME);
        if !dir.exists() {
            return;
        }
        if fs::remove_dir_all(&dir).is_ok() {
            return;
        }
        let _ = Command::new(&self.docker)
            .args([
                "run",
                "--rm",
                "--entrypoint",
                "sh",
                "-v",
                &format!("{}:/live", self.appdata.display()),
                &self.image,
                "-c",
                &format!("rm -rf /live/{STAGING_DIR_NAME}"),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

impl Drop for StagingGuard {
    fn drop(&mut self) {
        self.stop_container();
        self.restore_live_nginx();
        if self.clean_staging_dir {
            self.remove_staging_dir();
        }
    }
}

/// For a one-time upgrade from an older Neo generation whose live `site-confs`
/// don't yet `include /config/nginx/acme-challenge.conf;`, patch the port-80 block
/// in place (and `StagingGuard` restores it on exit). Returns `None` when already
/// using the include or when the file has no port-80 server block.
pub fn patch_legacy_site_conf(body: &str) -> Option<String> {
    if body.contains("acme-challenge.conf") || !body.contains("listen 80") {
        return None;
    }
    // Case 1: old default.conf with inline `location ^~ /.well-known/acme-challenge/ { ... }`.
    if let Some(start) = body.find("location ^~ /.well-known/acme-challenge/") {
        if let Some(rel_end) = body[start..].find('}') {
            let end = start + rel_end + 1;
            let mut out = String::with_capacity(body.len());
            out.push_str(&body[..start]);
            out.push_str(
                "location ^~ /.well-known/acme-challenge/ {\n        include /config/nginx/acme-challenge.conf;\n    }",
            );
            out.push_str(&body[end..]);
            return Some(out);
        }
    }
    // Case 2: old customDomain / proxyPass conf with bare `return 301 https://$server_name$request_uri;`.
    let redirect = "return 301 https://$server_name$request_uri;";
    if body.contains(redirect) && !body.contains("/.well-known/acme-challenge/") {
        let replacement = "location ^~ /.well-known/acme-challenge/ {\n    include /config/nginx/acme-challenge.conf;\n  }\n  location / {\n    return 301 https://$server_name$request_uri;\n  }";
        return Some(body.replacen(redirect, replacement, 1));
    }
    None
}

/// Parse Certbot / SWAG logs into a structured, plain-language failure report.
pub fn diagnose_cert_failure(
    logs: &str,
    spec: &SwagCertSpec,
    expected: &[String],
    timed_out: bool,
) -> CertStageError {
    let mut issues = parse_certbot_domain_blocks(logs);

    if issues.is_empty() {
        let lower = logs.to_ascii_lowercase();
        if timed_out {
            issues.push(CertIssue {
                domain: None,
                kind: CertIssueKind::Timeout,
                label: CertIssueKind::Timeout.label().into(),
                detail: "Certificate validation did not finish before the timeout.".into(),
                hint: "Check outbound internet access and port 80 reachability, then try again."
                    .into(),
            });
        } else if lower.contains("ratelimited")
            || lower.contains("too many certificates")
            || lower.contains("rate limit")
        {
            issues.push(CertIssue {
                domain: None,
                kind: CertIssueKind::RateLimit,
                label: CertIssueKind::RateLimit.label().into(),
                detail: extract_matching_line(logs, &["rate", "too many certificates"])
                    .unwrap_or_else(|| "The certificate authority rate-limited this request.".into()),
                hint: "Switch Certificate provider to ZeroSSL in SWAG settings (no weekly limit), or wait until the rate-limit window clears."
                    .into(),
            });
        } else if lower.contains("unable to retrieve eab credentials from zerossl")
            || lower.contains("e-mail address has not been entered")
        {
            issues.push(CertIssue {
                domain: None,
                kind: CertIssueKind::Provider,
                label: CertIssueKind::Provider.label().into(),
                detail: extract_matching_line(logs, &["zerossl", "eab", "e-mail"])
                    .unwrap_or_else(|| "Could not register with ZeroSSL.".into()),
                hint: "Set a valid Certificate email in SWAG settings and verify outbound HTTPS access to api.zerossl.com."
                    .into(),
            });
        } else {
            let detail = extract_matching_line(
                logs,
                &[
                    "detail:",
                    "error:",
                    "failed",
                    "problem",
                    "urn:ietf:params:acme:error:",
                ],
            )
            .unwrap_or_else(|| "Certbot could not obtain a certificate.".into());
            issues.push(CertIssue {
                domain: None,
                kind: CertIssueKind::Other,
                label: CertIssueKind::Other.label().into(),
                detail,
                hint: "Review the activation log above for the full Certbot output.".into(),
            });
        }
    }

    let summary = if issues.iter().any(|i| i.kind == CertIssueKind::Dns) {
        "Could not get HTTPS certificates because DNS is not configured for one or more domains — activation stopped, your server was not changed."
    } else if issues.iter().any(|i| i.kind == CertIssueKind::Connection) {
        "Could not get HTTPS certificates because port 80 could not be reached — activation stopped, your server was not changed."
    } else if issues.iter().any(|i| i.kind == CertIssueKind::RateLimit) {
        "Could not get HTTPS certificates because the certificate authority rate limit was reached — activation stopped, your server was not changed."
    } else if issues.iter().any(|i| i.kind == CertIssueKind::Unauthorized) {
        "Could not get HTTPS certificates because HTTP validation hit the wrong response — activation stopped, your server was not changed."
    } else {
        "Could not get HTTPS certificates — activation stopped, your server was not changed."
    };

    CertStageError {
        summary: summary.into(),
        provider: spec.cert_provider_lower(),
        domains: expected.to_vec(),
        issues,
    }
}

fn parse_certbot_domain_blocks(logs: &str) -> Vec<CertIssue> {
    let mut issues = Vec::new();
    let mut seen = HashSet::new();
    let mut cur_domain: Option<String> = None;
    let mut cur_type: Option<String> = None;
    let mut cur_detail: Option<String> = None;

    let flush = |domain: &mut Option<String>,
                 kind_s: &mut Option<String>,
                 detail: &mut Option<String>,
                 issues: &mut Vec<CertIssue>,
                 seen: &mut HashSet<(Option<String>, String)>| {
        if let (Some(dom), Some(det)) = (domain.take(), detail.take()) {
            let t = kind_s.take().unwrap_or_default();
            let issue = classify_domain_issue(&dom, &t, &det);
            let key = (issue.domain.clone(), issue.detail.clone());
            if seen.insert(key) {
                issues.push(issue);
            }
        } else {
            *domain = None;
            *kind_s = None;
            *detail = None;
        }
    };

    for raw_line in logs.lines() {
        let line = raw_line.trim();
        if let Some(rest) = line.strip_prefix("Domain:") {
            flush(
                &mut cur_domain,
                &mut cur_type,
                &mut cur_detail,
                &mut issues,
                &mut seen,
            );
            let dom = rest.trim().to_string();
            if !dom.is_empty() {
                cur_domain = Some(dom);
            }
        } else if let Some(rest) = line.strip_prefix("Type:") {
            if cur_domain.is_some() {
                cur_type = Some(rest.trim().to_ascii_lowercase());
            }
        } else if let Some(rest) = line.strip_prefix("Detail:") {
            if cur_domain.is_some() {
                cur_detail = Some(rest.trim().to_string());
                flush(
                    &mut cur_domain,
                    &mut cur_type,
                    &mut cur_detail,
                    &mut issues,
                    &mut seen,
                );
            }
        }
    }
    flush(
        &mut cur_domain,
        &mut cur_type,
        &mut cur_detail,
        &mut issues,
        &mut seen,
    );
    issues
}

fn classify_domain_issue(domain: &str, acme_type: &str, detail: &str) -> CertIssue {
    let lower = detail.to_ascii_lowercase();
    let kind = if acme_type == "dns"
        || lower.contains("dns problem")
        || lower.contains("nxdomain")
        || lower.contains("no valid a records")
        || lower.contains("servfail")
        || acme_type == "caa"
        || lower.contains("caa record")
    {
        CertIssueKind::Dns
    } else if acme_type == "connection"
        || lower.contains("timeout during connect")
        || lower.contains("connection refused")
        || lower.contains("no route to host")
        || lower.contains("firewall problem")
    {
        CertIssueKind::Connection
    } else if acme_type == "unauthorized" || lower.contains("invalid response from http://") {
        CertIssueKind::Unauthorized
    } else if acme_type.contains("ratelimit") || lower.contains("rate limit") {
        CertIssueKind::RateLimit
    } else {
        CertIssueKind::Other
    };

    let hint = match kind {
        CertIssueKind::Dns => {
            if lower.contains("caa") {
                format!(
                    "A CAA DNS record for {domain} blocks this certificate authority. Update the CAA record to allow it."
                )
            } else {
                format!(
                    "Add an A/AAAA (or CNAME) DNS record pointing {domain} to your server's public IP or your streamproxy edge."
                )
            }
        }
        CertIssueKind::Connection => {
            format!(
                "Make sure TCP port 80 is forwarded to this server (or your streamproxy/rathole tunnel is running) so {domain} can be verified."
            )
        }
        CertIssueKind::Unauthorized => {
            format!(
                "Port 80 answered for {domain}, but not with our challenge token. Check that DNS points to this server (not another host or CDN proxy) and that streamproxy routes {domain}."
            )
        }
        CertIssueKind::RateLimit => {
            "Switch Certificate provider to ZeroSSL in SWAG settings (no weekly limit), or wait until the rate-limit window clears."
                .into()
        }
        _ => format!("Review the Certbot output for {domain} in the activation log above."),
    };

    CertIssue {
        domain: Some(domain.to_string()),
        label: kind.label().into(),
        kind,
        detail: detail.to_string(),
        hint,
    }
}

fn extract_matching_line(logs: &str, needles: &[&str]) -> Option<String> {
    logs.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .find(|l| {
            let low = l.to_ascii_lowercase();
            needles.iter().any(|n| low.contains(n))
        })
        .map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_spec() -> SwagCertSpec {
        SwagCertSpec {
            domain: "Example.COM".into(),
            subdomains: vec!["neo".into(), "photos".into()],
            extra_domains: vec!["www.other.org".into()],
            only_subdomains: true,
            cert_provider: "zerossl".into(),
            email: Some("me@example.com".into()),
            image: "lscr.io/linuxserver/swag:latest".into(),
            appdata: "/var/neo/appdata/swag".into(),
            local_http_port: 80,
            shared_network: "internal".into(),
            uid: 1000,
            gid: 1000,
            time_zone: "Europe/Zurich".into(),
        }
    }

    #[test]
    fn expected_domains_matches_linuxserver_swag_rules() {
        let mut s = sample_spec();
        assert_eq!(
            s.expected_domains(),
            vec!["neo.example.com", "photos.example.com", "www.other.org"]
        );
        s.only_subdomains = false;
        assert_eq!(
            s.expected_domains(),
            vec![
                "example.com",
                "neo.example.com",
                "photos.example.com",
                "www.other.org"
            ]
        );
    }

    #[test]
    fn donotedit_conf_parser_and_matching() {
        let raw = r#"ORIGURL="example.com" ORIGSUBDOMAINS="neo,photos" ORIGONLY_SUBDOMAINS="true" ORIGEXTRA_DOMAINS="www.other.org" ORIGVALIDATION="http" ORIGDNSPLUGIN="" ORIGPROPAGATION="" ORIGSTAGING="" ORIGCERTPROVIDER="zerossl" ORIGEMAIL="me@example.com" ORIGCERT_PROFILE="""#;
        let parsed = parse_donotedit_conf(raw);
        let spec = sample_spec();
        assert!(params_match_spec(Some(&parsed), &spec));

        let mut changed = spec.clone();
        changed.subdomains.push("vault".into());
        assert!(!params_match_spec(Some(&parsed), &changed));

        let mut provider_changed = spec.clone();
        provider_changed.cert_provider = "letsencrypt".into();
        assert!(!params_match_spec(Some(&parsed), &provider_changed));
    }

    #[test]
    fn parse_openssl_sans_extracts_dns_names() {
        let out = "X509v3 Subject Alternative Name:\n    DNS:neo.example.com, DNS:Photos.Example.COM, IP Address:1.2.3.4\n";
        let sans = parse_openssl_sans(out);
        assert!(sans.contains("neo.example.com"));
        assert!(sans.contains("photos.example.com"));
        assert_eq!(sans.len(), 2);
    }

    #[test]
    fn diagnose_parses_multiple_certbot_domain_failures() {
        let log = r#"
Saving debug log to /config/log/letsencrypt/letsencrypt.log
Requesting a certificate for neo.example.com and 2 more domains

Certbot failed to authenticate some domains (authenticator: standalone). The Certificate Authority reported these problems:
  Domain: photos.example.com
  Type:   dns
  Detail: DNS problem: NXDOMAIN looking up A for photos.example.com - check that a DNS record exists for this domain

  Domain: www.other.org
  Type:   connection
  Detail: 203.0.113.5: Fetching http://www.other.org/.well-known/acme-challenge/tok: Timeout during connect (likely firewall problem)

  Domain: neo.example.com
  Type:   unauthorized
  Detail: 203.0.113.5: Invalid response from http://neo.example.com/.well-known/acme-challenge/tok: 404

ERROR: Cert does not exist! Please see the validation error above.
"#;
        let spec = sample_spec();
        let err = diagnose_cert_failure(log, &spec, &spec.expected_domains(), false);
        assert_eq!(err.issues.len(), 3);
        assert_eq!(err.issues[0].domain.as_deref(), Some("photos.example.com"));
        assert_eq!(err.issues[0].kind, CertIssueKind::Dns);
        assert_eq!(err.issues[1].domain.as_deref(), Some("www.other.org"));
        assert_eq!(err.issues[1].kind, CertIssueKind::Connection);
        assert_eq!(err.issues[2].domain.as_deref(), Some("neo.example.com"));
        assert_eq!(err.issues[2].kind, CertIssueKind::Unauthorized);
        assert!(err.summary.contains("DNS"), "{}", err.summary);
    }

    #[test]
    fn diagnose_handles_rate_limit_and_zerossl_eab() {
        let spec = sample_spec();
        let rl = diagnose_cert_failure(
            "An unexpected error occurred:\nurn:ietf:params:acme:error:rateLimited :: too many certificates already issued",
            &spec,
            &spec.expected_domains(),
            false,
        );
        assert_eq!(rl.issues[0].kind, CertIssueKind::RateLimit);
        assert!(rl.issues[0].hint.contains("ZeroSSL"));

        let eab = diagnose_cert_failure(
            "Unable to retrieve EAB credentials from ZeroSSL. Check the outgoing connections to api.zerossl.com",
            &spec,
            &spec.expected_domains(),
            false,
        );
        assert_eq!(eab.issues[0].kind, CertIssueKind::Provider);
    }

    #[test]
    fn patch_legacy_site_conf_rewrites_old_default_and_custom_domain() {
        let old_default = "server {\n    listen 80 default_server;\n    location ^~ /.well-known/acme-challenge/ {\n        default_type \"text/plain\";\n        root /config/www;\n        allow all;\n    }\n}\n";
        let patched = patch_legacy_site_conf(old_default).unwrap();
        assert!(patched.contains("include /config/nginx/acme-challenge.conf;"));
        assert!(patch_legacy_site_conf(&patched).is_none());

        let old_custom = "server {\n  listen 80;\n  server_name a.example.org;\n  return 301 https://$server_name$request_uri;\n}\n";
        let patched_custom = patch_legacy_site_conf(old_custom).unwrap();
        assert!(patched_custom.contains("include /config/nginx/acme-challenge.conf;"));
        assert!(patched_custom.contains("location / {\n    return 301"));
        assert!(patch_legacy_site_conf(&patched_custom).is_none());
    }

    #[test]
    fn parse_dig_response_distinguishes_nxdomain_no_address_address_and_servfail() {
        let ok = ";; ->>HEADER<<- opcode: QUERY, status: NOERROR, id: 1\n\
                  ;; ANSWER SECTION:\n\
                  neo.example.com. 300 IN A 203.0.113.5\n";
        assert_eq!(parse_dig_response(ok, "A"), PublicDnsOutcome::HasAddress);

        let cname_only = ";; ->>HEADER<<- opcode: QUERY, status: NOERROR, id: 2\n\
                          ;; ANSWER SECTION:\n\
                          a.example.com. 300 IN CNAME b.example.com.\n";
        assert_eq!(
            parse_dig_response(cname_only, "A"),
            PublicDnsOutcome::NoAddress
        );

        let nx = ";; ->>HEADER<<- opcode: QUERY, status: NXDOMAIN, id: 3\n";
        assert_eq!(parse_dig_response(nx, "A"), PublicDnsOutcome::NxDomain);

        let servfail = ";; ->>HEADER<<- opcode: QUERY, status: SERVFAIL, id: 4\n";
        assert_eq!(
            parse_dig_response(servfail, "A"),
            PublicDnsOutcome::Inconclusive
        );
    }
}
