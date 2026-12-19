//! Pure audition metrics computed from exported logs (design "Success Criteria"):
//! used at least 5 days out of 7, ≥ 70 % 👍 over rated definitions, first token < 1.5 s.

use std::collections::BTreeSet;

use serde::Serialize;

use super::retention::MS_PER_DAY;
use crate::domain::{Rating, UsageEvent};

/// Length of the audition week, in calendar days.
pub const AUDITION_WINDOW_DAYS: u32 = 7;
/// Minimum number of distinct days with at least one lookup.
pub const AUDITION_MIN_ACTIVE_DAYS: u32 = 5;
/// Minimum share of 👍 among rated definitions, in percent (inclusive).
pub const AUDITION_MIN_THUMBS_UP_PERCENT: u64 = 70;
/// Below this many rated definitions the 👍 rate is not meaningful.
/// The design asks for "a minimum count" without a value; 10 is this lane's proposal.
pub const AUDITION_MIN_RATED_COUNT: usize = 10;
/// The median time to first token must be strictly below this (design: "< 1,5 s").
pub const AUDITION_MAX_MEDIAN_LATENCY_MS: u64 = 1_500;

/// A run of whole local calendar days ending with the day that contains `end_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditionWindow {
    /// Any instant of the last day of the window (Unix ms).
    pub end_ms: u64,
    /// Number of calendar days in the window; 0 makes an empty window.
    pub days: u32,
    /// Offset of the friend's local time from UTC (e.g. -300 for Montréal in winter),
    /// so days are cut at local midnight rather than UTC midnight.
    pub utc_offset_minutes: i32,
}

/// Raw numbers behind the success criteria, restricted to events inside the window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuditionMetrics {
    /// Lookups inside the window.
    pub lookup_count: usize,
    /// Distinct local days with at least one lookup.
    pub active_days_in_window: u32,
    /// Definitions rated 👍 or 👎.
    pub rated_count: usize,
    /// Definitions rated 👍.
    pub thumbs_up_count: usize,
    /// 👍 / rated, between 0 and 1; `None` when nothing was rated.
    pub thumbs_up_rate_over_rated: Option<f64>,
    /// Median of the known first-token latencies; even counts average the two middle values
    /// (rounded down). `None` when no lookup received a first token.
    pub median_first_token_latency_ms: Option<u64>,
}

/// Whether one success criterion is satisfied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CriterionStatus {
    Met,
    NotMet,
    /// Not enough data to decide (too few ratings, no latency measured).
    InsufficientData,
}

/// Verdict for each measurable success criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AuditionVerdict {
    pub daily_use: CriterionStatus,
    pub satisfaction: CriterionStatus,
    pub latency: CriterionStatus,
}

impl AuditionWindow {
    /// The standard audition week ending on the day containing `end_ms`.
    pub fn audition_week_ending_at(end_ms: u64, utc_offset_minutes: i32) -> Self {
        AuditionWindow {
            end_ms,
            days: AUDITION_WINDOW_DAYS,
            utc_offset_minutes,
        }
    }

    /// True when the event's local day is one of the window's days.
    pub fn contains(&self, event: &UsageEvent) -> bool {
        if self.days == 0 {
            return false;
        }
        let last_day = local_day_index(self.end_ms, self.utc_offset_minutes);
        let first_day = last_day - i64::from(self.days - 1);
        let event_day = local_day_index(event.timestamp_ms, self.utc_offset_minutes);
        (first_day..=last_day).contains(&event_day)
    }
}

/// Index of the local calendar day containing `timestamp_ms` (day 0 = 1970-01-01 local).
pub fn local_day_index(timestamp_ms: u64, utc_offset_minutes: i32) -> i64 {
    // Timestamps beyond i64 are far past any real clock; clamp instead of wrapping.
    let utc_ms = i64::try_from(timestamp_ms).unwrap_or(i64::MAX);
    let offset_ms = i64::from(utc_offset_minutes) * 60_000;
    utc_ms
        .saturating_add(offset_ms)
        .div_euclid(MS_PER_DAY as i64)
}

