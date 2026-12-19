//! Lane A — simulated copy with full clipboard save/restore and change-counter failure detection.
//!
//! Flow (design, "Capture et presse-papier"):
//! 1. wait until the shortcut modifiers are released;
//! 2. snapshot the change counter and save every clipboard format;
//! 3. send Cmd+C / Ctrl+C;
//! 4. no counter change within `CLIPBOARD_COPY_TIMEOUT_MS` -> failure, old content never read;
//! 5. wait for the copied text to be readable and the counter to stop moving (reference);
//! 6. restore the saved formats only if the counter still equals the reference.

use std::thread;
use std::time::{Duration, Instant};

use crate::capture::pipeline::SelectionCopier;
use crate::domain::{CLIPBOARD_COPY_TIMEOUT_MS, CaptureError};

/// Clipboard change counter (macOS `changeCount`, Windows `GetClipboardSequenceNumber`).
/// Compared with `!=`, never `>`, so a wrapped Windows counter still counts as a change.
pub type ChangeCount = i64;

/// A clipboard or keyboard OS call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardError(pub String);

/// Every OS operation the guard needs; faked in tests.
pub trait ClipboardBackend {
    /// Opaque copy of every clipboard format, restorable later.
    type Snapshot;

    /// Blocks until no modifier key is held, or `timeout` elapses; true when released.
    fn wait_until_modifiers_released(&self, timeout: Duration) -> bool;
    /// Current clipboard change counter.
    fn change_count(&self) -> Result<ChangeCount, ClipboardError>;
    /// Saves every format currently on the clipboard (an empty clipboard is a valid snapshot).
    fn save_all_formats(&self) -> Result<Self::Snapshot, ClipboardError>;
    /// Sends the platform copy shortcut to the frontmost app.
    fn send_copy_shortcut(&self) -> Result<(), ClipboardError>;
    /// Plain text currently on the clipboard, `None` when there is no text format.
    fn read_text(&self) -> Result<Option<String>, ClipboardError>;
    /// Replaces the clipboard content with `snapshot`.
    fn restore_formats(&self, snapshot: Self::Snapshot) -> Result<(), ClipboardError>;
}

/// Monotonic time source, faked in tests to avoid real sleeps.
pub trait Clock {
    /// Time elapsed since an arbitrary fixed origin.
    fn now(&self) -> Duration;
    /// Waits for `duration`.
    fn sleep(&self, duration: Duration);
}

/// Real clock backed by `Instant` and `thread::sleep`.
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// Starts a clock whose origin is now.
    pub fn new() -> Self {
        Self { origin: Instant::now() }
    }
}

impl Default for SystemClock {
    /// Same as `SystemClock::new`.
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    /// Elapsed time since the clock was created.
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    /// Blocks the current thread.
    fn sleep(&self, duration: Duration) {
        thread::sleep(duration);
    }
}

/// Polls `condition` every `interval` until it is true (returns true) or `timeout` elapses
/// (returns false). Checked once immediately, so a zero timeout still tests the condition.
pub fn poll_until_true(
    clock: &impl Clock,
    timeout: Duration,
    interval: Duration,
    mut condition: impl FnMut() -> bool,
) -> bool {
    let deadline = clock.now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if clock.now() >= deadline {
            return false;
        }
        clock.sleep(interval);
    }
}

/// Delay between two checks of the keyboard modifier state.
pub const MODIFIER_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Tunable delays (R3-2: the copy timeout must be adjustable after the probe).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardGuardTiming {
    /// Max wait for the user to release the shortcut modifiers.
    pub modifier_release_timeout: Duration,
    /// The counter must change within this delay after the copy shortcut.
    pub copy_timeout: Duration,
    /// Max extra wait for the copied text to become readable and stable.
    pub settle_timeout: Duration,
    /// The counter must stay unchanged this long before the copy is considered settled.
    pub quiet_period: Duration,
    /// Delay between two polls of the counter.
    pub poll_interval: Duration,
}

impl Default for ClipboardGuardTiming {
    /// Values from the design (300 ms copy timeout) plus conservative polling delays.
    fn default() -> Self {
        Self {
            modifier_release_timeout: Duration::from_millis(1000),
            copy_timeout: Duration::from_millis(CLIPBOARD_COPY_TIMEOUT_MS),
            settle_timeout: Duration::from_millis(300),
            quiet_period: Duration::from_millis(30),
            poll_interval: Duration::from_millis(10),
        }
    }
}

