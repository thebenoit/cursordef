//! Lane A — normalized text comparison (case, accents, whitespace, typographic quotes)
//! shared by the OCR matcher and the accessibility context check.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Folds text for comparison: compatibility decomposition (ligatures, NBSP), accents removed,
/// lowercase, typographic quotes/dashes mapped to ASCII, whitespace runs collapsed.
pub fn normalize_for_matching(text: &str) -> String {
    let folded: String = text
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(fold_typographic_char)
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Maps curly quotes and dashes that OCR and editors use interchangeably to ASCII.
fn fold_typographic_char(c: char) -> char {
    match c {
        '’' | '‘' | '`' | '´' => '\'',
        '“' | '”' | '«' | '»' => '"',
        '–' | '—' | '‐' | '‑' => '-',
        other => other,
    }
}

/// Counts non-overlapping occurrences of `needle` in `haystack` that are not glued to
/// letters or digits (so "rate" does not match inside "separate"). Inputs must already
/// be normalized with `normalize_for_matching`.
pub fn count_word_bounded_occurrences(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    haystack
        .match_indices(needle)
        .filter(|(start, _)| is_word_bounded_at(haystack, *start, needle.len()))
        .count()
}

/// True when the match at `[start, start + len)` has no alphanumeric neighbour.
fn is_word_bounded_at(haystack: &str, start: usize, len: usize) -> bool {
    let before = haystack[..start].chars().next_back();
    let after = haystack[start + len..].chars().next();
    !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
}

/// True when `text` contains `term` as a word-bounded, normalized match.
pub fn text_mentions_term(text: &str, term: &str) -> bool {
    count_word_bounded_occurrences(&normalize_for_matching(text), &normalize_for_matching(term))
        > 0
}

/// True when `text` and `term` are the same after normalization (context adds nothing).
pub fn is_same_text_as_term(text: &str, term: &str) -> bool {
    normalize_for_matching(text) == normalize_for_matching(term)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_folds_case_accents_and_whitespace() {
        assert_eq!(normalize_for_matching("  Élan\u{00A0}VITAL\n "), "elan vital");
        assert_eq!(normalize_for_matching("Ça coûte"), "ca coute");
        assert_eq!(normalize_for_matching("naïve façade"), "naive facade");
    }

    #[test]
    fn normalization_folds_ligatures_and_quotes() {
        assert_eq!(normalize_for_matching("ﬁnance"), "finance");
        assert_eq!(normalize_for_matching("l’EBITDA"), "l'ebitda");
        assert_eq!(normalize_for_matching("«go»"), "\"go\"");
        assert_eq!(normalize_for_matching("go–to"), "go-to");
    }

    #[test]
    fn normalization_of_empty_text_is_empty() {
        assert_eq!(normalize_for_matching(""), "");
        assert_eq!(normalize_for_matching(" \t\n"), "");
    }

    #[test]
    fn word_bounded_count_ignores_partial_words() {
        assert_eq!(count_word_bounded_occurrences("separate rates", "rate"), 0);
        assert_eq!(count_word_bounded_occurrences("the rate, the rate.", "rate"), 2);
        assert_eq!(count_word_bounded_occurrences("rate", "rate"), 1);
        assert_eq!(count_word_bounded_occurrences("(rate)", "rate"), 1);
    }

    #[test]
    fn word_bounded_count_handles_multi_word_needles() {
        assert_eq!(count_word_bounded_occurrences("our burn rate grew", "burn rate"), 1);
        assert_eq!(count_word_bounded_occurrences("reburn rate", "burn rate"), 0);
    }

    #[test]
    fn word_bounded_count_of_empty_needle_is_zero() {
        assert_eq!(count_word_bounded_occurrences("anything", ""), 0);
        assert_eq!(count_word_bounded_occurrences("", "x"), 0);
    }

    #[test]
    fn word_bounded_count_respects_non_ascii_letters() {
        assert_eq!(count_word_bounded_occurrences("élan", "lan"), 0);
        assert_eq!(count_word_bounded_occurrences("日本語", "本"), 0);
    }

    #[test]
    fn mentions_term_compares_normalized_text() {
        assert!(text_mentions_term("Notre BURN RATE a doublé.", "burn rate"));
        assert!(text_mentions_term("Le café est fermé", "CAFE"));
        assert!(!text_mentions_term("Separate things", "rate"));
    }

    #[test]
    fn same_text_as_term_detects_useless_context() {
        assert!(is_same_text_as_term(" Burn  Rate ", "burn rate"));
        assert!(!is_same_text_as_term("Our burn rate", "burn rate"));
    }
}
