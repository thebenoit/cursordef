//! Usage measurements of one shown definition, turned into a `UsageEvent` when the bubble closes.
//! Pure: callers pass every `Instant`, so the rules are unit-tested without a clock.

use std::time::Instant;

use crate::app::clock::elapsed_ms_between;
use crate::domain::{CapturedSelection, Rating, UsageEvent};

/// Measurements of one lookup. Holds only the term length, never the term or its context.
#[derive(Debug, Clone, PartialEq)]
pub struct LookupUsage {
    /// Unix time (ms) of the shortcut press.
    timestamp_ms: u64,
    source_app: String,
    term_length: usize,
    had_context: bool,
    /// When the bubble became visible (start of the open duration).
    opened_at: Instant,
    /// Start of the current attempt (shortcut press, or the last "Réessayer").
    attempt_started_at: Instant,
    /// Latency of the current attempt's first visible text.
    first_token_latency_ms: Option<u64>,
    rating: Rating,
}

/// Facts known once the capture succeeded and the bubble is about to show.
#[derive(Debug, Clone, Copy)]
pub struct LookupTiming {
    pub timestamp_ms: u64,
    pub pressed_at: Instant,
    pub opened_at: Instant,
}

impl LookupUsage {
    /// Starts measuring a lookup; latency is counted from the shortcut press.
    pub fn start(selection: &CapturedSelection, had_context: bool, timing: LookupTiming) -> Self {
        Self {
            timestamp_ms: timing.timestamp_ms,
            source_app: selection.source_app.clone(),
            term_length: term_length_in_chars(&selection.term),
            had_context,
            opened_at: timing.opened_at,
            attempt_started_at: timing.pressed_at,
            first_token_latency_ms: None,
            rating: Rating::None,
        }
    }

    /// Records the first visible text of the current attempt; later calls are ignored.
    pub fn record_first_token(&mut self, received_at: Instant) {
        if self.first_token_latency_ms.is_none() {
            self.first_token_latency_ms =
                Some(elapsed_ms_between(self.attempt_started_at, received_at));
        }
    }

    /// "Réessayer": latency is measured again and the rating is cleared, like the bubble does.
    pub fn restart_attempt(&mut self, retried_at: Instant) {
        self.attempt_started_at = retried_at;
        self.first_token_latency_ms = None;
        self.rating = Rating::None;
    }

    /// Stores the user's 👍/👎 (or "none" when the thumb is clicked again).
    pub fn set_rating(&mut self, rating: Rating) {
        self.rating = rating;
    }

    /// Latency of the current attempt, if text already arrived.
    pub fn first_token_latency_ms(&self) -> Option<u64> {
        self.first_token_latency_ms
    }

    /// The log line written when the bubble closes at `closed_at`.
    pub fn into_usage_event(self, closed_at: Instant) -> UsageEvent {
        UsageEvent {
            timestamp_ms: self.timestamp_ms,
            source_app: self.source_app,
            term_length: self.term_length,
            had_context: self.had_context,
            first_token_latency_ms: self.first_token_latency_ms,
            rating: self.rating,
            open_duration_ms: elapsed_ms_between(self.opened_at, closed_at),
        }
    }
}

/// Length of the term in characters (not bytes: "café" is 4).
pub fn term_length_in_chars(term: &str) -> usize {
    term.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A captured selection with a context.
    fn selection(term: &str) -> CapturedSelection {
        CapturedSelection {
            term: term.into(),
            context: Some(format!("Une phrase avec {term} dedans.")),
            source_app: "com.apple.Safari".into(),
            anchor: None,
        }
    }

    /// Timing where the bubble opens 800 ms after the press.
    fn timing(pressed_at: Instant) -> LookupTiming {
        LookupTiming {
            timestamp_ms: 1_700_000_000_000,
            pressed_at,
            opened_at: pressed_at + Duration::from_millis(800),
        }
    }

    #[test]
    fn usage_event_never_contains_the_term_or_context() {
        let pressed_at = Instant::now();
        let usage = LookupUsage::start(&selection("EBITDA"), true, timing(pressed_at));
        let event = usage.into_usage_event(pressed_at + Duration::from_secs(5));
        let line = serde_json::to_string(&event).unwrap();
        assert!(!line.contains("EBITDA"));
        assert!(!line.contains("phrase"));
        assert_eq!(event.term_length, 6);
        assert_eq!(event.source_app, "com.apple.Safari");
        assert!(event.had_context);
    }

    #[test]
    fn latency_is_measured_from_the_shortcut_press() {
        let pressed_at = Instant::now();
        let mut usage = LookupUsage::start(&selection("churn"), false, timing(pressed_at));
        usage.record_first_token(pressed_at + Duration::from_millis(1_200));
        assert_eq!(usage.first_token_latency_ms(), Some(1_200));
    }

    #[test]
    fn only_the_first_token_sets_the_latency() {
        let pressed_at = Instant::now();
        let mut usage = LookupUsage::start(&selection("churn"), false, timing(pressed_at));
        usage.record_first_token(pressed_at + Duration::from_millis(900));
        usage.record_first_token(pressed_at + Duration::from_millis(1_500));
        assert_eq!(usage.first_token_latency_ms(), Some(900));
    }

    #[test]
    fn no_token_means_no_latency() {
        let pressed_at = Instant::now();
        let usage = LookupUsage::start(&selection("churn"), false, timing(pressed_at));
        let event = usage.into_usage_event(pressed_at + Duration::from_secs(2));
        assert_eq!(event.first_token_latency_ms, None);
    }

    #[test]
    fn open_duration_starts_when_the_bubble_opens() {
        let pressed_at = Instant::now();
        let usage = LookupUsage::start(&selection("churn"), true, timing(pressed_at));
        let event = usage.into_usage_event(pressed_at + Duration::from_millis(3_800));
        assert_eq!(event.open_duration_ms, 3_000);
        assert_eq!(event.timestamp_ms, 1_700_000_000_000);
    }

    #[test]
    fn closing_before_opening_gives_zero_duration() {
        let pressed_at = Instant::now();
        let usage = LookupUsage::start(&selection("churn"), true, timing(pressed_at));
        let event = usage.into_usage_event(pressed_at);
        assert_eq!(event.open_duration_ms, 0);
    }

    #[test]
    fn retry_measures_latency_again_and_clears_the_rating() {
        let pressed_at = Instant::now();
        let mut usage = LookupUsage::start(&selection("churn"), true, timing(pressed_at));
        usage.record_first_token(pressed_at + Duration::from_millis(700));
        usage.set_rating(Rating::Down);
        let retried_at = pressed_at + Duration::from_secs(4);
        usage.restart_attempt(retried_at);
        assert_eq!(usage.first_token_latency_ms(), None);
        usage.record_first_token(retried_at + Duration::from_millis(450));
        let event = usage.into_usage_event(retried_at + Duration::from_secs(1));
        assert_eq!(event.first_token_latency_ms, Some(450));
        assert_eq!(event.rating, Rating::None);
    }

    #[test]
    fn rating_is_kept_in_the_event() {
        let pressed_at = Instant::now();
        let mut usage = LookupUsage::start(&selection("churn"), true, timing(pressed_at));
        usage.set_rating(Rating::Up);
        let event = usage.into_usage_event(pressed_at + Duration::from_secs(2));
        assert_eq!(event.rating, Rating::Up);
    }

    #[test]
    fn term_length_counts_characters_not_bytes() {
        assert_eq!(term_length_in_chars("café"), 4);
        assert_eq!(term_length_in_chars("ROI"), 3);
        assert_eq!(term_length_in_chars(""), 0);
    }
}
