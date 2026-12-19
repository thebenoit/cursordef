//! Lane A — capture: word + context pipelines behind `domain::SelectionCapture`.
//! Exposes `platform_capture()` returning the implementation for the current OS.

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;
pub mod clipboard_guard;
pub mod ocr;
