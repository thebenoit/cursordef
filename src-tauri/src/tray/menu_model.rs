//! Pure tray menu model: item ids, French labels, tooltips and the erase confirmation.

/// Every command the tray menu can trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMenuCommand {
    TogglePause,
    Configure,
    ExportLog,
    ClearLog,
    Quit,
}

/// All commands, in menu order (used to validate ids round-trip).
pub const ALL_TRAY_MENU_COMMANDS: [TrayMenuCommand; 5] = [
    TrayMenuCommand::TogglePause,
    TrayMenuCommand::Configure,
    TrayMenuCommand::ExportLog,
    TrayMenuCommand::ClearLog,
    TrayMenuCommand::Quit,
];

/// Label of the pause item while lookups are active.
pub const LABEL_PAUSE: &str = "Mettre en pause";
/// Label of the pause item while lookups are paused.
pub const LABEL_RESUME: &str = "Reprendre";
/// Opens the onboarding / configuration window.
pub const LABEL_CONFIGURE: &str = "Configurer…";
/// Writes the log to the Downloads folder.
pub const LABEL_EXPORT_LOG: &str = "Exporter le journal";
/// First click on erase: arms the confirmation.
pub const LABEL_CLEAR_LOG: &str = "Effacer le journal";
/// Second click on erase within the window: actually erases.
pub const LABEL_CONFIRM_CLEAR_LOG: &str = "Confirmer l'effacement du journal";
/// Quits the app.
pub const LABEL_QUIT: &str = "Quitter";

/// Erasing the audition log is irreversible, so it needs a second click within this delay.
pub const CLEAR_CONFIRMATION_WINDOW_MS: u64 = 10_000;

/// Tooltip prefix shared by every tray status message.
const TOOLTIP_APP_NAME: &str = "cursordef";

impl TrayMenuCommand {
    /// Stable menu item id of this command.
    pub fn menu_id(self) -> &'static str {
        match self {
            TrayMenuCommand::TogglePause => "tray.toggle_pause",
            TrayMenuCommand::Configure => "tray.configure",
            TrayMenuCommand::ExportLog => "tray.export_log",
            TrayMenuCommand::ClearLog => "tray.clear_log",
            TrayMenuCommand::Quit => "tray.quit",
        }
    }

    /// Command for a clicked menu id; `None` for ids this tray does not own.
    pub fn from_menu_id(menu_id: &str) -> Option<Self> {
        ALL_TRAY_MENU_COMMANDS
            .into_iter()
            .find(|command| command.menu_id() == menu_id)
    }
}

/// Label of the pause/resume item for the current state.
pub fn pause_toggle_label(paused: bool) -> &'static str {
    if paused { LABEL_RESUME } else { LABEL_PAUSE }
}

/// Tooltip describing whether lookups are active.
pub fn tray_status_tooltip(paused: bool) -> String {
    if paused {
        format!("{TOOLTIP_APP_NAME} — en pause")
    } else {
        TOOLTIP_APP_NAME.to_string()
    }
}

/// Tooltip shown after a successful export.
pub fn export_succeeded_tooltip(exported_file_name: &str) -> String {
    format!("{TOOLTIP_APP_NAME} — journal exporté dans Téléchargements : {exported_file_name}")
}

/// Tooltip shown after a failed tray action.
pub fn action_failed_tooltip(error_message: &str) -> String {
    format!("{TOOLTIP_APP_NAME} — échec : {error_message}")
}

/// Tooltip shown after the log has been erased.
pub fn log_cleared_tooltip() -> String {
    format!("{TOOLTIP_APP_NAME} — journal effacé")
}

/// What to do after a click on the erase item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearLogDecision {
    /// First click (or confirmation expired): relabel the item and wait for a second click.
    AskForConfirmation,
    /// Second click within the window: erase now.
    ClearNow,
}

/// Two-click confirmation for erasing the log, driven by a monotonic clock in ms.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClearLogConfirmation {
    armed_at_ms: Option<u64>,
}

impl ClearLogConfirmation {
    /// Handles a click on the erase item at `now_ms`.
    pub fn on_clear_clicked(&mut self, now_ms: u64) -> ClearLogDecision {
        if self.is_confirmation_pending(now_ms) {
            self.armed_at_ms = None;
            return ClearLogDecision::ClearNow;
        }
        self.armed_at_ms = Some(now_ms);
        ClearLogDecision::AskForConfirmation
    }

    /// True while a first click is waiting for its confirmation (window inclusive).
    pub fn is_confirmation_pending(&self, now_ms: u64) -> bool {
        match self.armed_at_ms {
            Some(armed_at) => now_ms.saturating_sub(armed_at) <= CLEAR_CONFIRMATION_WINDOW_MS,
            None => false,
        }
    }

    /// Cancels a pending confirmation; returns whether one was pending (label must be restored).
    pub fn disarm(&mut self) -> bool {
        self.armed_at_ms.take().is_some()
    }

