//! Bookkeeping of the single active lookup: id allocation, cancellation, retry and rating.
//! No Tauri types here, so every rule is unit-tested.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use tokio_util::sync::CancellationToken;

use crate::app::usage_record::LookupUsage;
use crate::domain::{DefinitionRequest, ExplanationLevel, Rating};

/// The lookup currently owning the bubble.
#[derive(Debug)]
pub struct ActiveLookup {
    pub lookup_id: u64,
    /// Cancels the capture follow-up and the AI stream of this lookup.
    pub cancel: CancellationToken,
    /// Set once the capture succeeded; `None` while capturing or after a capture error.
    pub request: Option<DefinitionRequest>,
    /// Set once a definition is shown; `None` for capture errors (nothing is logged).
    pub usage: Option<LookupUsage>,
}

/// Why a command about a lookup was refused (French, shown as-is by the frontend).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LookupRegistryError {
    /// The id is not the lookup on screen (closed, or replaced by a newer one).
    #[error("Cette définition n'est plus affichée.")]
    NotActive,
    /// The lookup stopped at capture: there is no request to send again.
    #[error("Cette consultation ne peut pas être relancée.")]
    NothingToRetry,
    /// The lookup stopped at capture: no definition was shown.
    #[error("Il n'y a aucune définition à noter.")]
    NothingToRate,
}

/// What a retry needs to stream again.
#[derive(Debug, Clone)]
pub struct RetryTicket {
    pub request: DefinitionRequest,
    pub cancel: CancellationToken,
}

/// Owner of the lookup id counter and of the active lookup.
#[derive(Debug, Default)]
pub struct LookupRegistry {
    /// Last id handed out; ids start at 1.
    last_lookup_id: AtomicU64,
    active: Mutex<Option<ActiveLookup>>,
}

impl LookupRegistry {
    /// Allocates a new id, makes it the active lookup and returns the previous one
    /// (already cancelled) so the caller can close and log it.
    pub fn begin_lookup(&self) -> (u64, CancellationToken, Option<ActiveLookup>) {
        let lookup_id = self.last_lookup_id.fetch_add(1, Ordering::SeqCst) + 1;
        let cancel = CancellationToken::new();
        let fresh = ActiveLookup {
            lookup_id,
            cancel: cancel.clone(),
            request: None,
            usage: None,
        };
        let previous = self.lock_active().replace(fresh);
        // A new press always cancels the previous capture or stream.
        if let Some(previous) = &previous {
            previous.cancel.cancel();
        }
        (lookup_id, cancel, previous)
    }

    /// True when `lookup_id` still owns the bubble.
    pub fn is_current(&self, lookup_id: u64) -> bool {
        self.lock_active()
            .as_ref()
            .is_some_and(|active| active.lookup_id == lookup_id)
    }

    /// Stores the request and usage once the definition starts; false if the lookup was replaced.
    pub fn attach_definition(
        &self,
        lookup_id: u64,
        request: DefinitionRequest,
        usage: LookupUsage,
    ) -> bool {
        self.update_if_current(lookup_id, |active| {
            active.request = Some(request);
            active.usage = Some(usage);
        })
        .is_ok()
    }

    /// Removes and cancels the active lookup; `expected_id = None` removes whatever is active.
    pub fn take_active(&self, expected_id: Option<u64>) -> Option<ActiveLookup> {
        let mut active = self.lock_active();
        // A stale dismiss callback must not close a newer lookup.
        let matches = active
            .as_ref()
            .is_some_and(|current| expected_id.is_none_or(|id| id == current.lookup_id));
        let taken = if matches { active.take() } else { None };
        if let Some(taken) = &taken {
            taken.cancel.cancel();
        }
        taken
    }

    /// Records the first visible text of the current attempt (ignored for stale lookups).
    pub fn record_first_token(&self, lookup_id: u64, received_at: Instant) {
        let _ = self.update_if_current(lookup_id, |active| {
            if let Some(usage) = active.usage.as_mut() {
                usage.record_first_token(received_at);
            }
        });
    }

    /// Stores a rating for the lookup on screen.
    pub fn set_rating(&self, lookup_id: u64, rating: Rating) -> Result<(), LookupRegistryError> {
        let rated =
            self.update_if_current(lookup_id, |active| rate_active_usage(active, rating))?;
        // A capture error shows no definition, so there is nothing to rate.
        if rated {
            Ok(())
        } else {
            Err(LookupRegistryError::NothingToRate)
        }
    }

