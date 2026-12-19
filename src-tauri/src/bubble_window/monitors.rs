//! Pure multi-monitor logic: pick the monitor containing the anchor and convert coordinates.
//!
//! Coordinate convention (same as Tauri/tao monitors): a logical point `L` on monitor `M`
//! maps to the physical point `L * M.scale_factor`. Monitor frames/work areas are physical.
//! `ScreenRect` anchors coming from the capture pipeline are logical (domain contract).

use crate::bubble_window::geometry::{
    is_finite_rect, is_point_inside_rect, rect_center, sanitize_scale_factor, scale_rect,
    squared_distance_to_rect,
};
use crate::bubble_window::placement::{BubbleSize, compute_bubble_origin};
use crate::domain::ScreenRect;

/// Height of the virtual anchor built around the mouse cursor, in logical pixels,
/// so the bubble opens below the cursor glyph instead of under the hotspot.
pub const CURSOR_ANCHOR_HEIGHT_LOGICAL: f64 = 20.0;
/// Bubble size declared in tauri.conf.json, used when the window size cannot be read.
pub const DEFAULT_BUBBLE_SIZE: BubbleSize = BubbleSize { width: 380.0, height: 180.0 };

/// One monitor as reported by the OS, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorArea {
    /// Full monitor bounds (physical).
    pub frame: ScreenRect,
    /// Bounds minus menu bar / dock / taskbar (physical).
    pub work_area: ScreenRect,
    /// Physical pixels per logical pixel (1.0, 1.25, 1.5, 2.0...).
    pub scale_factor: f64,
}

impl MonitorArea {
    /// Monitor bounds converted to logical pixels.
    pub fn logical_frame(&self) -> ScreenRect {
        scale_rect(&self.frame, 1.0 / sanitize_scale_factor(self.scale_factor))
    }
}

/// Final bubble position: physical origin on the chosen monitor plus that monitor's scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannedBubblePosition {
    pub physical_x: f64,
    pub physical_y: f64,
    pub scale_factor: f64,
}

impl PlannedBubblePosition {
    /// Same origin in logical pixels (what macOS window positioning expects).
    pub fn logical_origin(&self) -> (f64, f64) {
        let scale_factor = sanitize_scale_factor(self.scale_factor);
        (self.physical_x / scale_factor, self.physical_y / scale_factor)
    }
}

/// Plans where the bubble goes for a logical anchor; `None` when no monitor is known.
pub fn plan_bubble_position(
    anchor_logical: &ScreenRect,
    monitors: &[MonitorArea],
    bubble_size: BubbleSize,
) -> Option<PlannedBubblePosition> {
    let (center_x, center_y) = rect_center(anchor_logical);
    let monitor = find_monitor_for_logical_point(center_x, center_y, monitors)?;
    let scale_factor = sanitize_scale_factor(monitor.scale_factor);
    // Move the anchor into the monitor's physical frame, then run the pure placement.
    let anchor_physical = scale_rect(anchor_logical, scale_factor);
    let (physical_x, physical_y) =
        compute_bubble_origin(anchor_physical, bubble_size, monitor.work_area, scale_factor);
    Some(PlannedBubblePosition { physical_x, physical_y, scale_factor })
}

/// Returns the monitor whose logical frame contains the point, else the nearest monitor.
pub fn find_monitor_for_logical_point(
    point_x: f64,
    point_y: f64,
    monitors: &[MonitorArea],
) -> Option<&MonitorArea> {
    let containing = monitors
        .iter()
        .find(|monitor| is_point_inside_rect(point_x, point_y, &monitor.logical_frame()));
    // A point between monitors (or off-screen) goes to the closest one.
    containing.or_else(|| nearest_monitor(point_x, point_y, monitors, MonitorArea::logical_frame))
}

/// Returns the monitor whose physical frame contains the point, else the nearest monitor.
pub fn find_monitor_for_physical_point(
    point_x: f64,
    point_y: f64,
    monitors: &[MonitorArea],
) -> Option<&MonitorArea> {
    let containing = monitors
        .iter()
        .find(|monitor| is_point_inside_rect(point_x, point_y, &monitor.frame));
    containing.or_else(|| nearest_monitor(point_x, point_y, monitors, |monitor| monitor.frame))
}

