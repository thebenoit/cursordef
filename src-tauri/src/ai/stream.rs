//! Pure state machine turning raw stream bytes into `DefinitionEvent`s.
//! The network client only forwards bytes and end/failure signals; every
//! decision (chunk, done, which error) is made here so it can be unit-tested.

use serde_json::Value;

use super::error_mapping::{
    TransportFailure, map_mid_stream_transport_failure, map_provider_error_object,
    map_stream_end_without_done,
};
use super::sse::SseParser;
use crate::domain::{AiError, DefinitionEvent};

/// Data payload that marks the normal end of an OpenAI-compatible stream.
const DONE_MARKER: &str = "[DONE]";

/// Meaning of one SSE `data` payload.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamPayload {
    /// `[DONE]` marker.
    Done,
    /// Non-empty `choices[0].delta.content`.
    Content(String),
    /// JSON `{"error": ...}` object sent inside the stream.
    ProviderError(AiError),
    /// Nothing to show: role-only delta, null/absent content, reasoning, usage, malformed JSON.
    Nothing,
}

/// Classifies one SSE `data` payload.
pub fn interpret_event_data(data: &str) -> StreamPayload {
    if data.trim() == DONE_MARKER {
        return StreamPayload::Done;
    }
    // Malformed JSON is skipped: one bad frame must not kill an otherwise good stream.
    let Ok(json) = serde_json::from_str::<Value>(data) else {
        return StreamPayload::Nothing;
    };
    if let Some(error) = json.get("error").filter(|error| !error.is_null()) {
        return StreamPayload::ProviderError(map_provider_error_object(error));
    }
    match first_choice_delta_content(&json) {
        Some(content) if !content.is_empty() => StreamPayload::Content(content.to_string()),
        _ => StreamPayload::Nothing,
    }
}

/// Reads `choices[0].delta.content` as a string, if present.
fn first_choice_delta_content(json: &Value) -> Option<&str> {
    json.get("choices")?.get(0)?.get("delta")?.get("content")?.as_str()
}

/// Tracks one streamed definition and decides which events reach the bubble.
#[derive(Debug, Default)]
pub struct DefinitionStreamTracker {
    /// Byte-level SSE parser.
    parser: SseParser,
    /// At least one chunk contained a non-whitespace character.
    has_visible_text: bool,
    /// A terminal event (`Done` / `Failed`) was produced; later input is ignored.
    finished: bool,
}

impl DefinitionStreamTracker {
    /// Creates a tracker for a new stream.
    pub fn new() -> Self {
        Self::default()
    }

    /// True once `Done` or `Failed` was produced.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// True once visible (non-whitespace) text was emitted.
    pub fn has_visible_text(&self) -> bool {
        self.has_visible_text
    }

    /// Feeds one network read; returns the events to forward, in order.
    pub fn accept_bytes(&mut self, bytes: &[u8]) -> Vec<DefinitionEvent> {
        if self.finished {
            return Vec::new();
        }
        match self.parser.push_bytes(bytes) {
            Ok(payloads) => self.apply_payloads(payloads),
            // An absurdly large frame means a broken provider response.
            Err(_) => {
                let error = self.oversized_frame_error();
                vec![self.finish_with_error(error)]
            }
        }
    }

    /// Called when the byte stream ends: flushes the parser, then closes the stream.
    pub fn accept_end_of_stream(&mut self) -> Vec<DefinitionEvent> {
        if self.finished {
            return Vec::new();
        }
        let last_payload: Vec<String> = self.parser.finish().into_iter().collect();
        let mut events = self.apply_payloads(last_payload);
        if !self.finished {
            let error = map_stream_end_without_done(self.has_visible_text);
            events.push(self.finish_with_error(error));
        }
        events
    }

    /// Called when reading the body fails; returns the terminal event, if not already finished.
    pub fn accept_transport_failure(&mut self, failure: TransportFailure) -> Option<DefinitionEvent> {
        if self.finished {
            return None;
        }
        let error = map_mid_stream_transport_failure(failure, self.has_visible_text);
        Some(self.finish_with_error(error))
    }

    /// Applies payloads in order, stopping at the first terminal one.
    fn apply_payloads(&mut self, payloads: Vec<String>) -> Vec<DefinitionEvent> {
        let mut events = Vec::new();
        for payload in payloads {
            if let Some(event) = self.apply_payload(interpret_event_data(&payload)) {
                events.push(event);
            }
            if self.finished {
                break;
            }
        }
        events
    }

