//! Tests of `DefinitionClient`: pure helpers first, then end-to-end runs against a
//! scripted local HTTP server (std only, no mocking crate).

use super::*;
use crate::ai::provider::deepseek_provider_config;
use crate::domain::ExplanationLevel;
use fake_server::{ScriptedResponse, serve_once, sse_response, status_response};

/// Request used by most tests.
fn sample_request() -> DefinitionRequest {
    DefinitionRequest {
        term: "churn".to_string(),
        context: Some("Notre churn a doublé ce trimestre.".to_string()),
        language: "fr".to_string(),
        level: ExplanationLevel::Standard,
    }
}

/// SSE frame carrying one content delta.
fn content_frame(text: &str) -> String {
    let json = json!({"choices": [{"index": 0, "delta": {"content": text}}]});
    format!("data: {json}\n\n")
}

/// Client pointing at a local fake server (local host => key optional).
fn local_client(base_url: &str) -> DefinitionClient {
    let config = ProviderConfig { base_url: base_url.to_string(), model: "test-model".to_string() };
    DefinitionClient::new(config).expect("valid local base URL")
}

/// Runs one lookup and collects every emitted event.
async fn run_lookup(client: &DefinitionClient, api_key: Option<&str>) -> (StreamOutcome, Vec<DefinitionEvent>) {
    let mut events = Vec::new();
    let token = CancellationToken::new();
    let outcome = client.stream_definition(&sample_request(), api_key, &token, |event| events.push(event)).await;
    (outcome, events)
}

/// Serves one scripted response and runs a lookup against it; returns the raw request too.
async fn lookup_against(script: ScriptedResponse, api_key: Option<&str>) -> (StreamOutcome, Vec<DefinitionEvent>, String) {
    let (base_url, server) = serve_once(script);
    let (outcome, events) = run_lookup(&local_client(&base_url), api_key).await;
    let request = server.join().unwrap_or_default();
    (outcome, events, request)
}

/// Shorthand for a chunk event.
fn chunk(text: &str) -> DefinitionEvent {
    DefinitionEvent::Chunk(text.to_string())
}

// --- Construction ---

#[test]
fn new_rejects_unusable_base_url() {
    let config = ProviderConfig { base_url: "not a url".to_string(), model: "m".to_string() };
    assert_eq!(DefinitionClient::new(config).err(), Some(AiError::ProviderUnavailable));
}

#[test]
fn new_keeps_config() {
    let client = DefinitionClient::new(deepseek_provider_config()).expect("valid default");
    assert_eq!(client.config(), &deepseek_provider_config());
}

// --- Request body ---

#[test]
fn request_body_is_openai_streaming_shape() {
    let body = build_chat_request_body("deepseek-flash", &sample_request(), ProviderQuirks::default());
    assert_eq!(body["model"], "deepseek-flash");
    assert_eq!(body["stream"], true);
    assert_eq!(body["max_tokens"], MAX_ANSWER_TOKENS);
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][1]["role"], "user");
    assert!(body["messages"][1]["content"].as_str().is_some_and(|text| text.contains("churn")));
    assert!(body.get("thinking").is_none());
}

#[test]
fn request_body_disables_thinking_when_required() {
    let quirks = ProviderQuirks { disable_thinking: true };
    let body = build_chat_request_body("deepseek-flash", &sample_request(), quirks);
    assert_eq!(body["thinking"], json!({"type": "disabled"}));
}

#[test]
fn request_body_sends_the_simpler_prompt_for_the_simpler_level() {
    let request = DefinitionRequest {
        level: ExplanationLevel::Simpler,
        ..sample_request()
    };
    let body = build_chat_request_body("m", &request, ProviderQuirks::default());
    let system = body["messages"][0]["content"].as_str().unwrap_or_default();
    assert!(system.ends_with(crate::ai::prompt::SIMPLER_INSTRUCTION));
}

