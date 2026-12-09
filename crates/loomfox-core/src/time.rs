//! UTC timestamps without a date library.

use std::time::{SystemTime, UNIX_EPOCH};

/// `2026-12-03T14:05:09Z`.
pub fn rfc3339(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let (date, time) = civil(secs);
    format!("{date}T{time}Z")
}

/// UTC date (`YYYY-MM-DD`) and time (`HH:MM:SS`) for seconds since the Unix epoch, by Howard
/// Hinnant's days-to-civil algorithm.
pub fn civil(secs: u64) -> (String, String) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (format!("{year:04}-{month:02}-{day:02}"), format!("{:02}:{:02}:{:02}", rem / 3600, (rem % 3600) / 60, rem % 60))
}

/// Now, as [`rfc3339`].
pub fn now() -> String {
    rfc3339(SystemTime::now())
}

/// Seconds since the Unix epoch for `YYYY-MM-DDTHH:MM:SS` followed by `Z` or `±HH:MM`
/// (fractions of a second are ignored), or a bare `YYYY-MM-DD` (midnight UTC).
pub fn parse_rfc3339(text: &str) -> Option<u64> {
    let text = text.trim();
    let date = text.get(..10)?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (mut secs, rest) = match text.get(10..) {
        None | Some("") => (0, ""),
        Some(rest) => {
            let rest = rest.strip_prefix(['T', 't', ' '])?;
            let hms = rest.get(..8)?;
            let mut hms = hms.split(':').map(|part| part.parse::<i64>().ok());
            let (h, m, s) = (hms.next()??, hms.next()??, hms.next()??);
            let mut rest = &rest[8..];
            if let Some(frac) = rest.strip_prefix('.') {
                rest = frac.trim_start_matches(|ch: char| ch.is_ascii_digit());
            }
            (h * 3600 + m * 60 + s, rest)
        },
    };
    match rest {
        "" | "Z" | "z" => {},
        offset => {
            let sign = match offset.chars().next()? {
                '+' => 1,
                '-' => -1,
                _ => return None,
            };
            let h: i64 = offset.get(1..3)?.parse().ok()?;
            let m: i64 = offset.get(4..6)?.parse().ok()?;
            secs -= sign * (h * 3600 + m * 60);
        },
    }
    // Days from civil, the inverse of [`civil`].
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + secs).ok()
}

/// A moment on the local clock: what a workflow's schedule is in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Local {
    /// `2026-12-07`.
    pub date: String,
    /// 0 for Monday … 6 for Sunday.
    pub weekday: usize,
    /// `09:05`.
    pub hm: String,
}

/// The local clock's offset from UTC at `at`, in seconds.
pub fn local_offset(at: u64) -> i64 {
    let Ok(time) = libc::time_t::try_from(at) else { return 0 };
    // SAFETY: localtime_r writes only into `tm`, which lives on this stack frame.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&time, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff
    }
}

/// `secs` on the local clock.
pub fn local(secs: u64) -> Local {
    let shifted = (secs as i64 + local_offset(secs)).max(0) as u64;
    let (date, time) = civil(shifted);
    // 1970-01-01 was a Thursday (3, counting Monday as 0).
    let weekday = ((shifted / 86_400 + 3) % 7) as usize;
    Local { date, weekday, hm: time[..5].to_string() }
}

/// Seconds since the Unix epoch, now.
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// How long `secs` is, short, for time columns: "now" under a minute, then "5m", "3h", "6d",
/// "1w" from 7 days to "4w", and "1mo", "2mo" … from 30 days.
pub fn short_age(secs: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    match secs {
        0..MINUTE => "now".into(),
        MINUTE..HOUR => format!("{}m", secs / MINUTE),
        HOUR..DAY => format!("{}h", secs / HOUR),
        _ if secs < 7 * DAY => format!("{}d", secs / DAY),
        _ if secs < 30 * DAY => format!("{}w", secs / (7 * DAY)),
        _ => format!("{}mo", secs / (30 * DAY)),
    }
}

/// [`short_age`] from `then` to `now` (seconds since the Unix epoch); a future `then` is "now".
pub fn age(then: u64, now: u64) -> String {
    short_age(now.saturating_sub(then))
}

/// [`age`] in a sentence: "just now", "5m ago", "1w ago".
pub fn ago(then: u64, now: u64) -> String {
    match now.saturating_sub(then) {
        0..60 => "just now".into(),
        secs => format!("{} ago", short_age(secs)),
    }
}

/// `2026-12` for seconds since the Unix epoch: the month usage is filed under.
pub fn month_of(secs: u64) -> String {
    civil(secs).0[..7].to_string()
}

#[cfg(test)]
mod parse_tests {
    use super::*;

    #[test]
    fn round_trips_and_offsets() {
        for secs in [0, 1_764_806_400, 1_798_000_123] {
            let text = rfc3339(UNIX_EPOCH + std::time::Duration::from_secs(secs));
            assert_eq!(parse_rfc3339(&text), Some(secs), "{text}");
        }
        assert_eq!(parse_rfc3339("2026-12-04T18:00:00+09:00"), parse_rfc3339("2026-12-04T09:00:00Z"));
        assert_eq!(parse_rfc3339("2026-12-04T09:00:00.123Z"), parse_rfc3339("2026-12-04T09:00:00Z"));
        assert_eq!(parse_rfc3339("2026-12-04"), parse_rfc3339("2026-12-04T00:00:00Z"));
        assert_eq!(parse_rfc3339("Friday"), None);
        assert_eq!(month_of(parse_rfc3339("2026-12-31T23:59:59Z").unwrap()), "2026-12");
    }
}

#[cfg(test)]
mod age_tests {
    use super::*;

    #[test]
    fn ages_turn_over_at_each_unit() {
        const M: u64 = 60;
        const H: u64 = 3600;
        const D: u64 = 86_400;
        let cases = [
            (0, "now"),
            (59, "now"),
            (60, "1m"),
            (59 * M + 59, "59m"),
            (H, "1h"),
            (23 * H + 59 * M, "23h"),
            (D, "1d"),
            (6 * D + 23 * H, "6d"),
            (7 * D, "1w"),
            (13 * D, "1w"),
            (14 * D, "2w"),
            (28 * D, "4w"),
            (29 * D + 23 * H, "4w"),
            (30 * D, "1mo"),
            (65 * D, "2mo"),
        ];
        for (secs, want) in cases {
            assert_eq!(short_age(secs), want, "{secs}s");
        }
        assert_eq!(age(100, 130), "now");
        assert_eq!(age(500, 100), "now");
        assert_eq!([ago(0, 59), ago(0, 300), ago(0, 7 * D)], ["just now", "5m ago", "1w ago"]);
    }
}
