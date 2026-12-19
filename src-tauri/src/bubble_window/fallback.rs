//! Other platforms (Linux...): not a v1 target. Plain Tauri show/hide keeps the crate compiling.

use tauri::{AppHandle, PhysicalPosition, Runtime, WebviewWindow};

use crate::bubble_window::click_outside::ClickOutsideCallback;
use crate::bubble_window::error::{BubbleWindowError, window_system_error};
use crate::bubble_window::monitors::PlannedBubblePosition;
use crate::bubble_window::native_flags::physical_coordinate_to_i32;

/// No native non-activating window here: nothing to prepare.
pub fn make_window_non_activating<R: Runtime>(
    _app: &AppHandle<R>,
    _window: &WebviewWindow<R>,
) -> Result<(), BubbleWindowError> {
    Ok(())
}

/// Moves and shows the window through Tauri (may take focus on these platforms).
pub fn place_and_show_without_focus<R: Runtime>(
    _app: &AppHandle<R>,
    window: &WebviewWindow<R>,
    planned: PlannedBubblePosition,
) -> Result<(), BubbleWindowError> {
    let x = physical_coordinate_to_i32(planned.physical_x);
    let y = physical_coordinate_to_i32(planned.physical_y);
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(window_system_error)?;
    window.show().map_err(window_system_error)
}

/// Hides the window through Tauri.
pub fn hide_without_focus_change<R: Runtime>(
    _app: &AppHandle<R>,
    window: &WebviewWindow<R>,
) -> Result<(), BubbleWindowError> {
    window.hide().map_err(window_system_error)
}

/// No global mouse monitor on these platforms.
pub fn start_click_outside_monitor<R: Runtime>(
    _window: &WebviewWindow<R>,
    _on_click_outside: ClickOutsideCallback,
) -> Result<(), BubbleWindowError> {
    Err(BubbleWindowError::ClickMonitorUnavailable(
        "click-outside dismissal is only implemented on macOS and Windows".to_string(),
    ))
}

/// Nothing to stop.
pub fn stop_click_outside_monitor() {}
