//! Windows bubble: no-activate/tool/topmost extended styles, `SW_SHOWNOACTIVATE`, and a
//! `WH_MOUSE_LL` hook for click-outside dismissal. Runs on the main (event-loop) thread,
//! which pumps the messages the low-level hook needs.

use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard};

use tauri::{AppHandle, Runtime, WebviewWindow};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowRect, HC_ACTION, HHOOK, HWND_TOPMOST,
    MSLLHOOKSTRUCT, SW_HIDE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW, ShowWindow,
    UnhookWindowsHookEx, WH_MOUSE_LL,
};

use crate::bubble_window::click_outside::{ClickOutsideCallback, dispatch_click_outside};
use crate::bubble_window::error::{BubbleWindowError, window_system_error};
use crate::bubble_window::geometry::is_point_outside_rect;
use crate::bubble_window::monitors::PlannedBubblePosition;
use crate::bubble_window::native_flags::{
    WS_EX_NOACTIVATE_BITS, WS_EX_TOOLWINDOW_BITS, WS_EX_TOPMOST_BITS,
    add_non_activating_bubble_ex_style, is_mouse_button_down_message, physical_coordinate_to_i32,
};
use crate::domain::ScreenRect;

/// Live hook data; handles are stored as integers because raw Win32 handles are not `Send`.
struct MouseHookState {
    hook_handle: isize,
    bubble_window_handle: isize,
    on_click_outside: ClickOutsideCallback,
}

/// The single active low-level mouse hook (the bubble is a singleton).
static MOUSE_HOOK_STATE: Mutex<Option<MouseHookState>> = Mutex::new(None);

/// Adds the non-activating extended styles and verifies Windows kept them.
pub fn make_window_non_activating<R: Runtime>(
    _app: &AppHandle<R>,
    window: &WebviewWindow<R>,
) -> Result<(), BubbleWindowError> {
    let hwnd = bubble_hwnd(window)?;
    apply_non_activating_ex_style(hwnd)?;
    ensure_non_activating_ex_style_applied(hwnd)
}

/// Returns the bubble's HWND.
fn bubble_hwnd<R: Runtime>(window: &WebviewWindow<R>) -> Result<HWND, BubbleWindowError> {
    window.hwnd().map_err(window_system_error)
}

/// Writes the new extended style and asks Windows to re-apply topmost and the frame.
fn apply_non_activating_ex_style(hwnd: HWND) -> Result<(), BubbleWindowError> {
    // SAFETY: `hwnd` is the live bubble window owned by this process.
    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, add_non_activating_bubble_ex_style(current));
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags).map_err(window_system_error)
    }
}

/// `SetWindowLongPtrW` cannot report failure reliably, so read the style back to confirm.
fn ensure_non_activating_ex_style_applied(hwnd: HWND) -> Result<(), BubbleWindowError> {
    let required = WS_EX_NOACTIVATE_BITS | WS_EX_TOOLWINDOW_BITS | WS_EX_TOPMOST_BITS;
    // SAFETY: read-only query on our own window.
    let applied = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    if applied & required == required {
        Ok(())
    } else {
        Err(window_system_error("Windows refused the no-activate bubble styles"))
    }
}

/// Moves the bubble (topmost, no activation) and shows it with `SW_SHOWNOACTIVATE`.
pub fn place_and_show_without_focus<R: Runtime>(
    _app: &AppHandle<R>,
    window: &WebviewWindow<R>,
    planned: PlannedBubblePosition,
) -> Result<(), BubbleWindowError> {
    let hwnd = bubble_hwnd(window)?;
    let x = physical_coordinate_to_i32(planned.physical_x);
    let y = physical_coordinate_to_i32(planned.physical_y);
    // SAFETY: `hwnd` is the live bubble window; flags never activate it.
    unsafe {
        SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE)
            .map_err(window_system_error)?;
        // The return value is the previous visibility, not an error indicator.
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    Ok(())
}