/// Returns the finite monitor closest to the point, using `frame_of` to pick the coordinate space.
fn nearest_monitor(
    point_x: f64,
    point_y: f64,
    monitors: &[MonitorArea],
    frame_of: impl Fn(&MonitorArea) -> ScreenRect,
) -> Option<&MonitorArea> {
    monitors
        .iter()
        .filter(|monitor| is_finite_rect(&frame_of(monitor)))
        .min_by(|left, right| {
            let left_distance = squared_distance_to_rect(point_x, point_y, &frame_of(left));
            let right_distance = squared_distance_to_rect(point_x, point_y, &frame_of(right));
            left_distance.total_cmp(&right_distance)
        })
}

/// Converts a true physical desktop point (Windows cursor) to the logical convention.
pub fn physical_point_to_logical(
    point_x: f64,
    point_y: f64,
    monitors: &[MonitorArea],
) -> (f64, f64) {
    // Without monitors there is no scale to apply: keep the raw value.
    let scale_factor = find_monitor_for_physical_point(point_x, point_y, monitors)
        .map_or(1.0, |monitor| sanitize_scale_factor(monitor.scale_factor));
    (point_x / scale_factor, point_y / scale_factor)
}

/// Converts the macOS cursor reported by tao (logical points x primary-monitor scale) to logical.
pub fn macos_cursor_to_logical(point_x: f64, point_y: f64, primary_scale_factor: f64) -> (f64, f64) {
    let scale_factor = sanitize_scale_factor(primary_scale_factor);
    (point_x / scale_factor, point_y / scale_factor)
}

/// Builds the virtual anchor used when the OS gave no selection rectangle.
pub fn cursor_anchor_rect(cursor_x: f64, cursor_y: f64) -> ScreenRect {
    ScreenRect { x: cursor_x, y: cursor_y, width: 0.0, height: CURSOR_ANCHOR_HEIGHT_LOGICAL }
}

/// Anchor used when neither the selection nor the cursor is known: center of the first
/// monitor's work area, in logical pixels. `None` without monitors.
pub fn fallback_anchor_for_monitors(monitors: &[MonitorArea]) -> Option<ScreenRect> {
    let monitor = monitors.first()?;
    let work_area_logical = scale_rect(&monitor.work_area, 1.0 / sanitize_scale_factor(monitor.scale_factor));
    let (center_x, center_y) = rect_center(&work_area_logical);
    Some(ScreenRect { x: center_x, y: center_y, width: 0.0, height: 0.0 })
}