    /// Turns one interpreted payload into at most one event, updating the state.
    fn apply_payload(&mut self, payload: StreamPayload) -> Option<DefinitionEvent> {
        match payload {
            StreamPayload::Content(text) => Some(self.record_chunk(text)),
            StreamPayload::Done => Some(self.finish_on_done_marker()),
            StreamPayload::ProviderError(error) => Some(self.finish_with_error(error)),
            StreamPayload::Nothing => None,
        }
    }

    /// Records a text chunk (whitespace-only chunks are forwarded: they separate words).
    fn record_chunk(&mut self, text: String) -> DefinitionEvent {
        if text.chars().any(|character| !character.is_whitespace()) {
            self.has_visible_text = true;
        }
        DefinitionEvent::Chunk(text)
    }

    /// `[DONE]` closes normally only if something visible was written.
    fn finish_on_done_marker(&mut self) -> DefinitionEvent {
        self.finished = true;
        if self.has_visible_text {
            DefinitionEvent::Done
        } else {
            DefinitionEvent::Failed(AiError::EmptyResponse)
        }
    }

    /// Marks the stream finished with a failure.
    fn finish_with_error(&mut self, error: AiError) -> DefinitionEvent {
        self.finished = true;
        DefinitionEvent::Failed(error)
    }

    /// Error for an oversized frame: keep visible text as "interrupted".
    fn oversized_frame_error(&self) -> AiError {
        if self.has_visible_text {
            AiError::StreamInterrupted
        } else {
            AiError::ProviderUnavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::sse::MAX_SSE_EVENT_BYTES;

    /// Builds one SSE frame carrying a content delta (JSON-escaped).
    fn content_frame(text: &str) -> String {
        let json = serde_json::json!({"choices": [{"index": 0, "delta": {"content": text}}]});
        format!("data: {json}\n\n")
    }

    /// Runs a whole stream (reads, then normal end) through a fresh tracker.
    fn run_stream(reads: &[&str]) -> Vec<DefinitionEvent> {
        let mut tracker = DefinitionStreamTracker::new();
        let mut events = Vec::new();
        for read in reads {
            events.extend(tracker.accept_bytes(read.as_bytes()));
        }
        events.extend(tracker.accept_end_of_stream());
        events
    }

    /// Shorthand for a chunk event.
    fn chunk(text: &str) -> DefinitionEvent {
        DefinitionEvent::Chunk(text.to_string())
    }

    // --- interpret_event_data ---

    #[test]
    fn interpret_done_marker() {
        assert_eq!(interpret_event_data("[DONE]"), StreamPayload::Done);
        assert_eq!(interpret_event_data("  [DONE] "), StreamPayload::Done);
    }

    #[test]
    fn interpret_content_delta() {
        let data = r#"{"choices":[{"delta":{"content":"Bonjour"}}]}"#;
        assert_eq!(interpret_event_data(data), StreamPayload::Content("Bonjour".into()));
    }

    #[test]
    fn interpret_content_with_quotes_newlines_and_unicode() {
        let data = r#"{"choices":[{"delta":{"content":"« churn » \"x\"\nété"}}]}"#;
        assert_eq!(
            interpret_event_data(data),
            StreamPayload::Content("« churn » \"x\"\nété".into())
        );
    }

    #[test]
    fn interpret_null_absent_or_empty_content_as_nothing() {
        let cases = [
            r#"{"choices":[{"delta":{"content":null}}]}"#,
            r#"{"choices":[{"delta":{"role":"assistant"}}]}"#,
            r#"{"choices":[{"delta":{"content":""}}]}"#,
            r#"{"choices":[{"delta":{}}]}"#,
            r#"{"choices":[{"delta":{"content":null,"reasoning_content":"thinking"}}]}"#,
            r#"{"choices":[{"delta":{"content":42}}]}"#,
            r#"{"choices":[{"finish_reason":"stop"}]}"#,
            r#"{"choices":[]}"#,
            r#"{"choices":null}"#,
            r#"{"usage":{"total_tokens":10},"choices":[]}"#,
            r#"{}"#,
            r#"[]"#,
            r#""text""#,
        ];
        for data in cases {
            assert_eq!(interpret_event_data(data), StreamPayload::Nothing, "{data}");
        }
    }

    #[test]
    fn interpret_malformed_json_as_nothing() {
        for data in ["{not json", "", "   ", "data", "{\"choices\":[{"] {
            assert_eq!(interpret_event_data(data), StreamPayload::Nothing, "{data:?}");
        }
    }

    #[test]
    fn interpret_error_objects() {
        let rate = r#"{"error":{"message":"slow down","type":"rate_limit_error","code":429}}"#;
        assert_eq!(interpret_event_data(rate), StreamPayload::ProviderError(AiError::RateLimited));
        let auth = r#"{"error":{"message":"bad key","type":"authentication_error"}}"#;
        assert_eq!(interpret_event_data(auth), StreamPayload::ProviderError(AiError::InvalidKey));
        let bare = r#"{"error":"boom"}"#;
        assert_eq!(
            interpret_event_data(bare),
            StreamPayload::ProviderError(AiError::ProviderUnavailable)
        );
    }

    #[test]
    fn interpret_null_error_field_is_not_an_error() {
        let data = r#"{"error":null,"choices":[{"delta":{"content":"ok"}}]}"#;
        assert_eq!(interpret_event_data(data), StreamPayload::Content("ok".into()));
    }

    #[test]
    fn interpret_uses_only_first_choice() {
        let data = r#"{"choices":[{"delta":{"content":null}},{"delta":{"content":"second"}}]}"#;
        assert_eq!(interpret_event_data(data), StreamPayload::Nothing);
    }

    // --- DefinitionStreamTracker: whole streams ---

    #[test]
    fn normal_stream_emits_chunks_then_done() {
        let events = run_stream(&[&content_frame("Le churn"), &content_frame(" est"), "data: [DONE]\n\n"]);
        assert_eq!(events, vec![chunk("Le churn"), chunk(" est"), DefinitionEvent::Done]);
    }

    #[test]
    fn stream_split_across_reads_mid_json() {
        let full = format!("{}data: [DONE]\n\n", content_frame("Bonjour"));
        let (first, second) = full.split_at(17);
        assert_eq!(run_stream(&[first, second]), vec![chunk("Bonjour"), DefinitionEvent::Done]);
    }

    #[test]
    fn stream_split_byte_by_byte() {
        let full = format!("{}{}data: [DONE]\n\n", content_frame("é"), content_frame("t"));
        let mut tracker = DefinitionStreamTracker::new();
        let mut events = Vec::new();
        for byte in full.as_bytes() {
            events.extend(tracker.accept_bytes(std::slice::from_ref(byte)));
        }
        events.extend(tracker.accept_end_of_stream());
        assert_eq!(events, vec![chunk("é"), chunk("t"), DefinitionEvent::Done]);
    }

    #[test]
    fn many_events_in_one_read() {
        let read = format!("{}{}data: [DONE]\n\n", content_frame("a"), content_frame("b"));
        assert_eq!(run_stream(&[&read]), vec![chunk("a"), chunk("b"), DefinitionEvent::Done]);
    }

    #[test]
    fn role_only_and_null_deltas_are_skipped() {
        let role = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":null}}]}\n\n";
        let events = run_stream(&[role, &content_frame("x"), "data: [DONE]\n\n"]);
        assert_eq!(events, vec![chunk("x"), DefinitionEvent::Done]);
    }

    #[test]
    fn keep_alive_comments_are_skipped() {
        let events = run_stream(&[": keep-alive\n\n", &content_frame("x"), ": keep-alive\n\n", "data: [DONE]\n\n"]);
        assert_eq!(events, vec![chunk("x"), DefinitionEvent::Done]);
    }

    #[test]
    fn crlf_stream_is_supported() {
        let frame = content_frame("x").replace('\n', "\r\n");
        let events = run_stream(&[&frame, "data: [DONE]\r\n\r\n"]);
        assert_eq!(events, vec![chunk("x"), DefinitionEvent::Done]);
    }

    #[test]
    fn done_without_any_text_is_empty_response() {
        assert_eq!(run_stream(&["data: [DONE]\n\n"]), vec![DefinitionEvent::Failed(AiError::EmptyResponse)]);
    }

    #[test]
    fn done_after_whitespace_only_chunks_is_empty_response() {
        let events = run_stream(&[&content_frame("  "), &content_frame("\n"), "data: [DONE]\n\n"]);
        assert_eq!(
            events,
            vec![chunk("  "), chunk("\n"), DefinitionEvent::Failed(AiError::EmptyResponse)]
        );
    }

    #[test]
    fn end_without_done_after_text_is_interrupted() {
        let events = run_stream(&[&content_frame("Le churn")]);
        assert_eq!(events, vec![chunk("Le churn"), DefinitionEvent::Failed(AiError::StreamInterrupted)]);
    }

    #[test]
    fn end_without_done_and_without_text_is_empty_response() {
        assert_eq!(run_stream(&[]), vec![DefinitionEvent::Failed(AiError::EmptyResponse)]);
        assert_eq!(run_stream(&[": keep-alive\n\n"]), vec![DefinitionEvent::Failed(AiError::EmptyResponse)]);
    }

    #[test]
    fn done_without_trailing_newline_is_flushed_at_end() {
        let events = run_stream(&[&content_frame("x"), "data: [DONE]"]);
        assert_eq!(events, vec![chunk("x"), DefinitionEvent::Done]);
    }

    #[test]
    fn error_mid_stream_keeps_previous_chunks() {
        let error = "data: {\"error\":{\"message\":\"overloaded\",\"code\":503}}\n\n";
        let events = run_stream(&[&content_frame("Le"), error, &content_frame("ignored")]);
        assert_eq!(events, vec![chunk("Le"), DefinitionEvent::Failed(AiError::ProviderUnavailable)]);
    }

    #[test]
    fn error_before_any_text() {
        let error = "data: {\"error\":{\"type\":\"rate_limit_error\"}}\n\n";
        assert_eq!(run_stream(&[error]), vec![DefinitionEvent::Failed(AiError::RateLimited)]);
    }

    #[test]
    fn events_after_done_in_same_read_are_ignored() {
        let read = format!("{}data: [DONE]\n\n{}", content_frame("a"), content_frame("late"));
        assert_eq!(run_stream(&[&read]), vec![chunk("a"), DefinitionEvent::Done]);
    }

    #[test]
    fn reads_after_finish_are_ignored() {
        let mut tracker = DefinitionStreamTracker::new();
        let _ = tracker.accept_bytes(b"data: [DONE]\n\n");
        assert!(tracker.is_finished());
        assert_eq!(tracker.accept_bytes(content_frame("late").as_bytes()), vec![]);
        assert_eq!(tracker.accept_end_of_stream(), vec![]);
        assert_eq!(tracker.accept_transport_failure(TransportFailure::Other), None);
    }

    #[test]
    fn malformed_frame_is_skipped() {
        let events = run_stream(&["data: {oops\n\n", &content_frame("x"), "data: [DONE]\n\n"]);
        assert_eq!(events, vec![chunk("x"), DefinitionEvent::Done]);
    }

    #[test]
    fn transport_failure_before_text_keeps_transport_meaning() {
        let mut tracker = DefinitionStreamTracker::new();
        assert_eq!(
            tracker.accept_transport_failure(TransportFailure::Timeout),
            Some(DefinitionEvent::Failed(AiError::Timeout))
        );
        assert!(tracker.is_finished());
    }

    #[test]
    fn transport_failure_after_text_is_interrupted() {
        let mut tracker = DefinitionStreamTracker::new();
        let _ = tracker.accept_bytes(content_frame("Le").as_bytes());
        assert!(tracker.has_visible_text());
        assert_eq!(
            tracker.accept_transport_failure(TransportFailure::Connect),
            Some(DefinitionEvent::Failed(AiError::StreamInterrupted))
        );
    }

    #[test]
    fn oversized_frame_before_text_is_provider_unavailable() {
        let mut tracker = DefinitionStreamTracker::new();
        let huge = vec![b'x'; MAX_SSE_EVENT_BYTES + 1];
        assert_eq!(tracker.accept_bytes(&huge), vec![DefinitionEvent::Failed(AiError::ProviderUnavailable)]);
        assert!(tracker.is_finished());
    }

    #[test]
    fn oversized_frame_after_text_is_interrupted() {
        let mut tracker = DefinitionStreamTracker::new();
        let _ = tracker.accept_bytes(content_frame("Le").as_bytes());
        let huge = vec![b'x'; MAX_SSE_EVENT_BYTES + 1];
        assert_eq!(tracker.accept_bytes(&huge), vec![DefinitionEvent::Failed(AiError::StreamInterrupted)]);
    }

    #[test]
    fn events_serialize_with_kind_and_data() {
        let json = serde_json::to_value(chunk("x")).expect("serializable");
        assert_eq!(json, serde_json::json!({"kind": "chunk", "data": "x"}));
    }
}
