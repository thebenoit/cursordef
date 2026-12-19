//! Which onboarding step to open at startup (decision 3A).
//!
//! - No API key: first launch, onboarding opens at "privacy" as before.
//! - macOS, key stored, Accessibility missing (e.g. lost after an ad-hoc signed update):
//!   onboarding opens at "permissions".
//! - macOS, key stored, Screen Recording requested earlier (marker file) but still not
//!   granted after a restart: onboarding reopens at "permissions".
//! - Screen Recording now granted: the marker is deleted and nothing is shown.
//! - Windows: never reopens (no Accessibility or Screen Recording gate); a stray marker is deleted.
//!
//! "Plus tard" on the permissions step deletes the marker (`forget_screen_recording_request`):
//! the user explicitly postponed, so we don't nag again on every launch. They can still
//! open the step from the tray ("Configurer…").

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use crate::app::onboarding_window::show_onboarding_window_or_log;
use crate::app::permissions::is_accessibility_granted;
use crate::app::screen_recording_marker::{
    forget_screen_recording_request_or_log, is_screen_recording_request_remembered,
};
use crate::capture::ocr::has_screen_recording_permission;
use crate::secrets::has_api_key;

/// Step the onboarding page opens at; serialized as "privacy" / "permissions".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnboardingStartStep {
    #[default]
    Privacy,
    Permissions,
}

/// Everything the startup decision depends on, read once at launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupOnboardingFacts {
    pub is_macos: bool,
    pub has_api_key: bool,
    /// Accessibility granted to this exact build (lost after an ad-hoc signed update).
    pub accessibility_granted: bool,
    /// The Screen Recording marker file exists.
    pub screen_recording_requested: bool,
    pub screen_recording_granted: bool,
}

/// What startup must do: open onboarding (and where), and whether to delete the marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupOnboardingPlan {
    /// `None` keeps the window hidden.
    pub open_at: Option<OnboardingStartStep>,
    pub delete_marker: bool,
}

/// Pure startup rule (see the module doc for the cases).
pub fn plan_startup_onboarding(facts: StartupOnboardingFacts) -> StartupOnboardingPlan {
    StartupOnboardingPlan {
        open_at: startup_onboarding_step(facts),
        delete_marker: should_delete_screen_recording_marker(facts),
    }
}

/// Step to open at launch, or `None` to stay in the tray.
fn startup_onboarding_step(facts: StartupOnboardingFacts) -> Option<OnboardingStartStep> {
    // No key yet (or removed): the full flow, which includes the permissions step anyway.
    if !facts.has_api_key {
        return Some(OnboardingStartStep::Privacy);
    }
    // macOS without Accessibility: global shortcut won't work, so open at permissions.
    if is_accessibility_missing(facts) {
        return Some(OnboardingStartStep::Permissions);
    }
    // Key stored but Screen Recording still pending after a restart: resume there.
    if is_screen_recording_still_pending(facts) {
        return Some(OnboardingStartStep::Permissions);
    }
    None
}

/// macOS only: Accessibility permission is not granted to this build.
fn is_accessibility_missing(facts: StartupOnboardingFacts) -> bool {
    facts.is_macos && !facts.accessibility_granted
}

/// macOS only: requested earlier and still not granted.
fn is_screen_recording_still_pending(facts: StartupOnboardingFacts) -> bool {
    facts.is_macos && facts.screen_recording_requested && !facts.screen_recording_granted
}

/// Delete when there is a marker and nothing is left to resume (granted, or not macOS).
fn should_delete_screen_recording_marker(facts: StartupOnboardingFacts) -> bool {
    facts.screen_recording_requested && (facts.screen_recording_granted || !facts.is_macos)
}

/// Start step the onboarding page asks for (`get_onboarding_start_step`).
/// Managed from the builder so the page can query it before `setup` runs.
#[derive(Debug, Default)]
pub struct OnboardingResumeState {
    resume_at_permissions: AtomicBool,
}

impl OnboardingResumeState {
    /// Step the page should open at (or jump to once, when reopened).
    pub fn start_step(&self) -> OnboardingStartStep {
        // One flag is enough: "privacy" is the default, "permissions" the only resume point.
        if self.resume_at_permissions.load(Ordering::SeqCst) {
            OnboardingStartStep::Permissions
        } else {
            OnboardingStartStep::Privacy
        }
    }

