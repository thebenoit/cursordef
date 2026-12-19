//! Lane C — bubble window: non-activating panel (macOS NSPanel / Windows WS_EX_NOACTIVATE),
//! placement next to the selection, and click-outside dismissal.
//!
//! Public entry points are safe to call from any thread: native work is forwarded to the
//! main thread. `prepare_bubble_window` must run once at startup (e.g. in `setup`).

mod click_outside;
pub mod error;
pub mod geometry;
mod main_thread;
pub mod monitors;
#[cfg_attr(not(windows), allow(dead_code))]
mod native_flags;
pub mod placement;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(windows)]
mod win32;
#[cfg(windows)]
use win32 as platform;

#[cfg(not(any(target_os = "macos", windows)))]
mod fallback;
#[cfg(not(any(target_os = "macos", windows)))]
use fallback as platform;

use std::sync::Arc;

#[cfg(any(target_os = "macos", test))]
use tauri::utils::config::WindowEffectsConfig;
#[cfg(any(target_os = "macos", test))]
use tauri::window::{Effect, EffectState, EffectsBuilder};
use tauri::{AppHandle, Manager, Monitor, Runtime, WebviewWindow};

use crate::domain::ScreenRect;
use click_outside::ClickOutsideCallback;
use geometry::is_finite_rect;
use main_thread::run_on_main_thread_and_wait;
use monitors::{
    MonitorArea, cursor_anchor_rect, fallback_anchor_for_monitors, logical_bubble_size,
    plan_bubble_position,
};
use placement::BubbleSize;

pub use error::BubbleWindowError;
pub use geometry::is_point_outside_rect;
pub use placement::compute_bubble_origin;

/// Label of the bubble window declared in tauri.conf.json.
pub const BUBBLE_WINDOW_LABEL: &str = "bubble";

/// Corner radius of the native blur on macOS, kept equal to the `.bubble` card radius in `styles.css`.
#[cfg(any(target_os = "macos", test))]
const BUBBLE_GLASS_CORNER_RADIUS: f64 = 14.0;

/// Turns the "bubble" window into a surface that never steals focus, then adds the frosted glass.
///
/// macOS: converts it to a non-activating `NSPanel` (requires `tauri_nspanel::init()` on the builder).
/// Windows: adds `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`. Safe to call twice.
pub fn prepare_bubble_window<R: Runtime>(app: &AppHandle<R>) -> Result<(), BubbleWindowError> {
    let window = find_bubble_window(app)?;
    let window_for_main_thread = window.clone();
    let app_for_main_thread = app.clone();
    run_on_main_thread_and_wait(app, move || {
        platform::make_window_non_activating(&app_for_main_thread, &window_for_main_thread)
    })??;
    // Applied after the panel conversion; the blur is cosmetic, so a failure is only logged.
    apply_frosted_glass_effect_or_log(&window);
    Ok(())
}

/// Adds Tauri's built-in native blur behind the transparent webview on macOS (`Popover` material).
/// Disabled on Windows, where `Acrylic` renders poorly on a borderless rounded panel.
#[cfg(target_os = "macos")]
fn apply_frosted_glass_effect_or_log<R: Runtime>(window: &WebviewWindow<R>) {
    if let Err(error) = window.set_effects(frosted_glass_effects()) {
        crate::app::log::log_warning(&format!("effet de verre dépoli impossible : {error}"));
    }
}

/// No-op outside macOS: the bubble uses the CSS card surface without native blur.
#[cfg(not(target_os = "macos"))]
fn apply_frosted_glass_effect_or_log<R: Runtime>(_window: &WebviewWindow<R>) {}

/// Effects config for macOS: `Popover` follows the light/dark appearance like the CSS tokens.
#[cfg(any(target_os = "macos", test))]
fn frosted_glass_effects() -> WindowEffectsConfig {
    EffectsBuilder::new()
        .effect(Effect::Popover)
        // The panel never activates the app, so "follow window state" would look inactive.
        .state(EffectState::Active)
        .radius(BUBBLE_GLASS_CORNER_RADIUS)
        .build()
}

/// Shows the bubble without focus next to `anchor` (logical pixels), or next to the mouse
/// cursor when the selection rectangle is unknown. The position is clamped to that monitor.
pub fn show_bubble_at<R: Runtime>(
    app: &AppHandle<R>,
    anchor: Option<ScreenRect>,
) -> Result<(), BubbleWindowError> {
    let window = find_bubble_window(app)?;
    let monitors = read_monitor_areas(app)?;
    let anchor_logical = resolve_anchor_logical(app, anchor, &monitors)?;
    let bubble_size = read_bubble_logical_size(&window);
    let planned = plan_bubble_position(&anchor_logical, &monitors, bubble_size)
        .ok_or(BubbleWindowError::NoMonitor)?;
    let app_for_main_thread = app.clone();
    run_on_main_thread_and_wait(app, move || {
        platform::place_and_show_without_focus(&app_for_main_thread, &window, planned)
    })?
}

/// Hides the bubble and stops the click-outside monitor (Escape is handled by `triggers::hotkey`).
pub fn hide_bubble<R: Runtime>(app: &AppHandle<R>) -> Result<(), BubbleWindowError> {
    let window = find_bubble_window(app)?;
    let app_for_main_thread = app.clone();
    run_on_main_thread_and_wait(app, move || {
        // The monitor must never outlive the visible bubble.
        platform::stop_click_outside_monitor();
        platform::hide_without_focus_change(&app_for_main_thread, &window)
    })?
}

