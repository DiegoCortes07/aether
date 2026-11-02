//! Tiny time helpers (no chrono dependency).

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses `YYYY-MM-DDTHH:MM:SS[.fff]Z` into epoch milliseconds. Offsets other than `Z` are rejected.
pub fn parse_iso_ms(s: &str) -> Option<u64> {
    let s = s.strip_suffix('Z')?;
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let (y, mo, da): (i64, i64, i64) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    if d.next().is_some() || !(1..=12).contains(&mo) || !(1..=31).contains(&da) {
        return None;
    }
    let (hms, frac) = match time.split_once('.') {
        Some((h, f)) => (h, f),
        None => (time, ""),
    };
    let mut t = hms.split(':');
    let (h, mi, se): (i64, i64, i64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    if t.next().is_some() || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let millis: i64 = if frac.is_empty() {
        0
    } else {
        let digits: String = frac.chars().take(3).collect();
        let n: i64 = digits.parse().ok()?;
        n * 10_i64.pow(3 - digits.len() as u32)
    };
    let secs = days_from_civil(y, mo, da) * 86_400 + h * 3_600 + mi * 60 + se;
    u64::try_from(secs * 1_000 + millis).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_known_instant() {
        // 2026-11-02T03:16:51.104Z
        assert_eq!(parse_iso_ms("2026-11-02T03:16:51.104Z"), Some(1_793_589_411_104));
    }

    #[test]
    fn handles_epoch_and_missing_fraction() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso_ms("1970-01-01T00:00:01Z"), Some(1000));
    }

    #[test]
    fn pads_short_fractions() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00.5Z"), Some(500));
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00.25Z"), Some(250));
    }

    #[test]
    fn handles_leap_day() {
        assert_eq!(parse_iso_ms("2024-03-01T00:00:00Z").unwrap() - parse_iso_ms("2024-02-28T00:00:00Z").unwrap(), 2 * 86_400_000);
    }

    #[test]
    fn rejects_garbage_and_offsets() {
        for s in ["", "nope", "2026-11-02", "2026-11-02T03:16:51+02:00", "2026-13-02T03:16:51Z", "2026-11-02T25:00:00Z"] {
            assert_eq!(parse_iso_ms(s), None, "{s}");
        }
    }
}