#[test]
fn request_body_escapes_quotes_in_json() {
    let mut request = sample_request();
    request.term = "\"MRR\" & <ARR>".to_string();
    let body = build_chat_request_body("m", &request, ProviderQuirks::default());
    let serialized = serde_json::to_string(&body).expect("serializable");
    let reparsed: Value = serde_json::from_str(&serialized).expect("valid JSON");
    assert!(reparsed["messages"][1]["content"].as_str().is_some_and(|text| text.contains("\"MRR\" & <ARR>")));
}

// --- Bearer token ---

/// One row of the bearer-token table: requirement, stored key, expected resolution.
type BearerCase = (ApiKeyRequirement, Option<&'static str>, Result<Option<String>, AiError>);

#[test]
fn bearer_token_resolution_table() {
    use ApiKeyRequirement::{Optional, Required};
    let table: &[BearerCase] = &[
        (Required, None, Err(AiError::MissingKey)),
        (Required, Some(""), Err(AiError::MissingKey)),
        (Required, Some("  \n"), Err(AiError::MissingKey)),
        (Required, Some(" sk-abc "), Ok(Some("sk-abc".to_string()))),
        (Required, Some("sk abc"), Err(AiError::InvalidKey)),
        (Required, Some("sk-é"), Err(AiError::InvalidKey)),
        (Optional, None, Ok(None)),
        (Optional, Some("   "), Ok(None)),
        (Optional, Some("ollama"), Ok(Some("ollama".to_string()))),
        (Optional, Some("bad\u{0}key"), Err(AiError::InvalidKey)),
    ];
    for (requirement, key, expected) in table {
        assert_eq!(&resolve_bearer_token(*requirement, *key), expected, "{requirement:?} {key:?}");
    }
}

// --- Event forwarding ---

#[test]
fn outcome_of_event_table() {
    assert_eq!(outcome_of_event(&chunk("x")), None);
    assert_eq!(outcome_of_event(&DefinitionEvent::Done), Some(StreamOutcome::Completed));
    assert_eq!(
        outcome_of_event(&DefinitionEvent::Failed(AiError::Timeout)),
        Some(StreamOutcome::Failed(AiError::Timeout))
    );
}

#[test]
fn forward_events_stops_at_first_terminal_event() {
    let mut emitted = Vec::new();
    let events = vec![chunk("a"), DefinitionEvent::Done, chunk("late")];
    let outcome = forward_events(events, &mut |event| emitted.push(event));
    assert_eq!(outcome, Some(StreamOutcome::Completed));
    assert_eq!(emitted, vec![chunk("a"), DefinitionEvent::Done]);
}

#[test]
fn forward_events_without_terminal_event_returns_none() {
    let mut emitted = Vec::new();
    let outcome = forward_events(vec![chunk("a"), chunk("b")], &mut |event| emitted.push(event));
    assert_eq!(outcome, None);
    assert_eq!(emitted.len(), 2);
}

#[test]
fn next_read_bytes_and_end_of_body_reach_the_tracker() {
    let mut tracker = DefinitionStreamTracker::new();
    let read: Option<Result<Vec<u8>, reqwest::Error>> = Some(Ok(content_frame("x").into_bytes()));
    assert_eq!(events_for_next_read(&mut tracker, read), vec![chunk("x")]);
    let end: Option<Result<Vec<u8>, reqwest::Error>> = None;
    assert_eq!(
        events_for_next_read(&mut tracker, end),
        vec![DefinitionEvent::Failed(AiError::StreamInterrupted)]
    );
}

#[tokio::test]
async fn run_unless_cancelled_prefers_cancellation() {
    let token = CancellationToken::new();
    token.cancel();
    assert_eq!(run_unless_cancelled(&token, async { 42 }).await, None);
}

#[tokio::test]
async fn run_unless_cancelled_returns_value_when_not_cancelled() {
    let token = CancellationToken::new();
    assert_eq!(run_unless_cancelled(&token, async { 42 }).await, Some(42));
}

// --- End to end (local fake server) ---

#[tokio::test]
async fn streams_chunks_then_done() {
    let frames = [content_frame("Le churn"), content_frame(" est le taux"), "data: [DONE]\n\n".to_string()];
    let parts: Vec<&str> = frames.iter().map(String::as_str).collect();
    let (outcome, events, _) = lookup_against(sse_response(&parts), None).await;
    assert_eq!(outcome, StreamOutcome::Completed);
    assert_eq!(events, vec![chunk("Le churn"), chunk(" est le taux"), DefinitionEvent::Done]);
}

#[tokio::test]
async fn sends_post_with_bearer_accept_and_streaming_body() {
    let frames = [content_frame("ok"), "data: [DONE]\n\n".to_string()];
    let parts: Vec<&str> = frames.iter().map(String::as_str).collect();
    let (_, _, request) = lookup_against(sse_response(&parts), Some("sk-test-123")).await;
    let lowered = request.to_lowercase();
    assert!(request.starts_with("POST /v1/chat/completions "), "{request}");
    assert!(lowered.contains("authorization: bearer sk-test-123"), "{request}");
    assert!(lowered.contains("accept: text/event-stream"), "{request}");
    assert!(request.contains("\"stream\":true"), "{request}");
    assert!(request.contains("\"model\":\"test-model\""), "{request}");
}

#[tokio::test]
async fn local_provider_without_key_sends_no_authorization() {
    let (_, _, request) = lookup_against(sse_response(&["data: [DONE]\n\n"]), None).await;
    assert!(!request.to_lowercase().contains("authorization:"), "{request}");
}

#[tokio::test]
async fn http_error_statuses_map_to_ai_errors() {
    let table = [
        ("401 Unauthorized", AiError::InvalidKey),
        ("403 Forbidden", AiError::InvalidKey),
        ("402 Payment Required", AiError::RateLimited),
        ("429 Too Many Requests", AiError::RateLimited),
        ("500 Internal Server Error", AiError::ProviderUnavailable),
        ("503 Service Unavailable", AiError::ProviderUnavailable),
        ("404 Not Found", AiError::ProviderUnavailable),
    ];
    for (status_line, expected) in table {
        let (outcome, events, _) = lookup_against(status_response(status_line), Some("sk-x")).await;
        assert_eq!(outcome, StreamOutcome::Failed(expected.clone()), "{status_line}");
        assert_eq!(events, vec![DefinitionEvent::Failed(expected)], "{status_line}");
    }
}

#[tokio::test]
async fn stream_cut_after_text_is_interrupted_and_keeps_text() {
    let frame = content_frame("Le churn");
    let (outcome, events, _) = lookup_against(sse_response(&[&frame]), None).await;
    assert_eq!(outcome, StreamOutcome::Failed(AiError::StreamInterrupted));
    assert_eq!(events, vec![chunk("Le churn"), DefinitionEvent::Failed(AiError::StreamInterrupted)]);
}

#[tokio::test]
async fn stream_without_any_content_is_empty_response() {
    let (outcome, events, _) = lookup_against(sse_response(&[": keep-alive\n\n"]), None).await;
    assert_eq!(outcome, StreamOutcome::Failed(AiError::EmptyResponse));
    assert_eq!(events, vec![DefinitionEvent::Failed(AiError::EmptyResponse)]);
}

#[tokio::test]
async fn provider_error_mid_stream_keeps_text() {
    let frame = content_frame("Le");
    let error = "data: {\"error\":{\"message\":\"overloaded\",\"code\":503}}\n\n";
    let (outcome, events, _) = lookup_against(sse_response(&[&frame, error]), None).await;
    assert_eq!(outcome, StreamOutcome::Failed(AiError::ProviderUnavailable));
    assert_eq!(events, vec![chunk("Le"), DefinitionEvent::Failed(AiError::ProviderUnavailable)]);
}

#[tokio::test]
async fn missing_key_fails_fast_for_remote_provider() {
    let client = DefinitionClient::new(deepseek_provider_config()).expect("valid default");
    let (outcome, events) = run_lookup(&client, None).await;
    assert_eq!(outcome, StreamOutcome::Failed(AiError::MissingKey));
    assert_eq!(events, vec![DefinitionEvent::Failed(AiError::MissingKey)]);
}

#[tokio::test]
async fn refused_connection_is_offline() {
    // Port 1 on loopback is closed on developer machines: the connection is refused at once.
    let (outcome, events) = run_lookup(&local_client("http://127.0.0.1:1/v1"), None).await;
    assert_eq!(outcome, StreamOutcome::Failed(AiError::Offline));
    assert_eq!(events, vec![DefinitionEvent::Failed(AiError::Offline)]);
}

#[tokio::test]
async fn cancelled_before_start_emits_nothing() {
    let client = local_client("http://127.0.0.1:1/v1");
    let token = CancellationToken::new();
    token.cancel();
    let mut events = Vec::new();
    let outcome = client.stream_definition(&sample_request(), None, &token, |event| events.push(event)).await;
    assert_eq!(outcome, StreamOutcome::Cancelled);
    assert!(events.is_empty());
}

#[tokio::test]
async fn cancellation_mid_stream_stops_emission() {
    let first = content_frame("Le churn");
    let script = ScriptedResponse {
        pause_between_parts: Duration::from_secs(3),
        ..sse_response(&[&first, "data: [DONE]\n\n"])
    };
    let (base_url, _server) = serve_once(script);
    let client = local_client(&base_url);
    let token = CancellationToken::new();
    let canceller = token.clone();
    let mut events = Vec::new();
    // Simulates a new shortcut press as soon as the first chunk is shown.
    let outcome = client
        .stream_definition(&sample_request(), None, &token, |event| {
            canceller.cancel();
            events.push(event);
        })
        .await;
    assert_eq!(outcome, StreamOutcome::Cancelled);
    assert_eq!(events, vec![chunk("Le churn")]);
}

/// Minimal one-shot HTTP/1.1 server on a std thread, scripted per test.
mod fake_server {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    /// Bytes written to the client, part by part, with a pause after each part.
    pub struct ScriptedResponse {
        pub parts: Vec<Vec<u8>>,
        pub pause_between_parts: Duration,
    }

    /// `200 OK` event-stream response whose body is closed by the connection (no length).
    /// The head is sent together with the first body part, so pauses only separate body parts.
    pub fn sse_response(body_parts: &[&str]) -> ScriptedResponse {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
        let first_part = format!("{head}{}", body_parts.first().copied().unwrap_or_default());
        let mut parts = vec![first_part.into_bytes()];
        parts.extend(body_parts.iter().skip(1).map(|part| part.as_bytes().to_vec()));
        ScriptedResponse { parts, pause_between_parts: Duration::ZERO }
    }

    /// Empty response with the given status line (e.g. `401 Unauthorized`).
    pub fn status_response(status_line: &str) -> ScriptedResponse {
        let head = format!("HTTP/1.1 {status_line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        ScriptedResponse { parts: vec![head.into_bytes()], pause_between_parts: Duration::ZERO }
    }

    /// Accepts one connection, records the request, plays the script; returns the base URL.
    pub fn serve_once(script: ScriptedResponse) -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let base_url = format!("http://{}/v1", listener.local_addr().expect("local address"));
        let handle = thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return String::new();
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let request = read_http_request(&mut stream);
            play_script(&mut stream, &script);
            request
        });
        (base_url, handle)
    }

    /// Reads headers and the `Content-Length` body of one request.
    fn read_http_request(stream: &mut TcpStream) -> String {
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; 4096];
        while !is_request_complete(&buffer) {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            }
        }
        String::from_utf8_lossy(&buffer).into_owned()
    }

    /// True once the headers and the announced body length were received.
    fn is_request_complete(buffer: &[u8]) -> bool {
        let Some(header_end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") else {
            return false;
        };
        let body_start = header_end + 4;
        buffer.len() >= body_start + content_length(&buffer[..header_end])
    }

    /// `Content-Length` header value, 0 when absent.
    fn content_length(headers: &[u8]) -> usize {
        String::from_utf8_lossy(headers)
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse().ok())
            .unwrap_or(0)
    }

    /// Writes each part, pausing after it; stops quietly if the client went away.
    fn play_script(stream: &mut TcpStream, script: &ScriptedResponse) {
        for part in &script.parts {
            if stream.write_all(part).and_then(|()| stream.flush()).is_err() {
                return;
            }
            thread::sleep(script.pause_between_parts);
        }
    }
}
