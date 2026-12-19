//! report.json and verdicts.json: findings grouped by vulnerability × package × version.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Unknown,
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" | "negligible" => Self::Low,
            "medium" | "moderate" => Self::Medium,
            "high" | "important" => Self::High,
            "critical" => Self::Critical,
            _ => Self::Unknown,
        }
    }

    /// CVSS base score bands (v3).
    pub fn from_cvss(score: f32) -> Self {
        match score {
            s if s >= 9.0 => Self::Critical,
            s if s >= 7.0 => Self::High,
            s if s >= 4.0 => Self::Medium,
            s if s > 0.0 => Self::Low,
            _ => Self::Unknown,
        }
    }

    /// Whether a finding of this severity stays in the report. Unknown
    /// severities count as medium: scanners leave it out for fresh CVEs.
    pub fn at_least(self, floor: Severity) -> bool {
        let s = if self == Self::Unknown {
            Self::Medium
        } else {
            self
        };
        s >= floor
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Nix,
    Image,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub vuln_id: String,
    pub package: String,
    pub version: String,
    pub severity: Severity,
    pub cvss: Option<f32>,
    pub fixed_version: Option<String>,
    /// Trivy status (fixed, affected, will_not_fix, fix_deferred, …) or the
    /// vulnxscan triage class (fix_update_to_version_nixpkgs, …).
    pub status: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub scanners: Vec<String>,
    /// Trivy: os-pkgs or the language package type (python-pkg, jar, …).
    pub pkg_class: Option<String>,
    pub pkg_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Target {
    /// Image reference, or "system".
    pub name: String,
    pub containers: Vec<String>,
    pub services: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Evidence {
    /// Running processes that have the package's files mapped, "unit (comm)".
    pub loaded_by: Vec<String>,
    /// The maps check could answer (container running, file list known, store path matched).
    pub load_checked: bool,
    #[serde(default)]
    pub services: Vec<String>,
    pub exposure: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Worth acting on now (or at least knowing about).
    Attention,
    /// Real, but only the image or nixpkgs maintainers can fix it.
    Waiting,
    /// False alarm or not reachable on this server.
    Harmless,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Verdict {
    pub status: Status,
    pub confidence: String,
    pub summary: String,
    pub explanation: String,
    pub action: String,
    /// "rule", "user" or "ai:<model>".
    pub by: String,
    pub at: u64,
    /// Shown with the verdict, e.g. an accept carried over from another version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<String>,
}

impl Verdict {
    pub fn is_user(&self) -> bool {
        self.by == "user"
    }

    pub fn is_ai(&self) -> bool {
        self.by.starts_with("ai:")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    /// Stable id from `key` (for `neo security accept <id>` and anchors).
    pub id: String,
    pub key: String,
    pub origin: Origin,
    pub vuln_id: String,
    pub package: String,
    pub version: String,
    pub severity: Severity,
    pub cvss: Option<f32>,
    pub fixed_version: Option<String>,
    pub status: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub scanners: Vec<String>,
    pub pkg_class: Option<String>,
    pub pkg_paths: Vec<String>,
    pub targets: Vec<Target>,
    pub evidence: Evidence,
    pub verdict: Option<Verdict>,
    /// Not in the previous check (same vulnerability and package, any version).
    #[serde(default)]
    pub new: bool,
    /// The AI verdict for an earlier version (`note` = that version), for the review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Verdict>,
}

impl Group {
    pub fn status(&self) -> Option<Status> {
        self.verdict.as_ref().map(|v| v.status)
    }

    /// List order: attention, unreviewed, waiting, harmless; then by severity.
    pub fn rank(&self) -> (u8, std::cmp::Reverse<Severity>) {
        let s = match self.status() {
            Some(Status::Attention) => 0,
            None => 1,
            Some(Status::Waiting) => 2,
            Some(Status::Harmless) => 3,
        };
        (s, std::cmp::Reverse(self.severity))
    }

    pub fn open(&self) -> bool {
        self.status() != Some(Status::Harmless)
    }

    pub fn services(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .targets
            .iter()
            .flat_map(|t| t.services.iter().cloned())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    pub started_at: u64,
    pub finished_at: u64,
    pub system: Option<String>,
    pub images: Vec<String>,
    /// Docker image ids scanned; with `system` they tell whether anything
    /// changed since (a check requested after an update is skipped otherwise).
    #[serde(default)]
    pub image_ids: Vec<String>,
    pub below_floor: usize,
    pub raw_findings: usize,
    pub errors: Vec<String>,
    pub ai: Option<String>,
    pub groups: Vec<Group>,
}

impl Report {
    pub fn count(&self, status: Option<Status>) -> usize {
        self.groups.iter().filter(|g| g.status() == status).count()
    }
}

pub fn is_finding_id(id: &str) -> bool {
    id.len() == 12 && id.chars().all(|c| c.is_ascii_hexdigit())
}

pub type Verdicts = BTreeMap<String, Verdict>;

/// FNV-1a, so ids stay the same across builds (std's hasher may change).
pub fn stable_id(key: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in key.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:012x}", h & 0xffff_ffff_ffff)
}

pub fn group_key(origin: Origin, vuln_id: &str, package: &str, version: &str) -> String {
    format!("{}{version}", package_key(origin, vuln_id, package))
}

/// The key without the version: the same finding in any version of the package.
pub fn package_key(origin: Origin, vuln_id: &str, package: &str) -> String {
    let o = match origin {
        Origin::Nix => "nix",
        Origin::Image => "image",
    };
    format!("{o}|{vuln_id}|{package}|")
}

pub fn key_version(key: &str) -> &str {
    key.rsplit_once('|').map_or("", |(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_bands_and_floor() {
        assert_eq!(Severity::from_cvss(9.8), Severity::Critical);
        assert_eq!(Severity::from_cvss(7.0), Severity::High);
        assert_eq!(Severity::from_cvss(0.0), Severity::Unknown);
        assert_eq!(Severity::parse("HIGH"), Severity::High);
        assert!(Severity::Unknown.at_least(Severity::Medium));
        assert!(!Severity::Unknown.at_least(Severity::High));
        assert!(Severity::Critical.at_least(Severity::High));
    }

    #[test]
    fn stable_ids_do_not_change() {
        let k = group_key(Origin::Nix, "CVE-2024-1", "curl", "8.0.1");
        assert_eq!(stable_id(&k), stable_id(&k));
        assert_eq!(stable_id(&k).len(), 12);
        assert_ne!(
            stable_id(&k),
            stable_id(&group_key(Origin::Image, "CVE-2024-1", "curl", "8.0.1"))
        );
    }
}
