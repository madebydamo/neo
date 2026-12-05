pub fn now_secs() -> u64 {
    epoch_secs(std::time::SystemTime::now())
}

/// 0 when unknown.
pub fn mtime_secs(meta: &std::fs::Metadata) -> u64 {
    meta.modified().map(epoch_secs).unwrap_or(0)
}

fn epoch_secs(t: std::time::SystemTime) -> u64 {
    t.duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn now_epoch() -> i64 {
    i64::try_from(now_secs()).unwrap_or(i64::MAX)
}

/// UTC `(year, month, day, hour, minute, second)` (Howard Hinnant's algorithm).
pub fn civil(secs: i64) -> (i64, i64, i64, i64, i64, i64) {
    let rem = secs.rem_euclid(86_400);
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, rem / 3600, rem % 3600 / 60, rem % 60)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `2026-11-18T04:12:00Z`
pub fn format_time(secs: i64) -> String {
    let (y, m, d, h, mi, s) = civil(secs);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// `2026-11-18 04:12` (UTC)
pub fn format_utc(secs: i64) -> String {
    let (y, m, d, h, mi, _) = civil(secs);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}")
}

/// `2026-11-18` (UTC)
pub fn format_date(secs: i64) -> String {
    let (y, m, d, ..) = civil(secs);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Strict RFC 3339: `T` separator and an offset (`Z`, `+01:00`) are required.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    parse_datetime(s.trim(), true)
}

/// Lenient: `1763442720`, `@1763442720`, RFC 3339, a space separator, no offset (UTC).
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let digits = s.strip_prefix('@').unwrap_or(s);
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        return digits.parse().ok();
    }
    parse_datetime(s, false)
}

fn parse_datetime(s: &str, strict: bool) -> Option<i64> {
    let b = s.as_bytes();
    let sep_ok = match b.get(10)? {
        b'T' | b't' => true,
        b' ' => !strict,
        _ => false,
    };
    if b.len() < 19 || !sep_ok {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = s.get(r)?;
        part.chars()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    if b[4] != b'-' || b[7] != b'-' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let n = frac.chars().take_while(|c| c.is_ascii_digit()).count();
        rest = &frac[n..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        "" if !strict => 0,
        "" => return None,
        _ => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let hm = &rest[1..];
            let (oh, om) = hm.split_once(':').unwrap_or((hm.get(..2)?, hm.get(2..)?));
            let (oh, om) = (oh.parse::<i64>().ok()?, om.parse::<i64>().ok()?);
            if !(0..=23).contains(&oh) || !(0..=59).contains(&om) {
                return None;
            }
            sign * (oh * 3600 + om * 60)
        }
    };
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec - offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lenient_times() {
        let t = parse_time("2026-11-18T05:12:00+01:00").unwrap();
        assert_eq!(format_time(t), "2026-11-18T04:12:00Z");
        assert_eq!(parse_time("2026-11-18T04:12:00Z"), Some(t));
        assert_eq!(parse_time("2026-11-18T04:12:00.123Z"), Some(t));
        assert_eq!(parse_time("2026-11-18 04:12:00"), Some(t));
        assert_eq!(parse_time(&t.to_string()), Some(t));
        assert_eq!(parse_time(&format!("@{t}")), Some(t));
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2000-02-29T00:00:00Z"), Some(951_782_400));
        assert_eq!(parse_time("garbage"), None);
        assert_eq!(parse_time("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn strict_times() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("2026-11-19T02:15:03Z"), Some(1_795_054_503));
        assert_eq!(parse_rfc3339("2000-02-29T12:00:00Z"), Some(951_825_600));
        assert_eq!(parse_rfc3339("2026-11-19 02:15:03"), None);
        assert_eq!(parse_rfc3339("2026-11-19 02:15:03Z"), None);
        assert_eq!(parse_rfc3339("2026-13-01T00:00:00Z"), None);
        assert_eq!(parse_rfc3339("1795054503"), None);
        assert_eq!(
            parse_rfc3339("2026-11-19T03:15:03.987654321+01:00"),
            Some(1_795_054_503)
        );
        assert_eq!(
            parse_rfc3339("2026-11-18T21:15:03-05:00"),
            Some(1_795_054_503)
        );
        assert_eq!(
            parse_rfc3339("2026-11-19T02:15:03.123Z"),
            Some(1_795_054_503)
        );
        assert_eq!(parse_rfc3339("2026-11-19T02:15:03"), None);
    }

    #[test]
    fn formats() {
        assert_eq!(format_utc(1_795_054_503), "2026-11-19 02:15");
        assert_eq!(format_date(1_795_054_503), "2026-11-19");
        assert_eq!(format_utc(951_825_600), "2000-02-29 12:00");
        assert_eq!(format_utc(0), "1970-01-01 00:00");
        assert_eq!(format_date(951_782_400), "2000-02-29");
        assert_eq!(civil(-1), (1969, 12, 31, 23, 59, 59));
    }
}
