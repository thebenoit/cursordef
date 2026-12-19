//! Pure rectangle helpers shared by bubble placement and click-outside detection.
//! No OS calls here, so every function is unit-testable on any platform.

use crate::domain::ScreenRect;

/// Scale factor used when the OS reports a zero, negative or non-finite value.
pub const FALLBACK_SCALE_FACTOR: f64 = 1.0;

/// Returns true when the point lies outside the rectangle; points on an edge count as inside.
/// A non-finite point or rectangle is treated as "outside" so a bad reading never keeps the bubble open.
pub fn is_point_outside_rect(point_x: f64, point_y: f64, rect: &ScreenRect) -> bool {
    !is_point_inside_rect(point_x, point_y, rect)
}

/// Returns true when the point lies inside the rectangle or on its edge.
pub fn is_point_inside_rect(point_x: f64, point_y: f64, rect: &ScreenRect) -> bool {
    // Comparisons with NaN are always false, so a NaN point is never inside.
    let rect = normalize_rect(rect);
    point_x >= rect.x
        && point_x <= rect.x + rect.width
        && point_y >= rect.y
        && point_y <= rect.y + rect.height
}

/// Flips negative widths/heights so the rectangle always grows right and down from (x, y).
pub fn normalize_rect(rect: &ScreenRect) -> ScreenRect {
    // A negative width means the origin is the right edge: move it to the left edge.
    let (x, width) = normalize_axis(rect.x, rect.width);
    let (y, height) = normalize_axis(rect.y, rect.height);
    ScreenRect { x, y, width, height }
}

/// Returns (start, length) with a non-negative length for one axis of a rectangle.
fn normalize_axis(start: f64, length: f64) -> (f64, f64) {
    if length < 0.0 {
        (start + length, -length)
    } else {
        (start, length)
    }
}

/// Returns true when every coordinate of the rectangle is a finite number.
pub fn is_finite_rect(rect: &ScreenRect) -> bool {
    rect.x.is_finite() && rect.y.is_finite() && rect.width.is_finite() && rect.height.is_finite()
}

/// Returns the center point of the rectangle.
pub fn rect_center(rect: &ScreenRect) -> (f64, f64) {
    let rect = normalize_rect(rect);
    (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

/// Multiplies every coordinate of the rectangle by `factor` (logical <-> physical conversion).
pub fn scale_rect(rect: &ScreenRect, factor: f64) -> ScreenRect {
    ScreenRect {
        x: rect.x * factor,
        y: rect.y * factor,
        width: rect.width * factor,
        height: rect.height * factor,
    }
}

/// Replaces a zero, negative or non-finite scale factor with `FALLBACK_SCALE_FACTOR`.
pub fn sanitize_scale_factor(scale_factor: f64) -> f64 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        FALLBACK_SCALE_FACTOR
    }
}

/// Squared distance from a point to the closest point of a rectangle (0 when inside).
pub fn squared_distance_to_rect(point_x: f64, point_y: f64, rect: &ScreenRect) -> f64 {
    let rect = normalize_rect(rect);
    // Distance along each axis is zero when the point is within that axis' span.
    let dx = axis_distance(point_x, rect.x, rect.x + rect.width);
    let dy = axis_distance(point_y, rect.y, rect.y + rect.height);
    dx * dx + dy * dy
}

