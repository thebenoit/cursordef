//! Lane A — pure helpers for the Windows backend (geometry, clipboard formats, UTF-16).
//! Compiled on every OS so the unit tests also run on macOS.

use crate::domain::ScreenRect;

/// DPI that Windows treats as 100 % scaling.
pub const BASE_DPI: f64 = 96.0;

// Standard clipboard formats whose handle is NOT an HGLOBAL (GDI objects, metafiles,
// owner-drawn) and therefore cannot be saved as raw bytes.
const CF_BITMAP: u32 = 2;
const CF_METAFILEPICT: u32 = 3;
const CF_PALETTE: u32 = 9;
const CF_ENHMETAFILE: u32 = 14;
const CF_OWNERDISPLAY: u32 = 0x0080;
const CF_DSPBITMAP: u32 = 0x0082;
const CF_DSPMETAFILEPICT: u32 = 0x0083;
const CF_DSPENHMETAFILE: u32 = 0x008E;
/// Private formats: handle type unknown, never freed by the system.
const CF_PRIVATE_RANGE: std::ops::RangeInclusive<u32> = 0x0200..=0x02FF;
/// GDI object formats: handles are GDI objects.
const CF_GDIOBJ_RANGE: std::ops::RangeInclusive<u32> = 0x0300..=0x03FF;

/// True when the clipboard format stores an HGLOBAL we can copy byte-for-byte and restore.
/// `CF_BITMAP` is still restored indirectly: Windows re-synthesizes it from `CF_DIB`.
pub fn is_restorable_clipboard_format(format: u32) -> bool {
    let gdi_or_owner_formats = [
        CF_BITMAP,
        CF_METAFILEPICT,
        CF_PALETTE,
        CF_ENHMETAFILE,
        CF_OWNERDISPLAY,
        CF_DSPBITMAP,
        CF_DSPMETAFILEPICT,
        CF_DSPENHMETAFILE,
    ];
    format != 0
        && !gdi_or_owner_formats.contains(&format)
        && !CF_PRIVATE_RANGE.contains(&format)
        && !CF_GDIOBJ_RANGE.contains(&format)
}

/// Decodes UTF-16 up to the first NUL (clipboard text is NUL-terminated); lossy on bad pairs.
pub fn decode_utf16_until_nul(units: &[u16]) -> String {
    let end = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// Reinterprets little-endian bytes as UTF-16 code units (a trailing odd byte is dropped).
pub fn utf16_units_from_le_bytes(bytes: &[u8]) -> Vec<u16> {
    let (pairs, _trailing_byte) = bytes.as_chunks::<2>();
    pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect()
}

/// Union of UI Automation bounding rectangles, given flat as `[x, y, w, h, x, y, w, h, ...]`.
/// Non-finite or empty rectangles are ignored; `None` when nothing usable remains.
pub fn union_of_bounding_rectangles(flat_values: &[f64]) -> Option<ScreenRect> {
    let (quadruples, _partial) = flat_values.as_chunks::<4>();
    quadruples
        .iter()
        .map(|&[x, y, width, height]| ScreenRect { x, y, width, height })
        .filter(is_usable_line_rect)
        .reduce(union_of_two_rects)
}

/// A line rectangle with finite coordinates and a positive area.
fn is_usable_line_rect(rect: &ScreenRect) -> bool {
    [rect.x, rect.y, rect.width, rect.height].iter().all(|v| v.is_finite())
        && rect.width > 0.0
        && rect.height > 0.0
}

/// Smallest rectangle containing both inputs.
fn union_of_two_rects(a: ScreenRect, b: ScreenRect) -> ScreenRect {
    let left = a.x.min(b.x);
    let top = a.y.min(b.y);
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    ScreenRect { x: left, y: top, width: right - left, height: bottom - top }
}

/// Monitor scale factor from its DPI (0 = unknown -> 100 %).
pub fn scale_factor_from_dpi(dpi: u32) -> f64 {
    if dpi == 0 { 1.0 } else { f64::from(dpi) / BASE_DPI }
}

/// Converts a physical-pixel rect to logical pixels with the monitor's scale factor.
pub fn physical_rect_to_logical(rect: ScreenRect, scale_factor: f64) -> ScreenRect {
    let scale = sanitized_scale(scale_factor);
    ScreenRect {
        x: rect.x / scale,
        y: rect.y / scale,
        width: rect.width / scale,
        height: rect.height / scale,
    }
}

/// Converts a physical-pixel point to logical pixels.
pub fn physical_point_to_logical(x: f64, y: f64, scale_factor: f64) -> (f64, f64) {
    let scale = sanitized_scale(scale_factor);
    (x / scale, y / scale)
}

/// Guards against zero, negative or NaN scale factors.
fn sanitized_scale(scale_factor: f64) -> f64 {
    if scale_factor.is_finite() && scale_factor > 0.0 { scale_factor } else { 1.0 }
}

/// True when a `GetAsyncKeyState` result says the key is currently down (high bit set).
pub fn is_key_down_state(state: i16) -> bool {
    state < 0
}

/// Pixel-aligned capture box in physical virtual-screen pixels (may be negative on
/// monitors left of / above the primary one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalPixelBox {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Physical pixels to capture for a logical region: scaled, then rounded outward so no
/// edge pixel is lost. `None` when non-finite, empty, or outside the `i32` range.
pub fn logical_region_to_physical_box(region: ScreenRect, scale_factor: f64) -> Option<PhysicalPixelBox> {
    let scale = sanitized_scale(scale_factor);
    let left = (region.x * scale).floor();
    let top = (region.y * scale).floor();
    let right = ((region.x + region.width) * scale).ceil();
    let bottom = ((region.y + region.height) * scale).ceil();
    pixel_box_from_edges(left, top, right, bottom)
}

/// Box from whole-pixel edges; `None` when empty or not representable as `i32`.
fn pixel_box_from_edges(left: f64, top: f64, right: f64, bottom: f64) -> Option<PhysicalPixelBox> {
    if right <= left || bottom <= top {
        return None;
    }
    Some(PhysicalPixelBox {
        x: whole_f64_to_i32(left)?,
        y: whole_f64_to_i32(top)?,
        width: whole_f64_to_i32(right - left)?,
        height: whole_f64_to_i32(bottom - top)?,
    })
}

/// Exact `i32` for a finite whole number in range, `None` otherwise (NaN included).
fn whole_f64_to_i32(value: f64) -> Option<i32> {
    let in_range = value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX);
    in_range.then_some(value as i32)
}