/// Converts the window's physical size to logical, falling back to the configured bubble size.
pub fn logical_bubble_size(physical_width: f64, physical_height: f64, scale_factor: f64) -> BubbleSize {
    let scale_factor = sanitize_scale_factor(scale_factor);
    let width = physical_width / scale_factor;
    let height = physical_height / scale_factor;
    // A hidden window may report 0x0 on some platforms: use the configured size instead.
    if width.is_finite() && height.is_finite() && width >= 1.0 && height >= 1.0 {
        BubbleSize { width, height }
    } else {
        DEFAULT_BUBBLE_SIZE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a rectangle tersely for test readability.
    fn rect(x: f64, y: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect { x, y, width, height }
    }

    /// Builds a monitor whose work area equals its frame minus a top bar.
    fn monitor(frame: ScreenRect, top_bar: f64, scale_factor: f64) -> MonitorArea {
        let work_area = rect(frame.x, frame.y + top_bar, frame.width, frame.height - top_bar);
        MonitorArea { frame, work_area, scale_factor }
    }

    /// Mac setup: Retina built-in (1440x900 pt @2x) + external 1920x1080 @1x on its right.
    /// tao reports physical = logical * own scale, so the external starts at x = 1440 physical.
    fn retina_plus_external() -> Vec<MonitorArea> {
        vec![
            monitor(rect(0.0, 0.0, 2880.0, 1800.0), 50.0, 2.0),
            monitor(rect(1440.0, 0.0, 1920.0, 1080.0), 25.0, 1.0),
        ]
    }

    /// Windows setup: primary 1920x1080 @150 % and a secondary 1280x1024 @100 % on its left.
    fn windows_mixed_dpi() -> Vec<MonitorArea> {
        vec![
            monitor(rect(0.0, 0.0, 1920.0, 1080.0), 0.0, 1.5),
            monitor(rect(-1280.0, 0.0, 1280.0, 1024.0), 0.0, 1.0),
        ]
    }

    #[test]
    fn logical_frame_divides_by_the_scale_factor() {
        let retina = monitor(rect(0.0, 0.0, 2880.0, 1800.0), 0.0, 2.0);
        assert_eq!(retina.logical_frame(), rect(0.0, 0.0, 1440.0, 900.0));
    }

    #[test]
    fn logical_frame_with_invalid_scale_uses_fallback() {
        let broken = monitor(rect(0.0, 0.0, 100.0, 100.0), 0.0, 0.0);
        assert_eq!(broken.logical_frame(), rect(0.0, 0.0, 100.0, 100.0));
    }

    #[test]
    fn finds_the_retina_monitor_for_a_point_on_it() {
        let monitors = retina_plus_external();
        let found = find_monitor_for_logical_point(700.0, 400.0, &monitors);
        assert_eq!(found.map(|m| m.scale_factor), Some(2.0));
    }

    #[test]
    fn finds_the_external_monitor_right_of_the_retina_one() {
        let monitors = retina_plus_external();
        let found = find_monitor_for_logical_point(2000.0, 400.0, &monitors);
        assert_eq!(found.map(|m| m.scale_factor), Some(1.0));
    }

    #[test]
    fn finds_a_monitor_with_negative_coordinates() {
        let monitors = windows_mixed_dpi();
        let found = find_monitor_for_logical_point(-640.0, 500.0, &monitors);
        assert_eq!(found.map(|m| m.frame.x), Some(-1280.0));
    }

    #[test]
    fn point_off_every_monitor_goes_to_the_nearest_one() {
        let monitors = windows_mixed_dpi();
        let found = find_monitor_for_logical_point(-5000.0, 10.0, &monitors);
        assert_eq!(found.map(|m| m.frame.x), Some(-1280.0));
    }

    #[test]
    fn no_monitor_means_no_match() {
        assert!(find_monitor_for_logical_point(0.0, 0.0, &[]).is_none());
        assert!(find_monitor_for_physical_point(0.0, 0.0, &[]).is_none());
    }

    #[test]
    fn monitors_with_broken_frames_are_skipped_for_nearest_search() {
        let monitors = vec![
            monitor(rect(f64::NAN, 0.0, 100.0, 100.0), 0.0, 1.0),
            monitor(rect(500.0, 0.0, 100.0, 100.0), 0.0, 1.0),
        ];
        let found = find_monitor_for_logical_point(-50.0, 50.0, &monitors);
        assert_eq!(found.map(|m| m.frame.x), Some(500.0));
    }

    #[test]
    fn finds_monitor_by_physical_point() {
        let monitors = windows_mixed_dpi();
        let found = find_monitor_for_physical_point(1800.0, 900.0, &monitors);
        assert_eq!(found.map(|m| m.scale_factor), Some(1.5));
    }

    #[test]
    fn physical_point_on_a_150_percent_monitor_converts_to_logical() {
        assert_eq!(physical_point_to_logical(1500.0, 900.0, &windows_mixed_dpi()), (1000.0, 600.0));
    }

    #[test]
    fn physical_point_on_a_negative_100_percent_monitor_is_unchanged() {
        assert_eq!(physical_point_to_logical(-100.0, 50.0, &windows_mixed_dpi()), (-100.0, 50.0));
    }

    #[test]
    fn physical_point_without_monitors_is_kept_as_is() {
        assert_eq!(physical_point_to_logical(12.0, 34.0, &[]), (12.0, 34.0));
    }

    #[test]
    fn macos_cursor_is_divided_by_the_primary_scale() {
        assert_eq!(macos_cursor_to_logical(1400.0, 800.0, 2.0), (700.0, 400.0));
        assert_eq!(macos_cursor_to_logical(10.0, 20.0, 0.0), (10.0, 20.0));
    }

    #[test]
    fn cursor_anchor_has_no_width_and_a_cursor_height() {
        assert_eq!(cursor_anchor_rect(5.0, 6.0), rect(5.0, 6.0, 0.0, CURSOR_ANCHOR_HEIGHT_LOGICAL));
    }

    #[test]
    fn fallback_anchor_is_the_logical_center_of_the_first_work_area() {
        // Retina work area: physical (0, 50, 2880, 1750) -> logical (0, 25, 1440, 875).
        let anchor = fallback_anchor_for_monitors(&retina_plus_external());
        assert_eq!(anchor, Some(rect(720.0, 462.5, 0.0, 0.0)));
    }

    #[test]
    fn fallback_anchor_without_monitors_is_none() {
        assert!(fallback_anchor_for_monitors(&[]).is_none());
    }

    #[test]
    fn logical_bubble_size_divides_physical_size_by_scale() {
        assert_eq!(logical_bubble_size(760.0, 360.0, 2.0), BubbleSize { width: 380.0, height: 180.0 });
        assert_eq!(logical_bubble_size(475.0, 225.0, 1.25), BubbleSize { width: 380.0, height: 180.0 });
    }

    #[test]
    fn logical_bubble_size_falls_back_for_zero_or_broken_sizes() {
        assert_eq!(logical_bubble_size(0.0, 0.0, 1.0), DEFAULT_BUBBLE_SIZE);
        assert_eq!(logical_bubble_size(f64::NAN, 100.0, 1.0), DEFAULT_BUBBLE_SIZE);
        assert_eq!(logical_bubble_size(380.0, 180.0, 0.0), BubbleSize { width: 380.0, height: 180.0 });
    }

    #[test]
    fn plan_on_retina_returns_physical_origin_and_scale() {
        let anchor = rect(500.0, 300.0, 60.0, 20.0);
        let planned = plan_bubble_position(&anchor, &retina_plus_external(), DEFAULT_BUBBLE_SIZE);
        // Physical anchor (1000, 600, 120, 40): below = 640 + 16 = 656.
        assert_eq!(
            planned,
            Some(PlannedBubblePosition { physical_x: 1000.0, physical_y: 656.0, scale_factor: 2.0 })
        );
    }

    #[test]
    fn plan_logical_origin_round_trips_to_logical_points() {
        let anchor = rect(500.0, 300.0, 60.0, 20.0);
        let planned = plan_bubble_position(&anchor, &retina_plus_external(), DEFAULT_BUBBLE_SIZE);
        assert_eq!(planned.map(|p| p.logical_origin()), Some((500.0, 328.0)));
    }

    #[test]
    fn plan_on_the_external_monitor_clamps_to_its_right_edge() {
        let anchor = rect(3300.0, 500.0, 40.0, 20.0);
        let planned = plan_bubble_position(&anchor, &retina_plus_external(), DEFAULT_BUBBLE_SIZE);
        assert_eq!(planned.map(|p| p.physical_x), Some(1440.0 + 1920.0 - 8.0 - 380.0));
    }

    #[test]
    fn plan_on_a_negative_secondary_windows_monitor() {
        let anchor = rect(-1278.0, 980.0, 50.0, 20.0);
        let planned = plan_bubble_position(&anchor, &windows_mixed_dpi(), DEFAULT_BUBBLE_SIZE);
        // Clamped left to -1272 and flipped above: 980 - 8 - 180 = 792.
        assert_eq!(
            planned,
            Some(PlannedBubblePosition { physical_x: -1272.0, physical_y: 792.0, scale_factor: 1.0 })
        );
    }

    #[test]
    fn plan_without_monitors_returns_none() {
        assert!(plan_bubble_position(&rect(0.0, 0.0, 1.0, 1.0), &[], DEFAULT_BUBBLE_SIZE).is_none());
    }

    #[test]
    fn planned_position_with_invalid_scale_uses_fallback_for_logical_origin() {
        let planned = PlannedBubblePosition { physical_x: 10.0, physical_y: 20.0, scale_factor: f64::NAN };
        assert_eq!(planned.logical_origin(), (10.0, 20.0));
    }
}
