//! Pure Server-Sent Events parser: bytes in, completed event `data` payloads out.
//! Handles events split across network reads, several events per read, comments
//! (keep-alives), CRLF line endings, multi-line data and UTF-8 split across reads.
//! A lone `\r` line terminator is not supported (OpenAI-compatible providers use `\n`).

/// Upper bound for one unterminated line or one event's accumulated data.
pub const MAX_SSE_EVENT_BYTES: usize = 256 * 1024;

/// Byte-order mark tolerated at the very start of the stream.
const BYTE_ORDER_MARK: char = '\u{FEFF}';

/// The provider sent a line or event larger than `MAX_SSE_EVENT_BYTES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("server-sent event larger than {MAX_SSE_EVENT_BYTES} bytes")]
pub struct SseEventTooLarge;

/// Incremental SSE parser; feed it every network read in order.
#[derive(Debug, Default)]
pub struct SseParser {
    /// Bytes of the current, not yet terminated line.
    pending_bytes: Vec<u8>,
    /// `data:` values of the event being built (joined with `\n` on dispatch).
    data_lines: Vec<String>,
    /// Total bytes in `data_lines`, to enforce the size limit cheaply.
    data_bytes: usize,
    /// Whether the first line was already seen (BOM stripping applies only to it).
    seen_first_line: bool,
}

/// Meaning of one SSE line.
#[derive(Debug, PartialEq, Eq)]
enum SseLine<'a> {
    /// Empty line: dispatches the pending event.
    Blank,
    /// Line starting with `:` (e.g. `: keep-alive`).
    Comment,
    /// `data:` field with its value (one optional leading space removed).
    Data(&'a str),
    /// `event:`, `id:`, `retry:` or unknown fields, all irrelevant here.
    OtherField,
}

impl SseParser {
    /// Creates an empty parser.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one network read; returns the data payload of every event it completed.
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Result<Vec<String>, SseEventTooLarge> {
        self.pending_bytes.extend_from_slice(bytes);
        let mut completed_events = Vec::new();
        for line in self.take_complete_lines() {
            if let Some(event) = self.consume_line(&line) {
                completed_events.push(event);
            }
        }
        self.ensure_within_size_limit()?;
        Ok(completed_events)
    }

    /// Called at end of stream: flushes an unterminated last line and pending event.
    pub fn finish(&mut self) -> Option<String> {
        let tail = std::mem::take(&mut self.pending_bytes);
        if !tail.is_empty() {
            // A non-empty tail can only add data; it cannot dispatch by itself.
            let line = decode_line(&tail);
            let _ = self.consume_line(&line);
        }
        self.dispatch_pending_event()
    }

    /// Removes every complete line from the buffer, keeping the unterminated rest.
    fn take_complete_lines(&mut self) -> Vec<String> {
        let Some(last_newline) = self.pending_bytes.iter().rposition(|byte| *byte == b'\n') else {
            return Vec::new();
        };
        // `\n` never occurs inside a multi-byte UTF-8 sequence, so lines decode safely.
        let complete: Vec<u8> = self.pending_bytes.drain(..=last_newline).collect();
        complete[..last_newline].split(|byte| *byte == b'\n').map(decode_line).collect()
    }

    /// Applies one line to the parser state; returns an event when the line dispatches one.
    fn consume_line(&mut self, line: &str) -> Option<String> {
        let line = self.strip_byte_order_mark_from_first_line(line);
        match classify_line(line) {
            SseLine::Blank => self.dispatch_pending_event(),
            SseLine::Data(value) => {
                self.data_bytes += value.len();
                self.data_lines.push(value.to_string());
                None
            }
            SseLine::Comment | SseLine::OtherField => None,
        }
    }

    /// Joins the pending `data:` lines into one payload; `None` if there were none.
    fn dispatch_pending_event(&mut self) -> Option<String> {
        if self.data_lines.is_empty() {
            return None;
        }
        self.data_bytes = 0;
        Some(std::mem::take(&mut self.data_lines).join("\n"))
    }