    /// Cancels the current attempt and hands out a fresh token for a new one (same lookup id).
    pub fn restart_for_retry(
        &self,
        lookup_id: u64,
        retried_at: Instant,
    ) -> Result<RetryTicket, LookupRegistryError> {
        self.update_if_current(lookup_id, |active| {
            restart_active_attempt(active, retried_at)
        })?
    }

    /// "Plus simple": switches the stored request to `ExplanationLevel::Simpler`, then restarts
    /// like a retry (same id, fresh token). Later retries keep the simpler level.
    pub fn restart_for_simpler(
        &self,
        lookup_id: u64,
        requested_at: Instant,
    ) -> Result<RetryTicket, LookupRegistryError> {
        self.update_if_current(lookup_id, |active| {
            set_request_level(active, ExplanationLevel::Simpler);
            restart_active_attempt(active, requested_at)
        })?
    }

    /// Runs `update` on the active lookup when its id matches.
    fn update_if_current<T>(
        &self,
        lookup_id: u64,
        update: impl FnOnce(&mut ActiveLookup) -> T,
    ) -> Result<T, LookupRegistryError> {
        let mut active = self.lock_active();
        match active.as_mut() {
            Some(current) if current.lookup_id == lookup_id => Ok(update(current)),
            _ => Err(LookupRegistryError::NotActive),
        }
    }

