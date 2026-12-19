//! Lane A — privacy filters: password fields, excluded apps, selection length,
//! term normalization and context truncation. Everything here is pure and OS-agnostic.

use crate::domain::{CaptureError, MAX_SELECTION_WORDS};

/// Apps whose selections are never captured (password managers), by macOS bundle id
/// and Windows executable name. Matching is case-insensitive.
const DEFAULT_EXCLUDED_APP_IDENTIFIERS: &[&str] = &[
    // 1Password 8 (macOS) and 1Password 7 (macOS).
    "com.1password.1password",
    "com.agilebits.onepassword7",
    // Bitwarden desktop (macOS).
    "com.bitwarden.desktop",
    // macOS Keychain Access and the Passwords app (macOS 15+).
    "com.apple.keychainaccess",
    "com.apple.Passwords",
    // Windows executables.
    "1Password.exe",
    "Bitwarden.exe",
];

/// Accessibility role/subrole macOS uses for password fields (`NSSecureTextField`).
const MACOS_SECURE_TEXT_FIELD: &str = "AXSecureTextField";

/// Opening/closing pairs stripped when they wrap the whole selection.
const BRACKET_PAIRS: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('«', '»'),
    ('“', '”'),
    ('‘', '’'),
    ('‹', '›'),
];

/// Punctuation stripped from either end of a selection (brackets are handled separately).
const EDGE_PUNCTUATION: &[char] = &[
    ',', '.', ';', ':', '!', '?', '…', '"', '\'', '`', '-', '–', '—', '*', '_', '¿', '¡', '„', '‚',
];

/// Returns the default exclusion list (password managers) as owned identifiers.
pub fn default_excluded_apps() -> Vec<String> {
    DEFAULT_EXCLUDED_APP_IDENTIFIERS
        .iter()
        .map(|identifier| identifier.to_string())
        .collect()
}

/// True when `source_app` (bundle id, exe name or full exe path) is in `excluded_apps`.
pub fn is_excluded_app(source_app: &str, excluded_apps: &[String]) -> bool {
    let candidate = app_identifier_file_name(source_app.trim());
    // An unknown frontmost app can never match the list.
    if candidate.is_empty() {
        return false;
    }
    excluded_apps
        .iter()
        .map(|excluded| app_identifier_file_name(excluded.trim()))
        .any(|excluded| !excluded.is_empty() && excluded.eq_ignore_ascii_case(candidate))
}

/// Keeps only the last path component so `C:\...\1Password.exe` matches `1Password.exe`.
pub fn app_identifier_file_name(identifier: &str) -> &str {
    identifier
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(identifier)
}

/// True when a macOS accessibility role or subrole denotes a password field.
pub fn is_secure_text_field_role(role: Option<&str>, subrole: Option<&str>) -> bool {
    role == Some(MACOS_SECURE_TEXT_FIELD) || subrole == Some(MACOS_SECURE_TEXT_FIELD)
}

/// Counts whitespace-separated words.
pub fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Rejects selections longer than `MAX_SELECTION_WORDS` words.
pub fn validate_selection_length(term: &str) -> Result<(), CaptureError> {
    if count_words(term) > MAX_SELECTION_WORDS {
        return Err(CaptureError::SelectionTooLong);
    }
    Ok(())
}

/// Turns a raw selection into a lookup term, or explains why it cannot be used.
/// Order matters: an empty selection is "nothing selected", never "too long".
pub fn prepare_selected_term(raw_selection: &str) -> Result<String, CaptureError> {
    let term = normalize_selected_term(raw_selection);
    // Copy succeeded but only whitespace/punctuation was selected.
    if term.is_empty() {
        return Err(CaptureError::NothingSelected);
    }
    validate_selection_length(&term)?;
    Ok(term)
}

/// Trims whitespace and surrounding punctuation, and collapses inner whitespace runs:
/// `"(burn rate),"` -> `"burn rate"`, `"  cash\nflow "` -> `"cash flow"`.
/// Brackets that belong to the term (`"f(x)"`, `"burn (rate)"`) are kept.
pub fn normalize_selected_term(raw_selection: &str) -> String {
    let collapsed = collapse_whitespace(raw_selection);
    let mut current = collapsed.as_str();
    // Peel layers until nothing changes, e.g. `"«(burn rate)»,"`.
    loop {
        let next = strip_one_layer_of_edge_noise(current);
        if next.len() == current.len() {
            return next.to_string();
        }
        current = next;
    }
}

