//! Marker file remembering that onboarding asked macOS for Screen Recording.
//!
//! macOS often reports the permission as granted only after the app restarts, so the
//! request is persisted as an empty file `<app_data_dir>/screen_recording_requested`
//! (no content, no personal data). Startup reads it to decide whether to reopen onboarding.

use std::io;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Runtime};

use crate::app::log::log_warning;

/// Name of the marker file inside the app data folder.
pub const SCREEN_RECORDING_MARKER_FILE_NAME: &str = "screen_recording_requested";

/// Full path of the marker inside `data_dir`.
pub fn screen_recording_marker_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SCREEN_RECORDING_MARKER_FILE_NAME)
}

/// Creates the (empty) marker, creating `data_dir` first if needed.
pub fn write_screen_recording_marker(data_dir: &Path) -> io::Result<()> {
    // The app data folder may not exist yet on a very first launch.
    std::fs::create_dir_all(data_dir)?;
    std::fs::write(screen_recording_marker_path(data_dir), b"")
}

/// True when the marker exists; an unreadable folder is reported as an error.
pub fn screen_recording_marker_exists(data_dir: &Path) -> io::Result<bool> {
    screen_recording_marker_path(data_dir).try_exists()
}

/// Removes the marker; a marker that is already gone is not an error.
pub fn delete_screen_recording_marker(data_dir: &Path) -> io::Result<()> {
    match std::fs::remove_file(screen_recording_marker_path(data_dir)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Persists the request; on failure logs it (onboarding just won't reopen after restart).
pub fn remember_screen_recording_request_or_log<R: Runtime>(app: &AppHandle<R>) {
    // No app data folder: nothing to write to, already logged by the helper.
    let Some(data_dir) = app_data_dir_or_log(app) else {
        return;
    };
    if let Err(error) = write_screen_recording_marker(&data_dir) {
        log_warning(&format!(
            "impossible d'enregistrer la demande d'enregistrement de l'écran ({error})"
        ));
    }
}

/// Forgets the request; on failure logs it (onboarding may reopen once more).
pub fn forget_screen_recording_request_or_log<R: Runtime>(app: &AppHandle<R>) {
    // No app data folder: there cannot be a marker to delete.
    let Some(data_dir) = app_data_dir_or_log(app) else {
        return;
    };
    if let Err(error) = delete_screen_recording_marker(&data_dir) {
        log_warning(&format!(
            "impossible d'effacer la demande d'enregistrement de l'écran ({error})"
        ));
    }
}

/// True when the marker exists; any read failure is logged and counts as "absent".
pub fn is_screen_recording_request_remembered<R: Runtime>(app: &AppHandle<R>) -> bool {
    // Without a data folder we cannot know: behave as if nothing was requested.
    let Some(data_dir) = app_data_dir_or_log(app) else {
        return false;
    };
    screen_recording_marker_exists(&data_dir).unwrap_or_else(|error| {
        log_warning(&format!(
            "impossible de lire la demande d'enregistrement de l'écran ({error})"
        ));
        false
    })
}

/// App data folder, or `None` after logging why it is unavailable.
fn app_data_dir_or_log<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    match app.path().app_data_dir() {
        Ok(data_dir) => Some(data_dir),
        Err(error) => {
            log_warning(&format!(
                "dossier de données de l'app introuvable ({error})"
            ));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Fresh, empty temp folder unique to one test; removed on drop.
    struct TempDataDir {
        path: PathBuf,
    }

    impl TempDataDir {
        fn new(label: &str) -> Self {
            let unique = format!("cursordef-marker-{label}-{}", std::process::id());
            let path = std::env::temp_dir().join(unique);
            let _ = fs::remove_dir_all(&path);
            Self { path }
        }
    }

    impl Drop for TempDataDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn marker_is_absent_in_a_missing_folder() {
        let dir = TempDataDir::new("missing");
        assert!(!screen_recording_marker_exists(&dir.path).unwrap());
    }

    #[test]
    fn writing_creates_the_folder_and_an_empty_marker() {
        let dir = TempDataDir::new("write");
        write_screen_recording_marker(&dir.path).unwrap();
        assert!(screen_recording_marker_exists(&dir.path).unwrap());
        let contents = fs::read(screen_recording_marker_path(&dir.path)).unwrap();
        assert!(contents.is_empty());
    }

    #[test]
    fn writing_twice_keeps_a_single_marker() {
        let dir = TempDataDir::new("write-twice");
        write_screen_recording_marker(&dir.path).unwrap();
        write_screen_recording_marker(&dir.path).unwrap();
        assert!(screen_recording_marker_exists(&dir.path).unwrap());
    }

    #[test]
    fn deleting_removes_the_marker() {
        let dir = TempDataDir::new("delete");
        write_screen_recording_marker(&dir.path).unwrap();
        delete_screen_recording_marker(&dir.path).unwrap();
        assert!(!screen_recording_marker_exists(&dir.path).unwrap());
    }

    #[test]
    fn deleting_a_missing_marker_is_not_an_error() {
        let dir = TempDataDir::new("delete-missing");
        assert!(delete_screen_recording_marker(&dir.path).is_ok());
    }

    #[test]
    fn writing_fails_when_the_data_folder_is_a_file() {
        let dir = TempDataDir::new("blocked");
        fs::write(&dir.path, b"not a folder").unwrap();
        assert!(write_screen_recording_marker(&dir.path).is_err());
        let _ = fs::remove_file(&dir.path);
    }

    #[test]
    fn marker_path_uses_the_fixed_file_name() {
        let path = screen_recording_marker_path(Path::new("/data"));
        assert_eq!(
            path,
            Path::new("/data").join(SCREEN_RECORDING_MARKER_FILE_NAME)
        );
    }
}