/// Distance from a coordinate to the closed interval [start, end] on one axis.
fn axis_distance(value: f64, start: f64, end: f64) -> f64 {
    if value < start {
        start - value
    } else if value > end {
        value - end
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a rectangle tersely for test readability.
    fn rect(x: f64, y: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect { x, y, width, height }
    }

    #[test]
    fn point_in_the_middle_is_inside() {
        assert!(!is_point_outside_rect(50.0, 50.0, &rect(0.0, 0.0, 100.0, 100.0)));
    }

    #[test]
    fn point_on_each_edge_counts_as_inside() {
        let bubble = rect(10.0, 20.0, 100.0, 50.0);
        assert!(!is_point_outside_rect(10.0, 40.0, &bubble), "left edge");
        assert!(!is_point_outside_rect(110.0, 40.0, &bubble), "right edge");
        assert!(!is_point_outside_rect(50.0, 20.0, &bubble), "top edge");
        assert!(!is_point_outside_rect(50.0, 70.0, &bubble), "bottom edge");
        assert!(!is_point_outside_rect(110.0, 70.0, &bubble), "bottom-right corner");
    }

    #[test]
    fn point_just_beyond_each_edge_is_outside() {
        let bubble = rect(10.0, 20.0, 100.0, 50.0);
        assert!(is_point_outside_rect(9.9, 40.0, &bubble), "left");
        assert!(is_point_outside_rect(110.1, 40.0, &bubble), "right");
        assert!(is_point_outside_rect(50.0, 19.9, &bubble), "above");
        assert!(is_point_outside_rect(50.0, 70.1, &bubble), "below");
    }

    #[test]
    fn point_far_away_is_outside() {
        assert!(is_point_outside_rect(5000.0, -3000.0, &rect(0.0, 0.0, 380.0, 180.0)));
    }

    #[test]
    fn negative_coordinates_are_handled_for_monitors_left_of_primary() {
        let bubble = rect(-1500.0, -200.0, 380.0, 180.0);
        assert!(!is_point_outside_rect(-1400.0, -100.0, &bubble));
        assert!(is_point_outside_rect(-1000.0, -100.0, &bubble));
    }

    #[test]
    fn rect_with_negative_size_is_normalized_before_hit_testing() {
        let flipped = rect(110.0, 70.0, -100.0, -50.0);
        assert!(!is_point_outside_rect(50.0, 40.0, &flipped));
        assert!(is_point_outside_rect(120.0, 40.0, &flipped));
    }

    #[test]
    fn zero_size_rect_only_contains_its_origin() {
        let point_rect = rect(5.0, 5.0, 0.0, 0.0);
        assert!(!is_point_outside_rect(5.0, 5.0, &point_rect));
        assert!(is_point_outside_rect(5.1, 5.0, &point_rect));
    }

    #[test]
    fn nan_point_is_treated_as_outside() {
        let bubble = rect(0.0, 0.0, 100.0, 100.0);
        assert!(is_point_outside_rect(f64::NAN, 50.0, &bubble));
        assert!(is_point_outside_rect(50.0, f64::NAN, &bubble));
    }

    #[test]
    fn nan_rect_is_treated_as_outside() {
        assert!(is_point_outside_rect(1.0, 1.0, &rect(f64::NAN, 0.0, 10.0, 10.0)));
    }

    #[test]
    fn normalize_rect_keeps_positive_rects_unchanged() {
        let original = rect(1.0, 2.0, 3.0, 4.0);
        assert_eq!(normalize_rect(&original), original);
    }

    #[test]
    fn normalize_rect_flips_negative_width_and_height() {
        assert_eq!(normalize_rect(&rect(10.0, 10.0, -4.0, -6.0)), rect(6.0, 4.0, 4.0, 6.0));
    }

    #[test]
    fn is_finite_rect_detects_infinite_and_nan_values() {
        assert!(is_finite_rect(&rect(0.0, 0.0, 1.0, 1.0)));
        assert!(!is_finite_rect(&rect(f64::INFINITY, 0.0, 1.0, 1.0)));
        assert!(!is_finite_rect(&rect(0.0, 0.0, f64::NAN, 1.0)));
    }

    #[test]
    fn rect_center_is_the_midpoint() {
        assert_eq!(rect_center(&rect(10.0, 20.0, 100.0, 40.0)), (60.0, 40.0));
    }

    #[test]
    fn scale_rect_multiplies_all_fields() {
        assert_eq!(scale_rect(&rect(1.0, 2.0, 3.0, 4.0), 1.5), rect(1.5, 3.0, 4.5, 6.0));
    }

    #[test]
    fn sanitize_scale_factor_keeps_valid_values() {
        assert_eq!(sanitize_scale_factor(1.0), 1.0);
        assert_eq!(sanitize_scale_factor(1.25), 1.25);
        assert_eq!(sanitize_scale_factor(2.0), 2.0);
    }

    #[test]
    fn sanitize_scale_factor_replaces_invalid_values() {
        assert_eq!(sanitize_scale_factor(0.0), FALLBACK_SCALE_FACTOR);
        assert_eq!(sanitize_scale_factor(-2.0), FALLBACK_SCALE_FACTOR);
        assert_eq!(sanitize_scale_factor(f64::NAN), FALLBACK_SCALE_FACTOR);
        assert_eq!(sanitize_scale_factor(f64::INFINITY), FALLBACK_SCALE_FACTOR);
    }

    #[test]
    fn squared_distance_is_zero_inside_and_on_edges() {
        let area = rect(0.0, 0.0, 10.0, 10.0);
        assert_eq!(squared_distance_to_rect(5.0, 5.0, &area), 0.0);
        assert_eq!(squared_distance_to_rect(10.0, 0.0, &area), 0.0);
    }

    #[test]
    fn squared_distance_measures_to_the_closest_edge_or_corner() {
        let area = rect(0.0, 0.0, 10.0, 10.0);
        assert_eq!(squared_distance_to_rect(13.0, 5.0, &area), 9.0);
        assert_eq!(squared_distance_to_rect(-3.0, -4.0, &area), 25.0);
    }
}