/// Starts the global mouse-down monitor; `on_click_outside` runs (on a worker thread) when a
/// button is pressed outside the bubble rectangle. Replaces any monitor already running.
pub fn start_click_outside_monitor<R, F>(
    app: &AppHandle<R>,
    on_click_outside: F,
) -> Result<(), BubbleWindowError>
where
    R: Runtime,
    F: Fn() + Send + Sync + 'static,
{
    let window = find_bubble_window(app)?;
    let callback: ClickOutsideCallback = Arc::new(on_click_outside);
    run_on_main_thread_and_wait(app, move || {
        platform::start_click_outside_monitor(&window, callback)
    })?
}

/// Stops the click-outside monitor if one is running (no-op otherwise).
pub fn stop_click_outside_monitor<R: Runtime>(app: &AppHandle<R>) -> Result<(), BubbleWindowError> {
    run_on_main_thread_and_wait(app, platform::stop_click_outside_monitor)
}

/// Returns the bubble webview window or a descriptive error.
fn find_bubble_window<R: Runtime>(app: &AppHandle<R>) -> Result<WebviewWindow<R>, BubbleWindowError> {
    app.get_webview_window(BUBBLE_WINDOW_LABEL)
        .ok_or_else(|| BubbleWindowError::WindowNotFound(BUBBLE_WINDOW_LABEL.to_string()))
}

/// Reads every monitor as a `MonitorArea`; errors when the OS reports none.
fn read_monitor_areas<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<MonitorArea>, BubbleWindowError> {
    let monitors = app.available_monitors().map_err(error::window_system_error)?;
    let areas: Vec<MonitorArea> = monitors.iter().map(monitor_area_from_tauri).collect();
    if areas.is_empty() {
        return Err(BubbleWindowError::NoMonitor);
    }
    Ok(areas)
}

/// Converts a Tauri monitor (physical pixels) into the pure `MonitorArea` model.
fn monitor_area_from_tauri(monitor: &Monitor) -> MonitorArea {
    let position = monitor.position();
    let size = monitor.size();
    let work_area = monitor.work_area();
    MonitorArea {
        frame: ScreenRect {
            x: f64::from(position.x),
            y: f64::from(position.y),
            width: f64::from(size.width),
            height: f64::from(size.height),
        },
        work_area: ScreenRect {
            x: f64::from(work_area.position.x),
            y: f64::from(work_area.position.y),
            width: f64::from(work_area.size.width),
            height: f64::from(work_area.size.height),
        },
        scale_factor: monitor.scale_factor(),
    }
}

/// Uses the selection rectangle when it is usable, else the cursor, else the first monitor's center.
fn resolve_anchor_logical<R: Runtime>(
    app: &AppHandle<R>,
    anchor: Option<ScreenRect>,
    monitors: &[MonitorArea],
) -> Result<ScreenRect, BubbleWindowError> {
    if let Some(anchor) = anchor.filter(is_finite_rect) {
        return Ok(anchor);
    }
    if let Some((cursor_x, cursor_y)) = read_cursor_logical_position(app, monitors) {
        return Ok(cursor_anchor_rect(cursor_x, cursor_y));
    }
    fallback_anchor_for_monitors(monitors).ok_or(BubbleWindowError::NoMonitor)
}

/// macOS: tao reports the cursor as logical points multiplied by the primary monitor scale.
#[cfg(target_os = "macos")]
fn read_cursor_logical_position<R: Runtime>(
    app: &AppHandle<R>,
    _monitors: &[MonitorArea],
) -> Option<(f64, f64)> {
    let cursor = app.cursor_position().ok()?;
    let primary_scale = app
        .primary_monitor()
        .ok()
        .flatten()
        .map_or(1.0, |monitor| monitor.scale_factor());
    Some(monitors::macos_cursor_to_logical(cursor.x, cursor.y, primary_scale))
}

/// Windows/other: the cursor is a true physical desktop point.
#[cfg(not(target_os = "macos"))]
fn read_cursor_logical_position<R: Runtime>(
    app: &AppHandle<R>,
    monitors: &[MonitorArea],
) -> Option<(f64, f64)> {
    let cursor = app.cursor_position().ok()?;
    Some(monitors::physical_point_to_logical(cursor.x, cursor.y, monitors))
}

/// Reads the bubble size in logical pixels, falling back to the configured 380x180.
fn read_bubble_logical_size<R: Runtime>(window: &WebviewWindow<R>) -> BubbleSize {
    match (window.outer_size(), window.scale_factor()) {
        (Ok(size), Ok(scale_factor)) => {
            logical_bubble_size(f64::from(size.width), f64::from(size.height), scale_factor)
        }
        _ => monitors::DEFAULT_BUBBLE_SIZE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only macOS gets the native Popover blur; Windows Acrylic is disabled.
    #[test]
    fn frosted_glass_effects_uses_macos_popover_only() {
        let effects = frosted_glass_effects();
        assert_eq!(effects.effects, vec![Effect::Popover]);
    }

    // A non-activating panel must not show the greyed "inactive window" material.
    #[test]
    fn frosted_glass_effects_stays_active_when_app_is_inactive() {
        assert_eq!(frosted_glass_effects().state, Some(EffectState::Active));
    }

    // Native blur corners must match the CSS card radius (14px) to avoid blurred corners.
    #[test]
    fn frosted_glass_effects_uses_card_corner_radius() {
        assert_eq!(frosted_glass_effects().radius, Some(14.0));
    }

    // No tint: the translucent CSS tokens handle the light/dark color.
    #[test]
    fn frosted_glass_effects_has_no_tint_color() {
        assert_eq!(frosted_glass_effects().color, None);
    }
}
