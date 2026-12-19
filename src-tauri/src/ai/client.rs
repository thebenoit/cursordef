//! Lane B — streaming `POST {base_url}/chat/completions` client mapping HTTP/stream failures to `domain::AiError`.
//!
//! This is the only AI module doing network I/O. Every decision (status mapping,
//! SSE parsing, chunk/done/failed) is delegated to pure modules.
//! No automatic retry: the bubble offers "Réessayer".
//!
//! Cancellation: create one `CancellationToken` per lookup and call `cancel()` on the
//! previous one when the shortcut is pressed again. A cancelled lookup emits no event.

use std::future::Future;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{ACCEPT, HeaderValue};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::error_mapping::{TransportFailure, map_http_status, map_transport_failure};
use super::prompt::build_chat_messages;
use super::provider::{
    ApiKeyRequirement, ProviderQuirks, api_key_requirement_for, chat_completions_url,
    provider_quirks_for,
};
use super::stream::DefinitionStreamTracker;
use crate::domain::{AI_CONNECT_TIMEOUT_SECS, AiError, DefinitionEvent, DefinitionRequest, ProviderConfig};
use crate::secrets::is_well_formed_api_key;

/// Maximum silence between two body reads before the stream is considered stalled.
pub const AI_READ_TIMEOUT_SECS: u64 = 30;
/// Cap on generated tokens: 1–3 sentences plus a short example fit comfortably.
pub const MAX_ANSWER_TOKENS: u32 = 400;

/// MIME type of Server-Sent Events.
const EVENT_STREAM_MIME: &str = "text/event-stream";

/// How one `stream_definition` call ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamOutcome {
    /// `DefinitionEvent::Done` was emitted.
    Completed,
    /// `DefinitionEvent::Failed(error)` was emitted.
    Failed(AiError),
    /// The token was cancelled; nothing more was emitted.
    Cancelled,
}

/// Client for one configured OpenAI-compatible provider. Cheap to clone and share.
#[derive(Debug, Clone)]
pub struct DefinitionClient {
    /// Shared HTTP connection pool.
    http: reqwest::Client,
    /// Provider settings (model is sent in every request).
    config: ProviderConfig,
    /// Precomputed `{base_url}/chat/completions`.
    endpoint: String,
    /// Whether a missing key fails fast.
    key_requirement: ApiKeyRequirement,
    /// Provider-specific body tweaks.
    quirks: ProviderQuirks,
}

impl DefinitionClient {
    /// Builds a client; fails with `ProviderUnavailable` if the base URL is unusable.
    pub fn new(config: ProviderConfig) -> Result<Self, AiError> {
        let endpoint = chat_completions_url(&config.base_url)?;
        Ok(Self {
            http: build_http_client()?,
            key_requirement: api_key_requirement_for(&config),
            quirks: provider_quirks_for(&config),
            endpoint,
            config,
        })
    }

    /// Provider settings this client was built with.
    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    /// Streams one definition, calling `emit` with every `Chunk`, then exactly one
    /// `Done` or `Failed` — unless `cancel` fires, in which case emission stops silently.
    pub async fn stream_definition<F>(
        &self,
        request: &DefinitionRequest,
        api_key: Option<&str>,
        cancel: &CancellationToken,
        mut emit: F,
    ) -> StreamOutcome
    where
        F: FnMut(DefinitionEvent) + Send,
    {
        // Open the connection; cancellation also aborts the in-flight request.
        let response = match run_unless_cancelled(cancel, self.open_stream(request, api_key)).await {
            None => return StreamOutcome::Cancelled,
            Some(Err(error)) => return emit_failure(&mut emit, error),
            Some(Ok(response)) => response,
        };
        relay_response_stream(response, cancel, &mut emit).await
    }

    /// Sends the request and checks the HTTP status before any body is read.
    async fn open_stream(
        &self,
        request: &DefinitionRequest,
        api_key: Option<&str>,
    ) -> Result<reqwest::Response, AiError> {
        let bearer_token = resolve_bearer_token(self.key_requirement, api_key)?;
        let body = build_chat_request_body(&self.config.model, request, self.quirks);
        let mut builder = self
            .http
            .post(&self.endpoint)
            .header(ACCEPT, HeaderValue::from_static(EVENT_STREAM_MIME))
            .json(&body);
        if let Some(token) = bearer_token {
            builder = builder.bearer_auth(token);
        }
        let response = builder.send().await.map_err(|error| map_transport_failure(classify_transport_error(&error)))?;
        match map_http_status(response.status().as_u16()) {
            Some(error) => Err(error),
            None => Ok(response),
        }
    }
}

