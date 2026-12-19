//! Errors raised by the bubble window module (not part of the shared domain contract).

/// Every way showing, hiding or preparing the bubble can fail.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BubbleWindowError {
    /// The window labelled "bubble" is missing from tauri.conf.json or was closed.
    #[error("bubble window \"{0}\" not found")]
    WindowNotFound(String),
    /// macOS: `tauri_nspanel::init()` was not registered on the Tauri builder.
    #[error("tauri-nspanel plugin is not registered")]
    PanelPluginNotRegistered,
    /// `prepare_bubble_window` was not called (or failed) before showing the bubble.
    #[error("bubble window was not prepared")]
    NotPrepared,
    /// The OS reported no monitor at all, so the bubble cannot be placed.
    #[error("no monitor available")]
    NoMonitor,
    /// A window-system call (Tauri, AppKit, Win32) failed.
    #[error("window system error: {0}")]
    WindowSystem(String),
    /// The main thread could not run (or did not answer) the requested window operation.
    #[error("main thread unavailable: {0}")]
    MainThreadUnavailable(String),
    /// The global mouse monitor used for click-outside dismissal could not be installed.
    #[error("click-outside monitor unavailable: {0}")]
    ClickMonitorUnavailable(String),
}

/// Wraps any displayable Tauri/OS error as `BubbleWindowError::WindowSystem`.
pub fn window_system_error(error: impl std::fmt::Display) -> BubbleWindowError {
    BubbleWindowError::WindowSystem(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_system_error_keeps_the_original_message() {
        assert_eq!(
            window_system_error("boom"),
            BubbleWindowError::WindowSystem("boom".to_string())
        );
    }

    #[test]
    fn messages_are_descriptive() {
        assert_eq!(
            BubbleWindowError::WindowNotFound("bubble".into()).to_string(),
            "bubble window \"bubble\" not found"
        );
        assert_eq!(BubbleWindowError::NoMonitor.to_string(), "no monitor available");
    }
}
