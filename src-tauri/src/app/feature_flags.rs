//! Remote feature flags fetched from GitHub (`flags.json`), cached locally on disk,
//! and backed by safe compiled-in defaults so the app always works offline.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};

use crate::app::log::log_warning;

/// Default remote URL hosting `flags.json` on the repository's `main` branch.
pub const DEFAULT_FLAGS_URL: &str =
    "https://raw.githubusercontent.com/thebenoit/cursordef/main/flags.json";

/// Local cache filename stored inside the Tauri app data directory.
const FLAGS_CACHE_FILENAME: &str = "feature_flags_cache.json";

/// Network timeout for the background remote flag fetch.
const FETCH_TIMEOUT: Duration = Duration::from_secs(5);

/// Default message shown when the remote kill switch is active without custom text.
pub const DEFAULT_KILL_SWITCH_MESSAGE: &str =
    "cursordef est temporairement en maintenance. Réessaie dans quelques instants.";

/// Onboarding-related feature flags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OnboardingFlags {
    /// Show the Screen Recording row in the macOS permissions step.
    pub show_screen_recording: bool,
    /// Block "Continuer" until Screen Recording is granted.
    pub require_screen_recording: bool,
}

impl Default for OnboardingFlags {
    fn default() -> Self {
        Self {
            show_screen_recording: true,
            require_screen_recording: false,
        }
    }
}

/// Optional remote overrides for AI requests.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiFlags {
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub system_prompt_override: Option<String>,
}

/// Emergency kill switch to pause lookups remotely with a user-facing message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KillSwitchFlags {
    pub enabled: bool,
    pub message: Option<String>,
}

/// Optional announcement banner text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AnnouncementFlags {
    pub text: Option<String>,
}

/// Full feature flag payload. Missing fields always fall back to `Default`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FeatureFlags {
    pub schema_version: u32,
    pub ocr_fallback_enabled: bool,
    pub auto_update_enabled: bool,
    pub onboarding: OnboardingFlags,
    pub ai: AiFlags,
    pub kill_switch: KillSwitchFlags,
    pub announcement: AnnouncementFlags,
}

impl Default for FeatureFlags {
    fn default() -> Self {
        Self {
            schema_version: 1,
            ocr_fallback_enabled: true,
            auto_update_enabled: true,
            onboarding: OnboardingFlags::default(),
            ai: AiFlags::default(),
            kill_switch: KillSwitchFlags::default(),
            announcement: AnnouncementFlags::default(),
        }
    }
}

impl FeatureFlags {
    /// Returns the kill-switch message if the kill switch is active, else `None`.
    pub fn active_kill_switch_message(&self) -> Option<String> {
        if !self.kill_switch.enabled {
            return None;
        }
        let custom = self
            .kill_switch
            .message
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        Some(custom.unwrap_or(DEFAULT_KILL_SWITCH_MESSAGE).to_string())
    }
}

/// Thread-safe store holding the currently active feature flags.
#[derive(Debug, Clone)]
pub struct FeatureFlagStore {
    inner: Arc<RwLock<FeatureFlags>>,
    cache_path: Option<PathBuf>,
}

impl Default for FeatureFlagStore {
    fn default() -> Self {
        Self {
            inner: Arc::new(RwLock::new(FeatureFlags::default())),
            cache_path: None,
        }
    }
}

impl FeatureFlagStore {
    /// Creates a store backed by `app_data_dir/feature_flags_cache.json` and loads
    /// any previously cached flags immediately.
    pub fn load_from_dir(app_data_dir: &Path) -> Self {
        let cache_path = app_data_dir.join(FLAGS_CACHE_FILENAME);
        let initial = read_cached_flags(&cache_path).unwrap_or_default();
        Self {
            inner: Arc::new(RwLock::new(initial)),
            cache_path: Some(cache_path),
        }
    }

