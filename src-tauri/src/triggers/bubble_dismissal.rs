//! Ties the two dismissal paths (global Escape, click outside) to the bubble's visibility,
//! so neither ever stays active while the bubble is hidden.

use std::sync::Arc;

use tauri::{AppHandle, Runtime};

use crate::bubble_window::{self, BubbleWindowError};
use crate::domain::ScreenRect;
use crate::triggers::hotkey::{register_escape_while_bubble_visible, unregister_escape};
use crate::triggers::shortcut_error::ShortcutError;

/// Which dismissal paths are active after the bubble was shown.
/// A failed path only disables that way of closing the bubble; it never blocks the lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BubbleDismissalStatus {
    /// Set when Escape could not be captured (e.g. owned by another app).
    pub escape_error: Option<ShortcutError>,
    /// Set when the global mouse monitor could not be installed.
    pub click_outside_error: Option<BubbleWindowError>,
}

impl BubbleDismissalStatus {
    /// True when both Escape and click-outside will dismiss the bubble.
    pub fn is_fully_armed(&self) -> bool {
        self.escape_error.is_none() && self.click_outside_error.is_none()
    }
}

/// Why hiding the bubble (or releasing Escape) failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BubbleDismissalError {
    /// The bubble window could not be hidden.
    #[error(transparent)]
    Hide(#[from] BubbleWindowError),
    /// The bubble is hidden but Escape is still held by this app.
    #[error(transparent)]
    ReleaseEscape(#[from] ShortcutError),
}

/// Shared handler run by Escape and by a click outside the bubble.
type DismissHandler<R> = Arc<dyn Fn(&AppHandle<R>) + Send + Sync + 'static>;

/// Shows the bubble, then arms Escape and click-outside; both call `on_dismiss`.
///
/// Fails only when the bubble itself cannot be shown (nothing is armed in that case).
/// Calling it again while visible re-arms both paths with the new handler.
pub fn show_bubble_with_dismissal<R, F>(
    app: &AppHandle<R>,
    anchor: Option<ScreenRect>,
    on_dismiss: F,
) -> Result<BubbleDismissalStatus, BubbleWindowError>
where
    R: Runtime,
    F: Fn(&AppHandle<R>) + Send + Sync + 'static,
{
    bubble_window::show_bubble_at(app, anchor)?;
    let on_dismiss: DismissHandler<R> = Arc::new(on_dismiss);
    let escape_result = arm_escape_dismissal(app, Arc::clone(&on_dismiss));
    let click_result = arm_click_outside_dismissal(app, on_dismiss);
    Ok(dismissal_status_from_results(escape_result, click_result))
}

/// Hides the bubble and releases Escape (the click-outside monitor stops with the bubble).
///
/// Escape is released even when hiding fails, so the user's apps get the key back.
pub fn hide_bubble_and_disarm_dismissal<R: Runtime>(app: &AppHandle<R>) -> Result<(), BubbleDismissalError> {
    let hide_result = bubble_window::hide_bubble(app);
    let escape_result = unregister_escape(app);
    combine_hide_results(hide_result, escape_result)
}

/// Registers Escape globally so a press runs the dismiss handler.
fn arm_escape_dismissal<R: Runtime>(app: &AppHandle<R>, on_dismiss: DismissHandler<R>) -> Result<(), ShortcutError> {
    register_escape_while_bubble_visible(app, move |app_handle: &AppHandle<R>| on_dismiss(app_handle))
}

/// Starts the global mouse monitor; the callback has no app handle, so capture a clone.
fn arm_click_outside_dismissal<R: Runtime>(
    app: &AppHandle<R>,
    on_dismiss: DismissHandler<R>,
) -> Result<(), BubbleWindowError> {
    let app_for_callback = app.clone();
    bubble_window::start_click_outside_monitor(app, move || on_dismiss(&app_for_callback))
}

/// Turns the two arming results into a status (pure, so it is unit-tested).
pub fn dismissal_status_from_results(
    escape_result: Result<(), ShortcutError>,
    click_outside_result: Result<(), BubbleWindowError>,
) -> BubbleDismissalStatus {
    BubbleDismissalStatus {
        escape_error: escape_result.err(),
        click_outside_error: click_outside_result.err(),
    }
}

/// Merges the hide and Escape-release results; a hide failure is reported first.
pub fn combine_hide_results(
    hide_result: Result<(), BubbleWindowError>,
    escape_result: Result<(), ShortcutError>,
) -> Result<(), BubbleDismissalError> {
    // A still-visible bubble matters more to the user than a key that stays captured.
    hide_result?;
    escape_result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A conflict error as the plugin would report it for Escape.
    fn escape_taken() -> ShortcutError {
        ShortcutError::AlreadyTaken { shortcut: "Escape".into(), label: "Esc".into() }
    }

    /// A click-monitor failure as the platform layer would report it.
    fn monitor_refused() -> BubbleWindowError {
        BubbleWindowError::ClickMonitorUnavailable("refused".into())
    }

    #[test]
    fn both_paths_armed_gives_a_fully_armed_status() {
        let status = dismissal_status_from_results(Ok(()), Ok(()));
        assert!(status.is_fully_armed());
        assert_eq!(status.escape_error, None);
        assert_eq!(status.click_outside_error, None);
    }

    #[test]
    fn escape_failure_only_disables_escape() {
        let status = dismissal_status_from_results(Err(escape_taken()), Ok(()));
        assert!(!status.is_fully_armed());
        assert_eq!(status.escape_error, Some(escape_taken()));
        assert_eq!(status.click_outside_error, None);
    }

    #[test]
    fn click_monitor_failure_only_disables_click_outside() {
        let status = dismissal_status_from_results(Ok(()), Err(monitor_refused()));
        assert!(!status.is_fully_armed());
        assert_eq!(status.escape_error, None);
        assert_eq!(status.click_outside_error, Some(monitor_refused()));
    }

    #[test]
    fn both_failures_are_both_reported() {
        let status = dismissal_status_from_results(Err(escape_taken()), Err(monitor_refused()));
        assert_eq!(status.escape_error, Some(escape_taken()));
        assert_eq!(status.click_outside_error, Some(monitor_refused()));
    }

    #[test]
    fn hide_and_release_succeeding_is_ok() {
        assert_eq!(combine_hide_results(Ok(()), Ok(())), Ok(()));
    }

    #[test]
    fn hide_failure_is_reported() {
        let result = combine_hide_results(Err(BubbleWindowError::NoMonitor), Ok(()));
        assert_eq!(result, Err(BubbleDismissalError::Hide(BubbleWindowError::NoMonitor)));
    }

    #[test]
    fn escape_release_failure_is_reported_when_hide_succeeds() {
        let result = combine_hide_results(Ok(()), Err(escape_taken()));
        assert_eq!(result, Err(BubbleDismissalError::ReleaseEscape(escape_taken())));
    }

    #[test]
    fn hide_failure_takes_priority_over_escape_failure() {
        let result = combine_hide_results(Err(BubbleWindowError::NotPrepared), Err(escape_taken()));
        assert_eq!(result, Err(BubbleDismissalError::Hide(BubbleWindowError::NotPrepared)));
    }

    #[test]
    fn dismissal_errors_keep_the_underlying_message() {
        let error = BubbleDismissalError::ReleaseEscape(escape_taken());
        assert_eq!(error.to_string(), escape_taken().to_string());
    }
}