    /// Locks the active slot; a panic elsewhere cannot leave it inconsistent, so poisoning is ignored.
    fn lock_active(&self) -> MutexGuard<'_, Option<ActiveLookup>> {
        self.active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Stores the rating when a definition is shown; false for a capture error.
fn rate_active_usage(active: &mut ActiveLookup, rating: Rating) -> bool {
    match active.usage.as_mut() {
        Some(usage) => {
            usage.set_rating(rating);
            true
        }
        None => false,
    }
}

/// Changes the wording level of the stored request (no-op after a capture error).
fn set_request_level(active: &mut ActiveLookup, level: ExplanationLevel) {
    if let Some(request) = active.request.as_mut() {
        request.level = level;
    }
}

/// Swaps the cancellation token and restarts the usage measurements of `active`.
fn restart_active_attempt(
    active: &mut ActiveLookup,
    retried_at: Instant,
) -> Result<RetryTicket, LookupRegistryError> {
    // Capture errors have nothing to resend.
    let request = active
        .request
        .clone()
        .ok_or(LookupRegistryError::NothingToRetry)?;
    active.cancel.cancel();
    active.cancel = CancellationToken::new();
    if let Some(usage) = active.usage.as_mut() {
        usage.restart_attempt(retried_at);
    }
    Ok(RetryTicket {
        request,
        cancel: active.cancel.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::usage_record::LookupTiming;
    use crate::domain::CapturedSelection;
    use std::time::Duration;

    /// A request for the term "churn".
    fn request() -> DefinitionRequest {
        DefinitionRequest {
            term: "churn".into(),
            context: None,
            language: "fr".into(),
            level: ExplanationLevel::Standard,
        }
    }

    /// Usage measurements starting now.
    fn usage(now: Instant) -> LookupUsage {
        let selection = CapturedSelection {
            term: "churn".into(),
            context: None,
            source_app: "app".into(),
            anchor: None,
        };
        LookupUsage::start(
            &selection,
            false,
            LookupTiming {
                timestamp_ms: 1,
                pressed_at: now,
                opened_at: now,
            },
        )
    }

    /// Registry whose active lookup already streams a definition.
    fn registry_with_definition(now: Instant) -> (LookupRegistry, u64, CancellationToken) {
        let registry = LookupRegistry::default();
        let (lookup_id, cancel, _) = registry.begin_lookup();
        assert!(registry.attach_definition(lookup_id, request(), usage(now)));
        (registry, lookup_id, cancel)
    }

    #[test]
    fn ids_start_at_one_and_increase() {
        let registry = LookupRegistry::default();
        let (first, _, _) = registry.begin_lookup();
        let (second, _, _) = registry.begin_lookup();
        assert_eq!(first, 1);
        assert_eq!(second, 2);
    }

    #[test]
    fn new_lookup_cancels_and_returns_the_previous_one() {
        let registry = LookupRegistry::default();
        let (first, first_cancel, none) = registry.begin_lookup();
        assert!(none.is_none());
        let (second, second_cancel, previous) = registry.begin_lookup();
        assert_eq!(previous.map(|lookup| lookup.lookup_id), Some(first));
        assert!(first_cancel.is_cancelled());
        assert!(!second_cancel.is_cancelled());
        assert!(registry.is_current(second));
        assert!(!registry.is_current(first));
    }

    #[test]
    fn attach_definition_is_refused_for_a_replaced_lookup() {
        let registry = LookupRegistry::default();
        let (first, _, _) = registry.begin_lookup();
        registry.begin_lookup();
        assert!(!registry.attach_definition(first, request(), usage(Instant::now())));
    }

    #[test]
    fn take_active_with_matching_id_cancels_and_clears() {
        let registry = LookupRegistry::default();
        let (lookup_id, cancel, _) = registry.begin_lookup();
        let taken = registry.take_active(Some(lookup_id));
        assert_eq!(taken.map(|lookup| lookup.lookup_id), Some(lookup_id));
        assert!(cancel.is_cancelled());
        assert!(!registry.is_current(lookup_id));
    }

    #[test]
    fn stale_dismissal_does_not_close_a_newer_lookup() {
        let registry = LookupRegistry::default();
        let (first, _, _) = registry.begin_lookup();
        let (second, second_cancel, _) = registry.begin_lookup();
        assert!(registry.take_active(Some(first)).is_none());
        assert!(registry.is_current(second));
        assert!(!second_cancel.is_cancelled());
    }

    #[test]
    fn take_active_without_id_closes_whatever_is_shown() {
        let registry = LookupRegistry::default();
        let (lookup_id, _, _) = registry.begin_lookup();
        assert_eq!(
            registry.take_active(None).map(|lookup| lookup.lookup_id),
            Some(lookup_id)
        );
        assert!(registry.take_active(None).is_none());
    }

    #[test]
    fn retry_keeps_the_id_and_swaps_the_token() {
        let now = Instant::now();
        let (registry, lookup_id, first_cancel) = registry_with_definition(now);
        let ticket = registry
            .restart_for_retry(lookup_id, now + Duration::from_secs(1))
            .unwrap();
        assert!(first_cancel.is_cancelled());
        assert!(!ticket.cancel.is_cancelled());
        assert_eq!(ticket.request, request());
        assert!(registry.is_current(lookup_id));
    }

    #[test]
    fn retry_of_an_unknown_lookup_is_refused() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        let result = registry.restart_for_retry(lookup_id + 1, now);
        assert_eq!(result.err(), Some(LookupRegistryError::NotActive));
    }

    #[test]
    fn retry_after_a_capture_error_is_refused() {
        let registry = LookupRegistry::default();
        let (lookup_id, _, _) = registry.begin_lookup();
        let result = registry.restart_for_retry(lookup_id, Instant::now());
        assert_eq!(result.err(), Some(LookupRegistryError::NothingToRetry));
    }

    // --- "Plus simple" ---

    /// The level of the request stored for the active lookup.
    fn active_level(registry: &LookupRegistry) -> Option<ExplanationLevel> {
        registry
            .lock_active()
            .as_ref()
            .and_then(|active| active.request.as_ref())
            .map(|request| request.level)
    }

    #[test]
    fn simpler_keeps_the_id_and_the_request_but_switches_the_level() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        let ticket = registry.restart_for_simpler(lookup_id, now).unwrap();
        let expected = DefinitionRequest {
            level: ExplanationLevel::Simpler,
            ..request()
        };
        assert_eq!(ticket.request, expected);
        assert_eq!(active_level(&registry), Some(ExplanationLevel::Simpler));
        assert!(registry.is_current(lookup_id));
    }

    #[test]
    fn simpler_while_streaming_cancels_the_running_attempt() {
        let now = Instant::now();
        let (registry, lookup_id, streaming_cancel) = registry_with_definition(now);
        let ticket = registry.restart_for_simpler(lookup_id, now).unwrap();
        assert!(streaming_cancel.is_cancelled());
        assert!(!ticket.cancel.is_cancelled());
    }

    #[test]
    fn simpler_twice_stays_simpler_and_cancels_the_previous_simpler_attempt() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        let first = registry.restart_for_simpler(lookup_id, now).unwrap();
        let second = registry.restart_for_simpler(lookup_id, now).unwrap();
        assert!(first.cancel.is_cancelled());
        assert!(!second.cancel.is_cancelled());
        assert_eq!(second.request.level, ExplanationLevel::Simpler);
    }

