//! Minimal stderr logging (no logging crate in v1). Messages are in French, never contain
//! the selected term, its context or the API key.

/// Prefix that makes cursordef lines easy to find in Console.app / a terminal.
const LOG_PREFIX: &str = "[cursordef]";

/// Writes a warning line to stderr.
pub fn log_warning(message: &str) {
    eprintln!("{LOG_PREFIX} avertissement : {message}");
}
