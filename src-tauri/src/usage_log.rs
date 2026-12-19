//! Lane D — local usage log (JSONL, no term/context), 30-day retention, export and erase.
//!
//! The log only ever stores `UsageEvent`, which by construction excludes the selected
//! term and its context. Pure logic (parsing, retention, file naming, audition metrics)
//! lives in submodules without file access so it can be unit-tested; `store` owns the I/O.

mod export_name;
mod jsonl;
pub mod metrics;
mod retention;
mod store;

pub use export_name::{EXPORT_FILE_EXTENSION, EXPORT_FILE_PREFIX};
pub use jsonl::LoadedEvents;
pub use metrics::{
    AUDITION_MAX_MEDIAN_LATENCY_MS, AUDITION_MIN_ACTIVE_DAYS, AUDITION_MIN_RATED_COUNT,
    AUDITION_MIN_THUMBS_UP_PERCENT, AUDITION_WINDOW_DAYS, AuditionMetrics, AuditionVerdict,
    AuditionWindow, CriterionStatus, compute_audition_metrics, evaluate_audition_criteria,
};
pub use retention::{DEFAULT_RETENTION_DAYS, MS_PER_DAY};
pub use store::{PruneOutcome, USAGE_LOG_FILE_NAME, UsageLog};

/// Every failure of the usage log, with a French message the UI can show as-is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UsageLogError {
    /// Reading, writing, renaming or deleting a log file failed.
    #[error("Erreur d'accès au journal d'usage : {0}")]
    Io(String),
    /// An event could not be turned into a JSON line (should never happen).
    #[error("Impossible d'enregistrer l'événement dans le journal : {0}")]
    Serialize(String),
    /// Every candidate export file name already exists in the destination folder.
    #[error("Impossible de trouver un nom de fichier libre pour l'export du journal")]
    NoFreeExportName,
}

impl From<std::io::Error> for UsageLogError {
    /// Keeps only the message: `io::Error` is neither `Clone` nor `PartialEq`.
    fn from(error: std::io::Error) -> Self {
        UsageLogError::Io(error.to_string())
    }
}
