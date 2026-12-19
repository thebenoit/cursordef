//! Integration layer: wires capture, AI, bubble, tray and usage log into the running app.
//!
//! - `setup`: startup sequence (bubble panel, usage log, tray, shortcut, startup onboarding).
//! - `onboarding_resume` + `screen_recording_marker`: reopen onboarding at "permissions"
//!   after a macOS restart while Screen Recording is still pending.
//! - `lookup`: shortcut -> capture -> bubble -> stream, closing and retry.
//! - `commands`: Tauri commands of the bubble and onboarding windows.
//! - Pure, unit-tested rules live in `lookup_plan`, `lookup_registry`, `usage_record`, `clock`.

pub mod bubble_events;
pub mod clipboard;
pub mod clock;
pub mod commands;
pub mod definition_stream;
pub mod feature_flags;
pub mod log;
pub mod lookup;
pub mod lookup_plan;
pub mod lookup_registry;
pub mod onboarding_resume;
pub mod onboarding_window;
pub mod permissions;
pub mod privacy_settings;
pub mod screen_recording_marker;
pub mod setup;
pub mod state;
pub mod tray_actions;
pub mod updater;
pub mod usage_record;