    /// Drops a BOM at the start of the very first line only.
    fn strip_byte_order_mark_from_first_line<'a>(&mut self, line: &'a str) -> &'a str {
        if self.seen_first_line {
            return line;
        }
        self.seen_first_line = true;
        line.strip_prefix(BYTE_ORDER_MARK).unwrap_or(line)
    }

    /// Fails (and resets) when a line or event grows beyond the size limit.
    fn ensure_within_size_limit(&mut self) -> Result<(), SseEventTooLarge> {
        if self.pending_bytes.len() + self.data_bytes <= MAX_SSE_EVENT_BYTES {
            return Ok(());
        }
        *self = Self { seen_first_line: true, ..Self::default() };
        Err(SseEventTooLarge)
    }
}

/// Decodes one raw line, dropping a trailing `\r` (CRLF streams).
fn decode_line(raw_line: &[u8]) -> String {
    let without_carriage_return = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
    String::from_utf8_lossy(without_carriage_return).into_owned()
}

/// Classifies one line according to the SSE grammar.
fn classify_line(line: &str) -> SseLine<'_> {
    if line.is_empty() {
        return SseLine::Blank;
    }
    if line.starts_with(':') {
        return SseLine::Comment;
    }
    match split_field(line) {
        ("data", value) => SseLine::Data(value),
        _ => SseLine::OtherField,
    }
}

