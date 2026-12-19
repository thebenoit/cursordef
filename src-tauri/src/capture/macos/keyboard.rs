//! Lane A — macOS keyboard: modifier state polling and the simulated Cmd+C.

use std::time::Duration;

use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGKeyCode,
};

use crate::capture::clipboard_guard::{
    ClipboardError, MODIFIER_POLL_INTERVAL, SystemClock, poll_until_true,
};

/// Virtual key code of the "C" key on an ANSI layout (`kVK_ANSI_C`).
const KEY_CODE_C: CGKeyCode = 8;

/// Modifiers that, if still held, would turn Cmd+C into a different shortcut.
fn shortcut_modifier_flags() -> CGEventFlags {
    CGEventFlags::MaskCommand
        | CGEventFlags::MaskControl
        | CGEventFlags::MaskAlternate
        | CGEventFlags::MaskShift
}

/// True when any shortcut modifier is currently pressed (hardware + software state).
fn are_shortcut_modifiers_held() -> bool {
    let flags = CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState);
    flags.intersects(shortcut_modifier_flags())
}

/// Waits until the user releases the global shortcut's modifiers; false on timeout.
pub fn wait_until_modifiers_released(timeout: Duration) -> bool {
    poll_until_true(&SystemClock::new(), timeout, MODIFIER_POLL_INTERVAL, || {
        !are_shortcut_modifiers_held()
    })
}

/// Posts Cmd+C (key down then key up) to the frontmost app.
/// Requires the Accessibility permission. Uses the ANSI key position, so a pure Dvorak
/// layout may receive a different letter (known limitation).
pub fn send_command_c() -> Result<(), ClipboardError> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
    post_command_key(source.as_deref(), KEY_CODE_C, true)?;
    post_command_key(source.as_deref(), KEY_CODE_C, false)
}

/// Creates and posts one keyboard event with only the Command modifier set.
fn post_command_key(
    source: Option<&CGEventSource>,
    key_code: CGKeyCode,
    key_down: bool,
) -> Result<(), ClipboardError> {
    let event = CGEvent::new_keyboard_event(source, key_code, key_down)
        .ok_or_else(|| ClipboardError("could not create keyboard event".into()))?;
    CGEvent::set_flags(Some(&event), CGEventFlags::MaskCommand);
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
    Ok(())
}
