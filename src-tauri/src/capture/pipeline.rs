//! Lane A — OS-agnostic capture pipeline (design, "Capture et presse-papier"):
//! - WORD: accessibility selected text, else simulated copy;
//! - CONTEXT: accessibility sentence, else OCR around the selection using the word,
//!   else `None` ("sans contexte").
//!
//! The OS backends only answer narrow questions (traits below); every decision lives here.

use crate::capture::ocr::{ContextRecognizer, band_around_cursor, region_around_selection};
use crate::capture::text_matching::{is_same_text_as_term, text_mentions_term};
use crate::domain::{CaptureError, CapturedSelection, MAX_CONTEXT_CHARS, ScreenRect, SelectionCapture};
use crate::privacy::{
    collapse_whitespace, is_excluded_app, prepare_selected_term, truncate_context_around_term,
};

/// `source_app` value when the frontmost app cannot be identified.
pub const UNKNOWN_SOURCE_APP: &str = "unknown";

/// Accessibility / UI Automation queries about the focused element of the frontmost app.
pub trait FocusedTextAccess: Send + Sync {
    /// Fails with `PermissionMissing` when the OS will refuse every capture method.
    fn ensure_capture_permissions(&self) -> Result<(), CaptureError>;
    /// Bundle id (macOS) or exe name (Windows) of the frontmost app.
    fn frontmost_app_identifier(&self) -> Option<String>;
    /// True when the focused element is a password field.
    fn focused_field_is_password(&self) -> bool;
    /// Selected text exposed by accessibility, if any.
    fn selected_text(&self) -> Option<String>;
    /// Sentence (or paragraph) around the selection exposed by accessibility, if any.
    fn selection_context(&self) -> Option<String>;
    /// On-screen rectangle of the selection, in logical pixels.
    fn selection_bounds(&self) -> Option<ScreenRect>;
    /// Mouse cursor position in logical pixels.
    fn cursor_position(&self) -> Option<(f64, f64)>;
}

/// Reads the selection by simulating the copy shortcut (clipboard guarded).
pub trait SelectionCopier: Send + Sync {
    /// Raw copied text, or `Unreadable` / `NothingSelected`.
    fn copy_selected_text(&self) -> Result<String, CaptureError>;
}

/// `SelectionCapture` built from the three platform capabilities and an exclusion list.
pub struct CapturePipeline<A, C, O> {
    accessibility: A,
    copier: C,
    context_recognizer: O,
    excluded_apps: Vec<String>,
}

impl<A, C, O> CapturePipeline<A, C, O>
where
    A: FocusedTextAccess,
    C: SelectionCopier,
    O: ContextRecognizer,
{
    /// Assembles a pipeline; `excluded_apps` holds bundle ids / exe names.
    pub fn new(accessibility: A, copier: C, context_recognizer: O, excluded_apps: Vec<String>) -> Self {
        Self { accessibility, copier, context_recognizer, excluded_apps }
    }

    /// Full capture: guards first (permission, excluded app, password), then word, then context.
    pub fn run(&self) -> Result<CapturedSelection, CaptureError> {
        self.accessibility.ensure_capture_permissions()?;
        let source_app = self.resolve_source_app();
        self.reject_excluded_app(&source_app)?;
        self.reject_password_field()?;
        let term = self.capture_term()?;
        let anchor = self.accessibility.selection_bounds().filter(is_plausible_screen_rect);
        let context = self.capture_context(&term, anchor);
        Ok(CapturedSelection { term, context, source_app, anchor })
    }

    /// Frontmost app identifier, or `UNKNOWN_SOURCE_APP`.
    fn resolve_source_app(&self) -> String {
        self.accessibility
            .frontmost_app_identifier()
            .map(|identifier| identifier.trim().to_string())
            .filter(|identifier| !identifier.is_empty())
            .unwrap_or_else(|| UNKNOWN_SOURCE_APP.to_string())
    }

    /// Stops before touching the selection when the app is on the exclusion list.
    fn reject_excluded_app(&self, source_app: &str) -> Result<(), CaptureError> {
        if is_excluded_app(source_app, &self.excluded_apps) {
            return Err(CaptureError::ExcludedApp);
        }
        Ok(())
    }

    /// Stops before reading or copying anything from a password field.
    fn reject_password_field(&self) -> Result<(), CaptureError> {
        if self.accessibility.focused_field_is_password() {
            return Err(CaptureError::PasswordField);
        }
        Ok(())
    }

    /// WORD pipeline: accessibility text when non-blank, otherwise the simulated copy.
    fn capture_term(&self) -> Result<String, CaptureError> {
        let from_accessibility = self
            .accessibility
            .selected_text()
            .filter(|text| !text.trim().is_empty());
        let raw_selection = match from_accessibility {
            Some(text) => text,
            None => self.copier.copy_selected_text()?,
        };
        prepare_selected_term(&raw_selection)
    }

    /// CONTEXT pipeline: accessibility, then OCR, then none; truncated around the term.
    fn capture_context(&self, term: &str, anchor: Option<ScreenRect>) -> Option<String> {
        let context = self
            .accessibility
            .selection_context()
            .and_then(|context| usable_context(&context, term))
            .or_else(|| self.context_from_ocr(term, anchor))?;
        Some(truncate_context_around_term(&context, term, MAX_CONTEXT_CHARS))
    }

    /// OCR of the selection rect (or a band around the cursor), filtered like accessibility.
    fn context_from_ocr(&self, term: &str, anchor: Option<ScreenRect>) -> Option<String> {
        let region = ocr_region(anchor, self.accessibility.cursor_position())?;
        let context = self.context_recognizer.recognize_context(region, term)?;
        usable_context(&context, term)
    }
}