/// Replaces every whitespace run (spaces, tabs, newlines, NBSP) with one space and trims.
pub fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Removes one round of edge whitespace, edge punctuation and wrapping/unmatched brackets.
fn strip_one_layer_of_edge_noise(text: &str) -> &str {
    let text = text.trim_matches(|c: char| c.is_whitespace() || EDGE_PUNCTUATION.contains(&c));
    let text = strip_enclosing_bracket_pair(text);
    strip_unmatched_edge_brackets(text)
}

/// Strips a bracket pair only when the first char's matching closer is the last char.
fn strip_enclosing_bracket_pair(text: &str) -> &str {
    let Some(first) = text.chars().next() else {
        return text;
    };
    let Some(closer) = closing_bracket_for(first) else {
        return text;
    };
    // `(a) (b)` must stay intact: the first `(` closes before the end.
    match matching_closer_byte_index(text, first, closer) {
        Some(index) if index + closer.len_utf8() == text.len() => {
            &text[first.len_utf8()..index]
        }
        _ => text,
    }
}

/// Strips a leading opener that never closes and a trailing closer that never opened.
fn strip_unmatched_edge_brackets(text: &str) -> &str {
    let mut result = text;
    // Leading opener without a matching closer, e.g. `"(burn rate"`.
    if let Some(first) = result.chars().next() {
        if let Some(closer) = closing_bracket_for(first) {
            if matching_closer_byte_index(result, first, closer).is_none() {
                result = &result[first.len_utf8()..];
            }
        }
    }
    // Trailing closer without a matching opener, e.g. `"burn rate)"`.
    if let Some(last) = result.chars().next_back() {
        if let Some(opener) = opening_bracket_for(last) {
            if !closer_has_matching_opener(result, opener, last) {
                result = &result[..result.len() - last.len_utf8()];
            }
        }
    }
    result
}

/// Returns the closing bracket paired with `opener`, if it is an opener.
fn closing_bracket_for(opener: char) -> Option<char> {
    BRACKET_PAIRS
        .iter()
        .find(|(open, _)| *open == opener)
        .map(|(_, close)| *close)
}

/// Returns the opening bracket paired with `closer`, if it is a closer.
fn opening_bracket_for(closer: char) -> Option<char> {
    BRACKET_PAIRS
        .iter()
        .find(|(_, close)| *close == closer)
        .map(|(open, _)| *open)
}

