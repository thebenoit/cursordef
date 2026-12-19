//! Lane A — Win32 clipboard backend for the clipboard guard: sequence number, save/restore
//! of every HGLOBAL format, `CF_UNICODETEXT` read, Ctrl+C.

use std::time::Duration;

use ::windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use ::windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardSequenceNumber, OpenClipboard, SetClipboardData,
};
use ::windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use ::windows::Win32::System::Ole::CF_UNICODETEXT;
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use ::windows::core::w;

use crate::capture::clipboard_guard::{
    ChangeCount, ClipboardBackend, ClipboardError, SystemClock, poll_until_true,
};
use crate::capture::windows::keyboard::{send_control_c, wait_until_modifiers_released};
use crate::capture::windows_logic::{
    decode_utf16_until_nul, is_restorable_clipboard_format, utf16_units_from_le_bytes,
};

/// How long to retry `OpenClipboard` while another app holds the clipboard.
const OPEN_CLIPBOARD_TIMEOUT: Duration = Duration::from_millis(100);
/// Delay between two `OpenClipboard` attempts.
const OPEN_CLIPBOARD_RETRY_INTERVAL: Duration = Duration::from_millis(10);

/// One clipboard format and the bytes of its HGLOBAL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedClipboardFormat {
    pub format: u32,
    pub bytes: Vec<u8>,
}

/// Stateless backend over the Win32 clipboard.
pub struct WindowsClipboardBackend;

impl ClipboardBackend for WindowsClipboardBackend {
    type Snapshot = Vec<SavedClipboardFormat>;

    /// Polls the modifier keys until released.
    fn wait_until_modifiers_released(&self, timeout: Duration) -> bool {
        wait_until_modifiers_released(timeout)
    }

    /// `GetClipboardSequenceNumber`; 0 means the window station denies clipboard access.
    fn change_count(&self) -> Result<ChangeCount, ClipboardError> {
        // SAFETY: no preconditions.
        match unsafe { GetClipboardSequenceNumber() } {
            0 => Err(ClipboardError("no clipboard access".into())),
            sequence => Ok(ChangeCount::from(sequence)),
        }
    }

    /// Copies every restorable format (GDI/private formats are skipped, see `windows_logic`).
    fn save_all_formats(&self) -> Result<Self::Snapshot, ClipboardError> {
        let _clipboard = OpenClipboardGuard::open(None)?;
        Ok(enumerate_clipboard_formats()
            .into_iter()
            .filter(|format| is_restorable_clipboard_format(*format))
            .filter_map(|format| {
                read_global_format_bytes(format).map(|bytes| SavedClipboardFormat { format, bytes })
            })
            .collect())
    }

    /// Sends Ctrl+C.
    fn send_copy_shortcut(&self) -> Result<(), ClipboardError> {
        send_control_c()
    }

    /// Reads `CF_UNICODETEXT`; `None` when the clipboard has no text.
    fn read_text(&self) -> Result<Option<String>, ClipboardError> {
        let _clipboard = OpenClipboardGuard::open(None)?;
        let Some(bytes) = read_global_format_bytes(u32::from(CF_UNICODETEXT.0)) else {
            return Ok(None);
        };
        Ok(Some(decode_utf16_until_nul(&utf16_units_from_le_bytes(&bytes))))
    }

    /// Empties the clipboard (owned by a hidden window, as `SetClipboardData` requires)
    /// and writes every saved format back.
    fn restore_formats(&self, snapshot: Self::Snapshot) -> Result<(), ClipboardError> {
        let owner = MessageOnlyWindow::create()?;
        let _clipboard = OpenClipboardGuard::open(Some(owner.handle))?;
        // SAFETY: the clipboard is open and owned by `owner`.
        unsafe { EmptyClipboard() }.map_err(|error| ClipboardError(error.to_string()))?;
        let failures = snapshot.iter().filter(|saved| write_global_format(saved).is_err()).count();
        // Partial restores are kept; only a total failure is reported.
        if !snapshot.is_empty() && failures == snapshot.len() {
            return Err(ClipboardError("no clipboard format could be restored".into()));
        }
        Ok(())
    }
}

/// Keeps the clipboard open for the guard's lifetime.
struct OpenClipboardGuard;

