//! Pure mapping of every AI failure source (HTTP status, transport error,
//! JSON error object, abnormal end of stream) to `domain::AiError`.

use serde_json::Value;

use crate::domain::AiError;

/// Transport-level failure, extracted from the HTTP library so the mapping stays pure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportFailure {
    /// Connect or read timeout.
    Timeout,
    /// DNS resolution or TCP/TLS connection failure (typically offline).
    Connect,
    /// Anything else (malformed request, connection reset, protocol error).
    Other,
}

/// Maps an HTTP status to an error; `None` means success (2xx).
pub fn map_http_status(status: u16) -> Option<AiError> {
    match status {
        200..=299 => None,
        401 | 403 => Some(AiError::InvalidKey),
        // 402 = DeepSeek "Insufficient Balance": the spending cap is reached.
        402 | 429 => Some(AiError::RateLimited),
        408 | 504 => Some(AiError::Timeout),
        // 5xx and unexpected 1xx/3xx/4xx: the provider cannot serve this request.
        _ => Some(AiError::ProviderUnavailable),
    }
}

/// Maps a transport failure that happened before any text was shown.
pub fn map_transport_failure(failure: TransportFailure) -> AiError {
    match failure {
        TransportFailure::Timeout => AiError::Timeout,
        TransportFailure::Connect => AiError::Offline,
        TransportFailure::Other => AiError::ProviderUnavailable,
    }
}

/// Maps a transport failure during streaming: once text is visible, the bubble
/// keeps it and offers "Réessayer", so any failure becomes `StreamInterrupted`.
pub fn map_mid_stream_transport_failure(failure: TransportFailure, has_visible_text: bool) -> AiError {
    if has_visible_text {
        AiError::StreamInterrupted
    } else {
        map_transport_failure(failure)
    }
}

/// Decides the error when the byte stream ends without a `[DONE]` marker.
pub fn map_stream_end_without_done(has_visible_text: bool) -> AiError {
    if has_visible_text {
        AiError::StreamInterrupted
    } else {
        AiError::EmptyResponse
    }
}

/// Maps an OpenAI-style `{"error": {...}}` object received inside the stream.
pub fn map_provider_error_object(error: &Value) -> AiError {
    // A numeric HTTP-like code is the most reliable signal.
    if let Some(mapped) = numeric_error_code(error).and_then(map_http_status) {
        return mapped;
    }
    // Otherwise fall back to the textual `type` / `code` fields.
    map_error_keywords(&error_keywords(error))
}

/// Reads `error.code` (or `error.status`) as a number, accepting numeric strings.
fn numeric_error_code(error: &Value) -> Option<u16> {
    ["code", "status"].iter().find_map(|field| match &error[*field] {
        Value::Number(number) => number.as_u64().and_then(|code| u16::try_from(code).ok()),
        Value::String(text) => text.trim().parse::<u16>().ok(),
        _ => None,
    })
}

