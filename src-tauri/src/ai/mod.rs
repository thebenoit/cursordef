//! Lane B — AI definitions: OpenAI-compatible streaming client and prompt construction.
//!
//! Layout (pure logic is kept apart from network I/O so it can be unit-tested):
//! - `prompt`: system/user messages, context guard, answer-language detection.
//! - `provider`: default provider settings, endpoint URL, API-key requirement, provider quirks.
//! - `sse`: byte-level Server-Sent Events parser.
//! - `stream`: turns SSE payloads into `DefinitionEvent`s (chunk / done / failed).
//! - `error_mapping`: HTTP status, transport and provider error -> `AiError`.
//! - `client`: the only module doing network I/O (`DefinitionClient`).

pub mod client;
pub mod error_mapping;
pub mod prompt;
pub mod provider;
pub mod sse;
pub mod stream;
