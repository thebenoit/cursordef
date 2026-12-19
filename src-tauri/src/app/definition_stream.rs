//! Streams one definition attempt to the bubble: loads the key, runs the client,
//! records the first-token latency and forwards every event tagged with the lookup id.

use std::time::Instant;

use tauri::{AppHandle, Manager, Runtime};
use tokio_util::sync::CancellationToken;

use crate::app::bubble_events::emit_definition_event;
use crate::app::log::log_warning;
use crate::app::state::AppState;
use crate::domain::{DefinitionEvent, DefinitionRequest};
use crate::secrets::load_api_key;

/// Runs one attempt; ends silently when `cancel` fires (new press, close, retry).
pub async fn stream_definition_to_bubble<R: Runtime>(
    app: AppHandle<R>,
    lookup_id: u64,
    request: DefinitionRequest,
    cancel: CancellationToken,
) {
    let api_key = load_api_key_off_thread().await;
    // Clone the client so no state borrow is held across the stream.
    let client = match &app.state::<AppState>().definition_client {
        Ok(client) => client.clone(),
        Err(error) => {
            return emit_definition_event(&app, lookup_id, DefinitionEvent::Failed(error.clone()));
        }
    };
    client
        .stream_definition(&request, api_key.as_deref(), &cancel, |event| {
            forward_definition_event(&app, lookup_id, event)
        })
        .await;
}

/// Records the latency on the first visible text, then sends the event to the bubble.
fn forward_definition_event<R: Runtime>(
    app: &AppHandle<R>,
    lookup_id: u64,
    event: DefinitionEvent,
) {
    if is_visible_chunk(&event) {
        app.state::<AppState>()
            .lookups
            .record_first_token(lookup_id, Instant::now());
    }
    emit_definition_event(app, lookup_id, event);
}

/// True for a chunk that adds visible text (whitespace-only chunks do not count as "first word").
fn is_visible_chunk(event: &DefinitionEvent) -> bool {
    matches!(event, DefinitionEvent::Chunk(text) if !text.trim().is_empty())
}

/// Reads the key from the keychain on a blocking thread; any failure means "no key"
/// (the client then reports `MissingKey`, whose bubble action opens the settings).
async fn load_api_key_off_thread() -> Option<String> {
    match tauri::async_runtime::spawn_blocking(load_api_key).await {
        Ok(Ok(key)) => key,
        Ok(Err(error)) => {
            log_warning(&format!("lecture de la clé API impossible : {error}"));
            None
        }
        Err(error) => {
            log_warning(&format!("lecture de la clé API interrompue ({error})"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::AiError;

    #[test]
    fn text_chunks_count_as_the_first_word() {
        assert!(is_visible_chunk(&DefinitionEvent::Chunk("Le".into())));
    }

    #[test]
    fn whitespace_chunks_do_not_count_as_the_first_word() {
        assert!(!is_visible_chunk(&DefinitionEvent::Chunk(" \n".into())));
        assert!(!is_visible_chunk(&DefinitionEvent::Chunk(String::new())));
    }

    #[test]
    fn terminal_events_are_not_chunks() {
        assert!(!is_visible_chunk(&DefinitionEvent::Done));
        assert!(!is_visible_chunk(&DefinitionEvent::Failed(
            AiError::Timeout
        )));
    }
}
