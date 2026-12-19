//! Lane D — menu-bar / notification-area icon: pause, configure, export log, erase log, quit.
//!
//! The tray owns only UI state (pause flag, labels, erase confirmation). Behavior is
//! injected by the integrator through `TrayActions`, so this module never touches the
//! capture pipeline or the usage log directly.

mod menu_model;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Runtime};

use crate::usage_log::UsageLogError;
pub use menu_model::{
    CLEAR_CONFIRMATION_WINDOW_MS, ClearLogConfirmation, ClearLogDecision, TrayMenuCommand,
    pause_toggle_label, tray_status_tooltip,
};
use menu_model::{
    LABEL_CLEAR_LOG, LABEL_CONFIGURE, LABEL_CONFIRM_CLEAR_LOG, LABEL_EXPORT_LOG, LABEL_QUIT,
    action_failed_tooltip, export_succeeded_tooltip, log_cleared_tooltip,
};

/// Id of the single tray icon (lets the integrator find it with `app.tray_by_id`).
pub const TRAY_ID: &str = "cursordef-tray";

/// Callback receiving only the app handle.
pub type TrayCallback<R> = Box<dyn Fn(&AppHandle<R>) + Send + Sync>;
/// Callback told the new pause state (`true` = paused).
pub type PauseChangedCallback<R> = Box<dyn Fn(&AppHandle<R>, bool) + Send + Sync>;
/// Callback exporting the log into the given folder and returning the written file.
pub type ExportLogCallback<R> =
    Box<dyn Fn(&AppHandle<R>, &Path) -> Result<PathBuf, UsageLogError> + Send + Sync>;
/// Callback erasing the log.
pub type ClearLogCallback<R> =
    Box<dyn Fn(&AppHandle<R>) -> Result<(), UsageLogError> + Send + Sync>;

/// Behavior wired by the integrator. Callbacks run on the main (event loop) thread,
/// so they must stay short.
pub struct TrayActions<R: Runtime> {
    /// "Mettre en pause" / "Reprendre": the shortcut must ignore presses while paused.
    pub on_pause_changed: PauseChangedCallback<R>,
    /// "Configurer…": typically shows the "onboarding" window.
    pub on_configure: TrayCallback<R>,
    /// "Exporter le journal": receives the user's Downloads folder.
    pub on_export_log: ExportLogCallback<R>,
    /// "Effacer le journal": called only after the second (confirming) click.
    pub on_clear_log: ClearLogCallback<R>,
    /// "Quitter": cleanup then `app.exit(0)`.
    pub on_quit: TrayCallback<R>,
}

/// Why the tray could not be created.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrayError {
    /// The bundle has no default window icon to show in the tray.
    #[error("Icône de l'application introuvable pour la barre des menus")]
    MissingIcon,
    /// Creating a menu item, the menu or the tray icon failed.
    #[error("Impossible de créer l'icône de la barre des menus : {0}")]
    Build(String),
}

impl From<tauri::Error> for TrayError {
    /// Keeps only the message so the error stays `Clone + PartialEq`.
    fn from(error: tauri::Error) -> Self {
        TrayError::Build(error.to_string())
    }
}

/// Live tray state shared with the menu event handler.
struct TrayState<R: Runtime> {
    actions: TrayActions<R>,
    pause_item: MenuItem<R>,
    clear_item: MenuItem<R>,
    paused: AtomicBool,
    clear_confirmation: Mutex<ClearLogConfirmation>,
    /// Origin of the monotonic clock used by the erase confirmation.
    clock_origin: Instant,
}

/// Menu items kept after building the menu.
struct TrayMenuItems<R: Runtime> {
    pause: MenuItem<R>,
    configure: MenuItem<R>,
    export_log: MenuItem<R>,
    clear_log: MenuItem<R>,
    separator: PredefinedMenuItem<R>,
    quit: MenuItem<R>,
}

