//! Pure placement math: where the bubble's top-left corner goes for a given selection.
//!
//! All rectangles passed to `compute_bubble_origin` are in **physical pixels** of one monitor's
//! coordinate frame; the bubble size and the spacing constants are in **logical pixels** and are
//! multiplied by the monitor scale factor (1.0, 1.25, 1.5, 2.0 for Retina...).

use crate::bubble_window::geometry::{is_finite_rect, normalize_rect, rect_center, sanitize_scale_factor};
use crate::domain::ScreenRect;

/// Vertical space between the selection and the bubble, in logical pixels.
pub const BUBBLE_GAP_LOGICAL: f64 = 8.0;
/// Minimum distance kept between the bubble and the monitor work-area edges, in logical pixels.
pub const SCREEN_MARGIN_LOGICAL: f64 = 8.0;

/// Bubble window size in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BubbleSize {
    pub width: f64,
    pub height: f64,
}

/// Returns the physical (x, y) of the bubble's top-left corner.
///
/// Prefers just below the anchor, flips above when there is not enough room below, and always
/// clamps the result inside `monitor_work_area` (the monitor that contains the anchor).
pub fn compute_bubble_origin(
    anchor_or_cursor: ScreenRect,
    bubble_size: BubbleSize,
    monitor_work_area: ScreenRect,
    scale_factor: f64,
) -> (f64, f64) {
    // A broken work area gives nothing to clamp against: keep the bubble at its anchor.
    if !is_finite_rect(&monitor_work_area) {
        return fallback_origin_without_work_area(&anchor_or_cursor);
    }
    let work_area = normalize_rect(&monitor_work_area);
    let anchor = sanitize_anchor(&anchor_or_cursor, &work_area);
    let spacing = PlacementSpacing::for_scale(scale_factor);
    let (width, height) = scaled_bubble_dimensions(bubble_size, spacing.scale_factor);
    let x = clamp_to_work_area_axis(anchor.x, width, work_area.x, work_area.width, spacing.margin);
    let y = choose_vertical_origin(&anchor, height, &work_area, &spacing);
    (x, y)
}

/// Gap and margin converted to physical pixels for one monitor.
struct PlacementSpacing {
    scale_factor: f64,
    gap: f64,
    margin: f64,
}

impl PlacementSpacing {
    /// Converts the logical spacing constants with a sanitized scale factor.
    fn for_scale(scale_factor: f64) -> Self {
        let scale_factor = sanitize_scale_factor(scale_factor);
        Self {
            scale_factor,
            gap: BUBBLE_GAP_LOGICAL * scale_factor,
            margin: SCREEN_MARGIN_LOGICAL * scale_factor,
        }
    }
}

/// Converts the logical bubble size to physical pixels, treating negative or NaN sizes as zero.
fn scaled_bubble_dimensions(bubble_size: BubbleSize, scale_factor: f64) -> (f64, f64) {
    let width = non_negative_or_zero(bubble_size.width) * scale_factor;
    let height = non_negative_or_zero(bubble_size.height) * scale_factor;
    (width, height)
}

/// Returns the value when it is a finite non-negative number, otherwise 0.
fn non_negative_or_zero(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 { value } else { 0.0 }
}

/// Normalizes the anchor; a non-finite anchor is replaced by the center of the work area.
fn sanitize_anchor(anchor: &ScreenRect, work_area: &ScreenRect) -> ScreenRect {
    if is_finite_rect(anchor) {
        return normalize_rect(anchor);
    }
    let (center_x, center_y) = rect_center(work_area);
    ScreenRect { x: center_x, y: center_y, width: 0.0, height: 0.0 }
}

/// Origin used when the work area is unusable: the anchor's own origin, or (0, 0) if it is broken too.
fn fallback_origin_without_work_area(anchor: &ScreenRect) -> (f64, f64) {
    if is_finite_rect(anchor) {
        let anchor = normalize_rect(anchor);
        (anchor.x, anchor.y)
    } else {
        (0.0, 0.0)
    }
}