/// Computes every audition number over the events that fall inside `window`.
pub fn compute_audition_metrics(events: &[UsageEvent], window: &AuditionWindow) -> AuditionMetrics {
    let in_window: Vec<&UsageEvent> = events
        .iter()
        .filter(|event| window.contains(event))
        .collect();
    let rated_count = count_rated(&in_window);
    let thumbs_up_count = count_thumbs_up(&in_window);
    AuditionMetrics {
        lookup_count: in_window.len(),
        active_days_in_window: count_active_days(&in_window, window.utc_offset_minutes),
        rated_count,
        thumbs_up_count,
        thumbs_up_rate_over_rated: ratio(thumbs_up_count, rated_count),
        median_first_token_latency_ms: median_first_token_latency(&in_window),
    }
}

/// Number of distinct local days among the events.
fn count_active_days(events: &[&UsageEvent], utc_offset_minutes: i32) -> u32 {
    let days: BTreeSet<i64> = events
        .iter()
        .map(|event| local_day_index(event.timestamp_ms, utc_offset_minutes))
        .collect();
    u32::try_from(days.len()).unwrap_or(u32::MAX)
}

/// Events rated 👍 or 👎 (an unrated definition is not part of the denominator).
fn count_rated(events: &[&UsageEvent]) -> usize {
    events
        .iter()
        .filter(|event| event.rating != Rating::None)
        .count()
}

/// Events rated 👍.
fn count_thumbs_up(events: &[&UsageEvent]) -> usize {
    events
        .iter()
        .filter(|event| event.rating == Rating::Up)
        .count()
}

/// `numerator / denominator`, or `None` for an empty denominator.
fn ratio(numerator: usize, denominator: usize) -> Option<f64> {
    if denominator == 0 {
        return None;
    }
    Some(numerator as f64 / denominator as f64)
}

/// Median of the known first-token latencies (lookups with `None` are ignored).
fn median_first_token_latency(events: &[&UsageEvent]) -> Option<u64> {
    let mut latencies: Vec<u64> = events
        .iter()
        .filter_map(|event| event.first_token_latency_ms)
        .collect();
    latencies.sort_unstable();
    median_of_sorted(&latencies)
}

/// Median of an ascending slice; the mean of the two middle values (floored) when even.
pub fn median_of_sorted(sorted: &[u64]) -> Option<u64> {
    let count = sorted.len();
    if count == 0 {
        return None;
    }
    let upper_middle = sorted[count / 2];
    if count % 2 == 1 {
        return Some(upper_middle);
    }
    let lower_middle = sorted[count / 2 - 1];
    // `a + (b - a) / 2` cannot overflow, unlike `(a + b) / 2`.
    Some(lower_middle + (upper_middle - lower_middle) / 2)
}

/// Compares the metrics with the design's thresholds.
pub fn evaluate_audition_criteria(metrics: &AuditionMetrics) -> AuditionVerdict {
    AuditionVerdict {
        daily_use: evaluate_daily_use(metrics.active_days_in_window),
        satisfaction: evaluate_satisfaction(metrics.thumbs_up_count, metrics.rated_count),
        latency: evaluate_latency(metrics.median_first_token_latency_ms),
    }
}

/// At least `AUDITION_MIN_ACTIVE_DAYS` active days.
fn evaluate_daily_use(active_days: u32) -> CriterionStatus {
    status_from_bool(active_days >= AUDITION_MIN_ACTIVE_DAYS)
}

/// ≥ 70 % 👍 over rated, decided in integer arithmetic so exactly 70 % is met.
fn evaluate_satisfaction(thumbs_up_count: usize, rated_count: usize) -> CriterionStatus {
    if rated_count < AUDITION_MIN_RATED_COUNT {
        return CriterionStatus::InsufficientData;
    }
    let thumbs_up_percent_scaled = (thumbs_up_count as u64).saturating_mul(100);
    let threshold_scaled = (rated_count as u64).saturating_mul(AUDITION_MIN_THUMBS_UP_PERCENT);
    status_from_bool(thumbs_up_percent_scaled >= threshold_scaled)
}