/// Builds the OpenAI-compatible streaming request body.
pub fn build_chat_request_body(model: &str, request: &DefinitionRequest, quirks: ProviderQuirks) -> Value {
    let mut body = json!({
        "model": model,
        "messages": build_chat_messages(request),
        "stream": true,
        "max_tokens": MAX_ANSWER_TOKENS,
    });
    // DeepSeek "thinking" would delay the first visible token far beyond the latency target.
    if let (true, Some(fields)) = (quirks.disable_thinking, body.as_object_mut()) {
        fields.insert("thinking".to_string(), json!({"type": "disabled"}));
    }
    body
}

/// Decides which bearer token to send: required keys must be present and well formed.
pub fn resolve_bearer_token(
    requirement: ApiKeyRequirement,
    api_key: Option<&str>,
) -> Result<Option<String>, AiError> {
    let key = api_key.map(str::trim).filter(|key| !key.is_empty());
    match (key, requirement) {
        (None, ApiKeyRequirement::Required) => Err(AiError::MissingKey),
        (None, ApiKeyRequirement::Optional) => Ok(None),
        // A key that cannot be an HTTP header value would be rejected by any provider.
        (Some(key), _) if !is_well_formed_api_key(key) => Err(AiError::InvalidKey),
        (Some(key), _) => Ok(Some(key.to_string())),
    }
}

/// Terminal outcome carried by an event, `None` for chunks.
pub fn outcome_of_event(event: &DefinitionEvent) -> Option<StreamOutcome> {
    match event {
        DefinitionEvent::Chunk(_) => None,
        DefinitionEvent::Done => Some(StreamOutcome::Completed),
        DefinitionEvent::Failed(error) => Some(StreamOutcome::Failed(error.clone())),
    }
}

/// Emits events in order; returns the outcome as soon as a terminal event is emitted.
pub fn forward_events<F>(events: Vec<DefinitionEvent>, emit: &mut F) -> Option<StreamOutcome>
where
    F: FnMut(DefinitionEvent),
{
    for event in events {
        let outcome = outcome_of_event(&event);
        emit(event);
        if outcome.is_some() {
            return outcome;
        }
    }
    None
}

/// HTTP client with the design's connect timeout and a stall (read) timeout.
fn build_http_client() -> Result<reqwest::Client, AiError> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
        .read_timeout(Duration::from_secs(AI_READ_TIMEOUT_SECS))
        .build()
        .map_err(|_| AiError::ProviderUnavailable)
}

/// Reads the response body and forwards events until a terminal one or cancellation.
async fn relay_response_stream<F>(response: reqwest::Response, cancel: &CancellationToken, emit: &mut F) -> StreamOutcome
where
    F: FnMut(DefinitionEvent) + Send,
{
    let mut tracker = DefinitionStreamTracker::new();
    let mut body = std::pin::pin!(response.bytes_stream());
    loop {
        // Every branch of `events_for_next_read` finishes the tracker on end/failure,
        // so this loop always terminates.
        let Some(next_read) = run_unless_cancelled(cancel, body.next()).await else {
            return StreamOutcome::Cancelled;
        };
        let events = events_for_next_read(&mut tracker, next_read);
        if let Some(outcome) = forward_events(events, emit) {
            return outcome;
        }
    }
}

/// Feeds one body read (bytes, read error, or end of body) to the tracker.
fn events_for_next_read<B: AsRef<[u8]>>(
    tracker: &mut DefinitionStreamTracker,
    next_read: Option<Result<B, reqwest::Error>>,
) -> Vec<DefinitionEvent> {
    match next_read {
        Some(Ok(bytes)) => tracker.accept_bytes(bytes.as_ref()),
        Some(Err(error)) => tracker.accept_transport_failure(classify_transport_error(&error)).into_iter().collect(),
        None => tracker.accept_end_of_stream(),
    }
}

/// Runs `work` unless the token is (or becomes) cancelled first; cancellation wins ties.
async fn run_unless_cancelled<T>(cancel: &CancellationToken, work: impl Future<Output = T>) -> Option<T> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => None,
        value = work => Some(value),
    }
}

/// Emits a failure and returns the matching outcome.
fn emit_failure<F>(emit: &mut F, error: AiError) -> StreamOutcome
where
    F: FnMut(DefinitionEvent),
{
    emit(DefinitionEvent::Failed(error.clone()));
    StreamOutcome::Failed(error)
}

/// Extracts the transport failure kind from a reqwest error (timeout checked first).
fn classify_transport_error(error: &reqwest::Error) -> TransportFailure {
    if error.is_timeout() {
        TransportFailure::Timeout
    } else if error.is_connect() {
        TransportFailure::Connect
    } else {
        TransportFailure::Other
    }
}

#[cfg(test)]
mod tests;
