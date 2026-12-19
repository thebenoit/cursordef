//! Lane A — identity of the foreground app (exe name) and DPI-aware coordinate helpers.

use ::windows::Win32::Foundation::{CloseHandle, HANDLE, POINT};
use ::windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use ::windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use ::windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId};
use ::windows::core::PWSTR;

use crate::capture::windows_logic::{physical_point_to_logical, scale_factor_from_dpi};
use crate::privacy::app_identifier_file_name;

/// Max UTF-16 length of a process image path (long-path aware).
const MAX_IMAGE_PATH_UTF16: usize = 32_768;

/// Exe file name (e.g. `chrome.exe`) of the process owning the foreground window.
pub fn foreground_process_exe_name() -> Option<String> {
    let process_id = foreground_process_id()?;
    // SAFETY: query-only access to a process id we just read.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }.ok()?;
    let path = process_image_path(process);
    // SAFETY: `process` is a handle we own; a close failure leaves nothing to clean up.
    let _ = unsafe { CloseHandle(process) };
    path.map(|path| app_identifier_file_name(&path).to_string())
}

/// Process id of the foreground window, `None` when there is no foreground window.
fn foreground_process_id() -> Option<u32> {
    // SAFETY: no preconditions.
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    let mut process_id = 0u32;
    // SAFETY: `process_id` is a valid out-pointer.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process_id)) };
    (process_id != 0).then_some(process_id)
}

/// Full Win32 path of a process image.
fn process_image_path(process: HANDLE) -> Option<String> {
    let mut buffer = vec![0u16; MAX_IMAGE_PATH_UTF16];
    let mut length = buffer.len() as u32;
    // SAFETY: buffer and length describe valid writable memory.
    unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length)
    }
    .ok()?;
    let length = (length as usize).min(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..length]))
}

/// Scale factor of the monitor containing a physical point (1.0 when unknown).
pub fn scale_factor_at_physical_point(x: f64, y: f64) -> f64 {
    let point = POINT { x: x as i32, y: y as i32 };
    // SAFETY: plain value arguments.
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
    // SAFETY: out-pointers are valid; on failure the DPI stays 0 (= 100 %).
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    scale_factor_from_dpi(dpi_x)
}

/// Scale factor of the monitor under the mouse cursor (1.0 when the cursor is unknown).
pub fn scale_factor_under_cursor() -> f64 {
    let mut point = POINT::default();
    // SAFETY: `point` is a valid out-pointer.
    if unsafe { GetCursorPos(&mut point) }.is_err() {
        return 1.0;
    }
    scale_factor_at_physical_point(f64::from(point.x), f64::from(point.y))
}

/// Mouse cursor position converted to logical pixels of its monitor.
pub fn logical_cursor_position() -> Option<(f64, f64)> {
    let mut point = POINT::default();
    // SAFETY: `point` is a valid out-pointer.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    let (x, y) = (f64::from(point.x), f64::from(point.y));
    Some(physical_point_to_logical(x, y, scale_factor_at_physical_point(x, y)))
}
