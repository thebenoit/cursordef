//! Time helpers shared by the lookup orchestration and the usage log.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Current Unix time in milliseconds (0 if the system clock is before 1970).
pub fn unix_now_ms() -> u64 {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    duration_as_ms(since_epoch)
}

/// Milliseconds from `start` to `end`; 0 when `end` is earlier (never panics).
pub fn elapsed_ms_between(start: Instant, end: Instant) -> u64 {
    duration_as_ms(end.saturating_duration_since(start))
}

/// Whole milliseconds of a duration, saturating at `u64::MAX`.
fn duration_as_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_ms_counts_whole_milliseconds() {
        let start = Instant::now();
        let end = start + Duration::from_micros(1_250_900);
        assert_eq!(elapsed_ms_between(start, end), 1_250);
    }

    #[test]
    fn elapsed_ms_is_zero_when_end_precedes_start() {
        let end = Instant::now();
        let start = end + Duration::from_millis(40);
        assert_eq!(elapsed_ms_between(start, end), 0);
    }

    #[test]
    fn elapsed_ms_is_zero_for_the_same_instant() {
        let now = Instant::now();
        assert_eq!(elapsed_ms_between(now, now), 0);
    }

    #[test]
    fn unix_now_is_after_2020() {
        // 2020-01-01T00:00:00Z in milliseconds.
        assert!(unix_now_ms() > 1_577_836_800_000);
    }

    #[test]
    fn huge_durations_saturate_instead_of_wrapping() {
        assert_eq!(duration_as_ms(Duration::MAX), u64::MAX);
    }
}
