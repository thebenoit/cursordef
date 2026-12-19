//! Lane A — sentence boundaries shared by the accessibility context (sentence around the
//! selected range) and the OCR matcher (sentences of the recognized text).

use std::ops::Range;

use crate::privacy::collapse_whitespace;

/// Characters that end a sentence when followed by whitespace or the end of the text.
const SENTENCE_TERMINATORS: &[char] = &['.', '!', '?', '…', '。', '！', '？'];

/// Closing quotes/brackets allowed between a terminator and the following whitespace.
const TRAILING_CLOSERS: &[char] = &['"', '\'', '”', '’', '»', ')', ']'];

/// A range in UTF-16 code units, as used by macOS `CFRange` and Windows UI Automation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Utf16Range {
    pub start: usize,
    pub length: usize,
}

impl Utf16Range {
    /// Builds a range from signed OS values (`CFRange`); `None` for negative values such as
    /// `kCFNotFound`.
    pub fn from_signed(start: i64, length: i64) -> Option<Self> {
        Some(Self { start: usize::try_from(start).ok()?, length: usize::try_from(length).ok()? })
    }
}

/// Window of a long text worth fetching around a selection: `margin` units on each side,
/// clamped to `[0, total_length]`, so a huge document is never copied whole.
pub fn context_window_around_selection(
    selection: Utf16Range,
    total_length: usize,
    margin: usize,
) -> Utf16Range {
    let start = selection.start.min(total_length).saturating_sub(margin);
    let selection_end = selection.start.saturating_add(selection.length).min(total_length);
    let end = selection_end.saturating_add(margin).min(total_length);
    Utf16Range { start, length: end.saturating_sub(start) }
}

/// Sentence around `selection` when only `window` of the full text was fetched as `window_text`.
pub fn sentence_around_selection_in_window(
    window_text: &str,
    window: Utf16Range,
    selection: Utf16Range,
) -> Option<String> {
    let relative_start = selection.start.checked_sub(window.start)?;
    sentence_around_utf16_range(window_text, relative_start, selection.length)
}

/// Splits `text` into trimmed, non-empty sentences.
pub fn split_into_sentences(text: &str) -> Vec<&str> {
    sentence_spans(text)
        .into_iter()
        .map(|span| text[span].trim())
        .filter(|sentence| !sentence.is_empty())
        .collect()
}

/// Returns the sentence(s) overlapping the selection given in UTF-16 code units, as
/// reported by macOS `AXSelectedTextRange` and Windows UI Automation. Whitespace is
/// collapsed. `None` when the range is outside the text or the result is empty.
pub fn sentence_around_utf16_range(
    text: &str,
    utf16_start: usize,
    utf16_length: usize,
) -> Option<String> {
    let selection_start = utf16_offset_to_byte_index(text, utf16_start)?;
    let selection_end = utf16_offset_to_byte_index(text, utf16_start.checked_add(utf16_length)?)?;
    let covering = covering_span(&sentence_spans(text), selection_start, selection_end)?;
    let sentence = collapse_whitespace(&text[covering]);
    (!sentence.is_empty()).then_some(sentence)
}

/// Union of the sentence spans that overlap `[start, end)` (a caret touches one span).
fn covering_span(spans: &[Range<usize>], start: usize, end: usize) -> Option<Range<usize>> {
    let overlapping: Vec<&Range<usize>> = spans
        .iter()
        .filter(|span| span_overlaps_selection(span, start, end))
        .collect();
    let first = overlapping.first()?;
    let last = overlapping.last()?;
    Some(first.start..last.end)
}

/// True when `span` shares at least one byte with the selection, or holds the caret.
fn span_overlaps_selection(span: &Range<usize>, start: usize, end: usize) -> bool {
    if start == end {
        return span.start <= start && start < span.end.max(span.start + 1);
    }
    span.start < end && start < span.end
}

/// Byte ranges of each sentence; boundaries are terminators followed by whitespace,
/// and line breaks (paragraphs, list items, titles without punctuation).
pub fn sentence_spans(text: &str) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut spans = terminated_sentence_spans(&chars, text.len());
    let span_start = spans.last().map_or(0, |span| span.end);
    // Trailing text without terminator is the last sentence.
    if span_start < text.len() {
        spans.push(span_start..text.len());
    }
    spans
}

/// Spans of every sentence closed by a boundary, scanning the chars once.
fn terminated_sentence_spans(chars: &[(usize, char)], text_len: usize) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut span_start = 0;
    let mut index = 0;
    while index < chars.len() {
        // Not a boundary: keep scanning.
        let Some(span_end_index) = sentence_end_index(chars, index) else {
            index += 1;
            continue;
        };
        let span_end = byte_index_after(chars, span_end_index, text_len);
        spans.push(span_start..span_end);
        span_start = span_end;
        index = span_end_index + 1;
    }
    spans
}

