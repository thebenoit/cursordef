//! Rust -> bubble events, always sent to the bubble window only.

use tauri::{AppHandle, Emitter, Runtime};

use crate::app::log::log_warning;
use crate::bubble_window::BUBBLE_WINDOW_LABEL;
use crate::domain::{
    BubbleShowPayload, DefinitionEvent, DefinitionEventPayload, EVENT_BUBBLE_HIDE,
    EVENT_BUBBLE_SHOW, EVENT_DEFINITION,
};

/// `bubble://show`: the bubble resets its state for this lookup.
pub fn emit_bubble_show<R: Runtime>(app: &AppHandle<R>, payload: &BubbleShowPayload) {
    let result = app.emit_to(BUBBLE_WINDOW_LABEL, EVENT_BUBBLE_SHOW, payload);
    report_emit_failure(EVENT_BUBBLE_SHOW, result);
}

/// `definition://event`, tagged with the lookup id so stale events are dropped by the bubble.
pub fn emit_definition_event<R: Runtime>(
    app: &AppHandle<R>,
    lookup_id: u64,
    event: DefinitionEvent,
) {
    let payload = DefinitionEventPayload { lookup_id, event };
    let result = app.emit_to(BUBBLE_WINDOW_LABEL, EVENT_DEFINITION, &payload);
    report_emit_failure(EVENT_DEFINITION, result);
}

/// `bubble://hide`: the bubble drops its state.
pub fn emit_bubble_hide<R: Runtime>(app: &AppHandle<R>) {
    let result = app.emit_to(BUBBLE_WINDOW_LABEL, EVENT_BUBBLE_HIDE, ());
    report_emit_failure(EVENT_BUBBLE_HIDE, result);
}

/// Logs a failed emit; the lookup goes on (the bubble simply misses this event).
fn report_emit_failure(event_name: &str, result: tauri::Result<()>) {
    if let Err(error) = result {
        log_warning(&format!(
            "envoi de l'événement {event_name} impossible ({error})"
        ));
    }
}
