//! Lane A — macOS capture: Accessibility (AXSelectedText, AXValue + AXSelectedTextRange),
//! then simulated Cmd+C through the clipboard guard, then OCR (stub) for the context.

mod accessibility;
mod keyboard;
mod pasteboard;

pub use accessibility::MacFocusedTextAccess;
pub use pasteboard::MacPasteboardBackend;

use crate::capture::clipboard_guard::{ClipboardGuardTiming, ClipboardSelectionCopier};
use crate::capture::ocr::{OcrContextRecognizer, platform_context_recognizer};
use crate::capture::pipeline::CapturePipeline;

/// The macOS capture pipeline type.
pub type MacSelectionCapture = CapturePipeline<
    MacFocusedTextAccess,
    ClipboardSelectionCopier<MacPasteboardBackend>,
    OcrContextRecognizer,
>;

/// Builds the macOS pipeline with the given exclusion list.
pub fn new_macos_capture(excluded_apps: Vec<String>) -> MacSelectionCapture {
    let copier = ClipboardSelectionCopier::new(MacPasteboardBackend, ClipboardGuardTiming::default());
    CapturePipeline::new(MacFocusedTextAccess, copier, platform_context_recognizer(), excluded_apps)
}
