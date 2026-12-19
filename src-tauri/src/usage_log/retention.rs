//! Pure retention rules: which events are old enough to be dropped.

use crate::domain::UsageEvent;

/// Retention required by the design ("conservation 30 jours").
pub const DEFAULT_RETENTION_DAYS: u64 = 30;
/// Milliseconds in one day.
pub const MS_PER_DAY: u64 = 24 * 60 * 60 * 1_000;

/// Oldest timestamp still kept: events strictly older than this are pruned.
/// Saturates at 0 so a clock near the epoch never underflows.
pub fn retention_cutoff_ms(retention_days: u64, now_ms: u64) -> u64 {
    let retention_ms = retention_days.saturating_mul(MS_PER_DAY);
    now_ms.saturating_sub(retention_ms)
}

/// True when the event is inside the retention window. Events dated in the
/// future (clock moved back) are kept rather than silently lost.
pub fn is_within_retention(event: &UsageEvent, cutoff_ms: u64) -> bool {
    event.timestamp_ms >= cutoff_ms
}

/// Splits events into those to keep (order preserved) and the number removed.
pub fn keep_events_within_retention(
    events: Vec<UsageEvent>,
    cutoff_ms: u64,
) -> (Vec<UsageEvent>, usize) {
    let total = events.len();
    let kept: Vec<UsageEvent> = events
        .into_iter()
        .filter(|event| is_within_retention(event, cutoff_ms))
        .collect();
    let removed = total - kept.len();
    (kept, removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Rating;

    /// Minimal event at the given timestamp.
    fn event_at(timestamp_ms: u64) -> UsageEvent {
        UsageEvent {
            timestamp_ms,
            source_app: "app".to_string(),
            term_length: 3,
            had_context: false,
            first_token_latency_ms: None,
            rating: Rating::None,
            open_duration_ms: 0,
        }
    }

    #[test]
    fn cutoff_is_now_minus_retention() {
        let now = 100 * MS_PER_DAY;
        assert_eq!(retention_cutoff_ms(30, now), 70 * MS_PER_DAY);
    }

    #[test]
    fn cutoff_saturates_at_zero_near_epoch() {
        assert_eq!(retention_cutoff_ms(30, 5), 0);
    }

    #[test]
    fn cutoff_does_not_overflow_with_huge_retention() {
        assert_eq!(retention_cutoff_ms(u64::MAX, u64::MAX), 0);
    }

    #[test]
    fn zero_retention_keeps_only_now_and_future() {
        let now = 10 * MS_PER_DAY;
        let (kept, removed) = keep_events_within_retention(
            vec![event_at(now - 1), event_at(now)],
            retention_cutoff_ms(0, now),
        );
        assert_eq!(kept, vec![event_at(now)]);
        assert_eq!(removed, 1);
    }

    #[test]
    fn event_exactly_at_cutoff_is_kept() {
        let cutoff = 70 * MS_PER_DAY;
        assert!(is_within_retention(&event_at(cutoff), cutoff));
    }

    #[test]
    fn event_one_ms_before_cutoff_is_pruned() {
        let cutoff = 70 * MS_PER_DAY;
        assert!(!is_within_retention(&event_at(cutoff - 1), cutoff));
    }

    #[test]
    fn future_events_are_kept() {
        let cutoff = 70 * MS_PER_DAY;
        assert!(is_within_retention(&event_at(u64::MAX), cutoff));
    }

    #[test]
    fn keep_events_preserves_order_and_counts_removed() {
        let cutoff = 1_000;
        let events = vec![
            event_at(2_000),
            event_at(10),
            event_at(1_000),
            event_at(999),
        ];
        let (kept, removed) = keep_events_within_retention(events, cutoff);
        assert_eq!(kept, vec![event_at(2_000), event_at(1_000)]);
        assert_eq!(removed, 2);
    }

    #[test]
    fn keep_events_of_empty_list_removes_nothing() {
        let (kept, removed) = keep_events_within_retention(Vec::new(), 1_000);
        assert!(kept.is_empty());
        assert_eq!(removed, 0);
    }
}
