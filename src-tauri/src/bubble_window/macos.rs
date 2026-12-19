//! macOS bubble: non-activating `NSPanel` (tauri-nspanel) and an `NSEvent` global mouse monitor.
//! Every function here must run on the main thread (callers go through `run_on_main_thread_and_wait`).

use std::cell::RefCell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSWindow};
use objc2_foundation::NSRect;
use tauri::{AppHandle, LogicalPosition, Manager, Runtime, WebviewWindow};
use tauri_nspanel::{
    CollectionBehavior, ManagerExt, Panel, PanelLevel, StyleMask, WebviewPanelManager,
    WebviewWindowExt,
};

use crate::bubble_window::click_outside::{ClickOutsideCallback, dispatch_click_outside};
use crate::bubble_window::error::{BubbleWindowError, window_system_error};
use crate::bubble_window::geometry::is_point_outside_rect;
use crate::bubble_window::monitors::PlannedBubblePosition;
use crate::domain::ScreenRect;
use bubble_panel_class::CursordefBubblePanel;

/// Isolated because `tauri_panel!` injects its own `use` items into the enclosing module.
mod bubble_panel_class {
    use tauri_nspanel::tauri_panel;

    // NSPanel subclass for the bubble: never key, never main, floats, stays visible when we are inactive.
    tauri_panel! {
        panel!(CursordefBubblePanel {
            config: {
                can_become_key_window: false,
                can_become_main_window: false,
                becomes_key_only_if_needed: true,
                is_floating_panel: true,
                hides_on_deactivate: false
            }
        })
    }
}

thread_local! {
    /// Token returned by `addGlobalMonitorForEventsMatchingMask`, kept on the main thread.
    static ACTIVE_MOUSE_MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Converts the bubble window into a configured non-activating panel (idempotent).
pub fn make_window_non_activating<R: Runtime>(
    app: &AppHandle<R>,
    window: &WebviewWindow<R>,
) -> Result<(), BubbleWindowError> {
    ensure_panel_plugin_registered(app)?;
    // `to_panel` must only run once per window: reuse the existing panel on a second call.
    if app.get_webview_panel(window.label()).is_ok() {
        return Ok(());
    }
    let panel = window
        .to_panel::<CursordefBubblePanel<R>>()
        .map_err(window_system_error)?;
    configure_bubble_panel(panel.as_ref())
}

/// tauri-nspanel panics without its plugin state, so check for it explicitly first.
fn ensure_panel_plugin_registered<R: Runtime>(app: &AppHandle<R>) -> Result<(), BubbleWindowError> {
    app.try_state::<WebviewPanelManager<R>>()
        .map(|_| ())
        .ok_or(BubbleWindowError::PanelPluginNotRegistered)
}

/// Applies level, Spaces behaviour and the non-activating style mask to the panel.
fn configure_bubble_panel<R: Runtime>(panel: &dyn Panel<R>) -> Result<(), BubbleWindowError> {
    // Status level keeps the bubble above normal and floating windows of other apps.
    panel.set_level(PanelLevel::Status.value());
    panel.set_floating_panel(true);
    panel.set_hides_on_deactivate(false);
    // Show over full-screen apps and on whichever Space is active.
    let behavior = CollectionBehavior::new().full_screen_auxiliary().move_to_active_space();
    panel.set_collection_behavior(behavior.into());
    panel
        .add_style_mask(StyleMask::empty().nonactivating_panel().into())
        .map_err(window_system_error)
}

/// Moves the panel to the planned origin and orders it front without making it key.
pub fn place_and_show_without_focus<R: Runtime>(
    app: &AppHandle<R>,
    window: &WebviewWindow<R>,
    planned: PlannedBubblePosition,
) -> Result<(), BubbleWindowError> {
    let panel = app
        .get_webview_panel(window.label())
        .map_err(|_| BubbleWindowError::NotPrepared)?;
    // macOS positions windows in logical points; physical values would use the wrong monitor scale.
    let (logical_x, logical_y) = planned.logical_origin();
    window
        .set_position(LogicalPosition::new(logical_x, logical_y))
        .map_err(window_system_error)?;
    // `show` is `orderFrontRegardless`: visible on top, focus stays in the user's app.
    panel.show();
    Ok(())
}

/// Orders the panel out; falls back to a plain hide if the window was never converted.
pub fn hide_without_focus_change<R: Runtime>(
    app: &AppHandle<R>,
    window: &WebviewWindow<R>,
) -> Result<(), BubbleWindowError> {
    match app.get_webview_panel(window.label()) {
        Ok(panel) => {
            panel.hide();
            Ok(())
        }
        Err(_) => window.hide().map_err(window_system_error),
    }
}

/// Installs a global mouse-down monitor that reports clicks outside the bubble frame.
pub fn start_click_outside_monitor<R: Runtime>(
    window: &WebviewWindow<R>,
    on_click_outside: ClickOutsideCallback,
) -> Result<(), BubbleWindowError> {
    stop_click_outside_monitor();
    let bubble = retain_ns_window(window)?;
    let handler = RcBlock::new(move |_event: NonNull<NSEvent>| {
        notify_if_click_is_outside_bubble(&bubble, &on_click_outside);
    });
    // AppKit copies and retains the block for as long as the monitor is installed.
    let monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mouse_down_mask(), &handler);
    let monitor = monitor.ok_or_else(|| {
        BubbleWindowError::ClickMonitorUnavailable("NSEvent refused the global mouse monitor".to_string())
    })?;
    ACTIVE_MOUSE_MONITOR.with(|slot| slot.replace(Some(monitor)));
    Ok(())
}

/// Removes the global mouse monitor if one is installed.
pub fn stop_click_outside_monitor() {
    let monitor = ACTIVE_MOUSE_MONITOR.with(|slot| slot.take());
    if let Some(monitor) = monitor {
        // SAFETY: `monitor` is the token AppKit returned when the monitor was added.
        unsafe { NSEvent::removeMonitor(&monitor) };
    }
}

/// Left, right and other (middle/side) mouse-button presses.
fn mouse_down_mask() -> NSEventMask {
    NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown
}

/// Compares the click location with the bubble frame and fires the callback when outside.
fn notify_if_click_is_outside_bubble(bubble: &NSWindow, on_click_outside: &ClickOutsideCallback) {
    // Both values use Cocoa screen coordinates (bottom-left origin), so no conversion is needed.
    let bubble_frame = ns_rect_to_screen_rect(bubble.frame());
    let click = NSEvent::mouseLocation();
    if is_point_outside_rect(click.x, click.y, &bubble_frame) {
        dispatch_click_outside(on_click_outside);
    }
}

/// Copies an AppKit rectangle into the domain rectangle type.
fn ns_rect_to_screen_rect(rect: NSRect) -> ScreenRect {
    ScreenRect {
        x: rect.origin.x,
        y: rect.origin.y,
        width: rect.size.width,
        height: rect.size.height,
    }
}

/// Retains the bubble's `NSWindow` so the monitor block can read its frame later.
fn retain_ns_window<R: Runtime>(window: &WebviewWindow<R>) -> Result<Retained<NSWindow>, BubbleWindowError> {
    let pointer = window.ns_window().map_err(window_system_error)?;
    // SAFETY: Tauri returns the live NSWindow (now an NSPanel subclass) owned by this window.
    let retained = unsafe { Retained::retain(pointer.cast::<NSWindow>()) };
    retained.ok_or_else(|| window_system_error("bubble NSWindow pointer is null"))
}
