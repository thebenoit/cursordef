//! Lane A — Windows keyboard: modifier state polling and the simulated Ctrl+C.

use std::time::Duration;

use ::windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    SendInput, VIRTUAL_KEY, VK_C, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};

use crate::capture::clipboard_guard::{
    ClipboardError, MODIFIER_POLL_INTERVAL, SystemClock, poll_until_true,
};
use crate::capture::windows_logic::is_key_down_state;

/// Modifiers that, if still held, would turn Ctrl+C into a different shortcut.
const SHORTCUT_MODIFIERS: [VIRTUAL_KEY; 5] = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];

/// True when any shortcut modifier is physically down.
fn are_shortcut_modifiers_held() -> bool {
    SHORTCUT_MODIFIERS.iter().any(|key| {
        // SAFETY: plain virtual-key query.
        is_key_down_state(unsafe { GetAsyncKeyState(i32::from(key.0)) })
    })
}

/// Waits until the user releases the global shortcut's modifiers; false on timeout.
pub fn wait_until_modifiers_released(timeout: Duration) -> bool {
    poll_until_true(&SystemClock::new(), timeout, MODIFIER_POLL_INTERVAL, || {
        !are_shortcut_modifiers_held()
    })
}

/// Sends Ctrl down, C down, C up, Ctrl up. Fails when Windows blocks the injection
/// (e.g. the foreground app runs elevated and UIPI drops our input).
pub fn send_control_c() -> Result<(), ClipboardError> {
    let inputs = [
        keyboard_input(VK_CONTROL, false),
        keyboard_input(VK_C, false),
        keyboard_input(VK_C, true),
        keyboard_input(VK_CONTROL, true),
    ];
    // SAFETY: `inputs` is a valid slice of initialized INPUT structures.
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(ClipboardError(format!("SendInput injected {sent} of {} events", inputs.len())))
    }
}

/// One key-down or key-up event for `SendInput`.
fn keyboard_input(key: VIRTUAL_KEY, key_up: bool) -> INPUT {
    let flags = if key_up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: key, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}