impl OpenClipboardGuard {
    /// Opens the clipboard, retrying briefly while another process holds it.
    fn open(owner: Option<HWND>) -> Result<Self, ClipboardError> {
        let opened = poll_until_true(
            &SystemClock::new(),
            OPEN_CLIPBOARD_TIMEOUT,
            OPEN_CLIPBOARD_RETRY_INTERVAL,
            // SAFETY: `owner` is either `None` or a live window of this thread.
            || unsafe { OpenClipboard(owner) }.is_ok(),
        );
        if opened { Ok(Self) } else { Err(ClipboardError("clipboard busy".into())) }
    }
}

impl Drop for OpenClipboardGuard {
    /// Closes the clipboard opened by `open`.
    fn drop(&mut self) {
        // SAFETY: paired with a successful `OpenClipboard`.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Hidden message-only window used as clipboard owner during a restore.
struct MessageOnlyWindow {
    handle: HWND,
}

impl MessageOnlyWindow {
    /// Creates a message-only `STATIC` window on the current thread.
    fn create() -> Result<Self, ClipboardError> {
        // SAFETY: system class, message-only parent, no creation parameters.
        let handle = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("cursordef-clipboard"),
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
        .map_err(|error| ClipboardError(error.to_string()))?;
        Ok(Self { handle })
    }
}

impl Drop for MessageOnlyWindow {
    /// Destroys the window; the clipboard data stays (it is not delay-rendered).
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread and is destroyed once.
        let _ = unsafe { DestroyWindow(self.handle) };
    }
}

/// Every format currently on the (open) clipboard, in enumeration order.
fn enumerate_clipboard_formats() -> Vec<u32> {
    let mut formats = Vec::new();
    let mut format = 0u32;
    loop {
        // SAFETY: the clipboard is open; 0 ends the enumeration (or signals an error).
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            return formats;
        }
        formats.push(format);
    }
}

/// Bytes of one HGLOBAL-backed format; `None` if absent or unreadable.
fn read_global_format_bytes(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open; the handle stays owned by the clipboard.
    let handle = unsafe { GetClipboardData(format) }.ok()?;
    let memory = HGLOBAL(handle.0);
    // SAFETY: `memory` is the clipboard's HGLOBAL for a restorable format.
    let size = unsafe { GlobalSize(memory) };
    if size == 0 {
        return None;
    }
    copy_locked_global_memory(memory, size)
}

/// Locks an HGLOBAL, copies `size` bytes, unlocks.
fn copy_locked_global_memory(memory: HGLOBAL, size: usize) -> Option<Vec<u8>> {
    // SAFETY: valid HGLOBAL; a null pointer means the lock failed.
    let pointer = unsafe { GlobalLock(memory) } as *const u8;
    if pointer.is_null() {
        return None;
    }
    // SAFETY: the locked block is at least `size` bytes (GlobalSize).
    let bytes = unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec();
    // SAFETY: balances the lock above; "error" here only reports the final unlock.
    let _ = unsafe { GlobalUnlock(memory) };
    Some(bytes)
}

/// Allocates an HGLOBAL with the saved bytes and hands it to the clipboard.
fn write_global_format(saved: &SavedClipboardFormat) -> Result<(), ClipboardError> {
    let memory = allocate_global_copy(&saved.bytes)?;
    // SAFETY: the clipboard is open and emptied by us; on success it owns `memory`.
    let result = unsafe { SetClipboardData(saved.format, Some(HANDLE(memory.0))) };
    if let Err(error) = result {
        // Ownership did not transfer: free the block ourselves.
        // SAFETY: `memory` was allocated above and is not owned by anyone else.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(ClipboardError(error.to_string()));
    }
    Ok(())
}

/// Movable global memory block holding a copy of `bytes` (at least 1 byte).
fn allocate_global_copy(bytes: &[u8]) -> Result<HGLOBAL, ClipboardError> {
    // SAFETY: plain allocation.
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }
        .map_err(|error| ClipboardError(error.to_string()))?;
    // SAFETY: freshly allocated block.
    let pointer = unsafe { GlobalLock(memory) } as *mut u8;
    if pointer.is_null() {
        // SAFETY: we own the block and never handed it out.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(ClipboardError("GlobalLock failed".into()));
    }
    // SAFETY: the block holds at least `bytes.len()` bytes and does not overlap `bytes`.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer, bytes.len()) };
    // SAFETY: balances the lock above.
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(memory)
}