/// What happened to the user's original clipboard content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreDecision {
    /// Our copy never changed the clipboard: nothing to restore.
    NotNeeded,
    /// The saved formats were put back.
    Restored,
    /// The counter moved after our copy settled (the user copied): left untouched.
    SkippedClipboardChangedByUser,
    /// The counter could not be read, so restoring might overwrite a user copy: left untouched.
    SkippedCounterUnreadable,
    /// Restoring was attempted and failed.
    RestoreFailed,
}

/// Result of one guarded copy: the selection text (or why it is missing) and the restore outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardedCopyOutcome {
    pub text: Result<String, CaptureError>,
    pub restore: RestoreDecision,
}

/// State between the copy and the restore: the copied text and what to restore against.
pub struct CopiedSelection<S> {
    /// Text read once the copy settled, `None` if the copy carried no text.
    pub text: Option<String>,
    /// Counter value once our copy settled; any later change is someone else's.
    pub reference: ChangeCount,
    /// The user's clipboard before our copy.
    pub snapshot: S,
}

/// Why the copy step stopped before producing a `CopiedSelection`.
pub enum CopyFailure<S> {
    /// Failed before the clipboard was touched: nothing to restore.
    ClipboardUntouched,
    /// The copy shortcut errored after the snapshot; restore if the counter moved.
    ShortcutFailed { before: ChangeCount, snapshot: S },
}

/// Full guarded copy: copy, read, then restore the user's clipboard when safe.
pub fn copy_selection_preserving_clipboard<B: ClipboardBackend>(
    backend: &B,
    clock: &impl Clock,
    timing: &ClipboardGuardTiming,
) -> GuardedCopyOutcome {
    match copy_selection_to_clipboard(backend, clock, timing) {
        Ok(copied) => {
            let restore = restore_clipboard_if_unchanged(backend, copied.snapshot, copied.reference);
            GuardedCopyOutcome { text: classify_copied_text(copied.text), restore }
        }
        Err(failure) => outcome_for_copy_failure(backend, failure),
    }
}

/// Copy step: steps 1–5 of the flow. Never reads the clipboard text unless the counter moved.
pub fn copy_selection_to_clipboard<B: ClipboardBackend>(
    backend: &B,
    clock: &impl Clock,
    timing: &ClipboardGuardTiming,
) -> Result<CopiedSelection<B::Snapshot>, CopyFailure<B::Snapshot>> {
    let (before, snapshot) = prepare_clipboard_for_copy(backend, timing)?;
    if backend.send_copy_shortcut().is_err() {
        return Err(CopyFailure::ShortcutFailed { before, snapshot });
    }
    let Some(first_change) = wait_for_counter_change(backend, clock, before, timing) else {
        return Err(CopyFailure::ClipboardUntouched);
    };
    let settled = wait_for_copied_text_to_settle(backend, clock, first_change, timing);
    Ok(CopiedSelection { text: settled.text, reference: settled.reference, snapshot })
}

/// Steps 1–2: waits for the modifiers, then reads the counter and saves every format.
/// Any failure here happens before the clipboard is touched.
fn prepare_clipboard_for_copy<B: ClipboardBackend>(
    backend: &B,
    timing: &ClipboardGuardTiming,
) -> Result<(ChangeCount, B::Snapshot), CopyFailure<B::Snapshot>> {
    // A held modifier would turn Cmd+C into another shortcut of the frontmost app.
    if !backend.wait_until_modifiers_released(timing.modifier_release_timeout) {
        return Err(CopyFailure::ClipboardUntouched);
    }
    let before = backend.change_count().map_err(|_| CopyFailure::ClipboardUntouched)?;
    // Without a snapshot the user's clipboard could not be restored: do not copy.
    let snapshot = backend.save_all_formats().map_err(|_| CopyFailure::ClipboardUntouched)?;
    Ok((before, snapshot))
}

/// Restore step: puts the snapshot back only if nobody changed the clipboard since `reference`.
pub fn restore_clipboard_if_unchanged<B: ClipboardBackend>(
    backend: &B,
    snapshot: B::Snapshot,
    reference: ChangeCount,
) -> RestoreDecision {
    match backend.change_count() {
        Ok(current) if current == reference => restore_snapshot(backend, snapshot),
        Ok(_) => RestoreDecision::SkippedClipboardChangedByUser,
        Err(_) => RestoreDecision::SkippedCounterUnreadable,
    }
}

