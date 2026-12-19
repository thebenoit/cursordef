//! Lane A — Windows capture: UI Automation TextPattern, then simulated Ctrl+C through the
//! clipboard guard, then Windows.Media.Ocr for the context.
//! Paths use `::windows::` because this module is itself named `windows`.

mod clipboard;
mod com;
mod foreground;
mod keyboard;
mod screen_ocr;
mod ui_automation;

pub use clipboard::WindowsClipboardBackend;
pub use screen_ocr::WindowsMediaTextRecognizer;
pub use ui_automation::WindowsFocusedTextAccess;

use crate::capture::clipboard_guard::{ClipboardGuardTiming, ClipboardSelectionCopier};
use crate::capture::ocr::{OcrContextRecognizer, platform_context_recognizer};
use crate::capture::pipeline::CapturePipeline;

/// The Windows capture pipeline type.
pub type WindowsSelectionCapture = CapturePipeline<
    WindowsFocusedTextAccess,
    ClipboardSelectionCopier<WindowsClipboardBackend>,
    OcrContextRecognizer,
>;

/// Builds the Windows pipeline with the given exclusion list (exe names).
pub fn new_windows_capture(excluded_apps: Vec<String>) -> WindowsSelectionCapture {
    let copier = ClipboardSelectionCopier::new(WindowsClipboardBackend, ClipboardGuardTiming::default());
    CapturePipeline::new(WindowsFocusedTextAccess, copier, platform_context_recognizer(), excluded_apps)
}
