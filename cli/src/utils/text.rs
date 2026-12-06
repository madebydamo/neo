/// First non-blank line, trimmed.
pub fn first_line(s: &str) -> &str {
    s.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
}

/// Last non-blank line, trimmed.
pub fn last_line(s: &str) -> &str {
    s.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
}

/// The last `n` characters of `s`.
pub fn tail(s: &str, n: usize) -> &str {
    match n.checked_sub(1) {
        None => "",
        Some(k) => &s[s.char_indices().rev().nth(k).map_or(0, |(i, _)| i)..],
    }
}

/// At most `max` characters, `…` appended when cut.
pub fn truncate(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        None => s.to_string(),
        Some((i, _)) => format!("{}…", &s[..i]),
    }
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// `just now`, `5 minutes ago`, `3 hours ago`, `2 days ago`.
pub fn ago(secs: i64) -> String {
    let secs = secs.max(0);
    let (n, unit) = if secs < 120 {
        return "just now".into();
    } else if secs < 7200 {
        (secs / 60, "minute")
    } else if secs < 2 * 86400 {
        (secs / 3600, "hour")
    } else {
        (secs / 86400, "day")
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// Decimal units: `512 B`, `1.5 MB`, `182 GB`.
pub fn size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "kB", "MB", "GB", "TB", "PB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 || v >= 100.0 {
        format!("{:.0} {}", v, UNITS[u])
    } else {
        format!("{:.1} {}", v, UNITS[u])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_truncation() {
        assert_eq!(first_line("\n  \n a b \nc"), "a b");
        assert_eq!(last_line("a\n b \n\n"), "b");
        assert_eq!(first_line(""), "");
        assert_eq!(truncate("äöü", 3), "äöü");
        assert_eq!(truncate("äöüx", 3), "äöü…");
        assert_eq!(truncate("", 0), "");
    }

    #[test]
    fn people_read_ages_and_sizes() {
        assert_eq!(ago(30), "just now");
        assert_eq!(ago(300), "5 minutes ago");
        assert_eq!(ago(5 * 3600), "5 hours ago");
        assert_eq!(ago(3 * 86400), "3 days ago");
        assert_eq!(size(512), "512 B");
        assert_eq!(size(182_400_000_000), "182 GB");
        assert_eq!(size(1_500_000), "1.5 MB");
    }
}
