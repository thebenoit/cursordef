//! File-backed usage log: one JSONL file inside the app data directory chosen by the caller.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use super::UsageLogError;
use super::export_name::export_file_name;
use super::jsonl::{
    LoadedEvents, decode_event_lines, encode_event_line, encode_event_lines,
    needs_separating_newline,
};
use super::retention::{keep_events_within_retention, retention_cutoff_ms};
use crate::domain::UsageEvent;

/// Name of the log file inside the data directory.
pub const USAGE_LOG_FILE_NAME: &str = "usage_log.jsonl";
/// Suffix of the scratch file used to rewrite the log atomically.
const REWRITE_TEMP_SUFFIX: &str = ".tmp";
/// How many `-2`, `-3`, ... names are tried before giving up on an export.
const MAX_EXPORT_NAME_ATTEMPTS: u32 = 100;

/// What a retention pass did to the log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneOutcome {
    /// Valid events still in the log.
    pub kept_count: usize,
    /// Valid events removed because they were too old.
    pub removed_count: usize,
    /// Corrupted lines dropped while rewriting the log.
    pub corrupted_dropped_count: usize,
}

/// The local usage log. Every file operation is serialized so the tray (export,
/// erase) and the lookup pipeline (append) can share one instance behind an `Arc`.
#[derive(Debug)]
pub struct UsageLog {
    log_path: PathBuf,
    file_lock: Mutex<()>,
}

impl UsageLog {
    /// Log stored as `USAGE_LOG_FILE_NAME` in `data_dir` (created lazily on first append).
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        UsageLog {
            log_path: data_dir.into().join(USAGE_LOG_FILE_NAME),
            file_lock: Mutex::new(()),
        }
    }

    /// Full path of the JSONL file.
    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    /// Appends one event as a new line, creating the directory and file if needed.
    pub fn append(&self, event: &UsageEvent) -> Result<(), UsageLogError> {
        let line = encode_event_line(event)?;
        let _guard = self.lock_files();
        create_parent_dir(&self.log_path)?;
        append_line_after_terminated_content(&self.log_path, &line)
    }

    /// Reads every valid event; corrupted lines are skipped and counted. A missing file is empty.
    pub fn load_events(&self) -> Result<LoadedEvents, UsageLogError> {
        let _guard = self.lock_files();
        self.load_events_while_locked()
    }

    /// Drops events older than `retention_days` before `now_ms` and any corrupted line.
    /// The file is only rewritten when something actually changes.
    pub fn prune_older_than(
        &self,
        retention_days: u64,
        now_ms: u64,
    ) -> Result<PruneOutcome, UsageLogError> {
        let _guard = self.lock_files();
        let loaded = self.load_events_while_locked()?;
        let cutoff_ms = retention_cutoff_ms(retention_days, now_ms);
        let (kept, removed_count) = keep_events_within_retention(loaded.events, cutoff_ms);
        let outcome = PruneOutcome {
            kept_count: kept.len(),
            removed_count,
            corrupted_dropped_count: loaded.corrupted_line_count,
        };
        if outcome.removed_count > 0 || outcome.corrupted_dropped_count > 0 {
            replace_file_atomically(&self.log_path, &encode_event_lines(&kept)?)?;
        }
        Ok(outcome)
    }

    /// Writes the valid events to a new timestamped file in `destination_dir`
    /// (never overwriting an existing file) and returns its path.
    pub fn export_to_file(
        &self,
        destination_dir: &Path,
        now_ms: u64,
    ) -> Result<PathBuf, UsageLogError> {
        let content = {
            let _guard = self.lock_files();
            encode_event_lines(&self.load_events_while_locked()?.events)?
        };
        fs::create_dir_all(destination_dir)?;
        let (mut file, path) = create_unique_export_file(destination_dir, now_ms)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        Ok(path)
    }

    /// Erases the whole log; erasing an absent log succeeds.
    pub fn clear(&self) -> Result<(), UsageLogError> {
        let _guard = self.lock_files();
        remove_file_if_exists(&self.log_path)
    }

    /// Takes the file lock; a panic in another holder cannot corrupt `()`, so poisoning is ignored.
    fn lock_files(&self) -> MutexGuard<'_, ()> {
        self.file_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Decodes the log; the caller must hold the file lock.
    fn load_events_while_locked(&self) -> Result<LoadedEvents, UsageLogError> {
        Ok(decode_event_lines(&read_bytes_or_empty_if_missing(
            &self.log_path,
        )?))
    }
}

