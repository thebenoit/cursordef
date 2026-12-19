//! Process-wide state managed by Tauri (`app.manage`) and shared by the shortcut,
//! the tray callbacks and the commands.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::ai::client::DefinitionClient;
use crate::ai::provider::deepseek_provider_config;
use crate::app::feature_flags::FeatureFlagStore;
use crate::app::lookup_registry::LookupRegistry;
use crate::capture::platform_capture;
use crate::domain::{AiError, SelectionCapture};
use crate::usage_log::UsageLog;

/// Everything the lookup flow needs, created once in `setup`.
pub struct AppState {
    /// Set from the tray: shortcut presses are ignored while paused.
    paused: AtomicBool,
    /// Active lookup and lookup id counter.
    pub lookups: LookupRegistry,
    /// OS capture implementation (blocking: always called inside `spawn_blocking`).
    pub capture: Arc<dyn SelectionCapture>,
    /// Serializes captures: two simulated copies at once would fight over the clipboard.
    pub capture_lock: Arc<Mutex<()>>,
    /// DeepSeek client, or the reason it could not be built (reported in the bubble).
    pub definition_client: Result<DefinitionClient, AiError>,
    /// Local JSONL usage log in the app data folder.
    pub usage_log: UsageLog,
    /// Remote-backed feature flags with local cache and safe defaults.
    pub feature_flags: FeatureFlagStore,
}

impl AppState {
    /// Builds the state with the platform capture, default DeepSeek provider and feature flags.
    pub fn new(usage_log: UsageLog, feature_flags: FeatureFlagStore) -> Self {
        Self {
            paused: AtomicBool::new(false),
            lookups: LookupRegistry::default(),
            capture: Arc::from(platform_capture()),
            capture_lock: Arc::new(Mutex::new(())),
            definition_client: DefinitionClient::new(deepseek_provider_config()),
            usage_log,
            feature_flags,
        }
    }

    /// True while the user paused lookups from the tray.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Stores the tray's pause state.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }
}