    #[test]
    fn retry_after_simpler_keeps_the_simpler_level() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        let simpler = registry.restart_for_simpler(lookup_id, now).unwrap();
        let retried = registry.restart_for_retry(lookup_id, now).unwrap();
        assert!(simpler.cancel.is_cancelled());
        assert_eq!(retried.request.level, ExplanationLevel::Simpler);
    }

    #[test]
    fn retry_without_simpler_stays_standard() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        let retried = registry.restart_for_retry(lookup_id, now).unwrap();
        assert_eq!(retried.request.level, ExplanationLevel::Standard);
    }

    #[test]
    fn simpler_of_an_unknown_lookup_is_refused_and_changes_nothing() {
        let now = Instant::now();
        let (registry, lookup_id, cancel) = registry_with_definition(now);
        let result = registry.restart_for_simpler(lookup_id + 1, now);
        assert_eq!(result.err(), Some(LookupRegistryError::NotActive));
        assert!(!cancel.is_cancelled());
        assert_eq!(active_level(&registry), Some(ExplanationLevel::Standard));
    }

    #[test]
    fn simpler_of_a_replaced_lookup_does_not_touch_the_newer_one() {
        let registry = LookupRegistry::default();
        let (first, _, _) = registry.begin_lookup();
        let (second, second_cancel, _) = registry.begin_lookup();
        assert!(registry.attach_definition(second, request(), usage(Instant::now())));
        let result = registry.restart_for_simpler(first, Instant::now());
        assert_eq!(result.err(), Some(LookupRegistryError::NotActive));
        assert!(!second_cancel.is_cancelled());
        assert_eq!(active_level(&registry), Some(ExplanationLevel::Standard));
    }

    #[test]
    fn simpler_of_a_closed_lookup_is_refused() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        registry.take_active(Some(lookup_id));
        let result = registry.restart_for_simpler(lookup_id, now);
        assert_eq!(result.err(), Some(LookupRegistryError::NotActive));
    }

    #[test]
    fn simpler_after_a_capture_error_is_refused() {
        let registry = LookupRegistry::default();
        let (lookup_id, cancel, _) = registry.begin_lookup();
        let result = registry.restart_for_simpler(lookup_id, Instant::now());
        assert_eq!(result.err(), Some(LookupRegistryError::NothingToRetry));
        assert!(!cancel.is_cancelled());
    }

    #[test]
    fn new_press_cancels_a_simpler_attempt() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        let ticket = registry.restart_for_simpler(lookup_id, now).unwrap();
        let (_, _, previous) = registry.begin_lookup();
        assert!(ticket.cancel.is_cancelled());
        assert_eq!(previous.map(|lookup| lookup.lookup_id), Some(lookup_id));
    }

    #[test]
    fn closing_cancels_a_simpler_attempt() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        let ticket = registry.restart_for_simpler(lookup_id, now).unwrap();
        registry.take_active(None);
        assert!(ticket.cancel.is_cancelled());
    }

    #[test]
    fn simpler_restarts_the_latency_measurement_and_clears_the_rating() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        registry.record_first_token(lookup_id, now + Duration::from_millis(100));
        registry.set_rating(lookup_id, Rating::Up).unwrap();
        let simpler_at = now + Duration::from_secs(2);
        registry.restart_for_simpler(lookup_id, simpler_at).unwrap();
        registry.record_first_token(lookup_id, simpler_at + Duration::from_millis(250));
        let event = registry
            .take_active(None)
            .unwrap()
            .usage
            .unwrap()
            .into_usage_event(simpler_at);
        assert_eq!(event.first_token_latency_ms, Some(250));
        assert_eq!(event.rating, Rating::None);
    }

    #[test]
    fn rating_is_stored_for_the_active_lookup() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        assert_eq!(registry.set_rating(lookup_id, Rating::Up), Ok(()));
        let event = registry
            .take_active(Some(lookup_id))
            .unwrap()
            .usage
            .unwrap()
            .into_usage_event(now);
        assert_eq!(event.rating, Rating::Up);
    }

    #[test]
    fn rating_a_closed_lookup_is_refused() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        registry.take_active(None);
        assert_eq!(
            registry.set_rating(lookup_id, Rating::Down),
            Err(LookupRegistryError::NotActive)
        );
    }

    #[test]
    fn rating_a_capture_error_is_refused() {
        let registry = LookupRegistry::default();
        let (lookup_id, _, _) = registry.begin_lookup();
        assert_eq!(
            registry.set_rating(lookup_id, Rating::Up),
            Err(LookupRegistryError::NothingToRate)
        );
    }

    #[test]
    fn first_token_is_recorded_only_for_the_current_lookup() {
        let now = Instant::now();
        let (registry, lookup_id, _) = registry_with_definition(now);
        registry.record_first_token(lookup_id + 1, now + Duration::from_millis(100));
        registry.record_first_token(lookup_id, now + Duration::from_millis(300));
        let usage = registry.take_active(None).unwrap().usage.unwrap();
        assert_eq!(usage.first_token_latency_ms(), Some(300));
    }
}
