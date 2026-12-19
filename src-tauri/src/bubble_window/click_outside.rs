//! Shared plumbing for click-outside dismissal (the OS monitors live in the platform modules).

use std::sync::Arc;

/// Callback invoked when the user presses a mouse button outside the visible bubble.
pub type ClickOutsideCallback = Arc<dyn Fn() + Send + Sync + 'static>;

/// Runs the callback on a short-lived thread, outside the OS mouse-event handler.
///
/// The callback typically hides the bubble, which removes the very monitor that is running;
/// leaving the OS handler first avoids re-entrancy and keeps the low-level hook fast.
pub fn dispatch_click_outside(callback: &ClickOutsideCallback) {
    let callback = Arc::clone(callback);
    let spawn_result = std::thread::Builder::new()
        .name("bubble-click-outside".to_string())
        .spawn(move || callback());
    // Failing to spawn only loses this one dismissal; the user can still press Escape.
    if let Err(error) = spawn_result {
        eprintln!("cursordef: click-outside callback could not start: {error}");
    }
}
