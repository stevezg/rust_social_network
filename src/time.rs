//! Timestamps: seconds since the Unix epoch, plus a formatter.
//!
//! The assignment suggests C++'s `<chrono>`; Rust's `std::time` gives us
//! "now" but no calendar formatting, and pulling in the `chrono` crate for
//! one function felt against the spirit of the project. So `format` does the
//! civil-date arithmetic itself (Howard Hinnant's `civil_from_days`).
//! Output is UTC.

use std::time::{SystemTime, UNIX_EPOCH};

pub type Timestamp = u64;

/// Current time as seconds since the epoch.
pub fn now() -> Timestamp {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `YYYY-MM-DD HH:MM` in UTC.
pub fn format(ts: Timestamp) -> String {
    let days = (ts / 86_400) as i64;
    let secs = ts % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", secs / 3600, (secs % 3600) / 60)
}

/// Days since 1970-01-01 → (year, month, day), proleptic Gregorian.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // day of era [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // year of era
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // day of year, March-based
    let mp = (5 * doy + 2) / 153; // month, March = 0
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_dates() {
        assert_eq!(format(0), "1970-01-01 00:00");
        assert_eq!(format(951_782_400), "2000-02-29 00:00"); // leap day
        assert_eq!(format(1_700_000_000), "2023-11-14 22:13");
        assert_eq!(format(1_758_067_200), "2025-09-17 00:00");
    }

    #[test]
    fn now_is_after_2025() {
        assert!(now() > 1_735_689_600);
    }
}
