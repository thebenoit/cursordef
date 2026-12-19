//! Shared contract between the capture, AI, bubble and usage-log modules.
//! Every lane depends on these types; changing one is a cross-lane decision.

use serde::{Deserialize, Serialize};

// --- Limits from the approved v1 design (docs/designs/cursordef-v1.md) ---

/// Selections longer than this many words are rejected as "too long".
pub const MAX_SELECTION_WORDS: usize = 30;
/// Context sent to the AI provider is truncated to about this many characters.
pub const MAX_CONTEXT_CHARS: usize = 500;
/// A simulated copy that does not bump the clipboard counter within this delay has failed.
pub const CLIPBOARD_COPY_TIMEOUT_MS: u64 = 300;
/// Connection timeout for the AI provider.
pub const AI_CONNECT_TIMEOUT_SECS: u64 = 5;

// --- Event names exchanged between Rust and the bubble UI ---

/// Rust -> bubble: a new lookup started (payload: `BubbleShowPayload`).
pub const EVENT_BUBBLE_SHOW: &str = "bubble://show";
/// Rust -> bubble: one streamed piece of the definition (payload: `DefinitionEventPayload`).
pub const EVENT_DEFINITION: &str = "definition://event";
/// Rust -> bubble: close the bubble (no payload).
pub const EVENT_BUBBLE_HIDE: &str = "bubble://hide";

// --- Screen geometry ---

/// Rectangle in logical pixels, used to anchor the bubble next to the selection.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

// --- Capture ---

/// What the capture pipeline produced for one shortcut press.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapturedSelection {
    /// The selected word or phrase, trimmed.
    pub term: String,
    /// Sentence around the term, `None` when it could not be captured ("sans contexte").
    pub context: Option<String>,
    /// Identifier of the app the selection came from (bundle id / exe name).
    pub source_app: String,
    /// Where the selection sits on screen, when the OS exposes it.
    pub anchor: Option<ScreenRect>,
}

/// Why a capture produced no usable term.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum CaptureError {
    /// Copy succeeded but the text was empty or whitespace: show nothing.
    #[error("nothing selected")]
    NothingSelected,
    /// Neither accessibility nor the simulated copy could read the selection.
    #[error("selection unreadable in this app")]
    Unreadable,
    /// The selection exceeds `MAX_SELECTION_WORDS`.
    #[error("selection too long")]
    SelectionTooLong,
    /// The focused field is a password field: never captured.
    #[error("password field")]
    PasswordField,
    /// The frontmost app is on the exclusion list.
    #[error("excluded app")]
    ExcludedApp,
    /// A required OS permission (Accessibility, Screen Recording) is missing.
    #[error("missing permission: {0}")]
    PermissionMissing(String),
}

/// Platform capture entry point; one implementation per OS.
pub trait SelectionCapture: Send + Sync {
    /// Captures the current selection and, when possible, its surrounding sentence.
    fn capture_selection(&self) -> Result<CapturedSelection, CaptureError>;
}

// --- AI definition ---

/// How simply the definition must be worded ("Plus simple" asks for `Simpler`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplanationLevel {
    /// The regular "comme à un enfant de cinq ans" definition.
    #[default]
    Standard,
    /// Even simpler: one or two very short sentences and an everyday example.
    Simpler,
}

/// Input for one definition lookup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefinitionRequest {
    pub term: String,
    pub context: Option<String>,
    /// ISO 639-1 language code the answer must be written in.
    pub language: String,
    /// Wording level; kept by "Réessayer" / "Régénérer" for the same lookup.
    #[serde(default)]
    pub level: ExplanationLevel,
}

/// OpenAI-compatible provider settings (the API key lives in the OS keychain, not here).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub base_url: String,
    pub model: String,
}

/// Every AI failure the bubble knows how to explain to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum AiError {
    #[error("no API key configured")]
    MissingKey,
    #[error("offline")]
    Offline,
    #[error("timeout")]
    Timeout,
    #[error("invalid API key")]
    InvalidKey,
    #[error("rate limited")]
    RateLimited,
    #[error("provider unavailable")]
    ProviderUnavailable,
    #[error("stream interrupted")]
    StreamInterrupted,
    #[error("empty response")]
    EmptyResponse,
}