/// Creates the tray icon with its French menu; lookups start active (not paused).
pub fn build_tray<R: Runtime>(
    app: &AppHandle<R>,
    actions: TrayActions<R>,
) -> Result<(), TrayError> {
    let items = build_menu_items(app)?;
    let menu = build_menu(app, &items)?;
    let state = Arc::new(TrayState {
        actions,
        pause_item: items.pause,
        clear_item: items.clear_log,
        paused: AtomicBool::new(false),
        clear_confirmation: Mutex::new(ClearLogConfirmation::default()),
        clock_origin: Instant::now(),
    });
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(app_icon(app)?)
        .tooltip(tray_status_tooltip(false))
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, event| handle_menu_event(&state, app, &event))
        .build(app)?;
    Ok(())
}

/// Creates every menu item with its id and French label.
fn build_menu_items<R: Runtime>(app: &AppHandle<R>) -> Result<TrayMenuItems<R>, TrayError> {
    Ok(TrayMenuItems {
        pause: menu_item(app, TrayMenuCommand::TogglePause, pause_toggle_label(false))?,
        configure: menu_item(app, TrayMenuCommand::Configure, LABEL_CONFIGURE)?,
        export_log: menu_item(app, TrayMenuCommand::ExportLog, LABEL_EXPORT_LOG)?,
        clear_log: menu_item(app, TrayMenuCommand::ClearLog, LABEL_CLEAR_LOG)?,
        separator: PredefinedMenuItem::separator(app)?,
        quit: menu_item(app, TrayMenuCommand::Quit, LABEL_QUIT)?,
    })
}

/// One enabled menu item without keyboard accelerator.
fn menu_item<R: Runtime>(
    app: &AppHandle<R>,
    command: TrayMenuCommand,
    label: &str,
) -> Result<MenuItem<R>, TrayError> {
    Ok(MenuItem::with_id(
        app,
        command.menu_id(),
        label,
        true,
        None::<&str>,
    )?)
}

/// Assembles the items in menu order, "Quitter" last after a separator.
fn build_menu<R: Runtime>(
    app: &AppHandle<R>,
    items: &TrayMenuItems<R>,
) -> Result<Menu<R>, TrayError> {
    Ok(Menu::with_items(
        app,
        &[
            &items.pause,
            &items.configure,
            &items.export_log,
            &items.clear_log,
            &items.separator,
            &items.quit,
        ],
    )?)
}

/// The bundle icon, reused as tray icon.
fn app_icon<R: Runtime>(app: &AppHandle<R>) -> Result<Image<'static>, TrayError> {
    app.default_window_icon()
        .cloned()
        .map(Image::to_owned)
        .ok_or(TrayError::MissingIcon)
}

/// Routes a menu click; any other click cancels a pending erase confirmation.
fn handle_menu_event<R: Runtime>(state: &Arc<TrayState<R>>, app: &AppHandle<R>, event: &MenuEvent) {
    let Some(command) = TrayMenuCommand::from_menu_id(event.id().as_ref()) else {
        return;
    };
    if command != TrayMenuCommand::ClearLog {
        cancel_clear_confirmation(state);
    }
    match command {
        TrayMenuCommand::TogglePause => toggle_pause(state, app),
        TrayMenuCommand::Configure => (state.actions.on_configure)(app),
        TrayMenuCommand::ExportLog => export_log_to_downloads(state, app),
        TrayMenuCommand::ClearLog => handle_clear_log_click(state, app),
        TrayMenuCommand::Quit => (state.actions.on_quit)(app),
    }
}

/// Flips the pause flag, updates label and tooltip, then notifies the integrator.
fn toggle_pause<R: Runtime>(state: &TrayState<R>, app: &AppHandle<R>) {
    // `fetch_xor(true)` flips atomically and returns the previous value.
    let paused = !state.paused.fetch_xor(true, Ordering::SeqCst);
    set_item_label(&state.pause_item, pause_toggle_label(paused));
    show_tray_tooltip(app, &tray_status_tooltip(paused));
    (state.actions.on_pause_changed)(app, paused);
}