/// Writes the snapshot back and reports success or failure.
fn restore_snapshot<B: ClipboardBackend>(backend: &B, snapshot: B::Snapshot) -> RestoreDecision {
    match backend.restore_formats(snapshot) {
        Ok(()) => RestoreDecision::Restored,
        Err(_) => RestoreDecision::RestoreFailed,
    }
}

/// Every copy failure is "unreadable"; a failed shortcut may still have touched the clipboard.
fn outcome_for_copy_failure<B: ClipboardBackend>(
    backend: &B,
    failure: CopyFailure<B::Snapshot>,
) -> GuardedCopyOutcome {
    let restore = match failure {
        CopyFailure::ClipboardUntouched => RestoreDecision::NotNeeded,
        CopyFailure::ShortcutFailed { before, snapshot } => {
            restore_after_failed_shortcut(backend, before, snapshot)
        }
    };
    GuardedCopyOutcome { text: Err(CaptureError::Unreadable), restore }
}

/// A partially sent shortcut can still copy: restore only if the counter moved since `before`.
fn restore_after_failed_shortcut<B: ClipboardBackend>(
    backend: &B,
    before: ChangeCount,
    snapshot: B::Snapshot,
) -> RestoreDecision {
    match backend.change_count() {
        Ok(current) if current == before => RestoreDecision::NotNeeded,
        Ok(_) => restore_snapshot(backend, snapshot),
        Err(_) => RestoreDecision::SkippedCounterUnreadable,
    }
}

/// Maps the settled clipboard text to the capture result (empty copy = nothing selected).
pub fn classify_copied_text(text: Option<String>) -> Result<String, CaptureError> {
    match text {
        Some(text) if !text.trim().is_empty() => Ok(text),
        // Copy succeeded with blank text, or with only non-text formats (e.g. an image).
        _ => Err(CaptureError::NothingSelected),
    }
}

/// Polls until the counter differs from `before`; `None` after `copy_timeout` or on read error.
fn wait_for_counter_change<B: ClipboardBackend>(
    backend: &B,
    clock: &impl Clock,
    before: ChangeCount,
    timing: &ClipboardGuardTiming,
) -> Option<ChangeCount> {
    let deadline = clock.now() + timing.copy_timeout;
    loop {
        let current = backend.change_count().ok()?;
        if current != before {
            return Some(current);
        }
        if clock.now() >= deadline {
            return None;
        }
        clock.sleep(timing.poll_interval);
    }
}

/// Text read after the copy and the counter value it was read at.
struct SettledCopy {
    text: Option<String>,
    reference: ChangeCount,
}

/// Tracks the last counter value and since when it has stopped moving.
struct SettleTracker {
    reference: ChangeCount,
    quiet_since: Duration,
}

impl SettleTracker {
    /// Adopts a new counter value and restarts the quiet period when it moved.
    fn observe_counter(&mut self, count: ChangeCount, now: Duration) {
        if count != self.reference {
            self.reference = count;
            self.quiet_since = now;
        }
    }

    /// Settled once text is readable and the counter has been quiet for `quiet_period`.
    fn is_settled(&self, text: &Option<String>, now: Duration, quiet_period: Duration) -> bool {
        text.is_some() && now.saturating_sub(self.quiet_since) >= quiet_period
    }
}

/// Waits for apps that clear then write, or write formats one by one (R3-2), so the
/// reference is the last counter value once our text is readable.
fn wait_for_copied_text_to_settle<B: ClipboardBackend>(
    backend: &B,
    clock: &impl Clock,
    first_change: ChangeCount,
    timing: &ClipboardGuardTiming,
) -> SettledCopy {
    let deadline = clock.now() + timing.settle_timeout;
    let mut tracker = SettleTracker { reference: first_change, quiet_since: clock.now() };
    loop {
        // Read text before the counter so the reference covers the text we return.
        let text = backend.read_text().ok().flatten();
        let now = clock.now();
        let count = backend.change_count().unwrap_or(tracker.reference);
        tracker.observe_counter(count, now);
        if tracker.is_settled(&text, now, timing.quiet_period) || now >= deadline {
            return SettledCopy { text, reference: tracker.reference };
        }
        clock.sleep(timing.poll_interval);
    }
}