/// If a sentence ends at char `index`, returns the index of its last char (terminator
/// plus trailing closers, or the line break itself).
fn sentence_end_index(chars: &[(usize, char)], index: usize) -> Option<usize> {
    let (_, c) = chars[index];
    if c == '\n' {
        return Some(index);
    }
    if !SENTENCE_TERMINATORS.contains(&c) {
        return None;
    }
    let last = last_index_of_trailing_closers(chars, index);
    // "3.5" or "Node.js": a terminator glued to the next char does not end a sentence.
    match chars.get(last + 1) {
        None => Some(last),
        Some((_, next)) if next.is_whitespace() => Some(last),
        Some(_) => None,
    }
}

/// Skips extra terminators and closing quotes/brackets right after a terminator ("?!", `."`).
fn last_index_of_trailing_closers(chars: &[(usize, char)], terminator_index: usize) -> usize {
    let mut last = terminator_index;
    while let Some((_, next)) = chars.get(last + 1) {
        if TRAILING_CLOSERS.contains(next) || SENTENCE_TERMINATORS.contains(next) {
            last += 1;
        } else {
            break;
        }
    }
    last
}

/// Byte index just after the char at `char_index`.
fn byte_index_after(chars: &[(usize, char)], char_index: usize, text_len: usize) -> usize {
    chars
        .get(char_index + 1)
        .map(|(byte_index, _)| *byte_index)
        .unwrap_or(text_len)
}

