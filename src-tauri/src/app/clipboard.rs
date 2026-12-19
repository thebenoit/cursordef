//! "Copier" in the bubble: writes plain text to the system clipboard from Rust
//! (the bubble never has focus, so the web clipboard API cannot be used).

/// Writes `text` to the clipboard; blank text is refused with a French message.
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("Rien à copier.".to_string());
    }
    platform::write_clipboard_text(text)
}

/// French error for a clipboard write the OS refused.
fn clipboard_write_error(reason: &str) -> String {
    format!("Impossible de copier le texte ({reason}).")
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::NSString;

    use super::clipboard_write_error;

    /// Replaces the general pasteboard content with `text`.
    pub fn write_clipboard_text(text: &str) -> Result<(), String> {
        let pasteboard = NSPasteboard::generalPasteboard();
        // `setString:forType:` only adds a type: the old items must be cleared first.
        pasteboard.clearContents();
        // SAFETY: `NSPasteboardTypeString` is an immutable AppKit constant.
        let text_type = unsafe { NSPasteboardTypeString };
        if pasteboard.setString_forType(&NSString::from_str(text), text_type) {
            Ok(())
        } else {
            Err(clipboard_write_error("le presse-papier a refusé le texte"))
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::thread::sleep;
    use std::time::Duration;

    use ::windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
    use ::windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use ::windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use ::windows::Win32::System::Ole::CF_UNICODETEXT;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
    };
    use ::windows::core::w;

    use super::clipboard_write_error;

    /// `OpenClipboard` attempts while another app holds the clipboard (10 ms apart).
    const OPEN_CLIPBOARD_ATTEMPTS: u32 = 10;
    const OPEN_CLIPBOARD_RETRY_INTERVAL: Duration = Duration::from_millis(10);

    /// Writes `text` as `CF_UNICODETEXT`, owned by a temporary message-only window
    /// (`SetClipboardData` fails when the clipboard has no owner).
    pub fn write_clipboard_text(text: &str) -> Result<(), String> {
        let owner = MessageOnlyWindow::create()?;
        let _clipboard = OpenClipboardGuard::open(owner.handle)?;
        // SAFETY: the clipboard is open and owned by `owner`.
        unsafe { EmptyClipboard() }.map_err(|error| clipboard_write_error(&error.to_string()))?;
        set_unicode_text(&utf16_with_nul(text))
    }

    /// UTF-16 code units of `text` followed by the terminating NUL.
    fn utf16_with_nul(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Hands a global copy of `units` to the clipboard (freed by us if the clipboard refuses it).
    fn set_unicode_text(units: &[u16]) -> Result<(), String> {
        let memory = allocate_global_units(units)?;
        // SAFETY: the clipboard is open and emptied by us; on success it owns `memory`.
        let result =
            unsafe { SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))) };
        if let Err(error) = result {
            // SAFETY: ownership did not transfer, so the block is still ours.
            let _ = unsafe { GlobalFree(Some(memory)) };
            return Err(clipboard_write_error(&error.to_string()));
        }
        Ok(())
    }

    /// Movable global memory block holding a copy of `units`.
    fn allocate_global_units(units: &[u16]) -> Result<HGLOBAL, String> {
        let byte_len = std::mem::size_of_val(units);
        // SAFETY: plain allocation.
        let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) }
            .map_err(|error| clipboard_write_error(&error.to_string()))?;
        // SAFETY: freshly allocated block.
        let pointer = unsafe { GlobalLock(memory) } as *mut u16;
        if pointer.is_null() {
            // SAFETY: we own the block and never handed it out.
            let _ = unsafe { GlobalFree(Some(memory)) };
            return Err(clipboard_write_error("GlobalLock"));
        }
        // SAFETY: the block holds `units.len()` u16 values and does not overlap `units`.
        unsafe { std::ptr::copy_nonoverlapping(units.as_ptr(), pointer, units.len()) };
        // SAFETY: balances the lock above.
        let _ = unsafe { GlobalUnlock(memory) };
        Ok(memory)
    }

    /// Keeps the clipboard open for the guard's lifetime.
    struct OpenClipboardGuard;

    impl OpenClipboardGuard {
        /// Opens the clipboard for `owner`, retrying briefly while another process holds it.
        fn open(owner: HWND) -> Result<Self, String> {
            for _ in 0..OPEN_CLIPBOARD_ATTEMPTS {
                // SAFETY: `owner` is a live window of this thread.
                if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                    return Ok(Self);
                }
                sleep(OPEN_CLIPBOARD_RETRY_INTERVAL);
            }
            Err(clipboard_write_error("presse-papier occupé"))
        }
    }

    impl Drop for OpenClipboardGuard {
        /// Closes the clipboard opened by `open`.
        fn drop(&mut self) {
            // SAFETY: paired with a successful `OpenClipboard`.
            let _ = unsafe { CloseClipboard() };
        }
    }

    /// Hidden message-only window used as clipboard owner.
    struct MessageOnlyWindow {
        handle: HWND,
    }

    impl MessageOnlyWindow {
        /// Creates a message-only `STATIC` window on the current thread.
        fn create() -> Result<Self, String> {
            // SAFETY: system class, message-only parent, no creation parameters.
            let handle = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!("cursordef-copy"),
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
            }
            .map_err(|error| clipboard_write_error(&error.to_string()))?;
            Ok(Self { handle })
        }
    }

    impl Drop for MessageOnlyWindow {
        /// Destroys the window; the text stays on the clipboard (it is not delay-rendered).
        fn drop(&mut self) {
            // SAFETY: created by this thread and destroyed once.
            let _ = unsafe { DestroyWindow(self.handle) };
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn utf16_text_is_nul_terminated() {
            assert_eq!(utf16_with_nul("é"), vec![0x00E9, 0]);
            assert_eq!(utf16_with_nul(""), vec![0]);
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::clipboard_write_error;

    /// Unsupported OS: copying is unavailable.
    pub fn write_clipboard_text(_text: &str) -> Result<(), String> {
        Err(clipboard_write_error("système non pris en charge"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_text_is_refused_before_touching_the_clipboard() {
        assert_eq!(
            copy_text_to_clipboard("   "),
            Err("Rien à copier.".to_string())
        );
        assert_eq!(
            copy_text_to_clipboard(""),
            Err("Rien à copier.".to_string())
        );
    }

    #[test]
    fn write_errors_explain_the_reason_in_french() {
        assert_eq!(
            clipboard_write_error("occupé"),
            "Impossible de copier le texte (occupé)."
        );
    }
}
