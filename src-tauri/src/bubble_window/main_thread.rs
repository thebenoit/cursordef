//! Runs native window work on the main thread (AppKit and the Win32 hook both require it).

use std::sync::mpsc;
use std::time::Duration;

use tauri::{AppHandle, Runtime};

use crate::bubble_window::error::BubbleWindowError;

/// How long a background caller waits for the main thread before giving up.
const MAIN_THREAD_REPLY_TIMEOUT: Duration = Duration::from_secs(2);

/// Runs `task` on the main thread and returns its result.
///
/// Called from the main thread, Tauri runs the task inline; from another thread the task is
/// queued on the event loop and this call blocks (bounded by `MAIN_THREAD_REPLY_TIMEOUT`).
pub fn run_on_main_thread_and_wait<R, T, F>(app: &AppHandle<R>, task: F) -> Result<T, BubbleWindowError>
where
    R: Runtime,
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (reply_sender, reply_receiver) = mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        // The receiver may have timed out already: a dropped reply is harmless.
        let _ = reply_sender.send(task());
    })
    .map_err(|error| BubbleWindowError::MainThreadUnavailable(error.to_string()))?;
    reply_receiver
        .recv_timeout(MAIN_THREAD_REPLY_TIMEOUT)
        .map_err(|error| BubbleWindowError::MainThreadUnavailable(error.to_string()))
}
