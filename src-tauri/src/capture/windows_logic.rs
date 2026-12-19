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
    bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect()
}

/// Union of UI Automation bounding rectangles, given flat as `[x, y, w, h, x, y, w, h, ...]`.
/// Non-finite or empty rectangles are ignored; `None` when nothing usable remains.
pub fn union_of_bounding_rectangles(flat_values: &[f64]) -> Option<ScreenRect> {
    flat_values
        .chunks_exact(4)
        .map(|v| ScreenRect { x: v[0], y: v[1], width: v[2], height: v[3] })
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

    #[test]
    fn key_state_high_bit_means_down() {
        assert!(is_key_down_state(i16::MIN));
        assert!(is_key_down_state(-32767));
        assert!(!is_key_down_state(0));
        assert!(!is_key_down_state(1));
    }
}
