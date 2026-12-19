//! Lane A — COM apartment scope for UI Automation calls on arbitrary worker threads.

use ::windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use ::windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

/// Joins the multithreaded apartment for the current scope (UIA clients should be MTA).
/// Uninitializes on drop only if this guard actually initialized COM.
pub struct ComApartment {
    must_uninitialize: bool,
}

impl ComApartment {
    /// Enters COM; `None` when COM cannot be used on this thread at all.
    pub fn enter() -> Option<Self> {
        // SAFETY: standard COM initialization; balanced by `Drop` when it succeeds.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result.is_ok() {
            return Some(Self { must_uninitialize: true });
        }
        // The thread is already an STA (e.g. a UI thread): COM is usable, nothing to undo.
        if result == RPC_E_CHANGED_MODE {
            return Some(Self { must_uninitialize: false });
        }
        None
    }
}

impl Drop for ComApartment {
    /// Balances a successful `CoInitializeEx`.
    fn drop(&mut self) {
        if self.must_uninitialize {
            // SAFETY: paired with the successful `CoInitializeEx` in `enter`.
            unsafe { CoUninitialize() };
        }
    }
}