/// Byte index of the closer that matches the opener at index 0, tracking nesting depth.
fn matching_closer_byte_index(text: &str, opener: char, closer: char) -> Option<usize> {
    let mut depth = 0usize;
    for (index, c) in text.char_indices() {
        if c == opener {
            depth += 1;
        } else if c == closer {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

/// True when the closer ending `text` has a matching opener before it.
fn closer_has_matching_opener(text: &str, opener: char, closer: char) -> bool {
    let mut depth = 0usize;
    // Walk backwards from the end: the final closer opens depth 1.
    for c in text.chars().rev() {
        if c == closer {
            depth += 1;
        } else if c == opener {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return true;
            }
        }
    }
    false
}

/// Truncates `context` to at most `max_chars` characters, keeping `term` centered.
/// Works on chars (never splits a UTF-8 sequence). When the term is absent, keeps the start.
pub fn truncate_context_around_term(context: &str, term: &str, max_chars: usize) -> String {
    let total_chars = context.chars().count();
    // Short enough already: return as-is (trimmed).
    if total_chars <= max_chars {
        return context.trim().to_string();
    }
    let term_chars = term.chars().count();
    let window_start = match find_term_char_index(context, term) {
        Some(term_start) => centered_window_start(term_start, term_chars, max_chars, total_chars),
        None => 0,
    };
    slice_by_char_range(context, window_start, window_start + max_chars)
        .trim()
        .to_string()
}

/// First char index where the window must start so the term sits in its middle,
/// clamped so the window stays inside the text.
fn centered_window_start(
    term_start: usize,
    term_chars: usize,
    max_chars: usize,
    total_chars: usize,
) -> usize {
    let term_center = term_start + term_chars / 2;
    let ideal_start = term_center.saturating_sub(max_chars / 2);
    ideal_start.min(total_chars.saturating_sub(max_chars))
}

/// Returns the substring between two char indices (end clamped to the text length).
fn slice_by_char_range(text: &str, start_char: usize, end_char: usize) -> &str {
    let start_byte = char_index_to_byte_index(text, start_char);
    let end_byte = char_index_to_byte_index(text, end_char);
    &text[start_byte..end_byte]
}

/// Byte offset of the `char_index`-th char, or the text length when out of range.
fn char_index_to_byte_index(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(byte_index, _)| byte_index)
        .unwrap_or(text.len())
}

/// Char index of the first occurrence of `term` (exact first, then case-insensitive).
fn find_term_char_index(context: &str, term: &str) -> Option<usize> {
    if term.is_empty() {
        return None;
    }
    // Exact match is the common case and cheap.
    if let Some(byte_index) = context.find(term) {
        return Some(context[..byte_index].chars().count());
    }
    find_term_char_index_ignoring_case(context, term)
}

/// Char-by-char case-insensitive search that keeps indices aligned with `context`.
fn find_term_char_index_ignoring_case(context: &str, term: &str) -> Option<usize> {
    let context_chars: Vec<char> = context.chars().collect();
    let term_chars: Vec<char> = term.chars().collect();
    if term_chars.len() > context_chars.len() {
        return None;
    }
    (0..=context_chars.len() - term_chars.len()).find(|&start| {
        context_chars[start..start + term_chars.len()]
            .iter()
            .zip(&term_chars)
            .all(|(a, b)| chars_equal_ignoring_case(*a, *b))
    })
}

/// Unicode-aware case-insensitive comparison of two chars.
fn chars_equal_ignoring_case(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::MAX_CONTEXT_CHARS;

    // --- normalize_selected_term ---

    #[test]
    fn normalization_table() {
        let cases: &[(&str, &str)] = &[
            ("burn rate", "burn rate"),
            ("(burn rate),", "burn rate"),
            ("  burn rate  ", "burn rate"),
            ("\tburn\n rate\r\n", "burn rate"),
            ("burn\u{00A0}rate", "burn rate"),
            ("«burn rate»", "burn rate"),
            ("« burn rate »", "burn rate"),
            ("“burn rate”.", "burn rate"),
            ("\"burn rate\"", "burn rate"),
            ("'EBITDA'", "EBITDA"),
            ("EBITDA.", "EBITDA"),
            ("EBITDA?!", "EBITDA"),
            ("...EBITDA...", "EBITDA"),
            ("…EBITDA…", "EBITDA"),
            ("—churn—", "churn"),
            ("[churn]", "churn"),
            ("{churn}", "churn"),
            ("«(burn rate)»,", "burn rate"),
            ("((burn rate))", "burn rate"),
            ("burn (rate)", "burn (rate)"),
            ("f(x)", "f(x)"),
            ("(f(x))", "f(x)"),
            ("(a) and (b)", "(a) and (b)"),
            ("(burn rate", "burn rate"),
            ("burn rate)", "burn rate"),
            ("C++", "C++"),
            ("C#", "C#"),
            ("Node.js", "Node.js"),
            ("3.5%", "3.5%"),
            ("l'EBITDA", "l'EBITDA"),
            ("café", "café"),
            ("*bold*", "bold"),
            ("_term_", "term"),
            ("¿qué?", "qué"),
        ];
        for (raw, expected) in cases {
            assert_eq!(normalize_selected_term(raw), *expected, "input: {raw:?}");
        }
    }

    #[test]
    fn normalization_of_empty_or_noise_only_input_is_empty() {
        for raw in ["", "   ", "\n\t", ",", "...", "()", "( )", "«»", "—", "\"\""] {
            assert_eq!(normalize_selected_term(raw), "", "input: {raw:?}");
        }
    }

    #[test]
    fn collapse_whitespace_joins_runs_with_single_space() {
        assert_eq!(collapse_whitespace("  a \n\n b\t\tc  "), "a b c");
        assert_eq!(collapse_whitespace(""), "");
    }

    // --- prepare_selected_term / length limits ---

    #[test]
    fn prepare_rejects_empty_selection_as_nothing_selected() {
        assert_eq!(prepare_selected_term("  "), Err(CaptureError::NothingSelected));
        assert_eq!(prepare_selected_term("(),"), Err(CaptureError::NothingSelected));
    }

    #[test]
    fn prepare_returns_normalized_term() {
        assert_eq!(prepare_selected_term(" (burn rate), "), Ok("burn rate".to_string()));
    }

    #[test]
    fn prepare_rejects_selection_over_word_limit() {
        let long = vec!["word"; MAX_SELECTION_WORDS + 1].join(" ");
        assert_eq!(prepare_selected_term(&long), Err(CaptureError::SelectionTooLong));
    }

    #[test]
    fn length_limit_accepts_exactly_max_words() {
        let at_limit = vec!["word"; MAX_SELECTION_WORDS].join(" ");
        assert_eq!(validate_selection_length(&at_limit), Ok(()));
    }

    #[test]
    fn length_limit_rejects_one_word_over() {
        let over = vec!["word"; MAX_SELECTION_WORDS + 1].join(" ");
        assert_eq!(validate_selection_length(&over), Err(CaptureError::SelectionTooLong));
    }

    #[test]
    fn length_limit_counts_words_not_whitespace() {
        let spaced = vec!["word"; MAX_SELECTION_WORDS].join(" \n\t  ");
        assert_eq!(validate_selection_length(&spaced), Ok(()));
        assert_eq!(validate_selection_length(""), Ok(()));
        assert_eq!(count_words("  one   two\nthree "), 3);
        assert_eq!(count_words(""), 0);
    }

    // --- excluded apps ---

    #[test]
    fn default_list_contains_password_managers() {
        let apps = default_excluded_apps();
        for expected in [
            "com.1password.1password",
            "com.bitwarden.desktop",
            "com.apple.keychainaccess",
            "1Password.exe",
            "Bitwarden.exe",
        ] {
            assert!(apps.iter().any(|a| a == expected), "missing {expected}");
        }
    }

    #[test]
    fn excluded_app_matches_case_insensitively() {
        let apps = default_excluded_apps();
        assert!(is_excluded_app("com.1password.1password", &apps));
        assert!(is_excluded_app("COM.BITWARDEN.DESKTOP", &apps));
        assert!(is_excluded_app("1password.exe", &apps));
        assert!(is_excluded_app("  Bitwarden.exe  ", &apps));
    }

    #[test]
    fn excluded_app_matches_full_windows_path() {
        let apps = default_excluded_apps();
        assert!(is_excluded_app(r"C:\Program Files\1Password\app\8\1Password.exe", &apps));
        assert!(is_excluded_app("/Applications/x/Bitwarden.exe", &apps));
    }

    #[test]
    fn non_excluded_apps_do_not_match() {
        let apps = default_excluded_apps();
        assert!(!is_excluded_app("com.apple.Safari", &apps));
        assert!(!is_excluded_app("chrome.exe", &apps));
        assert!(!is_excluded_app("com.1password", &apps));
        assert!(!is_excluded_app("1Password", &apps));
    }

    #[test]
    fn unknown_or_empty_app_is_never_excluded() {
        let apps = vec!["".to_string(), "  ".to_string()];
        assert!(!is_excluded_app("", &apps));
        assert!(!is_excluded_app("   ", &default_excluded_apps()));
    }

    #[test]
    fn custom_exclusion_list_is_respected() {
        let apps = vec!["com.example.secret".to_string()];
        assert!(is_excluded_app("com.example.secret", &apps));
        assert!(!is_excluded_app("com.1password.1password", &apps));
        assert!(!is_excluded_app("com.example.secret", &[]));
    }

    // --- secure text field role ---

    #[test]
    fn secure_text_field_detected_by_role_or_subrole() {
        assert!(is_secure_text_field_role(Some("AXTextField"), Some("AXSecureTextField")));
        assert!(is_secure_text_field_role(Some("AXSecureTextField"), None));
        assert!(!is_secure_text_field_role(Some("AXTextField"), None));
        assert!(!is_secure_text_field_role(Some("AXTextArea"), Some("AXSearchField")));
        assert!(!is_secure_text_field_role(None, None));
    }

    // --- truncate_context_around_term ---

    #[test]
    fn short_context_is_returned_unchanged() {
        let context = "Our burn rate doubled.";
        assert_eq!(truncate_context_around_term(context, "burn rate", 500), context);
    }

    #[test]
    fn context_exactly_at_limit_is_unchanged() {
        let context = "a".repeat(MAX_CONTEXT_CHARS);
        let result = truncate_context_around_term(&context, "a", MAX_CONTEXT_CHARS);
        assert_eq!(result.chars().count(), MAX_CONTEXT_CHARS);
    }

    #[test]
    fn term_in_middle_is_centered() {
        let context = format!("{}TERM{}", "x".repeat(1000), "y".repeat(1000));
        let result = truncate_context_around_term(&context, "TERM", 100);
        assert_eq!(result.chars().count(), 100);
        let term_index = result.find("TERM").expect("term kept");
        assert!((46..=50).contains(&term_index), "term at {term_index}");
    }

    #[test]
    fn term_at_start_keeps_beginning() {
        let context = format!("TERM{}", "y".repeat(1000));
        let result = truncate_context_around_term(&context, "TERM", 100);
        assert!(result.starts_with("TERM"));
        assert_eq!(result.chars().count(), 100);
    }

    #[test]
    fn term_at_end_keeps_end() {
        let context = format!("{}TERM", "x".repeat(1000));
        let result = truncate_context_around_term(&context, "TERM", 100);
        assert!(result.ends_with("TERM"));
        assert_eq!(result.chars().count(), 100);
    }

    #[test]
    fn multibyte_chars_are_never_split() {
        let context = format!("{}burn rate{}", "é🚀".repeat(400), "日本".repeat(400));
        let result = truncate_context_around_term(&context, "burn rate", 101);
        assert!(result.contains("burn rate"));
        assert!(result.chars().count() <= 101);
    }

    #[test]
    fn multibyte_term_is_found_and_centered() {
        let context = format!("{}élan vital{}", "à".repeat(600), "ü".repeat(600));
        let result = truncate_context_around_term(&context, "élan vital", 50);
        assert!(result.contains("élan vital"));
        assert_eq!(result.chars().count(), 50);
    }

    #[test]
    fn term_is_found_case_insensitively() {
        let context = format!("{}Burn Rate{}", "x".repeat(1000), "y".repeat(1000));
        let result = truncate_context_around_term(&context, "burn rate", 100);
        assert!(result.contains("Burn Rate"));
    }

    #[test]
    fn missing_term_keeps_start_of_context() {
        let context = format!("START{}", "x".repeat(1000));
        let result = truncate_context_around_term(&context, "absent", 100);
        assert!(result.starts_with("START"));
        assert_eq!(result.chars().count(), 100);
    }

    #[test]
    fn empty_term_keeps_start_of_context() {
        let context = format!("START{}", "x".repeat(1000));
        assert!(truncate_context_around_term(&context, "", 100).starts_with("START"));
    }

    #[test]
    fn term_longer_than_limit_still_returns_limit_chars() {
        let term = "t".repeat(200);
        let context = format!("{}{}{}", "x".repeat(500), term, "y".repeat(500));
        let result = truncate_context_around_term(&context, &term, 100);
        assert_eq!(result, "t".repeat(100));
    }

    #[test]
    fn zero_limit_returns_empty() {
        assert_eq!(truncate_context_around_term("some context", "some", 0), "");
    }

    #[test]
    fn truncated_result_is_trimmed() {
        let context = format!("{} TERM {}", " ".repeat(300), " ".repeat(300));
        assert_eq!(truncate_context_around_term(&context, "TERM", 50), "TERM");
    }
}