/// `SelectionCopier` backed by a real clipboard backend and the system clock.
pub struct ClipboardSelectionCopier<B> {
    backend: B,
    timing: ClipboardGuardTiming,
}

impl<B> ClipboardSelectionCopier<B> {
    /// Uses `backend` with the given timing.
    pub fn new(backend: B, timing: ClipboardGuardTiming) -> Self {
        Self { backend, timing }
    }
}

impl<B: ClipboardBackend + Send + Sync> SelectionCopier for ClipboardSelectionCopier<B> {
    /// Runs a full guarded copy and returns only the text part.
    fn copy_selected_text(&self) -> Result<String, CaptureError> {
        copy_selection_preserving_clipboard(&self.backend, &SystemClock::new(), &self.timing).text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Something the fake app does to the clipboard after the copy shortcut.
    #[derive(Clone)]
    enum ClipboardWrite {
        /// Empties the clipboard (counter +1).
        Clear,
        /// Puts text on the clipboard (counter +1).
        Text(&'static str),
        /// Puts a non-text format, e.g. an image (counter +1).
        NonText,
    }

    /// Scripted OS: virtual time, a counter, the clipboard text and call journals.
    struct FakeOs {
        now_ms: Cell<u64>,
        counter: Cell<ChangeCount>,
        clipboard_text: RefCell<Option<String>>,
        /// Writes applied `delay_ms` after the copy shortcut.
        copy_script: Vec<(u64, ClipboardWrite)>,
        copy_sent_at_ms: Cell<Option<u64>>,
        applied_writes: Cell<usize>,
        modifiers_released: bool,
        counter_readable: Cell<bool>,
        save_fails: bool,
        send_fails: bool,
        restore_fails: bool,
        read_text_calls: Cell<usize>,
        restored: RefCell<Option<Option<String>>>,
    }

    impl FakeOs {
        /// Clipboard holding "OLD SECRET" with counter 100, copy script given.
        fn new(copy_script: Vec<(u64, ClipboardWrite)>) -> Self {
            Self {
                now_ms: Cell::new(0),
                counter: Cell::new(100),
                clipboard_text: RefCell::new(Some("OLD SECRET".into())),
                copy_script,
                copy_sent_at_ms: Cell::new(None),
                applied_writes: Cell::new(0),
                modifiers_released: true,
                counter_readable: Cell::new(true),
                save_fails: false,
                send_fails: false,
                restore_fails: false,
                read_text_calls: Cell::new(0),
                restored: RefCell::new(None),
            }
        }

        /// Applies scripted writes whose time has come.
        fn apply_due_writes(&self) {
            let Some(sent_at) = self.copy_sent_at_ms.get() else { return };
            while let Some((delay, write)) = self.copy_script.get(self.applied_writes.get()) {
                if sent_at + delay > self.now_ms.get() {
                    break;
                }
                self.apply_write(write.clone());
                self.applied_writes.set(self.applied_writes.get() + 1);
            }
        }

        /// Mutates the clipboard like an app would, bumping the counter.
        fn apply_write(&self, write: ClipboardWrite) {
            let text = match write {
                ClipboardWrite::Text(text) => Some(text.to_string()),
                ClipboardWrite::Clear | ClipboardWrite::NonText => None,
            };
            *self.clipboard_text.borrow_mut() = text;
            self.counter.set(self.counter.get() + 1);
        }

        /// Simulates the user copying something else.
        fn user_copies(&self, text: &str) {
            *self.clipboard_text.borrow_mut() = Some(text.into());
            self.counter.set(self.counter.get() + 1);
        }
    }

    impl Clock for FakeOs {
        fn now(&self) -> Duration {
            Duration::from_millis(self.now_ms.get())
        }

        fn sleep(&self, duration: Duration) {
            self.now_ms.set(self.now_ms.get() + duration.as_millis() as u64);
            self.apply_due_writes();
        }
    }

    impl ClipboardBackend for FakeOs {
        type Snapshot = Option<String>;

        fn wait_until_modifiers_released(&self, _timeout: Duration) -> bool {
            self.modifiers_released
        }

        fn change_count(&self) -> Result<ChangeCount, ClipboardError> {
            self.apply_due_writes();
            if self.counter_readable.get() {
                Ok(self.counter.get())
            } else {
                Err(ClipboardError("counter".into()))
            }
        }

        fn save_all_formats(&self) -> Result<Self::Snapshot, ClipboardError> {
            if self.save_fails {
                return Err(ClipboardError("save".into()));
            }
            Ok(self.clipboard_text.borrow().clone())
        }

        fn send_copy_shortcut(&self) -> Result<(), ClipboardError> {
            if self.send_fails {
                return Err(ClipboardError("send".into()));
            }
            self.copy_sent_at_ms.set(Some(self.now_ms.get()));
            self.apply_due_writes();
            Ok(())
        }

        fn read_text(&self) -> Result<Option<String>, ClipboardError> {
            self.apply_due_writes();
            self.read_text_calls.set(self.read_text_calls.get() + 1);
            Ok(self.clipboard_text.borrow().clone())
        }

        fn restore_formats(&self, snapshot: Self::Snapshot) -> Result<(), ClipboardError> {
            if self.restore_fails {
                return Err(ClipboardError("restore".into()));
            }
            *self.clipboard_text.borrow_mut() = snapshot.clone();
            *self.restored.borrow_mut() = Some(snapshot);
            self.counter.set(self.counter.get() + 1);
            Ok(())
        }
    }

    /// Runs the full guarded copy against `os` with default timing.
    fn run(os: &FakeOs) -> GuardedCopyOutcome {
        copy_selection_preserving_clipboard(os, os, &ClipboardGuardTiming::default())
    }

    #[test]
    fn copy_ok_returns_text_and_restores_previous_clipboard() {
        let os = FakeOs::new(vec![(20, ClipboardWrite::Text("burn rate"))]);
        let outcome = run(&os);
        assert_eq!(outcome.text, Ok("burn rate".to_string()));
        assert_eq!(outcome.restore, RestoreDecision::Restored);
        assert_eq!(*os.clipboard_text.borrow(), Some("OLD SECRET".to_string()));
    }

    #[test]
    fn synchronous_copy_is_detected_immediately() {
        let os = FakeOs::new(vec![(0, ClipboardWrite::Text("churn"))]);
        assert_eq!(run(&os).text, Ok("churn".to_string()));
    }

    #[test]
    fn copy_timeout_is_unreadable_and_never_reads_old_content() {
        let os = FakeOs::new(vec![]);
        let outcome = run(&os);
        assert_eq!(outcome.text, Err(CaptureError::Unreadable));
        assert_eq!(outcome.restore, RestoreDecision::NotNeeded);
        assert_eq!(os.read_text_calls.get(), 0);
        assert!(os.restored.borrow().is_none());
    }

    #[test]
    fn copy_landing_after_timeout_is_a_failure() {
        let os = FakeOs::new(vec![(CLIPBOARD_COPY_TIMEOUT_MS + 50, ClipboardWrite::Text("late"))]);
        let outcome = run(&os);
        assert_eq!(outcome.text, Err(CaptureError::Unreadable));
        assert_eq!(os.read_text_calls.get(), 0);
    }

    #[test]
    fn copy_landing_just_before_timeout_succeeds() {
        let os = FakeOs::new(vec![(CLIPBOARD_COPY_TIMEOUT_MS - 10, ClipboardWrite::Text("ok"))]);
        assert_eq!(run(&os).text, Ok("ok".to_string()));
    }

    #[test]
    fn user_copy_between_settle_and_restore_skips_restore() {
        let os = FakeOs::new(vec![(20, ClipboardWrite::Text("burn rate"))]);
        let timing = ClipboardGuardTiming::default();
        let Ok(copied) = copy_selection_to_clipboard(&os, &os, &timing) else {
            panic!("copy should succeed");
        };
        os.user_copies("user text");
        let decision = restore_clipboard_if_unchanged(&os, copied.snapshot, copied.reference);
        assert_eq!(decision, RestoreDecision::SkippedClipboardChangedByUser);
        assert_eq!(*os.clipboard_text.borrow(), Some("user text".to_string()));
        assert_eq!(copied.text.as_deref(), Some("burn rate"));
    }

    #[test]
    fn empty_copied_text_is_nothing_selected_and_restores() {
        let os = FakeOs::new(vec![(10, ClipboardWrite::Text(""))]);
        let outcome = run(&os);
        assert_eq!(outcome.text, Err(CaptureError::NothingSelected));
        assert_eq!(outcome.restore, RestoreDecision::Restored);
    }

    #[test]
    fn whitespace_copied_text_is_nothing_selected() {
        let os = FakeOs::new(vec![(10, ClipboardWrite::Text(" \n\t "))]);
        assert_eq!(run(&os).text, Err(CaptureError::NothingSelected));
    }

    #[test]
    fn non_text_copy_is_nothing_selected_and_restores() {
        let os = FakeOs::new(vec![(10, ClipboardWrite::NonText)]);
        let outcome = run(&os);
        assert_eq!(outcome.text, Err(CaptureError::NothingSelected));
        assert_eq!(outcome.restore, RestoreDecision::Restored);
    }

    #[test]
    fn clear_then_write_uses_last_counter_as_reference_and_restores() {
        let os = FakeOs::new(vec![(10, ClipboardWrite::Clear), (40, ClipboardWrite::Text("ARR"))]);
        let timing = ClipboardGuardTiming::default();
        let Ok(copied) = copy_selection_to_clipboard(&os, &os, &timing) else {
            panic!("copy should succeed");
        };
        assert_eq!(copied.text.as_deref(), Some("ARR"));
        assert_eq!(copied.reference, 102);
        let decision = restore_clipboard_if_unchanged(&os, copied.snapshot, copied.reference);
        assert_eq!(decision, RestoreDecision::Restored);
    }

    #[test]
    fn extra_format_writes_after_text_do_not_block_restore() {
        let os = FakeOs::new(vec![
            (10, ClipboardWrite::Text("SaaS")),
            (20, ClipboardWrite::Text("SaaS")),
            (30, ClipboardWrite::Text("SaaS")),
        ]);
        let outcome = run(&os);
        assert_eq!(outcome.text, Ok("SaaS".to_string()));
        assert_eq!(outcome.restore, RestoreDecision::Restored);
    }

    #[test]
    fn slow_writer_within_settle_window_succeeds() {
        let os = FakeOs::new(vec![(10, ClipboardWrite::Clear), (250, ClipboardWrite::Text("LTV"))]);
        assert_eq!(run(&os).text, Ok("LTV".to_string()));
    }

    #[test]
    fn held_modifiers_abort_without_sending_copy() {
        let mut os = FakeOs::new(vec![(10, ClipboardWrite::Text("x"))]);
        os.modifiers_released = false;
        let outcome = run(&os);
        assert_eq!(outcome.text, Err(CaptureError::Unreadable));
        assert_eq!(outcome.restore, RestoreDecision::NotNeeded);
        assert!(os.copy_sent_at_ms.get().is_none());
    }

    #[test]
    fn snapshot_failure_aborts_without_sending_copy() {
        let mut os = FakeOs::new(vec![(10, ClipboardWrite::Text("x"))]);
        os.save_fails = true;
        assert_eq!(run(&os).text, Err(CaptureError::Unreadable));
        assert!(os.copy_sent_at_ms.get().is_none());
    }

    #[test]
    fn unreadable_counter_before_copy_aborts() {
        let os = FakeOs::new(vec![(10, ClipboardWrite::Text("x"))]);
        os.counter_readable.set(false);
        let outcome = run(&os);
        assert_eq!(outcome.text, Err(CaptureError::Unreadable));
        assert!(os.copy_sent_at_ms.get().is_none());
    }

    #[test]
    fn failed_shortcut_with_untouched_clipboard_needs_no_restore() {
        let mut os = FakeOs::new(vec![]);
        os.send_fails = true;
        let outcome = run(&os);
        assert_eq!(outcome.text, Err(CaptureError::Unreadable));
        assert_eq!(outcome.restore, RestoreDecision::NotNeeded);
    }

    #[test]
    fn failed_shortcut_that_still_changed_clipboard_restores() {
        let os = FakeOs::new(vec![]);
        let failure = CopyFailure::ShortcutFailed { before: 100, snapshot: Some("OLD SECRET".into()) };
        os.user_copies("half-sent copy");
        let outcome = outcome_for_copy_failure(&os, failure);
        assert_eq!(outcome.text, Err(CaptureError::Unreadable));
        assert_eq!(outcome.restore, RestoreDecision::Restored);
        assert_eq!(*os.clipboard_text.borrow(), Some("OLD SECRET".to_string()));
    }

    #[test]
    fn failed_shortcut_with_unreadable_counter_skips_restore() {
        let os = FakeOs::new(vec![]);
        os.counter_readable.set(false);
        let failure = CopyFailure::ShortcutFailed { before: 100, snapshot: Some("OLD".into()) };
        let outcome = outcome_for_copy_failure(&os, failure);
        assert_eq!(outcome.restore, RestoreDecision::SkippedCounterUnreadable);
        assert!(os.restored.borrow().is_none());
    }

    #[test]
    fn counter_unreadable_during_wait_is_unreadable_without_reading_text() {
        let os = FakeOs::new(vec![(50, ClipboardWrite::Text("x"))]);
        let timing = ClipboardGuardTiming::default();
        let before = 100;
        os.counter_readable.set(false);
        assert_eq!(wait_for_counter_change(&os, &os, before, &timing), None);
        assert_eq!(os.read_text_calls.get(), 0);
    }

    #[test]
    fn copied_text_never_readable_settles_at_deadline_as_nothing_selected() {
        let os = FakeOs::new(vec![(10, ClipboardWrite::NonText)]);
        let timing = ClipboardGuardTiming::default();
        let Ok(copied) = copy_selection_to_clipboard(&os, &os, &timing) else {
            panic!("copy should succeed");
        };
        assert_eq!(copied.text, None);
        assert_eq!(copied.reference, 101);
        assert!(os.now_ms.get() >= timing.settle_timeout.as_millis() as u64);
    }

    #[test]
    fn restore_failure_still_returns_text() {
        let mut os = FakeOs::new(vec![(10, ClipboardWrite::Text("CAC"))]);
        os.restore_fails = true;
        let outcome = run(&os);
        assert_eq!(outcome.text, Ok("CAC".to_string()));
        assert_eq!(outcome.restore, RestoreDecision::RestoreFailed);
    }

    #[test]
    fn restore_is_skipped_when_counter_unreadable() {
        let os = FakeOs::new(vec![]);
        os.counter_readable.set(false);
        let decision = restore_clipboard_if_unchanged(&os, Some("old".into()), 100);
        assert_eq!(decision, RestoreDecision::SkippedCounterUnreadable);
        assert!(os.restored.borrow().is_none());
    }

    #[test]
    fn empty_original_clipboard_is_restored_as_empty() {
        let os = FakeOs::new(vec![(10, ClipboardWrite::Text("MRR"))]);
        *os.clipboard_text.borrow_mut() = None;
        let outcome = run(&os);
        assert_eq!(outcome.restore, RestoreDecision::Restored);
        assert_eq!(*os.clipboard_text.borrow(), None);
    }

    #[test]
    fn wrapped_counter_counts_as_a_change() {
        let os = FakeOs::new(vec![(10, ClipboardWrite::Text("wrap"))]);
        os.counter.set(-1);
        assert_eq!(run(&os).text, Ok("wrap".to_string()));
    }

    #[test]
    fn classify_copied_text_table() {
        assert_eq!(classify_copied_text(Some("a".into())), Ok("a".to_string()));
        assert_eq!(classify_copied_text(Some(" a ".into())), Ok(" a ".to_string()));
        assert_eq!(classify_copied_text(Some("".into())), Err(CaptureError::NothingSelected));
        assert_eq!(classify_copied_text(None), Err(CaptureError::NothingSelected));
    }

    #[test]
    fn poll_until_true_returns_true_once_condition_holds() {
        let os = FakeOs::new(vec![]);
        let mut checks = 0;
        let released = poll_until_true(&os, Duration::from_millis(100), Duration::from_millis(10), || {
            checks += 1;
            checks == 3
        });
        assert!(released);
        assert_eq!(os.now_ms.get(), 20);
    }

    #[test]
    fn poll_until_true_gives_up_after_timeout() {
        let os = FakeOs::new(vec![]);
        let released = poll_until_true(&os, Duration::from_millis(50), Duration::from_millis(10), || false);
        assert!(!released);
        assert_eq!(os.now_ms.get(), 50);
    }

    #[test]
    fn poll_until_true_checks_once_with_zero_timeout() {
        let os = FakeOs::new(vec![]);
        assert!(poll_until_true(&os, Duration::ZERO, Duration::from_millis(10), || true));
        assert!(!poll_until_true(&os, Duration::ZERO, Duration::from_millis(10), || false));
        assert_eq!(os.now_ms.get(), 0);
    }

    #[test]
    fn default_timing_uses_design_copy_timeout() {
        let timing = ClipboardGuardTiming::default();
        assert_eq!(timing.copy_timeout, Duration::from_millis(CLIPBOARD_COPY_TIMEOUT_MS));
        assert!(timing.poll_interval < timing.quiet_period);
    }
}
