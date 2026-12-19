//! Pure JSONL encoding/decoding of usage events (one JSON object per line).

use super::UsageLogError;
use crate::domain::UsageEvent;

/// Events read back from the log, plus how many lines could not be decoded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoadedEvents {
    /// Valid events, in file order.
    pub events: Vec<UsageEvent>,
    /// Non-blank lines that were not a valid `UsageEvent` (truncated write, manual edit, bad UTF-8).
    pub corrupted_line_count: usize,
}

/// Outcome of decoding a single line of the log.
#[derive(Debug, Clone, PartialEq)]
enum DecodedLine {
    /// Empty or whitespace-only line: ignored and not counted as corrupted.
    Blank,
    /// A valid event.
    Event(UsageEvent),
    /// Anything else.
    Corrupted,
}

/// Encodes one event as a JSON line terminated by `\n`.
pub fn encode_event_line(event: &UsageEvent) -> Result<String, UsageLogError> {
    let mut line = serde_json::to_string(event)
        .map_err(|error| UsageLogError::Serialize(error.to_string()))?;
    line.push('\n');
    Ok(line)
}

/// Encodes all events as JSONL; an empty slice gives an empty string.
pub fn encode_event_lines(events: &[UsageEvent]) -> Result<String, UsageLogError> {
    let mut content = String::new();
    for event in events {
        content.push_str(&encode_event_line(event)?);
    }
    Ok(content)
}

/// Decodes a whole log file, skipping (and counting) corrupted lines.
pub fn decode_event_lines(bytes: &[u8]) -> LoadedEvents {
    let mut loaded = LoadedEvents::default();
    for raw_line in bytes.split(|byte| *byte == b'\n') {
        match decode_event_line(raw_line) {
            DecodedLine::Blank => {}
            DecodedLine::Event(event) => loaded.events.push(event),
            DecodedLine::Corrupted => loaded.corrupted_line_count += 1,
        }
    }
    loaded
}

/// Decodes one line; tolerates surrounding whitespace and Windows `\r\n` endings.
fn decode_event_line(raw_line: &[u8]) -> DecodedLine {
    let line = raw_line.trim_ascii();
    if line.is_empty() {
        return DecodedLine::Blank;
    }
    // `from_slice` also rejects invalid UTF-8, so binary garbage counts as corrupted.
    match serde_json::from_slice::<UsageEvent>(line) {
        Ok(event) => DecodedLine::Event(event),
        Err(_) => DecodedLine::Corrupted,
    }
}

/// True when an append must first add `\n` so a previous unterminated line
/// (e.g. a write cut by a crash) does not swallow the new event.
pub fn needs_separating_newline(last_byte_of_file: Option<u8>) -> bool {
    matches!(last_byte_of_file, Some(byte) if byte != b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Rating;

    /// Builds a representative event with the given timestamp.
    fn sample_event(timestamp_ms: u64) -> UsageEvent {
        UsageEvent {
            timestamp_ms,
            source_app: "com.apple.Safari".to_string(),
            term_length: 7,
            had_context: true,
            first_token_latency_ms: Some(640),
            rating: Rating::Up,
            open_duration_ms: 4_200,
        }
    }

    #[test]
    fn encode_event_line_ends_with_single_newline() {
        let line = encode_event_line(&sample_event(1)).unwrap();
        assert!(line.ends_with('\n'));
        assert_eq!(line.matches('\n').count(), 1);
    }

    #[test]
    fn encode_event_line_never_contains_term_or_context_fields() {
        let line = encode_event_line(&sample_event(1)).unwrap();
        assert!(!line.contains("\"term\""));
        assert!(!line.contains("\"context\""));
    }

    #[test]
    fn encode_event_lines_of_empty_slice_is_empty() {
        assert_eq!(encode_event_lines(&[]).unwrap(), "");
    }

    #[test]
    fn encode_then_decode_roundtrips_all_events_in_order() {
        let events = vec![sample_event(1), sample_event(2), sample_event(3)];
        let content = encode_event_lines(&events).unwrap();
        let loaded = decode_event_lines(content.as_bytes());
        assert_eq!(loaded.events, events);
        assert_eq!(loaded.corrupted_line_count, 0);
    }

    #[test]
    fn decode_skips_and_counts_corrupted_lines() {
        let good = encode_event_line(&sample_event(5)).unwrap();
        let content = format!("{good}{{not json\n{good}{{\"timestamp_ms\":1}}\n");
        let loaded = decode_event_lines(content.as_bytes());
        assert_eq!(loaded.events.len(), 2);
        assert_eq!(loaded.corrupted_line_count, 2);
    }

    #[test]
    fn decode_ignores_blank_and_whitespace_lines_without_counting_them() {
        let good = encode_event_line(&sample_event(5)).unwrap();
        let content = format!("\n   \n{good}\t\n\n");
        let loaded = decode_event_lines(content.as_bytes());
        assert_eq!(loaded.events.len(), 1);
        assert_eq!(loaded.corrupted_line_count, 0);
    }

    #[test]
    fn decode_accepts_windows_line_endings() {
        let good = encode_event_line(&sample_event(5))
            .unwrap()
            .replace('\n', "\r\n");
        let loaded = decode_event_lines(format!("{good}{good}").as_bytes());
        assert_eq!(loaded.events.len(), 2);
        assert_eq!(loaded.corrupted_line_count, 0);
    }

    #[test]
    fn decode_counts_invalid_utf8_line_as_corrupted() {
        let mut bytes = encode_event_line(&sample_event(5)).unwrap().into_bytes();
        bytes.extend_from_slice(&[0xFF, 0xFE, 0x00, b'\n']);
        let loaded = decode_event_lines(&bytes);
        assert_eq!(loaded.events.len(), 1);
        assert_eq!(loaded.corrupted_line_count, 1);
    }

    #[test]
    fn decode_counts_truncated_last_line_as_corrupted() {
        let good = encode_event_line(&sample_event(5)).unwrap();
        let truncated = &good[..good.len() / 2];
        let loaded = decode_event_lines(format!("{good}{truncated}").as_bytes());
        assert_eq!(loaded.events.len(), 1);
        assert_eq!(loaded.corrupted_line_count, 1);
    }

    #[test]
    fn decode_of_empty_input_is_empty() {
        assert_eq!(decode_event_lines(b""), LoadedEvents::default());
    }

    #[test]
    fn decode_accepts_null_latency_and_every_rating() {
        let content = concat!(
            "{\"timestamp_ms\":1,\"source_app\":\"a\",\"term_length\":1,\"had_context\":false,",
            "\"first_token_latency_ms\":null,\"rating\":\"none\",\"open_duration_ms\":0}\n",
            "{\"timestamp_ms\":2,\"source_app\":\"a\",\"term_length\":1,\"had_context\":false,",
            "\"first_token_latency_ms\":null,\"rating\":\"down\",\"open_duration_ms\":0}\n",
        );
        let loaded = decode_event_lines(content.as_bytes());
        assert_eq!(loaded.events.len(), 2);
        assert_eq!(loaded.events[0].rating, Rating::None);
        assert_eq!(loaded.events[1].rating, Rating::Down);
        assert_eq!(loaded.events[0].first_token_latency_ms, None);
    }

    #[test]
    fn separating_newline_needed_only_after_unterminated_content() {
        assert!(!needs_separating_newline(None));
        assert!(!needs_separating_newline(Some(b'\n')));
        assert!(needs_separating_newline(Some(b'}')));
        assert!(needs_separating_newline(Some(b'\r')));
    }
}
