//! Pure flag math for the Windows bubble (extended styles, mouse messages).
//! The numeric values mirror the Win32 headers so they can be unit-tested on any host.

/// `WS_EX_TOPMOST`: the window stays above non-topmost windows.
pub const WS_EX_TOPMOST_BITS: isize = 0x0000_0008;
/// `WS_EX_TOOLWINDOW`: no taskbar button and no Alt+Tab entry.
pub const WS_EX_TOOLWINDOW_BITS: isize = 0x0000_0080;
/// `WS_EX_APPWINDOW`: forces a taskbar button; must be cleared for a tool window.
pub const WS_EX_APPWINDOW_BITS: isize = 0x0004_0000;
/// `WS_EX_NOACTIVATE`: clicking or showing the window never activates it.
pub const WS_EX_NOACTIVATE_BITS: isize = 0x0800_0000;

/// `WM_LBUTTONDOWN` low-level mouse message.
pub const WM_LBUTTONDOWN_ID: u32 = 0x0201;
/// `WM_RBUTTONDOWN` low-level mouse message.
pub const WM_RBUTTONDOWN_ID: u32 = 0x0204;
/// `WM_MBUTTONDOWN` low-level mouse message.
pub const WM_MBUTTONDOWN_ID: u32 = 0x0207;
/// `WM_XBUTTONDOWN` low-level mouse message (side buttons).
pub const WM_XBUTTONDOWN_ID: u32 = 0x020B;

/// Adds the no-activate, tool-window and topmost bits, and removes the app-window bit.
pub fn add_non_activating_bubble_ex_style(current_ex_style: isize) -> isize {
    let required = WS_EX_NOACTIVATE_BITS | WS_EX_TOOLWINDOW_BITS | WS_EX_TOPMOST_BITS;
    (current_ex_style | required) & !WS_EX_APPWINDOW_BITS
}

/// Returns true for any mouse-button press (left, right, middle, side) reported by `WH_MOUSE_LL`.
pub fn is_mouse_button_down_message(message_id: u32) -> bool {
    matches!(
        message_id,
        WM_LBUTTONDOWN_ID | WM_RBUTTONDOWN_ID | WM_MBUTTONDOWN_ID | WM_XBUTTONDOWN_ID
    )
}

/// Rounds a physical coordinate to the nearest pixel; NaN becomes 0 and huge values saturate.
pub fn physical_coordinate_to_i32(coordinate: f64) -> i32 {
    // `as` saturates at i32 bounds and maps NaN to 0, which is the behaviour we want.
    coordinate.round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_coordinates_round_to_the_nearest_pixel() {
        assert_eq!(physical_coordinate_to_i32(10.4), 10);
        assert_eq!(physical_coordinate_to_i32(10.5), 11);
        assert_eq!(physical_coordinate_to_i32(-1272.6), -1273);
    }

    #[test]
    fn broken_physical_coordinates_stay_representable() {
        assert_eq!(physical_coordinate_to_i32(f64::NAN), 0);
        assert_eq!(physical_coordinate_to_i32(f64::INFINITY), i32::MAX);
        assert_eq!(physical_coordinate_to_i32(f64::NEG_INFINITY), i32::MIN);
    }

    #[test]
    fn adds_all_three_bubble_bits_to_an_empty_style() {
        let style = add_non_activating_bubble_ex_style(0);
        assert_eq!(style, WS_EX_NOACTIVATE_BITS | WS_EX_TOOLWINDOW_BITS | WS_EX_TOPMOST_BITS);
    }

    #[test]
    fn keeps_unrelated_existing_bits() {
        // WS_EX_LAYERED (0x80000) is used by transparent windows and must survive.
        let layered = 0x0008_0000;
        assert_eq!(add_non_activating_bubble_ex_style(layered) & layered, layered);
    }

    #[test]
    fn removes_the_app_window_bit() {
        let style = add_non_activating_bubble_ex_style(WS_EX_APPWINDOW_BITS);
        assert_eq!(style & WS_EX_APPWINDOW_BITS, 0);
    }

    #[test]
    fn is_idempotent() {
        let once = add_non_activating_bubble_ex_style(0x0008_0000);
        assert_eq!(add_non_activating_bubble_ex_style(once), once);
    }

    #[test]
    fn recognizes_every_button_down_message() {
        for message in [WM_LBUTTONDOWN_ID, WM_RBUTTONDOWN_ID, WM_MBUTTONDOWN_ID, WM_XBUTTONDOWN_ID] {
            assert!(is_mouse_button_down_message(message), "{message:#x}");
        }
    }

    #[test]
    fn ignores_moves_button_ups_and_wheel() {
        // WM_MOUSEMOVE, WM_LBUTTONUP, WM_RBUTTONUP, WM_MOUSEWHEEL, WM_XBUTTONUP.
        for message in [0x0200, 0x0202, 0x0205, 0x020A, 0x020C] {
            assert!(!is_mouse_button_down_message(message), "{message:#x}");
        }
    }
}