/// Hides the bubble without touching the foreground window.
pub fn hide_without_focus_change<R: Runtime>(
    _app: &AppHandle<R>,
    window: &WebviewWindow<R>,
) -> Result<(), BubbleWindowError> {
    let hwnd = bubble_hwnd(window)?;
    // SAFETY: hiding our own window; the return value is the previous visibility.
    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    Ok(())
}

/// Installs the low-level mouse hook that reports presses outside the bubble.
pub fn start_click_outside_monitor<R: Runtime>(
    window: &WebviewWindow<R>,
    on_click_outside: ClickOutsideCallback,
) -> Result<(), BubbleWindowError> {
    stop_click_outside_monitor();
    let hwnd = bubble_hwnd(window)?;
    let hook = install_low_level_mouse_hook()?;
    *lock_mouse_hook_state() = Some(MouseHookState {
        hook_handle: hook.0 as isize,
        bubble_window_handle: hwnd.0 as isize,
        on_click_outside,
    });
    Ok(())
}

/// Removes the low-level mouse hook if one is installed.
pub fn stop_click_outside_monitor() {
    // Take the state first so the lock is released before calling into Windows.
    let previous = lock_mouse_hook_state().take();
    if let Some(state) = previous {
        // SAFETY: the handle came from `SetWindowsHookExW`; a failure leaves nothing to clean up.
        let _ = unsafe { UnhookWindowsHookEx(HHOOK(state.hook_handle as *mut c_void)) };
    }
}

/// Locks the hook state, recovering the data if a previous holder panicked.
fn lock_mouse_hook_state() -> MutexGuard<'static, Option<MouseHookState>> {
    MOUSE_HOOK_STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Registers `low_level_mouse_proc` as a global `WH_MOUSE_LL` hook.
fn install_low_level_mouse_hook() -> Result<HHOOK, BubbleWindowError> {
    let hook_error = |error: windows::core::Error| {
        BubbleWindowError::ClickMonitorUnavailable(error.to_string())
    };
    // SAFETY: the hook procedure is a plain `extern "system"` fn living for the whole program.
    unsafe {
        let module = GetModuleHandleW(None).map_err(hook_error)?;
        SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), Some(HINSTANCE(module.0)), 0)
            .map_err(hook_error)
    }
}

/// Hook procedure: checks button presses, then always forwards to the next hook.
unsafe extern "system" fn low_level_mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && is_mouse_button_down_message(wparam.0 as u32) {
        notify_if_click_is_outside_bubble(lparam);
    }
    // SAFETY: forwarding the unchanged arguments as the hook contract requires.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Reads the click point and fires the callback when it lies outside the bubble rectangle.
fn notify_if_click_is_outside_bubble(lparam: LPARAM) {
    let Some(click) = read_click_point(lparam) else { return };
    let Some((bubble_handle, on_click_outside)) = snapshot_hook_target() else { return };
    let Some(bubble_rect) = window_screen_rect(HWND(bubble_handle as *mut c_void)) else { return };
    if is_point_outside_rect(click.0, click.1, &bubble_rect) {
        dispatch_click_outside(&on_click_outside);
    }
}

/// Extracts the physical screen point from the hook's `MSLLHOOKSTRUCT`.
fn read_click_point(lparam: LPARAM) -> Option<(f64, f64)> {
    if lparam.0 == 0 {
        return None;
    }
    // SAFETY: for WH_MOUSE_LL with HC_ACTION, lparam points to a valid MSLLHOOKSTRUCT.
    let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
    Some((f64::from(info.pt.x), f64::from(info.pt.y)))
}

/// Copies the bubble handle and callback out of the lock (never hold it while calling out).
fn snapshot_hook_target() -> Option<(isize, ClickOutsideCallback)> {
    let state = lock_mouse_hook_state();
    state
        .as_ref()
        .map(|state| (state.bubble_window_handle, state.on_click_outside.clone()))
}

/// Returns the window's bounds in physical screen pixels.
fn window_screen_rect(hwnd: HWND) -> Option<ScreenRect> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out-pointer; a destroyed window just makes the call fail.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some(ScreenRect {
        x: f64::from(rect.left),
        y: f64::from(rect.top),
        width: f64::from(rect.right - rect.left),
        height: f64::from(rect.bottom - rect.top),
    })
}
