//! `/proc/meminfo` + ZFS ARC. The ARC grows into "free" RAM and shrinks under
//! pressure, so it is its own segment instead of reading as used.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MemInfo {
    pub total_kb: u64,
    pub free_kb: u64,
    pub buffers_kb: u64,
    pub cached_kb: u64,
    pub sreclaimable_kb: u64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
}

/// Missing fields stay 0.
pub fn parse_meminfo(input: &str) -> MemInfo {
    let mut m = MemInfo::default();
    for line in input.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(v) = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok())
        else {
            continue;
        };
        let field = match key {
            "MemTotal" => &mut m.total_kb,
            "MemFree" => &mut m.free_kb,
            "Buffers" => &mut m.buffers_kb,
            "Cached" => &mut m.cached_kb,
            "SReclaimable" => &mut m.sreclaimable_kb,
            "SwapTotal" => &mut m.swap_total_kb,
            "SwapFree" => &mut m.swap_free_kb,
            _ => continue,
        };
        *field = v;
    }
    m
}

/// `size 4 17179869184` line of `arcstats`; `None` without ZFS.
pub fn parse_arcstats(input: &str) -> Option<u64> {
    for line in input.lines() {
        let mut it = line.split_whitespace();
        let name = it.next()?;
        if name != "size" {
            continue;
        }
        let _kind = it.next();
        return it.next()?.parse::<u64>().ok();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "\
MemTotal:       16374912 kB
MemFree:         1000000 kB
MemAvailable:    9000000 kB
Buffers:          200000 kB
Cached:          3000000 kB
SwapCached:            0 kB
Active:          5000000 kB
SReclaimable:     500000 kB
SwapTotal:       2097148 kB
SwapFree:        2097148 kB
";

    #[test]
    fn parses_expected_fields() {
        let m = parse_meminfo(MEMINFO);
        assert_eq!(m.total_kb, 16374912);
        assert_eq!(m.free_kb, 1000000);
        assert_eq!(m.buffers_kb, 200000);
        assert_eq!(m.cached_kb, 3000000);
        assert_eq!(m.sreclaimable_kb, 500000);
        assert_eq!(m.swap_total_kb, 2097148);
        assert_eq!(m.swap_free_kb, 2097148);
    }

    #[test]
    fn cached_does_not_swallow_swap_cached() {
        let m = parse_meminfo("Cached:  42 kB\nSwapCached:  7 kB\n");
        assert_eq!(m.cached_kb, 42);
    }

    #[test]
    fn missing_fields_default_to_zero() {
        let m = parse_meminfo("MemTotal: 1000 kB\n");
        assert_eq!(m.total_kb, 1000);
        assert_eq!(m.swap_total_kb, 0);
    }

    #[test]
    fn parses_arc_size_from_kstat_format() {
        let input = "name type data\nhits 4 123\nsize 4 17179869184\nc_max 4 999\n";
        assert_eq!(parse_arcstats(input), Some(17179869184));
    }

    #[test]
    fn missing_arc_file_or_no_size_line_is_none() {
        assert_eq!(parse_arcstats(""), None);
        assert_eq!(parse_arcstats("hits 4 123\n"), None);
    }
}