/// Splits `field: value`; a line without colon is a field with an empty value.
fn split_field(line: &str) -> (&str, &str) {
    match line.split_once(':') {
        Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
        None => (line, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds all reads in order, then finishes; returns every payload produced.
    fn parse_reads(reads: &[&[u8]]) -> Vec<String> {
        let mut parser = SseParser::new();
        let mut events = Vec::new();
        for read in reads {
            events.extend(parser.push_bytes(read).expect("within limit"));
        }
        events.extend(parser.finish());
        events
    }

    #[test]
    fn single_event_in_one_read() {
        assert_eq!(parse_reads(&[b"data: hello\n\n"]), vec!["hello"]);
    }

    #[test]
    fn multiple_events_in_one_read() {
        let events = parse_reads(&[b"data: a\n\ndata: b\n\ndata: [DONE]\n\n"]);
        assert_eq!(events, vec!["a", "b", "[DONE]"]);
    }

    #[test]
    fn event_split_inside_the_field_name() {
        assert_eq!(parse_reads(&[b"da", b"ta: split\n\n"]), vec!["split"]);
    }

    #[test]
    fn event_split_between_line_and_blank_line() {
        assert_eq!(parse_reads(&[b"data: x\n", b"\n"]), vec!["x"]);
    }

    #[test]
    fn event_split_byte_by_byte() {
        let stream = b"data: {\"a\":1}\n\ndata: [DONE]\n\n";
        let reads: Vec<&[u8]> = stream.chunks(1).collect();
        assert_eq!(parse_reads(&reads), vec!["{\"a\":1}", "[DONE]"]);
    }

    #[test]
    fn utf8_character_split_across_reads() {
        let stream = "data: café 日本\n\n".as_bytes();
        // Split in the middle of the two-byte "é".
        let split_at = "data: caf".len() + 1;
        let events = parse_reads(&[&stream[..split_at], &stream[split_at..]]);
        assert_eq!(events, vec!["café 日本"]);
    }

    #[test]
    fn push_returns_nothing_until_event_is_complete() {
        let mut parser = SseParser::new();
        assert_eq!(parser.push_bytes(b"data: part").expect("ok"), Vec::<String>::new());
        assert_eq!(parser.push_bytes(b"ial\n").expect("ok"), Vec::<String>::new());
        assert_eq!(parser.push_bytes(b"\n").expect("ok"), vec!["partial"]);
    }

    #[test]
    fn crlf_line_endings() {
        let events = parse_reads(&[b"data: a\r\n\r\ndata: b\r\n\r\n"]);
        assert_eq!(events, vec!["a", "b"]);
    }

    #[test]
    fn crlf_split_between_cr_and_lf() {
        assert_eq!(parse_reads(&[b"data: a\r", b"\n\r", b"\n"]), vec!["a"]);
    }

    #[test]
    fn comments_and_keep_alives_are_ignored() {
        let events = parse_reads(&[b": keep-alive\n\n:\n\ndata: real\n\n: ping\n\n"]);
        assert_eq!(events, vec!["real"]);
    }

    #[test]
    fn other_fields_are_ignored() {
        let events = parse_reads(&[b"event: message\nid: 7\nretry: 1000\ndata: x\n\n"]);
        assert_eq!(events, vec!["x"]);
    }

    #[test]
    fn event_without_data_is_not_dispatched() {
        assert_eq!(parse_reads(&[b"event: ping\n\n\n\n"]), Vec::<String>::new());
    }

    #[test]
    fn multi_line_data_is_joined_with_newline() {
        assert_eq!(parse_reads(&[b"data: first\ndata: second\n\n"]), vec!["first\nsecond"]);
    }

    #[test]
    fn data_without_space_after_colon() {
        assert_eq!(parse_reads(&[b"data:tight\n\n"]), vec!["tight"]);
    }

    #[test]
    fn only_one_leading_space_is_removed() {
        assert_eq!(parse_reads(&[b"data:   spaced\n\n"]), vec!["  spaced"]);
    }

    #[test]
    fn data_line_without_colon_is_empty_data() {
        assert_eq!(parse_reads(&[b"data\n\n"]), vec![""]);
    }

    #[test]
    fn colon_inside_value_is_kept() {
        assert_eq!(parse_reads(&[b"data: {\"k\":\"a:b\"}\n\n"]), vec!["{\"k\":\"a:b\"}"]);
    }

    #[test]
    fn last_event_without_trailing_blank_line_is_flushed_on_finish() {
        assert_eq!(parse_reads(&[b"data: tail\n"]), vec!["tail"]);
    }

    #[test]
    fn last_line_without_newline_is_flushed_on_finish() {
        assert_eq!(parse_reads(&[b"data: [DONE]"]), vec!["[DONE]"]);
    }

    #[test]
    fn finish_on_empty_parser_yields_nothing() {
        assert_eq!(SseParser::new().finish(), None);
    }

    #[test]
    fn byte_order_mark_at_stream_start_is_ignored() {
        let stream = "\u{FEFF}data: x\n\n".as_bytes();
        assert_eq!(parse_reads(&[stream]), vec!["x"]);
    }

    #[test]
    fn byte_order_mark_in_later_lines_is_kept() {
        let stream = "data: a\n\ndata: \u{FEFF}b\n\n".as_bytes();
        assert_eq!(parse_reads(&[stream]), vec!["a".to_string(), "\u{FEFF}b".to_string()]);
    }

    #[test]
    fn invalid_utf8_is_replaced_not_fatal() {
        let events = parse_reads(&[b"data: a\xFFb\n\n"]);
        assert_eq!(events, vec!["a\u{FFFD}b"]);
    }

    #[test]
    fn oversized_unterminated_line_is_rejected() {
        let mut parser = SseParser::new();
        let huge = vec![b'x'; MAX_SSE_EVENT_BYTES + 1];
        assert_eq!(parser.push_bytes(&huge), Err(SseEventTooLarge));
    }

    #[test]
    fn oversized_multi_line_event_is_rejected() {
        let mut parser = SseParser::new();
        let line = format!("data: {}\n", "y".repeat(1024));
        let mut result = Ok(Vec::new());
        for _ in 0..(MAX_SSE_EVENT_BYTES / 1024 + 2) {
            result = parser.push_bytes(line.as_bytes());
            if result.is_err() {
                break;
            }
        }
        assert_eq!(result, Err(SseEventTooLarge));
    }

    #[test]
    fn parser_recovers_after_oversized_event() {
        let mut parser = SseParser::new();
        let huge = vec![b'x'; MAX_SSE_EVENT_BYTES + 1];
        assert!(parser.push_bytes(&huge).is_err());
        assert_eq!(parser.push_bytes(b"data: ok\n\n").expect("ok"), vec!["ok"]);
    }

    #[test]
    fn classify_line_table() {
        assert_eq!(classify_line(""), SseLine::Blank);
        assert_eq!(classify_line(": c"), SseLine::Comment);
        assert_eq!(classify_line("data: v"), SseLine::Data("v"));
        assert_eq!(classify_line("event: e"), SseLine::OtherField);
        assert_eq!(classify_line("DATA: v"), SseLine::OtherField);
    }
}
