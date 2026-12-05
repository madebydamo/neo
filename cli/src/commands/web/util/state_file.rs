use std::path::Path;

use anyhow::{Context, Result};

pub fn write_atomic(path: &Path, body: &str, mode: u32) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    crate::utils::fsutil::write_atomic(path, body.as_bytes(), Some(mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::fsutil::read_json;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn write_then_load_round_trips_with_the_mode() {
        let dir = std::env::temp_dir().join(format!("neo-state-file-{}", std::process::id()));
        let path = dir.join("sub/state.json");
        write_atomic(&path, "[1,2]", 0o600).unwrap();
        assert_eq!(read_json::<Vec<u32>>(&path).ok(), Some(vec![1, 2]));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