/// Shrinks a box around its center so neither side exceeds `max_dimension`
/// (the OCR engine's image limit). 0 means "no limit".
pub fn clamp_box_to_max_dimension(area: PhysicalPixelBox, max_dimension: u32) -> PhysicalPixelBox {
    if max_dimension == 0 {
        return area;
    }
    let max = i32::try_from(max_dimension).unwrap_or(i32::MAX);
    let (x, width) = clamp_span_around_center(area.x, area.width, max);
    let (y, height) = clamp_span_around_center(area.y, area.height, max);
    PhysicalPixelBox { x, y, width, height }
}

/// One axis of `clamp_box_to_max_dimension`: keeps the span's center, caps its length.
fn clamp_span_around_center(start: i32, length: i32, max: i32) -> (i32, i32) {
    if length <= max {
        return (start, length);
    }
    let excess = length - max;
    (start.saturating_add(excess / 2), max)
}

/// Byte length of a 32-bit BGRA image; `None` for a non-positive size or on overflow.
pub fn bgra_byte_len(width: i32, height: i32) -> Option<usize> {
    let width = usize::try_from(width).ok().filter(|width| *width > 0)?;
    let height = usize::try_from(height).ok().filter(|height| *height > 0)?;
    width.checked_mul(height)?.checked_mul(4)
}