impl<A, C, O> SelectionCapture for CapturePipeline<A, C, O>
where
    A: FocusedTextAccess,
    C: SelectionCopier,
    O: ContextRecognizer,
{
    /// Delegates to `CapturePipeline::run`.
    fn capture_selection(&self) -> Result<CapturedSelection, CaptureError> {
        self.run()
    }
}

/// Region to OCR: around the selection when known, else a band around the cursor.
pub fn ocr_region(anchor: Option<ScreenRect>, cursor: Option<(f64, f64)>) -> Option<ScreenRect> {
    match (anchor, cursor) {
        (Some(selection), _) => Some(region_around_selection(selection)),
        (None, Some((x, y))) => Some(band_around_cursor(x, y)),
        (None, None) => None,
    }
}

/// Rejects the empty/garbage rects some apps report (`{0,0,0,0}`, NaN, negative size).
pub fn is_plausible_screen_rect(rect: &ScreenRect) -> bool {
    let values = [rect.x, rect.y, rect.width, rect.height];
    values.iter().all(|value| value.is_finite())
        && rect.width >= 0.0
        && rect.height >= 0.0
        && (rect.width > 0.0 || rect.height > 0.0)
}

/// Keeps a context only if it contains the term and says more than the term itself.
pub fn usable_context(context: &str, term: &str) -> Option<String> {
    let context = collapse_whitespace(context);
    if context.is_empty() || !text_mentions_term(&context, term) || is_same_text_as_term(&context, term)
    {
        return None;
    }
    Some(context)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::privacy::default_excluded_apps;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Accessibility answers fixed per test.
    #[derive(Default)]
    struct FakeAccessibility {
        permission_error: Option<CaptureError>,
        app: Option<String>,
        password: bool,
        selected: Option<String>,
        context: Option<String>,
        bounds: Option<ScreenRect>,
        cursor: Option<(f64, f64)>,
    }

    impl FocusedTextAccess for FakeAccessibility {
        fn ensure_capture_permissions(&self) -> Result<(), CaptureError> {
            self.permission_error.clone().map_or(Ok(()), Err)
        }
        fn frontmost_app_identifier(&self) -> Option<String> {
            self.app.clone()
        }
        fn focused_field_is_password(&self) -> bool {
            self.password
        }
        fn selected_text(&self) -> Option<String> {
            self.selected.clone()
        }
        fn selection_context(&self) -> Option<String> {
            self.context.clone()
        }
        fn selection_bounds(&self) -> Option<ScreenRect> {
            self.bounds
        }
        fn cursor_position(&self) -> Option<(f64, f64)> {
            self.cursor
        }
    }

    /// Copier returning a fixed result and counting calls.
    struct FakeCopier {
        result: Result<String, CaptureError>,
        calls: AtomicUsize,
    }

    impl SelectionCopier for FakeCopier {
        fn copy_selected_text(&self) -> Result<String, CaptureError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.result.clone()
        }
    }

    /// OCR returning a fixed context and recording the requested regions.
    struct FakeOcr {
        result: Option<String>,
        regions: Mutex<Vec<ScreenRect>>,
    }

    impl ContextRecognizer for FakeOcr {
        fn recognize_context(&self, region: ScreenRect, _term: &str) -> Option<String> {
            if let Ok(mut regions) = self.regions.lock() {
                regions.push(region);
            }
            self.result.clone()
        }
    }

    /// Test harness: a pipeline plus handles to its fakes' journals.
    type TestPipeline = CapturePipeline<FakeAccessibility, FakeCopier, FakeOcr>;

    const RECT: ScreenRect = ScreenRect { x: 400.0, y: 300.0, width: 60.0, height: 18.0 };

    /// Builds a pipeline with the default exclusion list.
    fn pipeline(
        accessibility: FakeAccessibility,
        copy: Result<&str, CaptureError>,
        ocr: Option<&str>,
    ) -> TestPipeline {
        let copier = FakeCopier { result: copy.map(str::to_string), calls: AtomicUsize::new(0) };
        let ocr = FakeOcr { result: ocr.map(str::to_string), regions: Mutex::new(Vec::new()) };
        CapturePipeline::new(accessibility, copier, ocr, default_excluded_apps())
    }

    /// Accessibility of a normal app with nothing exposed.
    fn plain_app() -> FakeAccessibility {
        FakeAccessibility { app: Some("com.apple.Safari".into()), ..Default::default() }
    }

    /// Number of OCR requests made by the pipeline.
    fn ocr_calls(pipeline: &TestPipeline) -> usize {
        pipeline.context_recognizer.regions.lock().map(|r| r.len()).unwrap_or(0)
    }

    // --- guards ---

    #[test]
    fn missing_permission_stops_everything() {
        let accessibility = FakeAccessibility {
            permission_error: Some(CaptureError::PermissionMissing("accessibility".into())),
            ..plain_app()
        };
        let p = pipeline(accessibility, Ok("x"), None);
        assert_eq!(p.run(), Err(CaptureError::PermissionMissing("accessibility".into())));
        assert_eq!(p.copier.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn excluded_app_is_rejected_before_any_read() {
        let accessibility = FakeAccessibility {
            app: Some("com.1password.1password".into()),
            selected: Some("secret".into()),
            ..Default::default()
        };
        let p = pipeline(accessibility, Ok("secret"), None);
        assert_eq!(p.run(), Err(CaptureError::ExcludedApp));
        assert_eq!(p.copier.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn password_field_is_never_captured() {
        let accessibility = FakeAccessibility { password: true, ..plain_app() };
        let p = pipeline(accessibility, Ok("hunter2"), Some("hunter2 ctx"));
        assert_eq!(p.run(), Err(CaptureError::PasswordField));
        assert_eq!(p.copier.calls.load(Ordering::SeqCst), 0);
        assert_eq!(ocr_calls(&p), 0);
    }

    #[test]
    fn unknown_app_gets_placeholder_identifier() {
        let accessibility = FakeAccessibility {
            app: Some("  ".into()),
            selected: Some("churn".into()),
            ..Default::default()
        };
        let captured = pipeline(accessibility, Ok("x"), None).run();
        assert_eq!(captured.map(|c| c.source_app), Ok(UNKNOWN_SOURCE_APP.to_string()));
    }

    // --- word pipeline ---

    #[test]
    fn accessibility_text_is_used_without_copy() {
        let accessibility = FakeAccessibility { selected: Some(" (burn rate), ".into()), ..plain_app() };
        let p = pipeline(accessibility, Ok("other"), None);
        assert_eq!(p.run().map(|c| c.term), Ok("burn rate".to_string()));
        assert_eq!(p.copier.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn blank_accessibility_text_falls_back_to_copy() {
        let accessibility = FakeAccessibility { selected: Some("  ".into()), ..plain_app() };
        let p = pipeline(accessibility, Ok("EBITDA"), None);
        assert_eq!(p.run().map(|c| c.term), Ok("EBITDA".to_string()));
        assert_eq!(p.copier.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn missing_accessibility_text_falls_back_to_copy() {
        let p = pipeline(plain_app(), Ok("churn"), None);
        assert_eq!(p.run().map(|c| c.term), Ok("churn".to_string()));
    }

    #[test]
    fn failed_copy_is_unreadable() {
        let p = pipeline(plain_app(), Err(CaptureError::Unreadable), None);
        assert_eq!(p.run(), Err(CaptureError::Unreadable));
    }

    #[test]
    fn empty_copy_is_nothing_selected() {
        let p = pipeline(plain_app(), Err(CaptureError::NothingSelected), None);
        assert_eq!(p.run(), Err(CaptureError::NothingSelected));
    }

    #[test]
    fn punctuation_only_copy_is_nothing_selected() {
        let p = pipeline(plain_app(), Ok(" ... "), None);
        assert_eq!(p.run(), Err(CaptureError::NothingSelected));
    }

    #[test]
    fn long_accessibility_selection_is_too_long() {
        let long = vec!["word"; 31].join(" ");
        let accessibility = FakeAccessibility { selected: Some(long), ..plain_app() };
        assert_eq!(pipeline(accessibility, Ok("x"), None).run(), Err(CaptureError::SelectionTooLong));
    }

    #[test]
    fn long_copied_selection_is_too_long() {
        let long = vec!["word"; 31].join(" ");
        assert_eq!(pipeline(plain_app(), Ok(&long), None).run(), Err(CaptureError::SelectionTooLong));
    }

    // --- context pipeline ---

    #[test]
    fn accessibility_context_is_used_without_ocr() {
        let accessibility = FakeAccessibility {
            selected: Some("burn rate".into()),
            context: Some("Our burn rate\ndoubled.".into()),
            bounds: Some(RECT),
            ..plain_app()
        };
        let p = pipeline(accessibility, Ok("x"), Some("ocr burn rate"));
        let captured = p.run();
        assert_eq!(captured.clone().map(|c| c.context), Ok(Some("Our burn rate doubled.".into())));
        assert_eq!(captured.map(|c| c.anchor), Ok(Some(RECT)));
        assert_eq!(ocr_calls(&p), 0);
    }

    #[test]
    fn ocr_runs_when_accessibility_has_no_context_even_after_copy() {
        let accessibility = FakeAccessibility { bounds: Some(RECT), ..plain_app() };
        let p = pipeline(accessibility, Ok("burn rate"), Some("Our burn rate doubled."));
        assert_eq!(p.run().map(|c| c.context), Ok(Some("Our burn rate doubled.".into())));
        assert_eq!(ocr_calls(&p), 1);
    }

    #[test]
    fn accessibility_context_without_term_falls_back_to_ocr() {
        let accessibility = FakeAccessibility {
            context: Some("Unrelated sentence.".into()),
            cursor: Some((100.0, 100.0)),
            ..plain_app()
        };
        let p = pipeline(accessibility, Ok("churn"), Some("Monthly churn is 2%."));
        assert_eq!(p.run().map(|c| c.context), Ok(Some("Monthly churn is 2%.".into())));
    }

    #[test]
    fn context_equal_to_term_counts_as_no_context() {
        let accessibility = FakeAccessibility {
            selected: Some("burn rate".into()),
            context: Some(" Burn  rate ".into()),
            ..plain_app()
        };
        let p = pipeline(accessibility, Ok("x"), None);
        assert_eq!(p.run().map(|c| c.context), Ok(None));
    }

    #[test]
    fn ocr_context_equal_to_term_is_discarded() {
        let accessibility = FakeAccessibility { cursor: Some((10.0, 10.0)), ..plain_app() };
        let p = pipeline(accessibility, Ok("churn"), Some("Churn"));
        assert_eq!(p.run().map(|c| c.context), Ok(None));
    }

    #[test]
    fn no_context_anywhere_is_sans_contexte() {
        let accessibility = FakeAccessibility { cursor: Some((10.0, 10.0)), ..plain_app() };
        let p = pipeline(accessibility, Ok("churn"), None);
        let captured = p.run();
        assert_eq!(captured.clone().map(|c| c.term), Ok("churn".into()));
        assert_eq!(captured.map(|c| c.context), Ok(None));
    }

    #[test]
    fn no_rect_and_no_cursor_skips_ocr() {
        let p = pipeline(plain_app(), Ok("churn"), Some("Monthly churn is 2%."));
        assert_eq!(p.run().map(|c| c.context), Ok(None));
        assert_eq!(ocr_calls(&p), 0);
    }

    #[test]
    fn ocr_uses_selection_region_when_rect_known() {
        let accessibility = FakeAccessibility { bounds: Some(RECT), cursor: Some((1.0, 1.0)), ..plain_app() };
        let p = pipeline(accessibility, Ok("churn"), None);
        let _ = p.run();
        let regions = p.context_recognizer.regions.lock().map(|r| r.clone()).unwrap_or_default();
        assert_eq!(regions, vec![region_around_selection(RECT)]);
    }

    #[test]
    fn ocr_uses_cursor_band_without_rect() {
        let accessibility = FakeAccessibility { cursor: Some((800.0, 600.0)), ..plain_app() };
        let p = pipeline(accessibility, Ok("churn"), None);
        let _ = p.run();
        let regions = p.context_recognizer.regions.lock().map(|r| r.clone()).unwrap_or_default();
        assert_eq!(regions, vec![band_around_cursor(800.0, 600.0)]);
    }

    #[test]
    fn long_context_is_truncated_around_term() {
        let context = format!("{} burn rate {}", "a ".repeat(600), "b ".repeat(600));
        let accessibility = FakeAccessibility {
            selected: Some("burn rate".into()),
            context: Some(context),
            ..plain_app()
        };
        let captured = pipeline(accessibility, Ok("x"), None).run();
        let context = captured.ok().and_then(|c| c.context).unwrap_or_default();
        assert!(context.chars().count() <= MAX_CONTEXT_CHARS);
        assert!(context.contains("burn rate"));
    }

    #[test]
    fn capture_selection_trait_delegates_to_run() {
        let accessibility = FakeAccessibility { selected: Some("ARR".into()), ..plain_app() };
        let capture: Box<dyn SelectionCapture> = Box::new(pipeline(accessibility, Ok("x"), None));
        assert_eq!(capture.capture_selection().map(|c| c.term), Ok("ARR".to_string()));
    }

    // --- helpers ---

    #[test]
    fn usable_context_table() {
        assert_eq!(usable_context("Our churn rose.", "churn"), Some("Our churn rose.".into()));
        assert_eq!(usable_context("  ", "churn"), None);
        assert_eq!(usable_context("Other text.", "churn"), None);
        assert_eq!(usable_context("CHURN", "churn"), None);
        assert_eq!(usable_context("Le café ferme.", "cafe"), Some("Le café ferme.".into()));
    }

    #[test]
    fn implausible_anchor_is_dropped_and_cursor_band_used() {
        let accessibility = FakeAccessibility {
            selected: Some("churn".into()),
            bounds: Some(ScreenRect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 }),
            cursor: Some((300.0, 300.0)),
            ..plain_app()
        };
        let p = pipeline(accessibility, Ok("x"), None);
        assert_eq!(p.run().map(|c| c.anchor), Ok(None));
        let regions = p.context_recognizer.regions.lock().map(|r| r.clone()).unwrap_or_default();
        assert_eq!(regions, vec![band_around_cursor(300.0, 300.0)]);
    }

    #[test]
    fn plausible_rect_table() {
        let rect = |x, y, width, height| ScreenRect { x, y, width, height };
        assert!(is_plausible_screen_rect(&rect(10.0, 10.0, 50.0, 18.0)));
        assert!(is_plausible_screen_rect(&rect(-1200.0, 10.0, 50.0, 18.0)));
        assert!(is_plausible_screen_rect(&rect(10.0, 10.0, 0.0, 18.0)));
        assert!(!is_plausible_screen_rect(&rect(0.0, 0.0, 0.0, 0.0)));
        assert!(!is_plausible_screen_rect(&rect(10.0, 10.0, -5.0, 18.0)));
        assert!(!is_plausible_screen_rect(&rect(f64::NAN, 10.0, 5.0, 18.0)));
        assert!(!is_plausible_screen_rect(&rect(10.0, 10.0, f64::INFINITY, 18.0)));
    }

    #[test]
    fn ocr_region_table() {
        assert_eq!(ocr_region(Some(RECT), Some((1.0, 1.0))), Some(region_around_selection(RECT)));
        assert_eq!(ocr_region(None, Some((500.0, 500.0))), Some(band_around_cursor(500.0, 500.0)));
        assert_eq!(ocr_region(None, None), None);
    }
}