/// Picks below, then above, then the roomier side, and clamps the result vertically.
fn choose_vertical_origin(
    anchor: &ScreenRect,
    bubble_height: f64,
    work_area: &ScreenRect,
    spacing: &PlacementSpacing,
) -> f64 {
    let preferred = preferred_vertical_origin(anchor, bubble_height, work_area, spacing);
    // Clamping also covers anchors that sit outside the work area (menu bar, taskbar).
    clamp_to_work_area_axis(preferred, bubble_height, work_area.y, work_area.height, spacing.margin)
}

/// Returns the unclamped y: below when it fits, above when it fits, else the side with more room.
fn preferred_vertical_origin(
    anchor: &ScreenRect,
    bubble_height: f64,
    work_area: &ScreenRect,
    spacing: &PlacementSpacing,
) -> f64 {
    let usable_top = work_area.y + spacing.margin;
    let usable_bottom = work_area.y + work_area.height - spacing.margin;
    let below = anchor.y + anchor.height + spacing.gap;
    let above = anchor.y - spacing.gap - bubble_height;
    if below + bubble_height <= usable_bottom {
        return below;
    }
    if above >= usable_top {
        return above;
    }
    // Neither side fits entirely: favour the side with more free space.
    let room_below = usable_bottom - below;
    let room_above = (anchor.y - spacing.gap) - usable_top;
    if room_below >= room_above { below } else { above }
}

