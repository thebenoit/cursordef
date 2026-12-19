//! Lane A — capture: word + context pipelines behind `domain::SelectionCapture`.
//! Exposes `platform_capture()` returning the implementation for the current OS.
//!
//! `capture_selection` blocks (modifier release wait, up to ~300 ms copy detection,
//! up to ~300 ms OCR): call it off the main/UI thread.

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;
pub mod clipboard_guard;
pub mod ocr;
pub mod pipeline;
pub mod sentence;
pub mod text_matching;
pub mod windows_logic;

use crate::domain::{CaptureError, CapturedSelection, SelectionCapture};
use crate::privacy::default_excluded_apps;

/// Capture implementation for the current OS, with the default exclusion list.
pub fn platform_capture() -> Box<dyn SelectionCapture> {
    platform_capture_with_excluded_apps(default_excluded_apps())
}

/// Capture implementation for the current OS, with a custom exclusion list
/// (bundle ids on macOS, exe names on Windows).
#[cfg(target_os = "macos")]
pub fn platform_capture_with_excluded_apps(excluded_apps: Vec<String>) -> Box<dyn SelectionCapture> {
    Box::new(macos::new_macos_capture(excluded_apps))
}

/// Capture implementation for the current OS, with a custom exclusion list
/// (bundle ids on macOS, exe names on Windows).
#[cfg(target_os = "windows")]
pub fn platform_capture_with_excluded_apps(excluded_apps: Vec<String>) -> Box<dyn SelectionCapture> {
    Box::new(windows::new_windows_capture(excluded_apps))
}

/// Unsupported OS: every capture is unreadable.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn platform_capture_with_excluded_apps(_excluded_apps: Vec<String>) -> Box<dyn SelectionCapture> {
    Box::new(UnsupportedPlatformCapture)
}

/// Placeholder capture for operating systems outside the v1 scope.
pub struct UnsupportedPlatformCapture;

impl SelectionCapture for UnsupportedPlatformCapture {
    /// Always `Unreadable`.
    fn capture_selection(&self) -> Result<CapturedSelection, CaptureError> {
        Err(CaptureError::Unreadable)
    }
}
