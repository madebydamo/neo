mod rules;

use super::{NixError, NixErrorKind};
use crate::utils::text::tail;
use rules::{summary_missing_path, summary_unknown, Rule, Summary, RULES};

fn extract_store_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let prefix = b"/nix/store/";
    let mut i = 0;
    while i + prefix.len() < bytes.len() {
        if bytes[i..].starts_with(prefix) {
            let start = i;
            i += prefix.len();
            while i < bytes.len() {
                let c = bytes[i];
                if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b'+' | b'/') {
                    i += 1;
                } else {
                    break;
                }
            }
            let mut end = i;
            while end > start {
                let c = bytes[end - 1];
                if matches!(c, b'\'' | b'"' | b',' | b')' | b']' | b';' | b':' | b'.') {
                    end -= 1;
                } else {
                    break;
                }
            }
            if end > start {
                let path = String::from_utf8_lossy(&bytes[start..end]).into_owned();
                if !out.iter().any(|p| p == &path) {
                    out.push(path);
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

fn rule_matches(rule: &Rule, text: &str, lower: &str) -> bool {
    rule.any
        .iter()
        .any(|needles| needles.iter().all(|n| lower.contains(&n.to_lowercase())))
        && rule.extra.is_none_or(|extra| extra(text))
}

fn trim_detail(text: &str) -> String {
    const MAX: usize = 4000;
    let t = text.trim();
    if t.len() <= MAX {
        t.to_string()
    } else {
        format!("…{}", tail(t, MAX))
    }
}

pub fn classify(text: &str) -> NixError {
    let paths = extract_store_paths(text);
    let lower = text.to_lowercase();

    let best = RULES
        .iter()
        .filter(|r| rule_matches(r, text, &lower))
        .min_by_key(|r| r.priority);

    let (kind, summary) = match best {
        Some(rule) => match rule.summary {
            Summary::Text(t) => (rule.kind, t.to_string()),
            Summary::With(f) => (rule.kind, f(text, &paths)),
        },
        None => {
            if lower.contains("/nix/store/") && lower.contains("does not exist") {
                (
                    NixErrorKind::MissingStorePath,
                    summary_missing_path(text, &paths),
                )
            } else {
                (NixErrorKind::Unknown, summary_unknown(text, &paths))
            }
        }
    };

    NixError {
        kind,
        summary,
        detail: trim_detail(text),
        paths,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::web::nix::errors::NixErrorKind;

    #[test]
    fn classifies_missing_store_path() {
        let sample = r#"
error:
       … while calling the 'toJSON' builtin
         at «string»:1:2:
       error: path '/nix/store/z10yq3qjir82v7jb3nakx5hm3hr0qv9r-source/flake.nix' does not exist
"#;
        let e = classify(sample);
        assert_eq!(e.kind, NixErrorKind::MissingStorePath);
        assert!(e
            .paths
            .iter()
            .any(|p| p.contains("z10yq3qjir82v7jb3nakx5hm3hr0qv9r")));
        assert!(e.user_message().contains("missing-store-path"));
    }

    #[test]
    fn classifies_hash_mismatch() {
        let e = classify("error: hash mismatch in fixed-output derivation '/nix/store/abc-foo'");
        assert_eq!(e.kind, NixErrorKind::HashMismatch);
    }

    #[test]
    fn classifies_network() {
        let e = classify("error: unable to download 'https://example.com/foo': HTTP error 503");
        assert_eq!(e.kind, NixErrorKind::NetworkFetchFailed);
    }

    #[test]
    fn classifies_infinite_recursion() {
        let e = classify("error: infinite recursion encountered");
        assert_eq!(e.kind, NixErrorKind::InfiniteRecursion);
    }

    #[test]
    fn classifies_timeout() {
        let e = classify("timeout waiting for marker __NEO_EVAL_1; output so far: ");
        assert_eq!(e.kind, NixErrorKind::Timeout);
    }

    #[test]
    fn unknown_fallback() {
        let e = classify("something completely unexpected from nix");
        assert_eq!(e.kind, NixErrorKind::Unknown);
    }

    #[test]
    fn classifies_sqlite_busy() {
        let e = classify("error: SQLite database is busy");
        assert_eq!(e.kind, NixErrorKind::PermissionDenied);
    }

    #[test]
    fn classifies_dns_failure() {
        let e =
            classify("error: unable to download 'https://github.com/x': Could not resolve host");
        // "unable to download" matches Network first
        assert_eq!(e.kind, NixErrorKind::NetworkFetchFailed);
    }

    #[test]
    fn classifies_git_file_lock() {
        let e = classify(
            "error: getting status of 'git+file:///home/dev/neo': No such file or directory",
        );
        assert_eq!(e.kind, NixErrorKind::FlakeLockStale);
    }

    #[test]
    fn classifies_cannot_coerce() {
        let e = classify("error: cannot coerce a set to a string");
        assert_eq!(e.kind, NixErrorKind::EvalAssertion);
    }

    #[test]
    fn classifies_missing_flake_attr() {
        let e = classify(
            "error: flake 'github:foo/bar' does not provide attribute 'nixosModules.default'",
        );
        assert_eq!(e.kind, NixErrorKind::EvalAssertion);
    }
}
