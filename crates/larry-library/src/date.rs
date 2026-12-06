//! Dates without a date crate: days since the Unix epoch, `YYYY-MM-DD` strings, and RFC 3339
//! timestamps in UTC.
//!
//! The library stores plain calendar dates (`last_reviewed`, `next_review`) and UTC timestamps
//! (`at`, `created`, `updated`), so this module is the whole calendar: Hinnant's civil-from-days
//! conversion for the arithmetic and a local allow on the one wall-clock read.

/// A calendar date, stored as days since 1970-01-01 in UTC.
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (i64::from(month) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The inverse of [`days_from_civil`].
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { y + 1 } else { y }, month, day)
}

/// `YYYY-MM-DD` for a day count.
pub fn ymd_from_days(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Parse `YYYY-MM-DD` into a day count. Anything else is `None`.
pub fn parse_ymd(text: &str) -> Option<i64> {
    let bytes = text.trim().as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year = parse_int(&bytes[0..4])?;
    let month = parse_int(&bytes[5..7])?;
    let day = parse_int(&bytes[8..10])?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(days_from_civil(
        year,
        u32::try_from(month).ok()?,
        u32::try_from(day).ok()?,
    ))
}

/// Today in UTC as `YYYY-MM-DD`.
pub fn today() -> String {
    ymd_from_days(now_secs() / 86_400)
}

/// `today + days`, as `YYYY-MM-DD`.
pub fn add_days(date: &str, days: i64) -> Option<String> {
    parse_ymd(date).map(|base| ymd_from_days(base + days))
}

/// The whole days between two `YYYY-MM-DD` dates (`to - from`).
pub fn days_between(from: &str, to: &str) -> Option<i64> {
    Some(parse_ymd(to)? - parse_ymd(from)?)
}

/// Now as an RFC 3339 UTC timestamp: `2026-12-06T03:11:00Z`.
pub fn now_rfc3339() -> String {
    rfc3339_from_secs(now_secs())
}

/// Format a Unix-seconds value as RFC 3339 UTC.
pub fn rfc3339_from_secs(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{}T{h:02}:{m:02}:{s:02}Z", ymd_from_days(days))
}

/// Parse an RFC 3339 UTC timestamp into Unix seconds. Fractional seconds and offsets are tolerated;
/// unparsable text is `None`.
pub fn parse_rfc3339_secs(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.len() < 19 {
        return None;
    }
    let days = parse_ymd(&text[0..10])?;
    if text.as_bytes()[10] != b'T' && text.as_bytes()[10] != b' ' {
        return None;
    }
    let bytes = text.as_bytes();
    let hour = parse_int(&bytes[11..13])?;
    let minute = parse_int(&bytes[14..16])?;
    let second = parse_int(&bytes[17..19])?;
    let secs = days * 86_400 + hour * 3600 + minute * 60 + second;
    // A non-UTC offset shifts the instant; `Z`, `+00:00`, or nothing at all needs no correction.
    let rest = &text[19..];
    for sign in ['+', '-'] {
        if let Some(pos) = rest.rfind(sign) {
            let offset = rest.get(pos + 1..)?;
            let hours = parse_int(offset.get(0..2)?.as_bytes())?;
            let minutes = parse_int(offset.get(3..5).unwrap_or("00").as_bytes())?;
            let delta = hours * 3600 + minutes * 60;
            return Some(if sign == '+' {
                secs - delta
            } else {
                secs + delta
            });
        }
    }
    Some(secs)
}

/// The wall clock in Unix seconds. The one place in this crate that reads the system clock, kept
/// behind a local allow like [`crate::paths::default_root`] does for the environment. `web_time`'s
/// clock (std's own natively, `Date.now()` in a browser): std's panics on `wasm32` (scripts/web-clock.ts).
fn now_secs() -> i64 {
    #[allow(clippy::disallowed_methods)]
    let now = web_time::SystemTime::now();
    now.duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn parse_int(bytes: &[u8]) -> Option<i64> {
    if bytes.is_empty() {
        return None;
    }
    let mut value = 0i64;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i64::from(byte - b'0');
    }
    Some(value)
}