/// Concatenates the lower-cased `type` and `code` strings of an error object.
fn error_keywords(error: &Value) -> String {
    ["type", "code"]
        .iter()
        .filter_map(|field| error[*field].as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Classifies an error from its keywords; unknown errors are "provider unavailable".
fn map_error_keywords(keywords: &str) -> AiError {
    let mentions = |needles: &[&str]| needles.iter().any(|needle| keywords.contains(needle));
    if mentions(&["auth", "api_key", "permission"]) {
        AiError::InvalidKey
    } else if mentions(&["rate_limit", "ratelimit", "too_many", "quota", "insufficient", "balance"]) {
        AiError::RateLimited
    } else if mentions(&["timeout"]) {
        AiError::Timeout
    } else {
        AiError::ProviderUnavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn http_status_mapping_table() {
        let table: &[(u16, Option<AiError>)] = &[
            (200, None),
            (204, None),
            (299, None),
            (101, Some(AiError::ProviderUnavailable)),
            (302, Some(AiError::ProviderUnavailable)),
            (400, Some(AiError::ProviderUnavailable)),
            (401, Some(AiError::InvalidKey)),
            (402, Some(AiError::RateLimited)),
            (403, Some(AiError::InvalidKey)),
            (404, Some(AiError::ProviderUnavailable)),
            (408, Some(AiError::Timeout)),
            (413, Some(AiError::ProviderUnavailable)),
            (422, Some(AiError::ProviderUnavailable)),
            (429, Some(AiError::RateLimited)),
            (500, Some(AiError::ProviderUnavailable)),
            (502, Some(AiError::ProviderUnavailable)),
            (503, Some(AiError::ProviderUnavailable)),
            (504, Some(AiError::Timeout)),
            (599, Some(AiError::ProviderUnavailable)),
        ];
        for (status, expected) in table {
            assert_eq!(&map_http_status(*status), expected, "status {status}");
        }
    }

    #[test]
    fn transport_failure_mapping_table() {
        assert_eq!(map_transport_failure(TransportFailure::Timeout), AiError::Timeout);
        assert_eq!(map_transport_failure(TransportFailure::Connect), AiError::Offline);
        assert_eq!(map_transport_failure(TransportFailure::Other), AiError::ProviderUnavailable);
    }

    #[test]
    fn mid_stream_failure_without_text_keeps_transport_meaning() {
        assert_eq!(map_mid_stream_transport_failure(TransportFailure::Timeout, false), AiError::Timeout);
        assert_eq!(map_mid_stream_transport_failure(TransportFailure::Connect, false), AiError::Offline);
        assert_eq!(
            map_mid_stream_transport_failure(TransportFailure::Other, false),
            AiError::ProviderUnavailable
        );
    }

    #[test]
    fn mid_stream_failure_after_text_is_interrupted() {
        for failure in [TransportFailure::Timeout, TransportFailure::Connect, TransportFailure::Other] {
            assert_eq!(map_mid_stream_transport_failure(failure, true), AiError::StreamInterrupted);
        }
    }

    #[test]
    fn stream_end_without_done_depends_on_text() {
        assert_eq!(map_stream_end_without_done(true), AiError::StreamInterrupted);
        assert_eq!(map_stream_end_without_done(false), AiError::EmptyResponse);
    }

    #[test]
    fn provider_error_with_numeric_code() {
        assert_eq!(map_provider_error_object(&json!({"code": 401})), AiError::InvalidKey);
        assert_eq!(map_provider_error_object(&json!({"code": 429})), AiError::RateLimited);
        assert_eq!(map_provider_error_object(&json!({"code": 503})), AiError::ProviderUnavailable);
        assert_eq!(map_provider_error_object(&json!({"status": 402})), AiError::RateLimited);
    }

    #[test]
    fn provider_error_with_numeric_string_code() {
        assert_eq!(map_provider_error_object(&json!({"code": " 429 "})), AiError::RateLimited);
    }

    #[test]
    fn provider_error_with_textual_type() {
        let table = [
            (json!({"type": "authentication_error"}), AiError::InvalidKey),
            (json!({"code": "invalid_api_key"}), AiError::InvalidKey),
            (json!({"type": "rate_limit_error"}), AiError::RateLimited),
            (json!({"code": "insufficient_quota"}), AiError::RateLimited),
            (json!({"type": "Request_Timeout"}), AiError::Timeout),
            (json!({"type": "server_error"}), AiError::ProviderUnavailable),
            (json!({"message": "model not found"}), AiError::ProviderUnavailable),
            (json!({}), AiError::ProviderUnavailable),
            (json!("plain string error"), AiError::ProviderUnavailable),
            (json!(null), AiError::ProviderUnavailable),
        ];
        for (error, expected) in table {
            assert_eq!(map_provider_error_object(&error), expected, "{error}");
        }
    }

    #[test]
    fn provider_error_with_out_of_range_code_uses_keywords() {
        let error = json!({"code": 999999, "type": "rate_limit_error"});
        assert_eq!(map_provider_error_object(&error), AiError::RateLimited);
    }

    #[test]
    fn provider_error_with_success_code_uses_keywords() {
        // A 200 code inside an error object is nonsense: classify by keywords instead.
        let error = json!({"code": 200, "type": "authentication_error"});
        assert_eq!(map_provider_error_object(&error), AiError::InvalidKey);
    }
}
