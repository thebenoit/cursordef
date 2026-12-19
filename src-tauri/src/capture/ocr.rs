//! Lane A — context fallback: screenshot of the selection area + OS text recognition
//! (Vision / Windows.Media.Ocr). Only the matched sentence leaves this module, never the image.
//!
//! The pure matcher (`extract_sentence_from_ocr_lines`) and the timeout runner are complete.
//! The native recognizers are STUBS for now (see `platform_text_recognizer`): the design only
//! enables OCR if the context probe retains it, and they report `OcrError::Unavailable`.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::capture::sentence::split_into_sentences;
use crate::capture::text_matching::{count_word_bounded_occurrences, normalize_for_matching};
use crate::domain::ScreenRect;

/// OCR budget from the design (R3-3): past this, the lookup goes on "sans contexte".
pub const OCR_TIMEOUT_MS: u64 = 300;

/// Width of the band captured around the cursor when the selection rect is unknown.
pub const CURSOR_BAND_WIDTH: f64 = 900.0;
/// Height of that band (a few text lines above and below the cursor).
pub const CURSOR_BAND_HEIGHT: f64 = 120.0;

/// Why the OS recognizer produced no lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OcrError {
    /// Screen Recording permission (macOS) is not granted.
    PermissionMissing,
    /// No native recognizer is available on this build/OS.
    Unavailable,
    /// Screenshot or recognition failed.
    RecognitionFailed(String),
}

/// OS text recognition of a screen region, one entry per recognized line (top to bottom).
pub trait ScreenTextRecognizer: Send + Sync {
    /// Captures `region` (logical pixels) and returns its text lines.
    fn recognize_lines(&self, region: ScreenRect) -> Result<Vec<String>, OcrError>;
}

/// Finds the sentence around `term` in a recognized screen region.
pub trait ContextRecognizer: Send + Sync {
    /// Returns the sentence containing `term` inside `region`, or `None` ("sans contexte").
    fn recognize_context(&self, region: ScreenRect, term: &str) -> Option<String>;
}

/// `ContextRecognizer` that runs a `ScreenTextRecognizer` under a timeout, then matches lines.
pub struct OcrContextRecognizer {
    recognizer: Arc<dyn ScreenTextRecognizer>,
    timeout: Duration,
}

impl OcrContextRecognizer {
    /// Wraps `recognizer` with the given timeout.
    pub fn new(recognizer: Arc<dyn ScreenTextRecognizer>, timeout: Duration) -> Self {
        Self { recognizer, timeout }
    }
}

impl ContextRecognizer for OcrContextRecognizer {
    /// Recognizes lines within the timeout, then extracts the unique sentence with `term`.
    fn recognize_context(&self, region: ScreenRect, term: &str) -> Option<String> {
        let lines = recognize_lines_with_timeout(Arc::clone(&self.recognizer), region, self.timeout)?;
        extract_sentence_from_ocr_lines(&lines, term)
    }
}

/// Runs recognition on a worker thread; `None` on error or when `timeout` elapses.
/// A timed-out worker is left to finish on its own; its result is dropped.
pub fn recognize_lines_with_timeout(
    recognizer: Arc<dyn ScreenTextRecognizer>,
    region: ScreenRect,
    timeout: Duration,
) -> Option<Vec<String>> {
    let (sender, receiver) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("cursordef-ocr".into())
        .spawn(move || {
            // The receiver may be gone after a timeout; ignoring the send error is intended.
            let _ = sender.send(recognizer.recognize_lines(region));
        });
    // Could not even start a thread: behave like a failed OCR.
    if spawned.is_err() {
        return None;
    }
    receiver.recv_timeout(timeout).ok()?.ok()
}

/// Region captured when the OS does not expose the selection rect: a band centered on the
/// cursor, kept at non-negative coordinates.
pub fn band_around_cursor(cursor_x: f64, cursor_y: f64) -> ScreenRect {
    ScreenRect {
        x: (cursor_x - CURSOR_BAND_WIDTH / 2.0).max(0.0),
        y: (cursor_y - CURSOR_BAND_HEIGHT / 2.0).max(0.0),
        width: CURSOR_BAND_WIDTH,
        height: CURSOR_BAND_HEIGHT,
    }
}