    /// Records the step decided at startup.
    pub fn set_start_step(&self, step: OnboardingStartStep) {
        let resume = step == OnboardingStartStep::Permissions;
        self.resume_at_permissions.store(resume, Ordering::SeqCst);
    }
}

/// Startup hook: decides off the main thread (keychain read) and applies the plan.
pub fn open_onboarding_at_startup_if_needed<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let plan = plan_startup_onboarding(read_startup_onboarding_facts(&app));
        apply_startup_onboarding_plan(&app, plan);
    });
}

/// Reads the platform, key presence, marker and current Screen Recording state.
fn read_startup_onboarding_facts<R: Runtime>(app: &AppHandle<R>) -> StartupOnboardingFacts {
    StartupOnboardingFacts {
        is_macos: cfg!(target_os = "macos"),
        has_api_key: has_api_key(),
        accessibility_granted: is_accessibility_granted(),
        screen_recording_requested: is_screen_recording_request_remembered(app),
        screen_recording_granted: has_screen_recording_permission(),
    }
}

/// Deletes the marker if asked, then records the start step and shows the window.
fn apply_startup_onboarding_plan<R: Runtime>(app: &AppHandle<R>, plan: StartupOnboardingPlan) {
    if plan.delete_marker {
        forget_screen_recording_request_or_log(app);
    }
    // Nothing to show: the app stays in the tray.
    let Some(step) = plan.open_at else {
        return;
    };
    // Record the step before showing: the page re-asks when the window gains focus.
    if let Some(state) = app.try_state::<OnboardingResumeState>() {
        state.set_start_step(step);
    }
    show_onboarding_window_or_log(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// macOS user with a key and Accessibility, Screen Recording neither requested nor granted.
    fn macos_with_key() -> StartupOnboardingFacts {
        StartupOnboardingFacts {
            is_macos: true,
            has_api_key: true,
            accessibility_granted: true,
            screen_recording_requested: false,
            screen_recording_granted: false,
        }
    }

    /// Same facts on Windows.
    fn windows_with_key() -> StartupOnboardingFacts {
        StartupOnboardingFacts {
            is_macos: false,
            ..macos_with_key()
        }
    }

    /// Plan shorthand for assertions.
    fn plan(open_at: Option<OnboardingStartStep>, delete_marker: bool) -> StartupOnboardingPlan {
        StartupOnboardingPlan {
            open_at,
            delete_marker,
        }
    }

    #[test]
    fn macos_requested_but_not_granted_reopens_at_permissions() {
        let facts = StartupOnboardingFacts {
            screen_recording_requested: true,
            ..macos_with_key()
        };
        assert_eq!(
            plan_startup_onboarding(facts),
            plan(Some(OnboardingStartStep::Permissions), false)
        );
    }

    #[test]
    fn macos_requested_and_now_granted_deletes_marker_and_stays_hidden() {
        let facts = StartupOnboardingFacts {
            screen_recording_requested: true,
            screen_recording_granted: true,
            ..macos_with_key()
        };
        assert_eq!(plan_startup_onboarding(facts), plan(None, true));
    }

    #[test]
    fn macos_never_requested_and_not_granted_stays_hidden() {
        assert_eq!(plan_startup_onboarding(macos_with_key()), plan(None, false));
    }

    #[test]
    fn macos_never_requested_but_granted_stays_hidden() {
        let facts = StartupOnboardingFacts {
            screen_recording_granted: true,
            ..macos_with_key()
        };
        assert_eq!(plan_startup_onboarding(facts), plan(None, false));
    }

    #[test]
    fn macos_first_launch_opens_at_privacy() {
        let facts = StartupOnboardingFacts {
            has_api_key: false,
            ..macos_with_key()
        };
        assert_eq!(
            plan_startup_onboarding(facts),
            plan(Some(OnboardingStartStep::Privacy), false)
        );
    }

    #[test]
    fn macos_without_key_and_pending_request_opens_the_full_flow_and_keeps_marker() {
        let facts = StartupOnboardingFacts {
            has_api_key: false,
            screen_recording_requested: true,
            ..macos_with_key()
        };
        assert_eq!(
            plan_startup_onboarding(facts),
            plan(Some(OnboardingStartStep::Privacy), false)
        );
    }

    #[test]
    fn macos_without_key_and_granted_request_opens_at_privacy_and_deletes_marker() {
        let facts = StartupOnboardingFacts {
            has_api_key: false,
            screen_recording_requested: true,
            screen_recording_granted: true,
            ..macos_with_key()
        };
        assert_eq!(
            plan_startup_onboarding(facts),
            plan(Some(OnboardingStartStep::Privacy), true)
        );
    }

    #[test]
    fn windows_with_key_stays_hidden() {
        assert_eq!(
            plan_startup_onboarding(windows_with_key()),
            plan(None, false)
        );
    }

    #[test]
    fn windows_never_reopens_and_deletes_a_stray_marker() {
        let facts = StartupOnboardingFacts {
            screen_recording_requested: true,
            ..windows_with_key()
        };
        assert_eq!(plan_startup_onboarding(facts), plan(None, true));
    }

    #[test]
    fn windows_first_launch_opens_at_privacy() {
        let facts = StartupOnboardingFacts {
            has_api_key: false,
            ..windows_with_key()
        };
        assert_eq!(
            plan_startup_onboarding(facts),
            plan(Some(OnboardingStartStep::Privacy), false)
        );
    }

    #[test]
    fn windows_first_launch_with_stray_marker_opens_at_privacy_and_deletes_it() {
        let facts = StartupOnboardingFacts {
            has_api_key: false,
            screen_recording_requested: true,
            ..windows_with_key()
        };
        assert_eq!(
            plan_startup_onboarding(facts),
            plan(Some(OnboardingStartStep::Privacy), true)
        );
    }

    // --- Accessibility lost (e.g. after an ad-hoc signed update) ---

    #[test]
    fn macos_with_key_but_accessibility_missing_opens_at_permissions() {
        let facts = StartupOnboardingFacts {
            accessibility_granted: false,
            ..macos_with_key()
        };
        assert_eq!(
            plan_startup_onboarding(facts),
            plan(Some(OnboardingStartStep::Permissions), false)
        );
    }

    #[test]
    fn macos_accessibility_missing_with_screen_recording_granted_opens_at_permissions_and_deletes_marker() {
        let facts = StartupOnboardingFacts {
            accessibility_granted: false,
            screen_recording_requested: true,
            screen_recording_granted: true,
            ..macos_with_key()
        };
        assert_eq!(
            plan_startup_onboarding(facts),
            plan(Some(OnboardingStartStep::Permissions), true)
        );
    }

    #[test]
    fn macos_without_key_and_accessibility_missing_opens_the_full_flow() {
        let facts = StartupOnboardingFacts {
            has_api_key: false,
            accessibility_granted: false,
            ..macos_with_key()
        };
        assert_eq!(
            plan_startup_onboarding(facts),
            plan(Some(OnboardingStartStep::Privacy), false)
        );
    }

    #[test]
    fn windows_ignores_the_accessibility_flag() {
        let facts = StartupOnboardingFacts {
            accessibility_granted: false,
            ..windows_with_key()
        };
        assert_eq!(plan_startup_onboarding(facts), plan(None, false));
    }

    #[test]
    fn start_step_serializes_to_the_page_ids() {
        assert_eq!(
            serde_json::to_value(OnboardingStartStep::Privacy).unwrap(),
            json!("privacy")
        );
        assert_eq!(
            serde_json::to_value(OnboardingStartStep::Permissions).unwrap(),
            json!("permissions")
        );
    }

    #[test]
    fn resume_state_defaults_to_privacy() {
        assert_eq!(
            OnboardingResumeState::default().start_step(),
            OnboardingStartStep::Privacy
        );
    }

    #[test]
    fn resume_state_returns_the_recorded_step_and_can_be_reset() {
        let state = OnboardingResumeState::default();
        state.set_start_step(OnboardingStartStep::Permissions);
        assert_eq!(state.start_step(), OnboardingStartStep::Permissions);
        state.set_start_step(OnboardingStartStep::Privacy);
        assert_eq!(state.start_step(), OnboardingStartStep::Privacy);
    }
}