/// Clamps a start coordinate so `[start, start + length]` stays inside the area minus margins.
/// When the bubble is larger than the usable span, it is centered (never before `area_start`).
fn clamp_to_work_area_axis(
    preferred_start: f64,
    length: f64,
    area_start: f64,
    area_length: f64,
    margin: f64,
) -> f64 {
    let min_start = area_start + margin;
    let max_start = area_start + area_length - margin - length;
    if max_start < min_start {
        // Too big for the margins: center it, and keep its top/left edge visible if even bigger.
        return (area_start + (area_length - length) / 2.0).max(area_start);
    }
    preferred_start.clamp(min_start, max_start)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Standard bubble from tauri.conf.json (380x180 logical).
    const BUBBLE: BubbleSize = BubbleSize { width: 380.0, height: 180.0 };

    /// Builds a rectangle tersely for test readability.
    fn rect(x: f64, y: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect { x, y, width, height }
    }

    /// 1920x1080 monitor at the origin with a 40 px taskbar at the bottom.
    fn full_hd_work_area() -> ScreenRect {
        rect(0.0, 0.0, 1920.0, 1040.0)
    }

    #[test]
    fn fits_below_the_selection_and_left_aligned_with_it() {
        let anchor = rect(500.0, 300.0, 120.0, 20.0);
        assert_eq!(compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 1.0), (500.0, 328.0));
    }

    #[test]
    fn flips_above_when_not_enough_room_below() {
        let anchor = rect(500.0, 950.0, 120.0, 20.0);
        let (_, y) = compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 1.0);
        assert_eq!(y, 950.0 - 8.0 - 180.0);
    }

    #[test]
    fn stays_below_when_it_exactly_fits_the_bottom_margin() {
        // below = 832 + 8 = 840 ; 840 + 180 = 1020 ; usable bottom = 1040 - 8 = 1032.
        let anchor = rect(500.0, 812.0, 50.0, 20.0);
        let (_, y) = compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 1.0);
        assert_eq!(y, 840.0);
    }

    #[test]
    fn flips_above_at_the_first_pixel_that_does_not_fit_below() {
        // below = 853 ; 853 + 180 = 1033 > 1032 -> above = 825 - 8 - 180 = 637.
        let anchor = rect(500.0, 825.0, 50.0, 20.0);
        let (_, y) = compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 1.0);
        assert_eq!(y, 637.0);
    }

    #[test]
    fn clamps_to_the_right_edge() {
        let anchor = rect(1800.0, 300.0, 100.0, 20.0);
        let (x, _) = compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 1.0);
        assert_eq!(x, 1920.0 - 8.0 - 380.0);
    }

    #[test]
    fn clamps_to_the_left_edge() {
        let anchor = rect(2.0, 300.0, 100.0, 20.0);
        let (x, _) = compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 1.0);
        assert_eq!(x, 8.0);
    }

    #[test]
    fn clamps_to_the_top_when_anchor_is_above_the_work_area() {
        // Selection in the macOS menu bar, above a work area starting at y = 25.
        let work_area = rect(0.0, 25.0, 1440.0, 875.0);
        let anchor = rect(100.0, 0.0, 50.0, 10.0);
        let (_, y) = compute_bubble_origin(anchor, BUBBLE, work_area, 1.0);
        assert_eq!(y, 25.0 + 8.0);
    }

    #[test]
    fn clamps_to_the_bottom_when_anchor_is_below_the_work_area() {
        // Selection inside the taskbar, below the work area.
        let anchor = rect(100.0, 1050.0, 50.0, 20.0);
        let (_, y) = compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 1.0);
        assert_eq!(y, 1040.0 - 8.0 - 180.0);
    }

    #[test]
    fn tall_selection_with_no_room_either_side_uses_the_roomier_side_and_clamps() {
        // Anchor covers most of a short work area: room above (84) > room below (58).
        let work_area = rect(0.0, 0.0, 1000.0, 400.0);
        let anchor = rect(100.0, 100.0, 50.0, 226.0);
        let (_, y) = compute_bubble_origin(anchor, BUBBLE, work_area, 1.0);
        assert_eq!(y, 8.0);
    }

    #[test]
    fn tall_selection_prefers_below_when_it_has_more_room_then_clamps() {
        let work_area = rect(0.0, 0.0, 1000.0, 400.0);
        let anchor = rect(100.0, 40.0, 50.0, 200.0);
        let (_, y) = compute_bubble_origin(anchor, BUBBLE, work_area, 1.0);
        assert_eq!(y, 400.0 - 8.0 - 180.0);
    }

    #[test]
    fn bubble_wider_than_the_work_area_is_pinned_to_its_left_edge() {
        let work_area = rect(100.0, 0.0, 300.0, 1000.0);
        let (x, _) = compute_bubble_origin(rect(150.0, 100.0, 10.0, 10.0), BUBBLE, work_area, 1.0);
        assert_eq!(x, 100.0);
    }

    #[test]
    fn bubble_that_only_fits_without_margins_is_centered() {
        // Usable width with margins is 374 < 380, but the full width 390 fits: center it.
        let work_area = rect(0.0, 0.0, 390.0, 1000.0);
        let (x, _) = compute_bubble_origin(rect(200.0, 100.0, 10.0, 10.0), BUBBLE, work_area, 1.0);
        assert_eq!(x, 5.0);
    }

    #[test]
    fn bubble_taller_than_the_work_area_is_pinned_to_its_top() {
        let work_area = rect(0.0, 50.0, 1000.0, 100.0);
        let (_, y) = compute_bubble_origin(rect(10.0, 60.0, 10.0, 10.0), BUBBLE, work_area, 1.0);
        assert_eq!(y, 50.0);
    }

    #[test]
    fn secondary_monitor_left_of_primary_with_negative_coordinates() {
        let work_area = rect(-1920.0, 0.0, 1920.0, 1040.0);
        let anchor = rect(-1915.0, 500.0, 100.0, 20.0);
        assert_eq!(compute_bubble_origin(anchor, BUBBLE, work_area, 1.0), (-1912.0, 528.0));
    }

    #[test]
    fn monitor_above_primary_with_negative_y_clamps_right_and_flips() {
        let work_area = rect(0.0, -1080.0, 1920.0, 1080.0);
        let anchor = rect(1850.0, -60.0, 60.0, 20.0);
        let (x, y) = compute_bubble_origin(anchor, BUBBLE, work_area, 1.0);
        assert_eq!(x, 1920.0 - 8.0 - 380.0);
        assert_eq!(y, -60.0 - 8.0 - 180.0);
    }

    #[test]
    fn retina_scale_two_doubles_bubble_size_gap_and_margin() {
        // 1440x900 logical Retina screen = 2880x1800 physical.
        let work_area = rect(0.0, 0.0, 2880.0, 1800.0);
        let anchor = rect(1000.0, 400.0, 200.0, 40.0);
        assert_eq!(compute_bubble_origin(anchor, BUBBLE, work_area, 2.0), (1000.0, 456.0));
    }

    #[test]
    fn retina_scale_two_clamps_right_with_physical_bubble_width() {
        let work_area = rect(0.0, 0.0, 2880.0, 1800.0);
        let (x, _) = compute_bubble_origin(rect(2800.0, 400.0, 40.0, 40.0), BUBBLE, work_area, 2.0);
        assert_eq!(x, 2880.0 - 16.0 - 760.0);
    }

    #[test]
    fn scale_125_percent_flips_above_using_scaled_height() {
        // Bubble 225 px tall at 125 %, gap 10 px, margin 10 px.
        let work_area = rect(0.0, 0.0, 1920.0, 1040.0);
        let anchor = rect(300.0, 820.0, 50.0, 20.0);
        let (_, y) = compute_bubble_origin(anchor, BUBBLE, work_area, 1.25);
        assert_eq!(y, 820.0 - 10.0 - 225.0);
    }

    #[test]
    fn scale_150_percent_clamps_left_with_scaled_margin() {
        let work_area = rect(0.0, 0.0, 2560.0, 1400.0);
        let (x, y) = compute_bubble_origin(rect(0.0, 100.0, 30.0, 30.0), BUBBLE, work_area, 1.5);
        assert_eq!(x, 12.0);
        assert_eq!(y, 100.0 + 30.0 + 12.0);
    }

    #[test]
    fn invalid_scale_factor_falls_back_to_one() {
        let anchor = rect(500.0, 300.0, 120.0, 20.0);
        let expected = compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 1.0);
        assert_eq!(compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 0.0), expected);
        assert_eq!(compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), f64::NAN), expected);
        assert_eq!(compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), -1.5), expected);
    }

    #[test]
    fn zero_size_cursor_anchor_places_bubble_just_below_the_point() {
        let (x, y) = compute_bubble_origin(rect(700.0, 400.0, 0.0, 0.0), BUBBLE, full_hd_work_area(), 1.0);
        assert_eq!((x, y), (700.0, 408.0));
    }

    #[test]
    fn anchor_with_negative_size_is_normalized() {
        let flipped = rect(620.0, 320.0, -120.0, -20.0);
        assert_eq!(compute_bubble_origin(flipped, BUBBLE, full_hd_work_area(), 1.0), (500.0, 328.0));
    }

    #[test]
    fn non_finite_anchor_is_replaced_by_the_work_area_center() {
        let anchor = rect(f64::NAN, 0.0, 10.0, 10.0);
        assert_eq!(compute_bubble_origin(anchor, BUBBLE, full_hd_work_area(), 1.0), (960.0, 528.0));
    }

    #[test]
    fn non_finite_work_area_keeps_the_anchor_origin() {
        let work_area = rect(0.0, 0.0, f64::INFINITY, 1000.0);
        let anchor = rect(42.0, 24.0, 10.0, 10.0);
        assert_eq!(compute_bubble_origin(anchor, BUBBLE, work_area, 1.0), (42.0, 24.0));
    }

    #[test]
    fn everything_non_finite_returns_the_origin() {
        let broken = rect(f64::NAN, f64::NAN, f64::NAN, f64::NAN);
        assert_eq!(compute_bubble_origin(broken, BUBBLE, broken, 1.0), (0.0, 0.0));
    }

    #[test]
    fn negative_or_nan_bubble_size_is_treated_as_zero() {
        let weird = BubbleSize { width: -10.0, height: f64::NAN };
        let (x, y) = compute_bubble_origin(rect(1919.0, 1039.0, 0.0, 0.0), weird, full_hd_work_area(), 1.0);
        assert_eq!((x, y), (1912.0, 1031.0));
    }

    #[test]
    fn result_always_stays_inside_the_work_area() {
        let work_area = rect(-1280.0, -200.0, 1280.0, 1024.0);
        let anchors = [
            rect(-5000.0, -5000.0, 10.0, 10.0),
            rect(5000.0, 5000.0, 10.0, 10.0),
            rect(-640.0, 300.0, 40.0, 20.0),
            rect(-1.0, 823.0, 1.0, 1.0),
        ];
        for anchor in anchors {
            let (x, y) = compute_bubble_origin(anchor, BUBBLE, work_area, 1.0);
            assert!(x >= -1280.0 && x + 380.0 <= 0.0, "x out of bounds for {anchor:?}: {x}");
            assert!(y >= -200.0 && y + 180.0 <= 824.0, "y out of bounds for {anchor:?}: {y}");
        }
    }
}