/// Converts a UTF-16 offset to a byte offset; `None` if past the end or inside a surrogate pair.
pub fn utf16_offset_to_byte_index(text: &str, utf16_offset: usize) -> Option<usize> {
    let mut utf16_position = 0usize;
    for (byte_index, c) in text.char_indices() {
        if utf16_position == utf16_offset {
            return Some(byte_index);
        }
        if utf16_position > utf16_offset {
            return None;
        }
        utf16_position += c.len_utf16();
    }
    (utf16_position == utf16_offset).then_some(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UTF-16 offset and length of `needle`'s first occurrence in `text`.
    fn utf16_range_of(text: &str, needle: &str) -> (usize, usize) {
        let byte_start = text.find(needle).expect("needle present");
        let start = text[..byte_start].encode_utf16().count();
        (start, needle.encode_utf16().count())
    }

    #[test]
    fn splits_on_terminators_followed_by_space() {
        let text = "First one. Second one! Third one? Fourth";
        assert_eq!(
            split_into_sentences(text),
            vec!["First one.", "Second one!", "Third one?", "Fourth"]
        );
    }

    #[test]
    fn does_not_split_inside_numbers_or_dotted_names() {
        assert_eq!(split_into_sentences("Grew 3.5% on Node.js today."), vec![
            "Grew 3.5% on Node.js today."
        ]);
    }

    #[test]
    fn splits_on_line_breaks() {
        assert_eq!(split_into_sentences("Title\nBody text here."), vec![
            "Title",
            "Body text here."
        ]);
    }

    #[test]
    fn keeps_closing_quotes_and_repeated_terminators_with_sentence() {
        assert_eq!(split_into_sentences("He said \"stop.\" Then left?! Ok"), vec![
            "He said \"stop.\"",
            "Then left?!",
            "Ok"
        ]);
    }

    #[test]
    fn ellipsis_and_cjk_terminators_end_sentences() {
        assert_eq!(split_into_sentences("Wait… Go。 Done"), vec!["Wait…", "Go。", "Done"]);
    }

    #[test]
    fn empty_and_blank_text_has_no_sentences() {
        assert!(split_into_sentences("").is_empty());
        assert!(split_into_sentences("  \n \n").is_empty());
    }

    #[test]
    fn sentence_around_range_returns_containing_sentence() {
        let text = "Intro sentence. Our burn rate doubled last quarter. Outro.";
        let (start, len) = utf16_range_of(text, "burn rate");
        assert_eq!(
            sentence_around_utf16_range(text, start, len).as_deref(),
            Some("Our burn rate doubled last quarter.")
        );
    }

    #[test]
    fn sentence_around_range_at_text_start_and_end() {
        let text = "Churn rose. Then ARR fell";
        let (start, len) = utf16_range_of(text, "Churn");
        assert_eq!(sentence_around_utf16_range(text, start, len).as_deref(), Some("Churn rose."));
        let (start, len) = utf16_range_of(text, "fell");
        assert_eq!(sentence_around_utf16_range(text, start, len).as_deref(), Some("Then ARR fell"));
    }

    #[test]
    fn selection_spanning_two_sentences_returns_both() {
        let text = "A one. B two. C three.";
        let (start, _) = utf16_range_of(text, "one");
        let (end_start, end_len) = utf16_range_of(text, "two");
        let len = end_start + end_len - start;
        assert_eq!(sentence_around_utf16_range(text, start, len).as_deref(), Some("A one. B two."));
    }

    #[test]
    fn utf16_offsets_with_emoji_and_accents_are_mapped() {
        let text = "🚀 Lancement réussi. Le café coûte cher.";
        let (start, len) = utf16_range_of(text, "café");
        assert_eq!(
            sentence_around_utf16_range(text, start, len).as_deref(),
            Some("Le café coûte cher.")
        );
    }

    #[test]
    fn out_of_range_selection_returns_none() {
        assert_eq!(sentence_around_utf16_range("short", 10, 2), None);
        assert_eq!(sentence_around_utf16_range("short", 3, 10), None);
        assert_eq!(sentence_around_utf16_range("short", usize::MAX, 1), None);
    }

    #[test]
    fn offset_inside_surrogate_pair_returns_none() {
        assert_eq!(sentence_around_utf16_range("🚀 go", 1, 1), None);
    }

    #[test]
    fn empty_text_returns_none() {
        assert_eq!(sentence_around_utf16_range("", 0, 0), None);
    }

    #[test]
    fn whitespace_inside_sentence_is_collapsed() {
        let text = "Our   burn\trate  doubled.";
        let (start, len) = utf16_range_of(text, "burn");
        assert_eq!(
            sentence_around_utf16_range(text, start, len).as_deref(),
            Some("Our burn rate doubled.")
        );
    }

    #[test]
    fn utf16_range_from_signed_rejects_negative_values() {
        assert_eq!(Utf16Range::from_signed(3, 4), Some(Utf16Range { start: 3, length: 4 }));
        assert_eq!(Utf16Range::from_signed(0, 0), Some(Utf16Range { start: 0, length: 0 }));
        assert_eq!(Utf16Range::from_signed(-1, 0), None);
        assert_eq!(Utf16Range::from_signed(0, -1), None);
    }

    #[test]
    fn context_window_is_clamped_to_text() {
        let selection = Utf16Range { start: 50, length: 10 };
        assert_eq!(
            context_window_around_selection(selection, 1000, 100),
            Utf16Range { start: 0, length: 160 }
        );
        assert_eq!(
            context_window_around_selection(selection, 70, 100),
            Utf16Range { start: 0, length: 70 }
        );
        assert_eq!(
            context_window_around_selection(Utf16Range { start: 500, length: 5 }, 1000, 100),
            Utf16Range { start: 400, length: 205 }
        );
    }

    #[test]
    fn context_window_handles_selection_past_end_and_overflow() {
        let window = context_window_around_selection(Utf16Range { start: 2000, length: 5 }, 100, 10);
        assert_eq!(window, Utf16Range { start: 90, length: 10 });
        let window =
            context_window_around_selection(Utf16Range { start: usize::MAX, length: usize::MAX }, 5, 1);
        assert_eq!(window, Utf16Range { start: 4, length: 1 });
    }

    #[test]
    fn sentence_in_window_uses_relative_offsets() {
        let full = "Intro. Our churn rose. End.";
        let (start, len) = utf16_range_of(full, "churn");
        let window = Utf16Range { start: 7, length: full.encode_utf16().count() - 7 };
        let window_text: String = String::from_utf16_lossy(&full.encode_utf16().collect::<Vec<_>>()[7..]);
        assert_eq!(
            sentence_around_selection_in_window(&window_text, window, Utf16Range { start, length: len })
                .as_deref(),
            Some("Our churn rose.")
        );
    }

    #[test]
    fn sentence_in_window_rejects_selection_before_window() {
        let window = Utf16Range { start: 10, length: 5 };
        assert_eq!(
            sentence_around_selection_in_window("hello", window, Utf16Range { start: 2, length: 1 }),
            None
        );
    }

    #[test]
    fn utf16_to_byte_conversion() {
        assert_eq!(utf16_offset_to_byte_index("aé🚀b", 0), Some(0));
        assert_eq!(utf16_offset_to_byte_index("aé🚀b", 2), Some(3));
        assert_eq!(utf16_offset_to_byte_index("aé🚀b", 3), None);
        assert_eq!(utf16_offset_to_byte_index("aé🚀b", 4), Some(7));
        assert_eq!(utf16_offset_to_byte_index("aé🚀b", 5), Some(8));
        assert_eq!(utf16_offset_to_byte_index("aé🚀b", 6), None);
    }
}
