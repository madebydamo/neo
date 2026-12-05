//! `/proc/mounts` filtering + `statvfs(2)` usage; no `df`/`zfs` under neo-web's closed PATH.

use std::ffi::CString;
use std::mem::MaybeUninit;

#[derive(Clone, Debug, PartialEq)]
pub struct MountInfo {
    pub mount_point: String,
    pub fs_type: String,
}

/// Leaves out pseudo filesystems and overlay (one mount per docker layer).
const REAL_FS_TYPES: &[&str] = &[
    "zfs", "ext2", "ext3", "ext4", "xfs", "btrfs", "vfat", "exfat", "ntfs", "ntfs3", "f2fs",
    "reiserfs", "jfs", "hfsplus",
];

/// Octal escapes (`\040`) in paths stay as they are.
pub fn parse_proc_mounts(input: &str) -> Vec<MountInfo> {
    let mut out = Vec::new();
    for line in input.lines() {
        let mut f = line.split_whitespace();
        let (Some(_device), Some(mount_point), Some(fs_type)) = (f.next(), f.next(), f.next())
        else {
            continue;
        };
        if REAL_FS_TYPES.contains(&fs_type) {
            out.push(MountInfo {
                mount_point: mount_point.to_string(),
                fs_type: fs_type.to_string(),
            });
        }
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UsageBytes {
    pub total: u64,
    pub used: u64,
}

pub fn statvfs_usage(path: &str) -> Option<UsageBytes> {
    let c_path = CString::new(path).ok()?;
    let mut buf: MaybeUninit<libc::statvfs> = MaybeUninit::uninit();
    // SAFETY: buf is a valid out pointer, read only after the call succeeds.
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    // SAFETY: statvfs returned 0, so the kernel filled in `buf`.
    let s = unsafe { buf.assume_init() };
    let frsize = if s.f_frsize > 0 {
        s.f_frsize
    } else {
        s.f_bsize
    };
    let total = frsize.saturating_mul(s.f_blocks);
    let avail = frsize.saturating_mul(s.f_bavail);
    // f_bfree includes root-reserved blocks; f_bavail matches what a non-root user sees.
    let used = total.saturating_sub(avail);
    Some(UsageBytes { total, used })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTS: &str = "\
rpool/root / zfs rw,relatime,xattr,noacl 0 0
proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0
sysfs /sys sysfs rw,nosuid,nodev,noexec,relatime 0 0
tmpfs /run tmpfs rw,nosuid,nodev,size=1635536k,mode=755 0 0
rpool/nix /nix zfs rw,relatime,xattr,noacl 0 0
/dev/sda1 /boot vfat rw,relatime 0 0
overlay /var/lib/docker/overlay2/abc123/merged overlay rw,relatime 0 0
cgroup2 /sys/fs/cgroup cgroup2 rw,nosuid,nodev,noexec,relatime 0 0
";

    #[test]
    fn keeps_only_real_filesystems() {
        let mounts = parse_proc_mounts(MOUNTS);
        let types: Vec<&str> = mounts.iter().map(|m| m.fs_type.as_str()).collect();
        assert_eq!(types, vec!["zfs", "zfs", "vfat"]);
    }

    #[test]
    fn keeps_mount_point() {
        let mounts = parse_proc_mounts(MOUNTS);
        assert_eq!(mounts[0].mount_point, "/");
        assert_eq!(mounts[1].mount_point, "/nix");
    }

    #[test]
    fn excludes_overlay_and_pseudo_filesystems() {
        let mounts = parse_proc_mounts(MOUNTS);
        assert!(!mounts.iter().any(|m| m.fs_type == "overlay"));
        assert!(!mounts.iter().any(|m| m.fs_type == "proc"));
        assert!(!mounts.iter().any(|m| m.fs_type == "tmpfs"));
        assert!(!mounts.iter().any(|m| m.fs_type == "cgroup2"));
    }

    #[test]
    fn empty_input_is_empty() {
        assert!(parse_proc_mounts("").is_empty());
    }

    #[test]
    fn statvfs_on_root_succeeds_and_is_self_consistent() {
        let usage = statvfs_usage("/").expect("statvfs(/) should work in test sandboxes");
        assert!(usage.total > 0);
        assert!(usage.used <= usage.total);
    }

    #[test]
    fn statvfs_on_missing_path_is_none() {
        assert_eq!(
            statvfs_usage("/definitely/does/not/exist/neo-test-path"),
            None
        );
    }
}
