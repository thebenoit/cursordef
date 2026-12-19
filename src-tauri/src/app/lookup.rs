//! Lookup orchestration: shortcut press -> capture -> bubble -> streamed definition,
//! plus closing (Escape, click outside, ✕, new press), "Réessayer" and "Plus simple".

use std::sync::Arc;
use std::time::Instant;

use tauri::{AppHandle, Manager, Runtime};
use tokio_util::sync::CancellationToken;

use crate::app::bubble_events::{emit_bubble_hide, emit_bubble_show};
use crate::app::clock::unix_now_ms;
use crate::app::definition_stream::stream_definition_to_bubble;
use crate::app::log::log_warning;
use crate::app::lookup_plan::{
    is_silent_capture_error, prepare_definition, show_payload_for_capture_error,
    show_payload_for_definition,
};
use crate::app::lookup_registry::{ActiveLookup, RetryTicket};
use crate::app::state::AppState;
use crate::app::usage_record::{LookupTiming, LookupUsage};
use crate::domain::{BubbleShowPayload, CaptureError, CapturedSelection, ScreenRect};
use crate::triggers::bubble_dismissal::{
    BubbleDismissalStatus, hide_bubble_and_disarm_dismissal, show_bubble_with_dismissal,
};

/// Identity and timing of one shortcut press.
struct LookupStart {
    lookup_id: u64,
    cancel: CancellationToken,
    pressed_at: Instant,
    timestamp_ms: u64,
}

// --- Shortcut press ---

/// Lookup shortcut handler (event-loop thread): replaces any previous lookup, then runs
/// the capture and the stream in the background.
pub fn on_lookup_shortcut<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    // Paused from the tray: the press does nothing at all.
    if state.is_paused() {
        return;
    }
    let pressed_at = Instant::now();
    let timestamp_ms = unix_now_ms();
    let (lookup_id, cancel, previous) = state.lookups.begin_lookup();
    // A new press closes the previous bubble (and logs it) before capturing.
    if let Some(previous) = previous {
        close_lookup(app, previous);
    }
    let start = LookupStart {
        lookup_id,
        cancel,
        pressed_at,
        timestamp_ms,
    };
    tauri::async_runtime::spawn(run_lookup(app.clone(), start));
}

/// Captures the selection, then shows either the capture error or the definition.
async fn run_lookup<R: Runtime>(app: AppHandle<R>, start: LookupStart) {
    // Remote kill switch: skip capture and AI calls when enabled.
    if let Some(message) = app
        .state::<AppState>()
        .feature_flags
        .snapshot()
        .active_kill_switch_message()
    {
        log_warning(&format!("lookup ignoré (kill switch actif) : {message}"));
        app.state::<AppState>()
            .lookups
            .take_active(Some(start.lookup_id));
        return;
    }
    let Some(capture_result) = capture_selection_off_thread(&app, start.cancel.clone()).await
    else {
        return;
    };
    // A newer press, Escape or pause during the ~1 s capture makes this result stale.
    if start.cancel.is_cancelled() {
        return;
    }
    match capture_result {
        Err(error) => show_capture_error(&app, start.lookup_id, error).await,
        Ok(selection) => start_definition(&app, start, selection).await,
    }
}

/// Runs the blocking capture on a worker thread; `None` when cancelled before it started.
async fn capture_selection_off_thread<R: Runtime>(
    app: &AppHandle<R>,
    cancel: CancellationToken,
) -> Option<Result<CapturedSelection, CaptureError>> {
    let state = app.state::<AppState>();
    let capture = Arc::clone(&state.capture);
    let capture_lock = Arc::clone(&state.capture_lock);
    let joined = tauri::async_runtime::spawn_blocking(move || {
        // One simulated copy at a time; a press superseded while waiting is skipped.
        let _capture_guard = capture_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (!cancel.is_cancelled()).then(|| capture.capture_selection())
    })
    .await;
    joined.unwrap_or_else(|error| {
        log_warning(&format!("la capture de la sélection a échoué ({error})"));
        Some(Err(CaptureError::Unreadable))
    })
}

// --- Capture failure ---

/// Silent errors end the lookup; the others are explained in the bubble.
async fn show_capture_error<R: Runtime>(app: &AppHandle<R>, lookup_id: u64, error: CaptureError) {
    if is_silent_capture_error(&error) {
        app.state::<AppState>().lookups.take_active(Some(lookup_id));
        return;
    }
    let payload = show_payload_for_capture_error(lookup_id, error);
    // No selection rectangle is known: the bubble opens next to the cursor.
    show_bubble_off_thread(app, payload, None).await;
}

// --- Definition ---

/// Registers the usage measurements, shows the bubble, then streams the definition.
async fn start_definition<R: Runtime>(
    app: &AppHandle<R>,
    start: LookupStart,
    selection: CapturedSelection,
) {
    let prepared = prepare_definition(&selection);
    let timing = LookupTiming {
        timestamp_ms: start.timestamp_ms,
        pressed_at: start.pressed_at,
        opened_at: Instant::now(),
    };
    let usage = LookupUsage::start(&selection, prepared.has_context, timing);
    // Attach before showing, so a dismissal during the show already logs this lookup.
    let state = app.state::<AppState>();
    if !state
        .lookups
        .attach_definition(start.lookup_id, prepared.request.clone(), usage)
    {
        return;
    }
    let payload = show_payload_for_definition(start.lookup_id, &prepared);
    if !show_bubble_off_thread(app, payload, selection.anchor).await {
        return;
    }
    stream_definition_to_bubble(app.clone(), start.lookup_id, prepared.request, start.cancel).await;
}