/// One step of a streamed definition, forwarded to the bubble as `EVENT_DEFINITION`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum DefinitionEvent {
    /// Next piece of text to append.
    Chunk(String),
    /// Stream finished normally.
    Done,
    /// Stream failed; text already shown stays visible.
    Failed(AiError),
}

/// Payload of `EVENT_DEFINITION`: the event tagged with the lookup it belongs to, so the
/// bubble can drop stale events. "Réessayer" keeps the same `lookup_id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefinitionEventPayload {
    /// Same id as the `BubbleShowPayload` of this lookup.
    pub lookup_id: u64,
    pub event: DefinitionEvent,
}

// --- Bubble ---

/// Payload of `EVENT_BUBBLE_SHOW`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BubbleShowPayload {
    /// Lookup id, echoed back by the bubble when the user rates the answer.
    pub lookup_id: u64,
    pub term: String,
    /// False when the definition is generated without context ("sans contexte" marker).
    pub has_context: bool,
    /// Set when capture failed and the bubble must show an error instead of a definition.
    pub capture_error: Option<CaptureError>,
}

// --- Usage log ---

/// User rating of a definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    Up,
    Down,
    None,
}

/// One line of the local usage log. Never stores the term or the context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageEvent {
    /// Unix timestamp in milliseconds.
    pub timestamp_ms: u64,
    pub source_app: String,
    pub term_length: usize,
    pub had_context: bool,
    /// Time to first streamed character, `None` if nothing arrived.
    pub first_token_latency_ms: Option<u64>,
    pub rating: Rating,
    /// How long the bubble stayed open.
    pub open_duration_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn definition_payload_serializes_with_snake_case_lookup_id_and_nested_event() {
        let payload = DefinitionEventPayload {
            lookup_id: 7,
            event: DefinitionEvent::Chunk("Bonjour".into()),
        };
        let expected = json!({"lookup_id": 7, "event": {"kind": "chunk", "data": "Bonjour"}});
        assert_eq!(serde_json::to_value(&payload).unwrap(), expected);
    }

    #[test]
    fn definition_payload_serializes_done_without_data() {
        let payload = DefinitionEventPayload {
            lookup_id: 1,
            event: DefinitionEvent::Done,
        };
        let expected = json!({"lookup_id": 1, "event": {"kind": "done"}});
        assert_eq!(serde_json::to_value(&payload).unwrap(), expected);
    }

    #[test]
    fn definition_payload_serializes_failures_as_unit_variant_names() {
        let payload = DefinitionEventPayload {
            lookup_id: 2,
            event: DefinitionEvent::Failed(AiError::RateLimited),
        };
        let expected = json!({"lookup_id": 2, "event": {"kind": "failed", "data": "RateLimited"}});
        assert_eq!(serde_json::to_value(&payload).unwrap(), expected);
    }

    #[test]
    fn explanation_level_defaults_to_standard() {
        assert_eq!(ExplanationLevel::default(), ExplanationLevel::Standard);
    }

    #[test]
    fn explanation_level_serializes_as_snake_case() {
        assert_eq!(
            serde_json::to_value(ExplanationLevel::Standard).unwrap(),
            json!("standard")
        );
        assert_eq!(
            serde_json::to_value(ExplanationLevel::Simpler).unwrap(),
            json!("simpler")
        );
    }

    #[test]
    fn request_without_level_deserializes_as_standard() {
        let request: DefinitionRequest =
            serde_json::from_value(json!({"term": "churn", "context": null, "language": "fr"}))
                .unwrap();
        assert_eq!(request.level, ExplanationLevel::Standard);
    }

    #[test]
    fn rating_deserializes_from_the_strings_the_bubble_sends() {
        assert_eq!(
            serde_json::from_value::<Rating>(json!("up")).unwrap(),
            Rating::Up
        );
        assert_eq!(
            serde_json::from_value::<Rating>(json!("down")).unwrap(),
            Rating::Down
        );
        assert_eq!(
            serde_json::from_value::<Rating>(json!("none")).unwrap(),
            Rating::None
        );
    }
}