    /// Returns a snapshot of the active flags.
    pub fn snapshot(&self) -> FeatureFlags {
        self.inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Replaces the in-memory flags and persists them to the local cache when configured.
    pub fn update(&self, flags: FeatureFlags) {
        if let Some(path) = &self.cache_path
            && let Err(error) = write_cached_flags(path, &flags)
        {
            log_warning(&format!(
                "sauvegarde du cache des feature flags impossible : {error}"
            ));
        }
        let mut guard = self
            .inner
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = flags;
    }
}

/// Parses a JSON payload into `FeatureFlags`, applying defaults for any omitted fields.
pub fn parse_feature_flags(json: &str) -> Result<FeatureFlags, serde_json::Error> {
    serde_json::from_str(json)
}

/// Reads and parses the cached flags file; returns `None` if missing or invalid.
fn read_cached_flags(path: &Path) -> Option<FeatureFlags> {
    let raw = fs::read_to_string(path).ok()?;
    parse_feature_flags(&raw).ok()
}

/// Serializes and writes flags to the local cache file, creating parent directories if needed.
fn write_cached_flags(path: &Path, flags: &FeatureFlags) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(flags)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    fs::write(path, body)
}

/// Fetches remote flags from `url` with a short timeout.
async fn fetch_remote_flags(url: &str) -> Result<FeatureFlags, String> {
    let client = reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|error| error.to_string())?;
    parse_feature_flags(&body).map_err(|error| error.to_string())
}

/// Spawns a non-blocking background refresh of the remote feature flags.
pub fn spawn_background_flags_refresh<R: Runtime>(app: &AppHandle<R>) {
    let store = app
        .state::<crate::app::state::AppState>()
        .feature_flags
        .clone();
    tauri::async_runtime::spawn(async move {
        match fetch_remote_flags(DEFAULT_FLAGS_URL).await {
            Ok(flags) => store.update(flags),
            Err(error) => {
                log_warning(&format!(
                    "rafraîchissement des feature flags ignoré : {error}"
                ));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_json_object_uses_all_defaults() {
        let parsed = parse_feature_flags("{}").expect("empty object should parse");
        assert_eq!(parsed, FeatureFlags::default());
    }

    #[test]
    fn partial_json_overrides_only_specified_fields() {
        let raw = r#"{
            "ocrFallbackEnabled": false,
            "onboarding": { "showScreenRecording": false },
            "killSwitch": { "enabled": true, "message": "Pause rapide." }
        }"#;
        let parsed = parse_feature_flags(raw).expect("partial json should parse");
        assert!(!parsed.ocr_fallback_enabled);
        assert!(parsed.auto_update_enabled);
        assert!(!parsed.onboarding.show_screen_recording);
        assert!(!parsed.onboarding.require_screen_recording);
        assert_eq!(
            parsed.active_kill_switch_message().as_deref(),
            Some("Pause rapide.")
        );
    }

    #[test]
    fn kill_switch_falls_back_to_default_message_when_blank() {
        let flags = FeatureFlags {
            kill_switch: KillSwitchFlags {
                enabled: true,
                message: Some("   ".to_string()),
            },
            ..FeatureFlags::default()
        };
        assert_eq!(
            flags.active_kill_switch_message().as_deref(),
            Some(DEFAULT_KILL_SWITCH_MESSAGE)
        );
    }

    #[test]
    fn kill_switch_disabled_returns_none() {
        let flags = FeatureFlags::default();
        assert_eq!(flags.active_kill_switch_message(), None);
    }

    #[test]
    fn store_persists_and_reloads_from_disk() {
        let dir = std::env::temp_dir().join(format!("cursordef_flags_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = FeatureFlagStore::load_from_dir(&dir);
        assert_eq!(store.snapshot(), FeatureFlags::default());

        let updated = FeatureFlags {
            auto_update_enabled: false,
            ..FeatureFlags::default()
        };
        store.update(updated.clone());

        let reloaded = FeatureFlagStore::load_from_dir(&dir);
        assert_eq!(reloaded.snapshot(), updated);
        let _ = fs::remove_dir_all(&dir);
    }
}