/// Creates the directory that will contain `path`.
fn create_parent_dir(path: &Path) -> Result<(), UsageLogError> {
    match path.parent() {
        Some(parent) => Ok(fs::create_dir_all(parent)?),
        None => Ok(()),
    }
}

/// Reads a whole file, treating "not found" as an empty file.
fn read_bytes_or_empty_if_missing(path: &Path) -> Result<Vec<u8>, UsageLogError> {
    match fs::read(path) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

/// Appends `line`, first closing a previous unterminated line so it cannot merge with ours.
fn append_line_after_terminated_content(path: &Path, line: &str) -> Result<(), UsageLogError> {
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(path)?;
    let mut bytes = Vec::with_capacity(line.len() + 1);
    if needs_separating_newline(read_last_byte(&mut file)?) {
        bytes.push(b'\n');
    }
    bytes.extend_from_slice(line.as_bytes());
    // One `write_all` keeps the event on a single line even if another process appends.
    file.write_all(&bytes)?;
    Ok(file.flush()?)
}

/// Last byte of the file, `None` when it is empty.
fn read_last_byte(file: &mut File) -> io::Result<Option<u8>> {
    if file.metadata()?.len() == 0 {
        return Ok(None);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0u8; 1];
    file.read_exact(&mut last)?;
    Ok(Some(last[0]))
}

/// Replaces `path` with `content` via a temp file + rename, so a crash never leaves half a log.
fn replace_file_atomically(path: &Path, content: &str) -> Result<(), UsageLogError> {
    let temp_path = temp_path_next_to(path);
    let written = write_and_sync(&temp_path, content).and_then(|()| fs::rename(&temp_path, path));
    if let Err(error) = written {
        // Best effort: a leftover temp file is harmless but untidy.
        let _ = fs::remove_file(&temp_path);
        return Err(error.into());
    }
    Ok(())
}

/// `<path>.tmp` in the same directory, so the rename stays on one file system.
fn temp_path_next_to(path: &Path) -> PathBuf {
    let mut temp_name = path.as_os_str().to_owned();
    temp_name.push(REWRITE_TEMP_SUFFIX);
    PathBuf::from(temp_name)
}

/// Creates/truncates `path`, writes `content` and flushes it to disk.
fn write_and_sync(path: &Path, content: &str) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()
}

