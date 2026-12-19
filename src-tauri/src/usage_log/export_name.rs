//! Pure naming of exported log files: `cursordef-journal-<os>-<YYYY-MM-DD>-<HHMMSS>Z[-n].jsonl`.
//!
//! The timestamp is UTC (std has no time-zone database) and marked with `Z`; the OS
//! label lets the founder tell the friend's Mac export from his Windows export.

/// Prefix of every exported file name.
pub const EXPORT_FILE_PREFIX: &str = "cursordef-journal";
/// Extension of every exported file (same JSONL format as the log itself).
pub const EXPORT_FILE_EXTENSION: &str = "jsonl";
/// Label used when the OS name contains no usable character.
const UNKNOWN_OS_LABEL: &str = "inconnu";

/// A UTC calendar date and time of day, to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcDateTime {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// Converts a Unix timestamp in milliseconds to a UTC date and time.
pub fn utc_date_time_from_unix_ms(unix_ms: u64) -> UtcDateTime {
    let total_seconds = unix_ms / 1_000;
    let days_since_epoch = (total_seconds / 86_400) as i64;
    let seconds_of_day = (total_seconds % 86_400) as u32;
    let (year, month, day) = civil_date_from_days_since_epoch(days_since_epoch);
    UtcDateTime {
        year,
        month,
        day,
        hour: seconds_of_day / 3_600,
        minute: (seconds_of_day % 3_600) / 60,
        second: seconds_of_day % 60,
    }
}

/// Proleptic Gregorian (year, month, day) for a day count since 1970-01-01
/// (Howard Hinnant's `civil_from_days` algorithm).
pub fn civil_date_from_days_since_epoch(days_since_epoch: i64) -> (i64, u32, u32) {
    // Shift the epoch to 0000-03-01 so leap days fall at the end of each 400-year era.
    let shifted_days = days_since_epoch + 719_468;
    let era = shifted_days.div_euclid(146_097);
    let day_of_era = shifted_days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    // Months are counted from March (0) to February (11) in this shifted calendar.
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Lowercase ASCII alphanumeric version of the OS name, safe for any file system.
pub fn sanitize_os_label(os_name: &str) -> String {
    let label: String = os_name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect();
    if label.is_empty() {
        UNKNOWN_OS_LABEL.to_string()
    } else {
        label
    }
}

/// Builds the export file name; `collision_index` 0 gives the plain name and
/// n > 0 appends `-{n+1}` so two exports in the same second never overwrite.
pub fn export_file_name(os_name: &str, now_ms: u64, collision_index: u32) -> String {
    let moment = utc_date_time_from_unix_ms(now_ms);
    let suffix = collision_suffix(collision_index);
    format!(
        "{EXPORT_FILE_PREFIX}-{os}-{y:04}-{mo:02}-{d:02}-{h:02}{mi:02}{s:02}Z{suffix}.{EXPORT_FILE_EXTENSION}",
        os = sanitize_os_label(os_name),
        y = moment.year,
        mo = moment.month,
        d = moment.day,
        h = moment.hour,
        mi = moment.minute,
        s = moment.second,
    )
}

/// `""` for the first attempt, then `-2`, `-3`, ...
fn collision_suffix(collision_index: u32) -> String {
    if collision_index == 0 {
        String::new()
    } else {
        format!("-{}", u64::from(collision_index) + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_is_1970_01_01_midnight() {
        let moment = utc_date_time_from_unix_ms(0);
        assert_eq!(
            moment,
            UtcDateTime {
                year: 1970,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0
            }
        );
    }

    #[test]
    fn known_timestamp_converts_to_expected_utc_time() {
        // 2027-01-30T15:04:05.999Z
        let moment = utc_date_time_from_unix_ms(1_801_321_445_999);
        assert_eq!(
            moment,
            UtcDateTime {
                year: 2027,
                month: 1,
                day: 30,
                hour: 15,
                minute: 4,
                second: 5
            }
        );
    }

    #[test]
    fn leap_day_2028_is_recognised() {
        // 2028-02-29T00:00:00Z
        let moment = utc_date_time_from_unix_ms(1_835_395_200_000);
        assert_eq!((moment.year, moment.month, moment.day), (2028, 2, 29));
    }

    #[test]
    fn century_non_leap_year_2100_skips_february_29() {
        // 2100-03-01 is 47_541 days after the epoch.
        assert_eq!(civil_date_from_days_since_epoch(47_541), (2100, 3, 1));
        assert_eq!(civil_date_from_days_since_epoch(47_540), (2100, 2, 28));
    }

    #[test]
    fn last_day_of_year_rolls_over_correctly() {
        // 2026-12-31 is 20_818 days after the epoch.
        assert_eq!(civil_date_from_days_since_epoch(20_818), (2026, 12, 31));
        assert_eq!(civil_date_from_days_since_epoch(20_819), (2027, 1, 1));
    }

    #[test]
    fn last_second_of_day_is_23_59_59() {
        let moment = utc_date_time_from_unix_ms(86_399_999);
        assert_eq!((moment.hour, moment.minute, moment.second), (23, 59, 59));
        assert_eq!(moment.day, 1);
    }

    #[test]
    fn export_file_name_has_expected_format() {
        let name = export_file_name("macos", 1_801_321_445_999, 0);
        assert_eq!(name, "cursordef-journal-macos-2027-01-30-150405Z.jsonl");
    }

    #[test]
    fn export_file_name_adds_suffix_on_collision() {
        assert_eq!(
            export_file_name("windows", 0, 1),
            "cursordef-journal-windows-1970-01-01-000000Z-2.jsonl"
        );
        assert_eq!(
            export_file_name("windows", 0, 9),
            "cursordef-journal-windows-1970-01-01-000000Z-10.jsonl"
        );
    }

    #[test]
    fn export_file_name_handles_max_collision_index_without_overflow() {
        let name = export_file_name("macos", 0, u32::MAX);
        assert!(name.ends_with("Z-4294967296.jsonl"));
    }

    #[test]
    fn os_label_is_sanitized_for_file_systems() {
        assert_eq!(sanitize_os_label("Mac OS/X:\\*"), "macosx");
        assert_eq!(sanitize_os_label("Windows"), "windows");
    }

    #[test]
    fn empty_os_label_falls_back_to_unknown() {
        assert_eq!(sanitize_os_label(""), "inconnu");
        assert_eq!(sanitize_os_label("../"), "inconnu");
    }
}