// --- Showing the bubble ---

/// Shows the bubble on a blocking thread (window calls wait for the main thread).
/// Returns false, and drops the lookup, when the bubble could not be shown.
async fn show_bubble_off_thread<R: Runtime>(
    app: &AppHandle<R>,
    payload: BubbleShowPayload,
    anchor: Option<ScreenRect>,
) -> bool {
    let lookup_id = payload.lookup_id;
    let app_for_thread = app.clone();
    let shown = tauri::async_runtime::spawn_blocking(move || {
        show_bubble_for_lookup(&app_for_thread, &payload, anchor)
    })
    .await
    .unwrap_or(false);
    let state = app.state::<AppState>();
    if !shown {
        state.lookups.take_active(Some(lookup_id));
        return false;
    }
    // Replaced or closed while the window was appearing: do not leave an orphan bubble.
    if !state.lookups.is_current(lookup_id) {
        hide_bubble_ui(app);
        return false;
    }
    true
}

/// Sends the show payload first (so no stale text flashes), then shows the window and arms
/// Escape / click-outside to close this lookup only.
fn show_bubble_for_lookup<R: Runtime>(
    app: &AppHandle<R>,
    payload: &BubbleShowPayload,
    anchor: Option<ScreenRect>,
) -> bool {
    let lookup_id = payload.lookup_id;
    emit_bubble_show(app, payload);
    let on_dismiss =
        move |app_handle: &AppHandle<R>| close_active_lookup(app_handle, Some(lookup_id));
    match show_bubble_with_dismissal(app, anchor, on_dismiss) {
        Ok(status) => {
            report_partial_dismissal(&status);
            true
        }
        Err(error) => {
            log_warning(&format!("impossible d'afficher la bulle : {error}"));
            false
        }
    }
}

/// Logs which closing path is unavailable (the bubble still works with the others).
fn report_partial_dismissal(status: &BubbleDismissalStatus) {
    if let Some(error) = &status.escape_error {
        log_warning(&format!("Échap ne fermera pas la bulle : {error}"));
    }
    if let Some(error) = &status.click_outside_error {
        log_warning(&format!(
            "un clic à l'extérieur ne fermera pas la bulle : {error}"
        ));
    }
}

// --- Closing ---

/// Closes the lookup on screen. With `Some(id)`, a stale request for an older lookup is ignored;
/// with `None` (✕ button, pause, quit), the bubble is hidden whatever it shows.
pub fn close_active_lookup<R: Runtime>(app: &AppHandle<R>, expected_id: Option<u64>) {
    let taken = app.state::<AppState>().lookups.take_active(expected_id);
    match taken {
        Some(lookup) => close_lookup(app, lookup),
        None if expected_id.is_none() => hide_bubble_ui(app),
        None => {}
    }
}

/// Hides the bubble and logs the lookup (it was already cancelled by the registry).
fn close_lookup<R: Runtime>(app: &AppHandle<R>, lookup: ActiveLookup) {
    hide_bubble_ui(app);
    record_lookup_usage(app, lookup);
}

/// Hides the window, releases Escape and tells the bubble to drop its state.
fn hide_bubble_ui<R: Runtime>(app: &AppHandle<R>) {
    if let Err(error) = hide_bubble_and_disarm_dismissal(app) {
        log_warning(&format!("fermeture de la bulle incomplète : {error}"));
    }
    emit_bubble_hide(app);
}

/// Appends the usage line of a shown definition (capture errors are not logged).
fn record_lookup_usage<R: Runtime>(app: &AppHandle<R>, lookup: ActiveLookup) {
    let Some(usage) = lookup.usage else {
        return;
    };
    let event = usage.into_usage_event(Instant::now());
    if let Err(error) = app.state::<AppState>().usage_log.append(&event) {
        log_warning(&error.to_string());
    }
}

// --- Retry ---

/// "Réessayer" / "Régénérer": streams the same request again under the same lookup id.
pub fn retry_lookup<R: Runtime>(app: &AppHandle<R>, lookup_id: u64) -> Result<(), String> {
    let ticket = app
        .state::<AppState>()
        .lookups
        .restart_for_retry(lookup_id, Instant::now())
        .map_err(|error| error.to_string())?;
    spawn_restarted_stream(app, lookup_id, ticket);
    Ok(())
}

/// "Plus simple": streams the same request again at the simpler level (same lookup id).
/// A new press or a close still cancels it, like any attempt of this lookup.
pub fn explain_simpler<R: Runtime>(app: &AppHandle<R>, lookup_id: u64) -> Result<(), String> {
    let ticket = app
        .state::<AppState>()
        .lookups
        .restart_for_simpler(lookup_id, Instant::now())
        .map_err(|error| error.to_string())?;
    spawn_restarted_stream(app, lookup_id, ticket);
    Ok(())
}

/// Streams a restarted attempt in the background, under its fresh cancellation token.
fn spawn_restarted_stream<R: Runtime>(app: &AppHandle<R>, lookup_id: u64, ticket: RetryTicket) {
    tauri::async_runtime::spawn(stream_definition_to_bubble(
        app.clone(),
        lookup_id,
        ticket.request,
        ticket.cancel,
    ));
}