/// Creates the first export file name that does not exist yet (`create_new` avoids races).
fn create_unique_export_file(
    destination_dir: &Path,
    now_ms: u64,
) -> Result<(File, PathBuf), UsageLogError> {
    for collision_index in 0..MAX_EXPORT_NAME_ATTEMPTS {
        let path = destination_dir.join(export_file_name(
            std::env::consts::OS,
            now_ms,
            collision_index,
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(UsageLogError::NoFreeExportName)
}

/// Deletes a file; a file that is already gone counts as success.
fn remove_file_if_exists(path: &Path) -> Result<(), UsageLogError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Rating;
    use crate::usage_log::retention::MS_PER_DAY;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Fixed "now" for retention tests: day 100 after the epoch.
    const NOW_MS: u64 = 100 * MS_PER_DAY;

    /// A unique scratch directory under the OS temp dir, deleted on drop.
    struct ScratchDir(PathBuf);

    impl ScratchDir {
        /// Creates a fresh directory whose name cannot collide with parallel tests.
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "cursordef-usage-log-{label}-{}-{nanos}-{unique}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            ScratchDir(path)
        }
    }

    impl Drop for ScratchDir {
        /// Best-effort cleanup.
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Event at `timestamp_ms` with distinguishable fields.
    fn event_at(timestamp_ms: u64) -> UsageEvent {
        UsageEvent {
            timestamp_ms,
            source_app: "com.microsoft.Word".to_string(),
            term_length: 11,
            had_context: timestamp_ms.is_multiple_of(2),
            first_token_latency_ms: Some(timestamp_ms % 1_000),
            rating: Rating::Down,
            open_duration_ms: 2_500,
        }
    }

    #[test]
    fn append_then_load_roundtrips_events_in_order() {
        let dir = ScratchDir::new("roundtrip");
        let log = UsageLog::new(&dir.0);
        let events = vec![event_at(1), event_at(2), event_at(3)];
        for event in &events {
            log.append(event).unwrap();
        }
        let loaded = log.load_events().unwrap();
        assert_eq!(loaded.events, events);
        assert_eq!(loaded.corrupted_line_count, 0);
    }

    #[test]
    fn append_creates_missing_data_directory() {
        let dir = ScratchDir::new("mkdir");
        let log = UsageLog::new(dir.0.join("nested").join("data"));
        log.append(&event_at(1)).unwrap();
        assert!(log.log_path().exists());
    }

    #[test]
    fn log_file_is_named_usage_log_jsonl_in_data_dir() {
        let dir = ScratchDir::new("path");
        assert_eq!(
            UsageLog::new(&dir.0).log_path(),
            dir.0.join(USAGE_LOG_FILE_NAME)
        );
    }

    #[test]
    fn load_of_missing_file_is_empty_not_an_error() {
        let dir = ScratchDir::new("missing");
        assert_eq!(
            UsageLog::new(&dir.0).load_events().unwrap(),
            LoadedEvents::default()
        );
    }

    #[test]
    fn corrupted_line_is_skipped_and_counted() {
        let dir = ScratchDir::new("corrupt");
        let log = UsageLog::new(&dir.0);
        log.append(&event_at(1)).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(log.log_path())
            .unwrap()
            .write_all(b"garbage\n")
            .unwrap();
        log.append(&event_at(2)).unwrap();
        let loaded = log.load_events().unwrap();
        assert_eq!(loaded.events, vec![event_at(1), event_at(2)]);
        assert_eq!(loaded.corrupted_line_count, 1);
    }

    #[test]
    fn append_after_unterminated_line_keeps_new_event_readable() {
        let dir = ScratchDir::new("unterminated");
        let log = UsageLog::new(&dir.0);
        fs::write(log.log_path(), b"{\"timestamp_ms\":1,\"sour").unwrap();
        log.append(&event_at(7)).unwrap();
        let loaded = log.load_events().unwrap();
        assert_eq!(loaded.events, vec![event_at(7)]);
        assert_eq!(loaded.corrupted_line_count, 1);
    }

    #[test]
    fn log_lines_never_contain_term_or_context_keys() {
        let dir = ScratchDir::new("privacy");
        let log = UsageLog::new(&dir.0);
        log.append(&event_at(1)).unwrap();
        let raw = fs::read_to_string(log.log_path()).unwrap();
        assert!(!raw.contains("\"term\""));
        assert!(!raw.contains("\"context\""));
    }

    #[test]
    fn prune_removes_only_events_older_than_retention() {
        let dir = ScratchDir::new("prune");
        let log = UsageLog::new(&dir.0);
        let cutoff = NOW_MS - 30 * MS_PER_DAY;
        for timestamp in [cutoff - 1, cutoff, cutoff + 1, NOW_MS] {
            log.append(&event_at(timestamp)).unwrap();
        }
        let outcome = log.prune_older_than(30, NOW_MS).unwrap();
        assert_eq!(
            outcome,
            PruneOutcome {
                kept_count: 3,
                removed_count: 1,
                corrupted_dropped_count: 0
            }
        );
        let kept: Vec<u64> = log
            .load_events()
            .unwrap()
            .events
            .iter()
            .map(|e| e.timestamp_ms)
            .collect();
        assert_eq!(kept, vec![cutoff, cutoff + 1, NOW_MS]);
    }

    #[test]
    fn prune_drops_corrupted_lines() {
        let dir = ScratchDir::new("prune-corrupt");
        let log = UsageLog::new(&dir.0);
        log.append(&event_at(NOW_MS)).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(log.log_path())
            .unwrap()
            .write_all(b"{oops\n")
            .unwrap();
        let outcome = log.prune_older_than(30, NOW_MS).unwrap();
        assert_eq!(outcome.corrupted_dropped_count, 1);
        assert_eq!(log.load_events().unwrap().corrupted_line_count, 0);
    }

    #[test]
    fn prune_without_changes_leaves_file_untouched() {
        let dir = ScratchDir::new("prune-noop");
        let log = UsageLog::new(&dir.0);
        log.append(&event_at(NOW_MS)).unwrap();
        let before = fs::read(log.log_path()).unwrap();
        let outcome = log.prune_older_than(30, NOW_MS).unwrap();
        assert_eq!(
            outcome,
            PruneOutcome {
                kept_count: 1,
                removed_count: 0,
                corrupted_dropped_count: 0
            }
        );
        assert_eq!(fs::read(log.log_path()).unwrap(), before);
    }

    #[test]
    fn prune_of_missing_log_is_a_no_op() {
        let dir = ScratchDir::new("prune-missing");
        let log = UsageLog::new(&dir.0);
        assert_eq!(
            log.prune_older_than(30, NOW_MS).unwrap(),
            PruneOutcome::default()
        );
        assert!(!log.log_path().exists());
    }

    #[test]
    fn prune_of_all_events_leaves_empty_log_and_no_temp_file() {
        let dir = ScratchDir::new("prune-all");
        let log = UsageLog::new(&dir.0);
        log.append(&event_at(1)).unwrap();
        log.prune_older_than(30, NOW_MS).unwrap();
        assert_eq!(fs::read(log.log_path()).unwrap(), b"");
        assert!(!temp_path_next_to(log.log_path()).exists());
    }

    #[test]
    fn export_writes_timestamped_file_with_valid_events_only() {
        let dir = ScratchDir::new("export");
        let log = UsageLog::new(dir.0.join("data"));
        log.append(&event_at(1)).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(log.log_path())
            .unwrap()
            .write_all(b"bad\n")
            .unwrap();
        log.append(&event_at(2)).unwrap();
        let downloads = dir.0.join("Downloads");
        let path = log.export_to_file(&downloads, 0).unwrap();
        let expected_name = format!(
            "cursordef-journal-{}-1970-01-01-000000Z.jsonl",
            std::env::consts::OS
        );
        assert_eq!(path, downloads.join(expected_name));
        let exported = decode_event_lines(&fs::read(&path).unwrap());
        assert_eq!(exported.events, vec![event_at(1), event_at(2)]);
        assert_eq!(exported.corrupted_line_count, 0);
    }

    #[test]
    fn export_twice_in_same_second_creates_two_distinct_files() {
        let dir = ScratchDir::new("export-twice");
        let log = UsageLog::new(&dir.0);
        log.append(&event_at(1)).unwrap();
        let first = log.export_to_file(&dir.0, 1_000).unwrap();
        let second = log.export_to_file(&dir.0, 1_000).unwrap();
        assert_ne!(first, second);
        assert!(second.to_string_lossy().ends_with("Z-2.jsonl"));
        assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());
    }

    #[test]
    fn export_of_empty_log_creates_empty_file() {
        let dir = ScratchDir::new("export-empty");
        let path = UsageLog::new(&dir.0).export_to_file(&dir.0, 0).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"");
    }

    #[test]
    fn export_does_not_modify_the_log() {
        let dir = ScratchDir::new("export-readonly");
        let log = UsageLog::new(&dir.0);
        log.append(&event_at(1)).unwrap();
        let before = fs::read(log.log_path()).unwrap();
        log.export_to_file(&dir.0.join("out"), 0).unwrap();
        assert_eq!(fs::read(log.log_path()).unwrap(), before);
    }

    #[test]
    fn clear_removes_all_events() {
        let dir = ScratchDir::new("clear");
        let log = UsageLog::new(&dir.0);
        log.append(&event_at(1)).unwrap();
        log.clear().unwrap();
        assert!(!log.log_path().exists());
        assert!(log.load_events().unwrap().events.is_empty());
    }

    #[test]
    fn clear_of_missing_log_succeeds() {
        let dir = ScratchDir::new("clear-missing");
        assert_eq!(UsageLog::new(&dir.0).clear(), Ok(()));
    }

    #[test]
    fn append_after_clear_starts_a_fresh_log() {
        let dir = ScratchDir::new("clear-append");
        let log = UsageLog::new(&dir.0);
        log.append(&event_at(1)).unwrap();
        log.clear().unwrap();
        log.append(&event_at(2)).unwrap();
        assert_eq!(log.load_events().unwrap().events, vec![event_at(2)]);
    }

    #[test]
    fn concurrent_appends_from_threads_keep_every_line_intact() {
        let dir = ScratchDir::new("concurrent");
        let log = std::sync::Arc::new(UsageLog::new(&dir.0));
        let handles: Vec<_> = (0..8)
            .map(|thread_index| {
                let log = log.clone();
                std::thread::spawn(move || {
                    for i in 0..25 {
                        log.append(&event_at(thread_index * 100 + i)).unwrap();
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let loaded = log.load_events().unwrap();
        assert_eq!(loaded.events.len(), 200);
        assert_eq!(loaded.corrupted_line_count, 0);
    }

    #[test]
    fn io_error_maps_to_french_usage_log_error() {
        let dir = ScratchDir::new("io-error");
        // A file where the data directory should be makes `create_dir_all` fail.
        let blocker = dir.0.join("not-a-dir");
        fs::write(&blocker, b"x").unwrap();
        let error = UsageLog::new(blocker.join("data"))
            .append(&event_at(1))
            .unwrap_err();
        assert!(matches!(error, UsageLogError::Io(_)));
        assert!(
            error
                .to_string()
                .starts_with("Erreur d'accès au journal d'usage")
        );
    }
}