/// Resolves the Downloads folder, exports there, and reports the result in the tooltip.
fn export_log_to_downloads<R: Runtime>(state: &TrayState<R>, app: &AppHandle<R>) {
    let downloads_dir = match app.path().download_dir() {
        Ok(dir) => dir,
        Err(error) => {
            return report_action_failure(
                app,
                &format!("dossier Téléchargements introuvable ({error})"),
            );
        }
    };
    match (state.actions.on_export_log)(app, &downloads_dir) {
        Ok(exported_path) => show_tray_tooltip(
            app,
            &export_succeeded_tooltip(&file_name_for_display(&exported_path)),
        ),
        Err(error) => report_action_failure(app, &error.to_string()),
    }
}

/// File name of `path` for display, falling back to the full path.
fn file_name_for_display(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.display().to_string(),
    }
}

/// First click arms the confirmation; a second click within the window erases the log.
fn handle_clear_log_click<R: Runtime>(state: &Arc<TrayState<R>>, app: &AppHandle<R>) {
    let decision = lock_confirmation(state).on_clear_clicked(monotonic_now_ms(state));
    match decision {
        ClearLogDecision::AskForConfirmation => {
            set_item_label(&state.clear_item, LABEL_CONFIRM_CLEAR_LOG);
            schedule_clear_confirmation_expiry(Arc::clone(state));
        }
        ClearLogDecision::ClearNow => {
            set_item_label(&state.clear_item, LABEL_CLEAR_LOG);
            clear_log_and_report(state, app);
        }
    }
}

/// Runs the integrator's erase callback and reports the result in the tooltip.
fn clear_log_and_report<R: Runtime>(state: &TrayState<R>, app: &AppHandle<R>) {
    match (state.actions.on_clear_log)(app) {
        Ok(()) => show_tray_tooltip(app, &log_cleared_tooltip()),
        Err(error) => report_action_failure(app, &error.to_string()),
    }
}

/// Restores the erase label once the confirmation window has passed without a second click.
fn schedule_clear_confirmation_expiry<R: Runtime>(state: Arc<TrayState<R>>) {
    // Small margin so the check runs strictly after the inclusive window end.
    let delay = Duration::from_millis(CLEAR_CONFIRMATION_WINDOW_MS + 50);
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        expire_clear_confirmation(&state);
    });
}

/// Disarms an elapsed confirmation and restores the label (no-op if re-armed or used).
fn expire_clear_confirmation<R: Runtime>(state: &TrayState<R>) {
    if lock_confirmation(state).expire_if_elapsed(monotonic_now_ms(state)) {
        set_item_label(&state.clear_item, LABEL_CLEAR_LOG);
    }
}

/// Cancels a pending erase confirmation and restores the label.
fn cancel_clear_confirmation<R: Runtime>(state: &TrayState<R>) {
    if lock_confirmation(state).disarm() {
        set_item_label(&state.clear_item, LABEL_CLEAR_LOG);
    }
}

/// Locks the confirmation state; it is plain data, so a poisoned lock is still usable.
fn lock_confirmation<R: Runtime>(state: &TrayState<R>) -> MutexGuard<'_, ClearLogConfirmation> {
    state
        .clear_confirmation
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Milliseconds since the tray was built (monotonic: immune to wall-clock changes).
fn monotonic_now_ms<R: Runtime>(state: &TrayState<R>) -> u64 {
    u64::try_from(state.clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Updates a menu label; a failure only leaves a stale label, so it is logged.
fn set_item_label<R: Runtime>(item: &MenuItem<R>, label: &str) {
    if let Err(error) = item.set_text(label) {
        eprintln!("[tray] impossible de changer le libellé « {label} » : {error}");
    }
}

/// Shows a status message as the tray tooltip (no notification plugin in v1).
fn show_tray_tooltip<R: Runtime>(app: &AppHandle<R>, text: &str) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    if let Err(error) = tray.set_tooltip(Some(text)) {
        eprintln!("[tray] impossible de mettre à jour l'infobulle : {error}");
    }
}

/// Logs a failed tray action and surfaces it in the tooltip.
fn report_action_failure<R: Runtime>(app: &AppHandle<R>, message: &str) {
    eprintln!("[tray] {message}");
    show_tray_tooltip(app, &action_failed_tooltip(message));
}