/// Region captured around a known selection rect: widened to whole lines of text on
/// both sides and one line above/below, so the full sentence is likely visible.
pub fn region_around_selection(selection: ScreenRect) -> ScreenRect {
    let line_height = selection.height.max(1.0);
    let center_x = selection.x + selection.width / 2.0;
    let width = (selection.width + CURSOR_BAND_WIDTH).max(CURSOR_BAND_WIDTH);
    ScreenRect {
        x: (center_x - width / 2.0).max(0.0),
        y: (selection.y - line_height).max(0.0),
        width,
        height: line_height * 3.0,
    }
}

/// Finds the single sentence containing `term` in OCR lines. Wrapped lines are joined
/// first; comparison ignores case, accents and whitespace. `None` when the term appears
/// zero times or more than once (ambiguous), per the design.
pub fn extract_sentence_from_ocr_lines(lines: &[String], term: &str) -> Option<String> {
    let normalized_term = normalize_for_matching(term);
    if normalized_term.is_empty() {
        return None;
    }
    let joined = join_wrapped_lines(lines);
    let sentences = split_into_sentences(&joined);
    let (match_count, matching_sentence) = count_term_in_sentences(&sentences, &normalized_term);
    // Exactly one occurrence in the whole region, otherwise we cannot tell which one.
    if match_count == 1 {
        matching_sentence.map(str::to_string)
    } else {
        None
    }
}

/// Total occurrences of the normalized term across sentences, plus the last matching one.
fn count_term_in_sentences<'a>(
    sentences: &[&'a str],
    normalized_term: &str,
) -> (usize, Option<&'a str>) {
    let mut total = 0;
    let mut matching = None;
    for sentence in sentences {
        let count = count_word_bounded_occurrences(&normalize_for_matching(sentence), normalized_term);
        if count > 0 {
            total += count;
            matching = Some(*sentence);
        }
    }
    (total, matching)
}

/// Joins OCR lines into one text: lines are separated by a space, and a word hyphenated
/// at the end of a line (`"manage-"` + `"ment"`) is re-glued without the hyphen.
pub fn join_wrapped_lines(lines: &[String]) -> String {
    let mut joined = String::new();
    for line in lines.iter().map(|line| line.trim()).filter(|line| !line.is_empty()) {
        append_wrapped_line(&mut joined, line);
    }
    joined
}

/// Appends one trimmed line, deciding between a space and a de-hyphenated join.
fn append_wrapped_line(joined: &mut String, line: &str) {
    if joined.is_empty() {
        joined.push_str(line);
    } else if ends_with_line_break_hyphen(joined) && starts_with_lowercase_letter(line) {
        joined.pop();
        joined.push_str(line);
    } else {
        joined.push(' ');
        joined.push_str(line);
    }
}

/// True when text ends with a letter followed by `-` (a word split across lines).
fn ends_with_line_break_hyphen(text: &str) -> bool {
    let mut reversed = text.chars().rev();
    reversed.next() == Some('-') && reversed.next().is_some_and(char::is_alphabetic)
}

/// True when the line starts with a lowercase letter (continuation of a split word).
fn starts_with_lowercase_letter(line: &str) -> bool {
    line.chars().next().is_some_and(char::is_lowercase)
}

/// Native recognizer for the current OS. Currently a stub on every platform.
pub fn platform_text_recognizer() -> Arc<dyn ScreenTextRecognizer> {
    Arc::new(UnavailableTextRecognizer)
}

/// Default OCR context fallback for the current OS, with the design's 300 ms budget.
pub fn platform_context_recognizer() -> OcrContextRecognizer {
    OcrContextRecognizer::new(platform_text_recognizer(), Duration::from_millis(OCR_TIMEOUT_MS))
}

/// STUB recognizer: native Vision (macOS) / Windows.Media.Ocr capture is not implemented yet.
/// On macOS it still reports a missing Screen Recording permission first, so the caller
/// can tell the two situations apart once a real backend lands.
pub struct UnavailableTextRecognizer;

impl ScreenTextRecognizer for UnavailableTextRecognizer {
    /// Always fails: permission missing (macOS) or no backend.
    fn recognize_lines(&self, _region: ScreenRect) -> Result<Vec<String>, OcrError> {
        if !has_screen_recording_permission() {
            return Err(OcrError::PermissionMissing);
        }
        Err(OcrError::Unavailable)
    }
}