/// Sets every pixel's alpha byte to 255: GDI screen captures leave it at 0, which an
/// alpha-aware consumer would read as fully transparent. A trailing partial pixel is ignored.
pub fn force_opaque_bgra(pixels: &mut [u8]) {
    let (whole_pixels, _partial) = pixels.as_chunks_mut::<4>();
    for [_blue, _green, _red, alpha] in whole_pixels {
        *alpha = u8::MAX;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hglobal_formats_are_restorable() {
        for format in [1, 7, 8, 13, 15, 16, 17, 0xC000, 0xC123, 0xFFFF] {
            assert!(is_restorable_clipboard_format(format), "format {format}");
        }
    }

    #[test]
    fn gdi_private_and_owner_formats_are_not_restorable() {
        for format in [0, 2, 3, 9, 14, 0x80, 0x82, 0x83, 0x8E, 0x200, 0x2FF, 0x300, 0x3FF] {
            assert!(!is_restorable_clipboard_format(format), "format {format}");
        }
    }

    #[test]
    fn utf16_decoding_stops_at_nul() {
        let units: Vec<u16> = "burn rate\0garbage".encode_utf16().collect();
        assert_eq!(decode_utf16_until_nul(&units), "burn rate");
        let units: Vec<u16> = "café 🚀".encode_utf16().collect();
        assert_eq!(decode_utf16_until_nul(&units), "café 🚀");
        assert_eq!(decode_utf16_until_nul(&[]), "");
        assert_eq!(decode_utf16_until_nul(&[0, 65]), "");
    }

    #[test]
    fn utf16_decoding_replaces_lone_surrogates() {
        assert_eq!(decode_utf16_until_nul(&[0xD800, 65]), "\u{FFFD}A");
    }

    #[test]
    fn le_bytes_become_utf16_units() {
        assert_eq!(utf16_units_from_le_bytes(&[0x41, 0x00, 0xE9, 0x00]), vec![0x41, 0xE9]);
        assert_eq!(utf16_units_from_le_bytes(&[0x41, 0x00, 0x42]), vec![0x41]);
        assert_eq!(utf16_units_from_le_bytes(&[]), Vec::<u16>::new());
        let bytes: Vec<u8> = "hé\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_utf16_until_nul(&utf16_units_from_le_bytes(&bytes)), "hé");
    }

    #[test]
    fn union_of_single_rect_is_itself() {
        let rect = union_of_bounding_rectangles(&[10.0, 20.0, 30.0, 40.0]);
        assert_eq!(rect, Some(ScreenRect { x: 10.0, y: 20.0, width: 30.0, height: 40.0 }));
    }

    #[test]
    fn union_covers_multi_line_selection() {
        let rect = union_of_bounding_rectangles(&[100.0, 10.0, 50.0, 20.0, 0.0, 30.0, 80.0, 20.0]);
        assert_eq!(rect, Some(ScreenRect { x: 0.0, y: 10.0, width: 150.0, height: 40.0 }));
    }

    #[test]
    fn union_ignores_empty_invalid_and_partial_rects() {
        assert_eq!(union_of_bounding_rectangles(&[]), None);
        assert_eq!(union_of_bounding_rectangles(&[1.0, 2.0, 0.0, 0.0]), None);
        assert_eq!(union_of_bounding_rectangles(&[f64::NAN, 2.0, 3.0, 4.0]), None);
        assert_eq!(
            union_of_bounding_rectangles(&[1.0, 2.0, 3.0, 4.0, 9.0, 9.0]),
            Some(ScreenRect { x: 1.0, y: 2.0, width: 3.0, height: 4.0 })
        );
    }

    #[test]
    fn dpi_maps_to_scale_factor() {
        assert_eq!(scale_factor_from_dpi(96), 1.0);
        assert_eq!(scale_factor_from_dpi(120), 1.25);
        assert_eq!(scale_factor_from_dpi(144), 1.5);
        assert_eq!(scale_factor_from_dpi(192), 2.0);
        assert_eq!(scale_factor_from_dpi(0), 1.0);
    }

    #[test]
    fn physical_to_logical_divides_by_scale() {
        let rect = ScreenRect { x: 150.0, y: 300.0, width: 75.0, height: 30.0 };
        assert_eq!(
            physical_rect_to_logical(rect, 1.5),
            ScreenRect { x: 100.0, y: 200.0, width: 50.0, height: 20.0 }
        );
        assert_eq!(physical_point_to_logical(250.0, 500.0, 1.25), (200.0, 400.0));
    }

    #[test]
    fn invalid_scale_is_treated_as_one() {
        let rect = ScreenRect { x: 10.0, y: 10.0, width: 5.0, height: 5.0 };
        assert_eq!(physical_rect_to_logical(rect, 0.0), rect);
        assert_eq!(physical_rect_to_logical(rect, -2.0), rect);
        assert_eq!(physical_rect_to_logical(rect, f64::NAN), rect);
        assert_eq!(physical_point_to_logical(3.0, 4.0, 0.0), (3.0, 4.0));
    }

    // --- logical_region_to_physical_box ---

    /// Shorthand for a logical rect.
    fn logical(x: f64, y: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect { x, y, width, height }
    }

    /// Shorthand for a physical box.
    fn pixels(x: i32, y: i32, width: i32, height: i32) -> PhysicalPixelBox {
        PhysicalPixelBox { x, y, width, height }
    }

    #[test]
    fn region_at_100_percent_maps_one_to_one() {
        assert_eq!(logical_region_to_physical_box(logical(10.0, 20.0, 300.0, 40.0), 1.0), Some(pixels(10, 20, 300, 40)));
    }

    #[test]
    fn region_is_scaled_by_monitor_factor() {
        assert_eq!(logical_region_to_physical_box(logical(100.0, 50.0, 200.0, 20.0), 1.5), Some(pixels(150, 75, 300, 30)));
        assert_eq!(logical_region_to_physical_box(logical(10.0, 10.0, 10.0, 10.0), 2.0), Some(pixels(20, 20, 20, 20)));
    }

    #[test]
    fn fractional_edges_are_rounded_outward() {
        // 1.25 x 10.4 = 13.0 -> 13; (10.4 + 5.3) x 1.25 = 19.625 -> 20.
        assert_eq!(logical_region_to_physical_box(logical(10.4, 10.4, 5.3, 5.3), 1.25), Some(pixels(13, 13, 7, 7)));
        assert_eq!(logical_region_to_physical_box(logical(0.2, 0.2, 0.1, 0.1), 1.0), Some(pixels(0, 0, 1, 1)));
    }

    #[test]
    fn negative_coordinates_of_secondary_monitors_are_kept() {
        assert_eq!(logical_region_to_physical_box(logical(-1920.0, -100.0, 900.0, 60.0), 1.0), Some(pixels(-1920, -100, 900, 60)));
        assert_eq!(logical_region_to_physical_box(logical(-0.5, -0.5, 1.0, 1.0), 1.0), Some(pixels(-1, -1, 2, 2)));
    }

    #[test]
    fn invalid_scale_falls_back_to_one_for_regions() {
        let expected = Some(pixels(1, 2, 3, 4));
        assert_eq!(logical_region_to_physical_box(logical(1.0, 2.0, 3.0, 4.0), 0.0), expected);
        assert_eq!(logical_region_to_physical_box(logical(1.0, 2.0, 3.0, 4.0), f64::NAN), expected);
    }

    #[test]
    fn empty_or_invalid_regions_have_no_box() {
        assert_eq!(logical_region_to_physical_box(logical(0.0, 0.0, 0.0, 10.0), 1.0), None);
        assert_eq!(logical_region_to_physical_box(logical(0.0, 0.0, 10.0, -5.0), 1.0), None);
        assert_eq!(logical_region_to_physical_box(logical(f64::NAN, 0.0, 10.0, 10.0), 1.0), None);
        assert_eq!(logical_region_to_physical_box(logical(0.0, 0.0, f64::INFINITY, 10.0), 1.0), None);
    }

    #[test]
    fn regions_outside_i32_range_have_no_box() {
        assert_eq!(logical_region_to_physical_box(logical(3e9, 0.0, 10.0, 10.0), 1.0), None);
        assert_eq!(logical_region_to_physical_box(logical(-2e9, 0.0, 4e9, 10.0), 1.0), None);
    }

    // --- clamp_box_to_max_dimension ---

    #[test]
    fn box_within_limit_is_unchanged() {
        assert_eq!(clamp_box_to_max_dimension(pixels(5, 6, 100, 50), 2600), pixels(5, 6, 100, 50));
        assert_eq!(clamp_box_to_max_dimension(pixels(5, 6, 2600, 2600), 2600), pixels(5, 6, 2600, 2600));
    }

    #[test]
    fn oversized_box_is_shrunk_around_its_center() {
        assert_eq!(clamp_box_to_max_dimension(pixels(0, 0, 3000, 100), 2600), pixels(200, 0, 2600, 100));
        assert_eq!(clamp_box_to_max_dimension(pixels(-500, 10, 50, 1001), 1000), pixels(-500, 10, 50, 1000));
    }

    #[test]
    fn zero_limit_means_unlimited_and_huge_limit_is_safe() {
        assert_eq!(clamp_box_to_max_dimension(pixels(0, 0, 9000, 9000), 0), pixels(0, 0, 9000, 9000));
        assert_eq!(clamp_box_to_max_dimension(pixels(0, 0, 9000, 9000), u32::MAX), pixels(0, 0, 9000, 9000));
    }

    #[test]
    fn clamping_near_i32_max_saturates() {
        let clamped = clamp_box_to_max_dimension(pixels(i32::MAX - 10, 0, 100, 10), 20);
        assert_eq!(clamped, pixels(i32::MAX, 0, 20, 10));
    }

    // --- BGRA buffers ---

    #[test]
    fn bgra_byte_len_table() {
        assert_eq!(bgra_byte_len(1, 1), Some(4));
        assert_eq!(bgra_byte_len(900, 60), Some(216_000));
        assert_eq!(bgra_byte_len(0, 10), None);
        assert_eq!(bgra_byte_len(10, 0), None);
        assert_eq!(bgra_byte_len(-1, 10), None);
        assert_eq!(bgra_byte_len(10, -1), None);
        assert_eq!(bgra_byte_len(i32::MAX, i32::MAX).is_some(), usize::BITS >= 64);
    }

    #[test]
    fn force_opaque_sets_only_alpha_bytes() {
        let mut buffer = vec![1, 2, 3, 0, 4, 5, 6, 7];
        force_opaque_bgra(&mut buffer);
        assert_eq!(buffer, vec![1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn force_opaque_ignores_trailing_partial_pixel_and_empty_buffers() {
        let mut buffer = vec![9, 9, 9, 0, 1, 2];
        force_opaque_bgra(&mut buffer);
        assert_eq!(buffer, vec![9, 9, 9, 255, 1, 2]);
        let mut empty: Vec<u8> = Vec::new();
        force_opaque_bgra(&mut empty);
        assert!(empty.is_empty());
    }

    #[test]
    fn key_state_high_bit_means_down() {
        assert!(is_key_down_state(i16::MIN));
        assert!(is_key_down_state(-32767));
        assert!(!is_key_down_state(0));
        assert!(!is_key_down_state(1));
    }
}