    /// Disarms if the window has elapsed; returns true when the label must be restored.
    pub fn expire_if_elapsed(&mut self, now_ms: u64) -> bool {
        if self.armed_at_ms.is_some() && !self.is_confirmation_pending(now_ms) {
            return self.disarm();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_menu_id_round_trips() {
        for command in ALL_TRAY_MENU_COMMANDS {
            assert_eq!(
                TrayMenuCommand::from_menu_id(command.menu_id()),
                Some(command)
            );
        }
    }

    #[test]
    fn menu_ids_are_unique() {
        let mut ids: Vec<&str> = ALL_TRAY_MENU_COMMANDS.iter().map(|c| c.menu_id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ALL_TRAY_MENU_COMMANDS.len());
    }

    #[test]
    fn unknown_or_empty_menu_id_is_ignored() {
        assert_eq!(TrayMenuCommand::from_menu_id("other.plugin.item"), None);
        assert_eq!(TrayMenuCommand::from_menu_id(""), None);
        assert_eq!(TrayMenuCommand::from_menu_id("TRAY.QUIT"), None);
    }

    #[test]
    fn pause_label_toggles_between_french_labels() {
        assert_eq!(pause_toggle_label(false), "Mettre en pause");
        assert_eq!(pause_toggle_label(true), "Reprendre");
    }

    #[test]
    fn status_tooltip_mentions_pause_only_when_paused() {
        assert_eq!(tray_status_tooltip(false), "cursordef");
        assert!(tray_status_tooltip(true).contains("en pause"));
    }

    #[test]
    fn export_tooltip_contains_file_name() {
        assert!(
            export_succeeded_tooltip("cursordef-journal.jsonl")
                .ends_with("cursordef-journal.jsonl")
        );
    }

    #[test]
    fn failure_tooltip_contains_error_message() {
        assert!(action_failed_tooltip("disque plein").contains("disque plein"));
    }

    #[test]
    fn first_clear_click_asks_for_confirmation() {
        let mut confirmation = ClearLogConfirmation::default();
        assert_eq!(
            confirmation.on_clear_clicked(1_000),
            ClearLogDecision::AskForConfirmation
        );
        assert!(confirmation.is_confirmation_pending(1_000));
    }

    #[test]
    fn second_click_within_window_clears_and_disarms() {
        let mut confirmation = ClearLogConfirmation::default();
        confirmation.on_clear_clicked(1_000);
        assert_eq!(
            confirmation.on_clear_clicked(5_000),
            ClearLogDecision::ClearNow
        );
        assert!(!confirmation.is_confirmation_pending(5_000));
    }

    #[test]
    fn second_click_exactly_at_window_end_still_clears() {
        let mut confirmation = ClearLogConfirmation::default();
        confirmation.on_clear_clicked(0);
        assert_eq!(
            confirmation.on_clear_clicked(CLEAR_CONFIRMATION_WINDOW_MS),
            ClearLogDecision::ClearNow
        );
    }

    #[test]
    fn second_click_after_window_asks_again() {
        let mut confirmation = ClearLogConfirmation::default();
        confirmation.on_clear_clicked(0);
        let late = CLEAR_CONFIRMATION_WINDOW_MS + 1;
        assert_eq!(
            confirmation.on_clear_clicked(late),
            ClearLogDecision::AskForConfirmation
        );
        assert!(confirmation.is_confirmation_pending(late));
    }

    #[test]
    fn third_click_after_clear_starts_over() {
        let mut confirmation = ClearLogConfirmation::default();
        confirmation.on_clear_clicked(0);
        confirmation.on_clear_clicked(1);
        assert_eq!(
            confirmation.on_clear_clicked(2),
            ClearLogDecision::AskForConfirmation
        );
    }

    #[test]
    fn disarm_cancels_pending_confirmation() {
        let mut confirmation = ClearLogConfirmation::default();
        confirmation.on_clear_clicked(0);
        assert!(confirmation.disarm());
        assert!(!confirmation.disarm());
        assert_eq!(
            confirmation.on_clear_clicked(1),
            ClearLogDecision::AskForConfirmation
        );
    }

    #[test]
    fn expire_restores_label_only_after_window() {
        let mut confirmation = ClearLogConfirmation::default();
        confirmation.on_clear_clicked(0);
        assert!(!confirmation.expire_if_elapsed(CLEAR_CONFIRMATION_WINDOW_MS));
        assert!(confirmation.expire_if_elapsed(CLEAR_CONFIRMATION_WINDOW_MS + 1));
        assert!(!confirmation.expire_if_elapsed(CLEAR_CONFIRMATION_WINDOW_MS + 2));
    }

    #[test]
    fn expire_without_pending_confirmation_does_nothing() {
        let mut confirmation = ClearLogConfirmation::default();
        assert!(!confirmation.expire_if_elapsed(u64::MAX));
    }
}
