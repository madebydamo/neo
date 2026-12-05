use std::fs;
use std::path::Path;

use anyhow::{anyhow, Result};

use super::super::errors::tail;
use super::super::registry::{EXTRACT_LIB, NIX_EXTRACTORS};

/// True when `text` looks like a finished Nix evaluation error (not a progress line).
pub(super) fn looks_like_terminal_nix_error(text: &str) -> bool {
    text.lines().any(|line| {
        let t = line.trim_start();
        // `error: path …` also appears nested in traces.
        t.starts_with("error:") || t.contains("error: path ")
    })
}

/// The leaf error sits at the end of a Nix trace, so keep the tail.
pub(super) fn trim_for_error(s: &str) -> &str {
    tail(s.trim(), 4000)
}

/// The "nix error:" prefix is what `repl_needs_restart` keys on.
pub(super) fn nix_error(text: &str) -> Option<anyhow::Error> {
    looks_like_terminal_nix_error(text).then(|| anyhow!("nix error: {}", trim_for_error(text)))
}

pub(crate) fn write_extract_files(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    for e in NIX_EXTRACTORS {
        fs::write(dir.join(e.file_name), e.content)?;
    }
    fs::write(dir.join(EXTRACT_LIB.0), EXTRACT_LIB.1)?;
    Ok(())
}