/// macOS: Screen Recording permission, checked without prompting the user.
#[cfg(target_os = "macos")]
pub fn has_screen_recording_permission() -> bool {
    objc2_core_graphics::CGPreflightScreenCaptureAccess()
}

/// Other platforms: no screen-capture permission gate.
#[cfg(not(target_os = "macos"))]
pub fn has_screen_recording_permission() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Builds owned lines from string slices.
    fn lines(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|line| line.to_string()).collect()
    }

    /// Recognizer returning fixed lines after an optional delay.
    struct FakeRecognizer {
        result: Result<Vec<String>, OcrError>,
        delay: Duration,
        calls: AtomicUsize,
    }

    impl ScreenTextRecognizer for FakeRecognizer {
        fn recognize_lines(&self, _region: ScreenRect) -> Result<Vec<String>, OcrError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            thread::sleep(self.delay);
            self.result.clone()
        }
    }

    /// Wraps a fake in an `Arc` for the timeout runner.
    fn fake(result: Result<Vec<String>, OcrError>, delay_ms: u64) -> Arc<FakeRecognizer> {
        Arc::new(FakeRecognizer {
            result,
            delay: Duration::from_millis(delay_ms),
            calls: AtomicUsize::new(0),
        })
    }

    const REGION: ScreenRect = ScreenRect { x: 0.0, y: 0.0, width: 100.0, height: 20.0 };

    // --- extract_sentence_from_ocr_lines ---

    #[test]
    fn single_match_returns_its_sentence() {
        let ocr = lines(&["Intro text. Our burn rate doubled.", "Next sentence here."]);
        assert_eq!(
            extract_sentence_from_ocr_lines(&ocr, "burn rate").as_deref(),
            Some("Our burn rate doubled.")
        );
    }

    #[test]
    fn sentence_wrapped_over_lines_is_joined() {
        let ocr = lines(&["File menu", "Our monthly burn", "rate doubled after the", "raise. Other."]);
        assert_eq!(
            extract_sentence_from_ocr_lines(&ocr, "burn rate").as_deref(),
            Some("File menu Our monthly burn rate doubled after the raise.")
        );
    }

    #[test]
    fn hyphenated_word_across_lines_is_reglued() {
        let ocr = lines(&["Better cash manage-", "ment is key."]);
        assert_eq!(
            extract_sentence_from_ocr_lines(&ocr, "management").as_deref(),
            Some("Better cash management is key.")
        );
    }

    #[test]
    fn hyphen_before_capitalized_line_is_kept() {
        assert_eq!(join_wrapped_lines(&lines(&["self-", "Service"])), "self- Service");
    }

    #[test]
    fn matching_ignores_case_and_accents() {
        let ocr = lines(&["Le CAFE coute cher."]);
        assert_eq!(
            extract_sentence_from_ocr_lines(&ocr, "café").as_deref(),
            Some("Le CAFE coute cher.")
        );
        let ocr = lines(&["L'élan vital compte."]);
        assert_eq!(
            extract_sentence_from_ocr_lines(&ocr, "ELAN VITAL").as_deref(),
            Some("L'élan vital compte.")
        );
    }

    #[test]
    fn matching_ignores_extra_whitespace_in_ocr() {
        let ocr = lines(&["Our  burn   rate doubled."]);
        assert_eq!(
            extract_sentence_from_ocr_lines(&ocr, "burn rate").as_deref(),
            Some("Our  burn   rate doubled.")
        );
    }

    #[test]
    fn duplicate_matches_in_different_sentences_return_none() {
        let ocr = lines(&["The burn rate rose.", "The burn rate fell."]);
        assert_eq!(extract_sentence_from_ocr_lines(&ocr, "burn rate"), None);
    }

    #[test]
    fn duplicate_matches_in_same_sentence_return_none() {
        let ocr = lines(&["Churn here and churn there."]);
        assert_eq!(extract_sentence_from_ocr_lines(&ocr, "churn"), None);
    }

    #[test]
    fn no_match_returns_none() {
        let ocr = lines(&["Nothing relevant here."]);
        assert_eq!(extract_sentence_from_ocr_lines(&ocr, "burn rate"), None);
    }

    #[test]
    fn partial_word_is_not_a_match() {
        let ocr = lines(&["We separate concerns."]);
        assert_eq!(extract_sentence_from_ocr_lines(&ocr, "rate"), None);
    }

    #[test]
    fn empty_inputs_return_none() {
        assert_eq!(extract_sentence_from_ocr_lines(&[], "term"), None);
        assert_eq!(extract_sentence_from_ocr_lines(&lines(&["Some text."]), ""), None);
        assert_eq!(extract_sentence_from_ocr_lines(&lines(&["Some text."]), "  "), None);
        assert_eq!(extract_sentence_from_ocr_lines(&lines(&["", "  "]), "term"), None);
    }

    #[test]
    fn join_skips_blank_lines_and_trims() {
        assert_eq!(join_wrapped_lines(&lines(&["  a ", "", "  ", "b"])), "a b");
        assert_eq!(join_wrapped_lines(&[]), "");
    }

    // --- regions ---

    #[test]
    fn cursor_band_is_centered_on_cursor() {
        let band = band_around_cursor(1000.0, 500.0);
        assert_eq!(band.x, 1000.0 - CURSOR_BAND_WIDTH / 2.0);
        assert_eq!(band.y, 500.0 - CURSOR_BAND_HEIGHT / 2.0);
        assert_eq!(band.width, CURSOR_BAND_WIDTH);
        assert_eq!(band.height, CURSOR_BAND_HEIGHT);
    }

    #[test]
    fn cursor_band_is_clamped_at_screen_origin() {
        let band = band_around_cursor(10.0, 5.0);
        assert_eq!((band.x, band.y), (0.0, 0.0));
    }

    #[test]
    fn selection_region_covers_line_above_and_below() {
        let selection = ScreenRect { x: 500.0, y: 300.0, width: 80.0, height: 20.0 };
        let region = region_around_selection(selection);
        assert_eq!(region.y, 280.0);
        assert_eq!(region.height, 60.0);
        assert!(region.x <= selection.x);
        assert!(region.x + region.width >= selection.x + selection.width);
    }

    #[test]
    fn selection_region_handles_zero_height_and_origin() {
        let region = region_around_selection(ScreenRect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 });
        assert_eq!((region.x, region.y), (0.0, 0.0));
        assert_eq!(region.height, 3.0);
    }

    // --- timeout runner ---

    #[test]
    fn recognition_within_timeout_returns_lines() {
        let recognizer = fake(Ok(lines(&["hello"])), 0);
        let result = recognize_lines_with_timeout(recognizer, REGION, Duration::from_millis(500));
        assert_eq!(result, Some(lines(&["hello"])));
    }

    #[test]
    fn recognition_past_timeout_returns_none() {
        let recognizer = fake(Ok(lines(&["late"])), 300);
        let result = recognize_lines_with_timeout(recognizer, REGION, Duration::from_millis(20));
        assert_eq!(result, None);
    }

    #[test]
    fn recognition_error_returns_none() {
        let recognizer = fake(Err(OcrError::PermissionMissing), 0);
        let result = recognize_lines_with_timeout(recognizer, REGION, Duration::from_millis(500));
        assert_eq!(result, None);
    }

    #[test]
    fn context_recognizer_matches_recognized_lines() {
        let recognizer = fake(Ok(lines(&["Our burn rate doubled."])), 0);
        let context = OcrContextRecognizer::new(recognizer.clone(), Duration::from_millis(500));
        assert_eq!(
            context.recognize_context(REGION, "burn rate").as_deref(),
            Some("Our burn rate doubled.")
        );
        assert_eq!(recognizer.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn context_recognizer_times_out_to_none() {
        let recognizer = fake(Ok(lines(&["Our burn rate doubled."])), 300);
        let context = OcrContextRecognizer::new(recognizer, Duration::from_millis(20));
        assert_eq!(context.recognize_context(REGION, "burn rate"), None);
    }

    #[test]
    fn stub_recognizer_never_returns_lines() {
        assert!(UnavailableTextRecognizer.recognize_lines(REGION).is_err());
    }
}