/// Median first-token latency strictly below the limit.
fn evaluate_latency(median_ms: Option<u64>) -> CriterionStatus {
    match median_ms {
        None => CriterionStatus::InsufficientData,
        Some(median) => status_from_bool(median < AUDITION_MAX_MEDIAN_LATENCY_MS),
    }
}

/// Maps a pass/fail check to `Met` / `NotMet`.
fn status_from_bool(passed: bool) -> CriterionStatus {
    if passed {
        CriterionStatus::Met
    } else {
        CriterionStatus::NotMet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2027-01-24T00:00:00Z, start of the test audition week.
    const WEEK_START_MS: u64 = 1_800_748_800_000;
    /// 2027-01-30T12:00:00Z, inside the last day of the test audition week.
    const WEEK_END_MS: u64 = WEEK_START_MS + 6 * MS_PER_DAY + 12 * 3_600_000;

    /// Event at `timestamp_ms` with the given rating and latency.
    fn event(timestamp_ms: u64, rating: Rating, latency: Option<u64>) -> UsageEvent {
        UsageEvent {
            timestamp_ms,
            source_app: "app".to_string(),
            term_length: 5,
            had_context: true,
            first_token_latency_ms: latency,
            rating,
            open_duration_ms: 1_000,
        }
    }

    /// Event at noon UTC of week day `day` (0-based).
    fn event_on_day(day: u64, rating: Rating) -> UsageEvent {
        event(
            WEEK_START_MS + day * MS_PER_DAY + 12 * 3_600_000,
            rating,
            Some(800),
        )
    }

    /// UTC audition week ending on `WEEK_END_MS`.
    fn utc_week() -> AuditionWindow {
        AuditionWindow::audition_week_ending_at(WEEK_END_MS, 0)
    }

    /// `ups` 👍 and `downs` 👎 on the first day of the week.
    fn rated_events(ups: usize, downs: usize) -> Vec<UsageEvent> {
        let mut events = vec![event_on_day(0, Rating::Up); ups];
        events.extend(vec![event_on_day(0, Rating::Down); downs]);
        events
    }

    #[test]
    fn no_events_gives_zero_counts_and_no_rates() {
        let metrics = compute_audition_metrics(&[], &utc_week());
        assert_eq!(metrics.lookup_count, 0);
        assert_eq!(metrics.active_days_in_window, 0);
        assert_eq!(metrics.rated_count, 0);
        assert_eq!(metrics.thumbs_up_rate_over_rated, None);
        assert_eq!(metrics.median_first_token_latency_ms, None);
    }

    #[test]
    fn no_events_verdict_is_not_met_then_insufficient() {
        let verdict = evaluate_audition_criteria(&compute_audition_metrics(&[], &utc_week()));
        assert_eq!(verdict.daily_use, CriterionStatus::NotMet);
        assert_eq!(verdict.satisfaction, CriterionStatus::InsufficientData);
        assert_eq!(verdict.latency, CriterionStatus::InsufficientData);
    }

    #[test]
    fn unrated_only_has_zero_rated_and_no_rate() {
        let events: Vec<UsageEvent> = (0..12).map(|_| event_on_day(1, Rating::None)).collect();
        let metrics = compute_audition_metrics(&events, &utc_week());
        assert_eq!(metrics.lookup_count, 12);
        assert_eq!(metrics.rated_count, 0);
        assert_eq!(metrics.thumbs_up_rate_over_rated, None);
        assert_eq!(
            evaluate_audition_criteria(&metrics).satisfaction,
            CriterionStatus::InsufficientData
        );
    }

    #[test]
    fn unrated_events_are_excluded_from_the_rate_denominator() {
        let mut events = rated_events(3, 1);
        events.extend(vec![event_on_day(0, Rating::None); 6]);
        let metrics = compute_audition_metrics(&events, &utc_week());
        assert_eq!(metrics.rated_count, 4);
        assert_eq!(metrics.thumbs_up_rate_over_rated, Some(0.75));
    }

    #[test]
    fn exactly_seventy_percent_meets_satisfaction() {
        let metrics = compute_audition_metrics(&rated_events(7, 3), &utc_week());
        assert_eq!(metrics.thumbs_up_rate_over_rated, Some(0.7));
        assert_eq!(
            evaluate_audition_criteria(&metrics).satisfaction,
            CriterionStatus::Met
        );
    }

    #[test]
    fn just_below_seventy_percent_does_not_meet_satisfaction() {
        // 69 / 100 = 69 %.
        let metrics = compute_audition_metrics(&rated_events(69, 31), &utc_week());
        assert_eq!(
            evaluate_audition_criteria(&metrics).satisfaction,
            CriterionStatus::NotMet
        );
    }

    #[test]
    fn high_rate_with_too_few_ratings_is_insufficient_data() {
        let metrics = compute_audition_metrics(&rated_events(9, 0), &utc_week());
        assert_eq!(metrics.rated_count, AUDITION_MIN_RATED_COUNT - 1);
        assert_eq!(
            evaluate_audition_criteria(&metrics).satisfaction,
            CriterionStatus::InsufficientData
        );
    }

    #[test]
    fn all_thumbs_down_gives_zero_rate() {
        let metrics = compute_audition_metrics(&rated_events(0, 10), &utc_week());
        assert_eq!(metrics.thumbs_up_rate_over_rated, Some(0.0));
        assert_eq!(
            evaluate_audition_criteria(&metrics).satisfaction,
            CriterionStatus::NotMet
        );
    }

    #[test]
    fn multiple_events_same_day_count_as_one_active_day() {
        let events = vec![
            event(WEEK_START_MS, Rating::None, None),
            event(WEEK_START_MS + 3_600_000, Rating::Up, None),
            event(WEEK_START_MS + MS_PER_DAY - 1, Rating::Down, None),
        ];
        let metrics = compute_audition_metrics(&events, &utc_week());
        assert_eq!(metrics.lookup_count, 3);
        assert_eq!(metrics.active_days_in_window, 1);
    }

    #[test]
    fn five_distinct_days_meet_daily_use() {
        let events: Vec<UsageEvent> = [0, 1, 3, 4, 6]
            .iter()
            .map(|day| event_on_day(*day, Rating::None))
            .collect();
        let metrics = compute_audition_metrics(&events, &utc_week());
        assert_eq!(metrics.active_days_in_window, 5);
        assert_eq!(
            evaluate_audition_criteria(&metrics).daily_use,
            CriterionStatus::Met
        );
    }

    #[test]
    fn four_distinct_days_do_not_meet_daily_use() {
        let events: Vec<UsageEvent> = (0..4).map(|day| event_on_day(day, Rating::None)).collect();
        let metrics = compute_audition_metrics(&events, &utc_week());
        assert_eq!(
            evaluate_audition_criteria(&metrics).daily_use,
            CriterionStatus::NotMet
        );
    }

    #[test]
    fn window_includes_first_millisecond_of_first_day() {
        let metrics =
            compute_audition_metrics(&[event(WEEK_START_MS, Rating::Up, None)], &utc_week());
        assert_eq!(metrics.lookup_count, 1);
    }

    #[test]
    fn window_excludes_last_millisecond_before_first_day() {
        let metrics =
            compute_audition_metrics(&[event(WEEK_START_MS - 1, Rating::Up, None)], &utc_week());
        assert_eq!(metrics.lookup_count, 0);
    }

    #[test]
    fn window_includes_last_millisecond_of_last_day() {
        let last_ms = WEEK_START_MS + 7 * MS_PER_DAY - 1;
        let metrics = compute_audition_metrics(&[event(last_ms, Rating::Up, None)], &utc_week());
        assert_eq!(metrics.lookup_count, 1);
    }

    #[test]
    fn window_excludes_day_after_last_day() {
        let next_day_ms = WEEK_START_MS + 7 * MS_PER_DAY;
        let metrics =
            compute_audition_metrics(&[event(next_day_ms, Rating::Up, None)], &utc_week());
        assert_eq!(metrics.lookup_count, 0);
    }

    #[test]
    fn events_outside_window_do_not_affect_ratings_or_latency() {
        let outside = event(WEEK_START_MS - MS_PER_DAY, Rating::Down, Some(9_000));
        let inside = event_on_day(2, Rating::Up);
        let metrics = compute_audition_metrics(&[outside, inside], &utc_week());
        assert_eq!(metrics.rated_count, 1);
        assert_eq!(metrics.thumbs_up_count, 1);
        assert_eq!(metrics.median_first_token_latency_ms, Some(800));
    }

    #[test]
    fn utc_offset_moves_day_boundaries_to_local_midnight() {
        // 2027-01-24T03:00Z is still 2027-01-23 22:00 in Montréal (UTC-5): outside the week.
        let late_evening_local = event(WEEK_START_MS + 3 * 3_600_000, Rating::Up, None);
        let montreal_week = AuditionWindow::audition_week_ending_at(WEEK_END_MS, -300);
        assert_eq!(
            compute_audition_metrics(std::slice::from_ref(&late_evening_local), &montreal_week)
                .lookup_count,
            0
        );
        assert_eq!(
            compute_audition_metrics(&[late_evening_local], &utc_week()).lookup_count,
            1
        );
    }

    #[test]
    fn zero_day_window_contains_nothing() {
        let window = AuditionWindow {
            end_ms: WEEK_END_MS,
            days: 0,
            utc_offset_minutes: 0,
        };
        assert_eq!(
            compute_audition_metrics(&[event_on_day(6, Rating::Up)], &window).lookup_count,
            0
        );
    }

    #[test]
    fn local_day_index_handles_negative_offset_at_epoch() {
        assert_eq!(local_day_index(0, -60), -1);
        assert_eq!(local_day_index(0, 0), 0);
    }

    #[test]
    fn local_day_index_clamps_huge_timestamps() {
        assert!(local_day_index(u64::MAX, 600) > 0);
    }

    #[test]
    fn median_of_odd_count_is_middle_value() {
        assert_eq!(median_of_sorted(&[100, 300, 900]), Some(300));
    }

    #[test]
    fn median_of_even_count_is_floored_mean_of_middles() {
        assert_eq!(median_of_sorted(&[100, 300, 400, 900]), Some(350));
        assert_eq!(median_of_sorted(&[1, 2]), Some(1));
    }

    #[test]
    fn median_of_single_value_is_that_value() {
        assert_eq!(median_of_sorted(&[42]), Some(42));
    }

    #[test]
    fn median_of_empty_is_none() {
        assert_eq!(median_of_sorted(&[]), None);
    }

    #[test]
    fn median_does_not_overflow_on_huge_values() {
        assert_eq!(
            median_of_sorted(&[u64::MAX - 1, u64::MAX]),
            Some(u64::MAX - 1)
        );
    }

    #[test]
    fn latency_median_ignores_none_and_sorts_unsorted_input() {
        let events = vec![
            event(WEEK_START_MS, Rating::None, Some(900)),
            event(WEEK_START_MS, Rating::None, None),
            event(WEEK_START_MS, Rating::None, Some(100)),
            event(WEEK_START_MS, Rating::None, Some(500)),
        ];
        let metrics = compute_audition_metrics(&events, &utc_week());
        assert_eq!(metrics.median_first_token_latency_ms, Some(500));
    }

    #[test]
    fn all_none_latencies_give_no_median() {
        let events = vec![event(WEEK_START_MS, Rating::Up, None); 3];
        let metrics = compute_audition_metrics(&events, &utc_week());
        assert_eq!(metrics.median_first_token_latency_ms, None);
        assert_eq!(
            evaluate_audition_criteria(&metrics).latency,
            CriterionStatus::InsufficientData
        );
    }

    #[test]
    fn latency_threshold_is_strict() {
        assert_eq!(evaluate_latency(Some(1_499)), CriterionStatus::Met);
        assert_eq!(evaluate_latency(Some(1_500)), CriterionStatus::NotMet);
    }
}
