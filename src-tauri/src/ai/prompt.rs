//! System/user prompt construction, context guard and answer-language detection.
//! Everything here is pure (no I/O) and unit-tested.

use serde::Serialize;
use whatlang::Lang;

use crate::domain::{DefinitionRequest, ExplanationLevel, MAX_CONTEXT_CHARS};

/// System prompt: explain like the reader is five, from first principles; `{lang}` is replaced.
pub const SYSTEM_PROMPT_TEMPLATE: &str = "Tu expliques des termes comme à un enfant de cinq ans, \
en partant des principes de base. Réponds dans la langue {lang}. Donne la définition du terme \
tel qu'utilisé dans ce contexte, en 1 à 3 phrases très simples et courtes qui disent ce que c'est, \
à quoi ça sert et pourquoi ça existe. Pas de jargon : si un mot compliqué est indispensable, \
explique-le tout de suite. Ajoute un exemple court du quotidien si utile. Pas de préambule.";

/// Appended to the system prompt for `ExplanationLevel::Simpler` ("Plus simple").
/// Comes last so it overrides the "1 à 3 phrases" and optional-example rules above.
pub const SIMPLER_INSTRUCTION: &str = "Cette fois, explique encore plus simplement : \
une ou deux phrases très courtes, avec les mots les plus courants possible, \
et un exemple concret de la vie de tous les jours. Aucun jargon, aucun mot technique.";

/// Placeholder of the answer language in `SYSTEM_PROMPT_TEMPLATE`.
pub const LANGUAGE_PLACEHOLDER: &str = "{lang}";

/// Language used when detection is impossible or unreliable (design: "puis français").
pub const FALLBACK_LANGUAGE: &str = "fr";

/// Instruction sent instead of the context when none could be captured.
/// Deliberately domain-neutral: no business or any other field is assumed.
pub const NO_CONTEXT_INSTRUCTION: &str = "Donne le sens le plus courant de ce terme, \
sans supposer de domaine particulier. Ne parle pas de contexte dans ta réponse.";

/// Below this many letters, language detection is considered meaningless.
const MIN_DETECTION_LETTERS: usize = 15;
/// Minimum whatlang confidence (0.0–1.0) to trust a detection. Tunable after the probe.
const MIN_DETECTION_CONFIDENCE: f64 = 0.5;

/// One chat message in the OpenAI `messages` array.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatMessage {
    /// `system` or `user`.
    pub role: &'static str,
    /// Message text.
    pub content: String,
}

/// Builds the `[system, user]` messages for one definition request.
pub fn build_chat_messages(request: &DefinitionRequest) -> Vec<ChatMessage> {
    let context = usable_context(request.context.as_deref(), &request.term);
    vec![
        ChatMessage {
            role: "system",
            content: build_system_prompt_for_level(&request.language, request.level),
        },
        ChatMessage {
            role: "user",
            content: build_user_message(&request.term, context.as_deref()),
        },
    ]
}

/// System prompt with the language placeholder filled (invalid codes fall back to French).
pub fn build_system_prompt(language: &str) -> String {
    SYSTEM_PROMPT_TEMPLATE.replace(LANGUAGE_PLACEHOLDER, &sanitize_language_code(language))
}

/// System prompt for a wording level: `Simpler` keeps the standard rules (language included)
/// and appends `SIMPLER_INSTRUCTION`.
pub fn build_system_prompt_for_level(language: &str, level: ExplanationLevel) -> String {
    let standard = build_system_prompt(language);
    match level {
        ExplanationLevel::Standard => standard,
        ExplanationLevel::Simpler => format!("{standard} {SIMPLER_INSTRUCTION}"),
    }
}

/// User message carrying the term and, when available, its context.
/// The context is expected to be already cleaned by `usable_context`.
pub fn build_user_message(term: &str, context: Option<&str>) -> String {
    let term_line = format!("Terme : {}", collapse_whitespace(term));
    match context {
        Some(context) => format!("{term_line}\nContexte : {context}"),
        None => format!("{term_line}\n{NO_CONTEXT_INSTRUCTION}"),
    }
}

/// Cleans a captured context: whitespace collapsed, control characters removed,
/// at most `MAX_CONTEXT_CHARS` characters kept around the term; `None` when empty.
/// The integrator should use the same rule for the bubble's "sans contexte" marker.
pub fn usable_context(context: Option<&str>, term: &str) -> Option<String> {
    let cleaned = collapse_whitespace(context?);
    if cleaned.is_empty() {
        return None;
    }
    Some(clamp_context_around_term(&cleaned, &collapse_whitespace(term)))
}

/// Guard: keeps at most `MAX_CONTEXT_CHARS` characters, centred on the first
/// (case-insensitive) occurrence of the term, or the beginning if it is absent.
pub fn clamp_context_around_term(context: &str, term: &str) -> String {
    let context_chars: Vec<char> = context.chars().collect();
    if context_chars.len() <= MAX_CONTEXT_CHARS {
        return context.to_string();
    }
    let start = context_window_start(&context_chars, term);
    context_chars[start..start + MAX_CONTEXT_CHARS].iter().collect()
}

/// Answer language: detected from the context, else from the term, else French.
pub fn detect_answer_language(context: Option<&str>, term: &str) -> String {
    context
        .and_then(detect_confident_language)
        .or_else(|| detect_confident_language(term))
        .unwrap_or(FALLBACK_LANGUAGE)
        .to_string()
}

/// Start index of the `MAX_CONTEXT_CHARS` window (requires context longer than the max).
fn context_window_start(context_chars: &[char], term: &str) -> usize {
    let latest_start = context_chars.len() - MAX_CONTEXT_CHARS;
    let term_chars: Vec<char> = term.chars().collect();
    let Some(term_index) = find_ignoring_case(context_chars, &term_chars) else {
        return 0;
    };
    // Equal margins before and after the term; a term longer than the window starts it.
    let margin = MAX_CONTEXT_CHARS.saturating_sub(term_chars.len()) / 2;
    term_index.saturating_sub(margin).min(latest_start)
}

/// Index of the first case-insensitive occurrence of `needle` in `haystack`.
fn find_ignoring_case(haystack: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|window| {
        window.iter().zip(needle).all(|(left, right)| chars_equal_ignoring_case(*left, *right))
    })
}

/// Unicode-aware case-insensitive comparison of two characters.
fn chars_equal_ignoring_case(left: char, right: char) -> bool {
    left == right || left.to_lowercase().eq(right.to_lowercase())
}

/// Removes control characters and collapses all whitespace runs into single spaces.
fn collapse_whitespace(text: &str) -> String {
    let without_controls: String = text
        .chars()
        .filter(|character| character.is_whitespace() || !character.is_control())
        .collect();
    without_controls.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Keeps a 2–3 letter ASCII language code (lower-cased); anything else becomes French.
fn sanitize_language_code(language: &str) -> String {
    let code = language.trim().to_ascii_lowercase();
    let is_valid_code = (2..=3).contains(&code.len()) && code.chars().all(|c| c.is_ascii_lowercase());
    if is_valid_code { code } else { FALLBACK_LANGUAGE.to_string() }
}

/// ISO 639-1 code of the text's language, only when the text is long enough
/// and whatlang is confident.
fn detect_confident_language(text: &str) -> Option<&'static str> {
    if !has_enough_letters_for_detection(text) {
        return None;
    }
    let info = whatlang::detect(text)?;
    if info.confidence() < MIN_DETECTION_CONFIDENCE {
        return None;
    }
    iso_639_1_code(info.lang())
}

/// True when the text has at least `MIN_DETECTION_LETTERS` alphabetic characters.
fn has_enough_letters_for_detection(text: &str) -> bool {
    text.chars().filter(|character| character.is_alphabetic()).count() >= MIN_DETECTION_LETTERS
}

/// Converts whatlang's ISO 639-3 language to the ISO 639-1 code used by the domain.
fn iso_639_1_code(lang: Lang) -> Option<&'static str> {
    ISO_639_1_CODES
        .iter()
        .find(|(known, _)| *known == lang)
        .map(|(_, code)| *code)
}

/// Every language whatlang 0.18 detects, with its ISO 639-1 code.
const ISO_639_1_CODES: [(Lang, &str); 70] = [
    (Lang::Epo, "eo"), (Lang::Eng, "en"), (Lang::Rus, "ru"), (Lang::Cmn, "zh"),
    (Lang::Spa, "es"), (Lang::Por, "pt"), (Lang::Ita, "it"), (Lang::Ben, "bn"),
    (Lang::Fra, "fr"), (Lang::Deu, "de"), (Lang::Ukr, "uk"), (Lang::Kat, "ka"),
    (Lang::Ara, "ar"), (Lang::Hin, "hi"), (Lang::Jpn, "ja"), (Lang::Heb, "he"),
    (Lang::Yid, "yi"), (Lang::Pol, "pl"), (Lang::Amh, "am"), (Lang::Jav, "jv"),
    (Lang::Kor, "ko"), (Lang::Nob, "nb"), (Lang::Dan, "da"), (Lang::Swe, "sv"),
    (Lang::Fin, "fi"), (Lang::Tur, "tr"), (Lang::Nld, "nl"), (Lang::Hun, "hu"),
    (Lang::Ces, "cs"), (Lang::Ell, "el"), (Lang::Bul, "bg"), (Lang::Bel, "be"),
    (Lang::Mar, "mr"), (Lang::Kan, "kn"), (Lang::Ron, "ro"), (Lang::Slv, "sl"),
    (Lang::Hrv, "hr"), (Lang::Srp, "sr"), (Lang::Mkd, "mk"), (Lang::Lit, "lt"),
    (Lang::Lav, "lv"), (Lang::Est, "et"), (Lang::Tam, "ta"), (Lang::Vie, "vi"),
    (Lang::Urd, "ur"), (Lang::Tha, "th"), (Lang::Guj, "gu"), (Lang::Uzb, "uz"),
    (Lang::Pan, "pa"), (Lang::Aze, "az"), (Lang::Ind, "id"), (Lang::Tel, "te"),
    (Lang::Pes, "fa"), (Lang::Mal, "ml"), (Lang::Ori, "or"), (Lang::Mya, "my"),
    (Lang::Nep, "ne"), (Lang::Sin, "si"), (Lang::Khm, "km"), (Lang::Tuk, "tk"),
    (Lang::Aka, "ak"), (Lang::Zul, "zu"), (Lang::Sna, "sn"), (Lang::Afr, "af"),
    (Lang::Lat, "la"), (Lang::Slk, "sk"), (Lang::Cat, "ca"), (Lang::Tgl, "tl"),
    (Lang::Hye, "hy"), (Lang::Cym, "cy"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a standard-level request with the given parts.
    fn request(term: &str, context: Option<&str>, language: &str) -> DefinitionRequest {
        DefinitionRequest {
            term: term.to_string(),
            context: context.map(str::to_string),
            language: language.to_string(),
            level: ExplanationLevel::Standard,
        }
    }

    /// Same request at the "Plus simple" level.
    fn simpler_request(term: &str, context: Option<&str>, language: &str) -> DefinitionRequest {
        DefinitionRequest {
            level: ExplanationLevel::Simpler,
            ..request(term, context, language)
        }
    }

    // --- System prompt ---

    #[test]
    fn system_prompt_is_verbatim_with_language_filled() {
        assert_eq!(
            build_system_prompt("en"),
            "Tu expliques des termes comme à un enfant de cinq ans, en partant des principes de base. \
Réponds dans la langue en. Donne la définition du terme tel qu'utilisé dans ce contexte, \
en 1 à 3 phrases très simples et courtes qui disent ce que c'est, à quoi ça sert et pourquoi ça existe. \
Pas de jargon : si un mot compliqué est indispensable, explique-le tout de suite. \
Ajoute un exemple court du quotidien si utile. Pas de préambule."
        );
    }

    #[test]
    fn system_prompt_has_no_placeholder_left() {
        for language in ["fr", "en", "", "zzzz", "{lang}"] {
            assert!(!build_system_prompt(language).contains(LANGUAGE_PLACEHOLDER), "{language:?}");
        }
    }

    #[test]
    fn system_prompt_normalises_language_case_and_spaces() {
        assert!(build_system_prompt(" EN ").contains("dans la langue en."));
    }

    #[test]
    fn system_prompt_falls_back_to_french_for_invalid_codes() {
        for invalid in ["", "   ", "e", "engl", "e1", "fr-FR", "{lang}", "é", "en\n"] {
            let expected_valid = invalid.trim() == "en";
            let prompt = build_system_prompt(invalid);
            assert_eq!(prompt.contains("dans la langue fr."), !expected_valid, "{invalid:?}");
        }
    }

    // --- Explanation level ---

    #[test]
    fn standard_level_prompt_is_the_unchanged_system_prompt() {
        for language in ["fr", "en", "", "zzzz"] {
            assert_eq!(
                build_system_prompt_for_level(language, ExplanationLevel::Standard),
                build_system_prompt(language),
                "{language:?}"
            );
        }
        assert!(!build_system_prompt("fr").contains(SIMPLER_INSTRUCTION));
    }

    #[test]
    fn simpler_level_prompt_is_the_standard_prompt_plus_the_instruction() {
        assert_eq!(
            build_system_prompt_for_level("en", ExplanationLevel::Simpler),
            format!("{} {SIMPLER_INSTRUCTION}", build_system_prompt("en"))
        );
    }

    #[test]
    fn simpler_instruction_is_verbatim() {
        assert_eq!(
            SIMPLER_INSTRUCTION,
            "Cette fois, explique encore plus simplement : une ou deux phrases très courtes, \
avec les mots les plus courants possible, et un exemple concret de la vie de tous les jours. \
Aucun jargon, aucun mot technique."
        );
    }

    #[test]
    fn simpler_level_prompt_keeps_the_language_rule() {
        let prompt = build_system_prompt_for_level(" ES ", ExplanationLevel::Simpler);
        assert!(prompt.contains("Réponds dans la langue es."));
        assert!(!prompt.contains(LANGUAGE_PLACEHOLDER));
    }

    #[test]
    fn simpler_level_prompt_falls_back_to_french_for_invalid_codes() {
        for invalid in ["", "fr-FR", "{lang}", "engl"] {
            let prompt = build_system_prompt_for_level(invalid, ExplanationLevel::Simpler);
            assert!(prompt.contains("dans la langue fr."), "{invalid:?}");
            assert!(!prompt.contains(LANGUAGE_PLACEHOLDER), "{invalid:?}");
        }
    }

    #[test]
    fn simpler_instruction_appears_exactly_once_at_the_end() {
        let prompt = build_system_prompt_for_level("fr", ExplanationLevel::Simpler);
        assert_eq!(prompt.matches(SIMPLER_INSTRUCTION).count(), 1);
        assert!(prompt.ends_with(SIMPLER_INSTRUCTION));
    }

    // --- User message ---

    #[test]
    fn user_message_with_context() {
        assert_eq!(
            build_user_message("churn", Some("Notre churn a doublé.")),
            "Terme : churn\nContexte : Notre churn a doublé."
        );
    }

    #[test]
    fn user_message_without_context_asks_for_domain_neutral_meaning() {
        let message = build_user_message("churn", None);
        assert_eq!(message, format!("Terme : churn\n{NO_CONTEXT_INSTRUCTION}"));
        assert!(message.contains("sens le plus courant"));
        assert!(message.contains("sans supposer de domaine particulier"));
        assert!(!message.contains("affaires"));
        assert!(!message.contains("Contexte :"));
    }

    #[test]
    fn user_message_keeps_quotes_and_special_characters_verbatim() {
        let message = build_user_message("\"LTV/CAC\"", Some("Le ratio « LTV/CAC » = 3 & <ok> {x} 100 %"));
        assert_eq!(message, "Terme : \"LTV/CAC\"\nContexte : Le ratio « LTV/CAC » = 3 & <ok> {x} 100 %");
    }

    #[test]
    fn user_message_flattens_newlines_in_term() {
        assert_eq!(build_user_message("burn\n\trate", None).lines().next(), Some("Terme : burn rate"));
    }

    // --- Chat messages ---

    #[test]
    fn chat_messages_have_system_then_user() {
        let messages = build_chat_messages(&request("churn", Some("Le churn monte."), "fr"));
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, "system");
        assert_eq!(messages[0].content, build_system_prompt("fr"));
        assert_eq!(messages[1].role, "user");
        assert_eq!(messages[1].content, "Terme : churn\nContexte : Le churn monte.");
    }

    #[test]
    fn standard_chat_messages_carry_no_simpler_instruction() {
        let messages = build_chat_messages(&request("churn", Some("Le churn monte."), "fr"));
        assert!(!messages[0].content.contains(SIMPLER_INSTRUCTION));
    }

    #[test]
    fn simpler_chat_messages_change_only_the_system_prompt() {
        let standard = build_chat_messages(&request("churn", Some("Le churn monte."), "en"));
        let simpler = build_chat_messages(&simpler_request("churn", Some("Le churn monte."), "en"));
        assert_eq!(simpler.len(), 2);
        assert_eq!(simpler[0].role, "system");
        assert_eq!(
            simpler[0].content,
            build_system_prompt_for_level("en", ExplanationLevel::Simpler)
        );
        assert_eq!(simpler[1], standard[1]);
    }

    #[test]
    fn simpler_chat_messages_keep_the_no_context_variant() {
        let messages = build_chat_messages(&simpler_request("churn", None, "fr"));
        assert!(messages[0].content.ends_with(SIMPLER_INSTRUCTION));
        assert!(messages[1].content.contains(NO_CONTEXT_INSTRUCTION));
    }

    #[test]
    fn chat_messages_use_no_context_variant_for_blank_context() {
        for context in [None, Some(""), Some("  \n\t ")] {
            let messages = build_chat_messages(&request("churn", context, "fr"));
            assert!(messages[1].content.contains(NO_CONTEXT_INSTRUCTION), "{context:?}");
        }
    }

    #[test]
    fn chat_messages_never_carry_more_than_max_context_chars() {
        let long_context = format!("{} churn {}", "a".repeat(800), "b".repeat(800));
        let messages = build_chat_messages(&request("churn", Some(&long_context), "fr"));
        let sent_context = messages[1].content.split("Contexte : ").nth(1).unwrap_or_default();
        assert_eq!(sent_context.chars().count(), MAX_CONTEXT_CHARS);
        assert!(sent_context.contains("churn"));
    }

    #[test]
    fn chat_messages_serialize_as_openai_messages() {
        let message = ChatMessage { role: "user", content: "« x » \"y\"".to_string() };
        let json = serde_json::to_value(&message).expect("serializable");
        assert_eq!(json, serde_json::json!({"role": "user", "content": "« x » \"y\""}));
    }

    // --- Context guard ---

    #[test]
    fn usable_context_cleans_whitespace_and_controls() {
        let cleaned = usable_context(Some("  Le \n churn\u{0}\t monte.  "), "churn");
        assert_eq!(cleaned.as_deref(), Some("Le churn monte."));
    }

    #[test]
    fn usable_context_is_none_when_missing_or_blank() {
        assert_eq!(usable_context(None, "x"), None);
        assert_eq!(usable_context(Some(""), "x"), None);
        assert_eq!(usable_context(Some(" \r\n\t "), "x"), None);
        assert_eq!(usable_context(Some("\u{0}\u{7}"), "x"), None);
    }

    #[test]
    fn clamp_keeps_short_context_unchanged() {
        let context = "x".repeat(MAX_CONTEXT_CHARS);
        assert_eq!(clamp_context_around_term(&context, "x"), context);
    }

    #[test]
    fn clamp_centres_window_on_term() {
        let context = format!("{}TERM{}", "a".repeat(1000), "b".repeat(1000));
        let clamped = clamp_context_around_term(&context, "term");
        assert_eq!(clamped.chars().count(), MAX_CONTEXT_CHARS);
        let term_position = clamped.find("TERM").expect("term kept");
        let margin = (MAX_CONTEXT_CHARS - 4) / 2;
        assert_eq!(term_position, margin);
    }

    #[test]
    fn clamp_term_near_start_keeps_beginning() {
        let context = format!("TERM{}", "b".repeat(1000));
        assert!(clamp_context_around_term(&context, "TERM").starts_with("TERM"));
    }

    #[test]
    fn clamp_term_near_end_keeps_end() {
        let context = format!("{}TERM", "a".repeat(1000));
        let clamped = clamp_context_around_term(&context, "TERM");
        assert!(clamped.ends_with("TERM"));
        assert_eq!(clamped.chars().count(), MAX_CONTEXT_CHARS);
    }

    #[test]
    fn clamp_without_term_keeps_beginning() {
        let context = format!("start{}", "z".repeat(1000));
        let clamped = clamp_context_around_term(&context, "absent");
        assert!(clamped.starts_with("start"));
        assert_eq!(clamped.chars().count(), MAX_CONTEXT_CHARS);
    }

    #[test]
    fn clamp_with_empty_term_keeps_beginning() {
        let context = format!("start{}", "z".repeat(1000));
        assert!(clamp_context_around_term(&context, "").starts_with("start"));
    }

    #[test]
    fn clamp_counts_characters_not_bytes() {
        let context = "é".repeat(MAX_CONTEXT_CHARS);
        assert_eq!(clamp_context_around_term(&context, "x"), context);
        let longer = "日".repeat(MAX_CONTEXT_CHARS + 10);
        assert_eq!(clamp_context_around_term(&longer, "x").chars().count(), MAX_CONTEXT_CHARS);
    }

    #[test]
    fn clamp_matches_term_case_insensitively_with_accents() {
        let context = format!("{}ÉTÉ{}", "a".repeat(1000), "b".repeat(1000));
        assert!(clamp_context_around_term(&context, "été").contains("ÉTÉ"));
    }

    #[test]
    fn clamp_term_longer_than_window_starts_at_term() {
        let term = "t".repeat(MAX_CONTEXT_CHARS + 5);
        let context = format!("{}{}{}", "a".repeat(100), term, "b".repeat(100));
        let clamped = clamp_context_around_term(&context, &term);
        assert_eq!(clamped, "t".repeat(MAX_CONTEXT_CHARS));
    }

    // --- Language detection ---

    #[test]
    fn language_detected_from_french_context() {
        let context = "Le taux de désabonnement de nos clients a fortement augmenté ce trimestre, il faut agir vite.";
        assert_eq!(detect_answer_language(Some(context), "churn"), "fr");
    }

    #[test]
    fn language_detected_from_english_context() {
        let context = "Our customer churn rate increased sharply this quarter and we need to act quickly.";
        assert_eq!(detect_answer_language(Some(context), "churn"), "en");
    }

    #[test]
    fn language_detected_from_spanish_context() {
        let context = "La tasa de cancelación de nuestros clientes aumentó mucho este trimestre y debemos actuar.";
        assert_eq!(detect_answer_language(Some(context), "churn"), "es");
    }

    #[test]
    fn context_language_wins_over_term_language() {
        let context = "Notre churn a beaucoup augmenté depuis le lancement de la nouvelle offre tarifaire.";
        let english_term = "the monthly recurring revenue of the subscription business";
        assert_eq!(detect_answer_language(Some(context), english_term), "fr");
    }

    #[test]
    fn falls_back_to_term_when_context_missing() {
        let term = "the monthly recurring revenue of our subscription business keeps growing";
        assert_eq!(detect_answer_language(None, term), "en");
    }

    #[test]
    fn falls_back_to_term_when_context_too_short() {
        let term = "the monthly recurring revenue of our subscription business keeps growing";
        assert_eq!(detect_answer_language(Some("ok"), term), "en");
    }

    #[test]
    fn falls_back_to_french_when_everything_is_too_short() {
        assert_eq!(detect_answer_language(None, "KPI"), "fr");
        assert_eq!(detect_answer_language(Some("voir KPI"), "KPI"), "fr");
        assert_eq!(detect_answer_language(Some(""), ""), "fr");
    }

    #[test]
    fn falls_back_to_french_for_non_letter_text() {
        assert_eq!(detect_answer_language(Some("1234567890 !!! ??? 42 % 3,14"), "42"), "fr");
    }

    #[test]
    fn letter_threshold_ignores_digits_and_punctuation() {
        assert!(!has_enough_letters_for_detection("abc 123456789012345 !!!"));
        assert!(has_enough_letters_for_detection("abcdefghijklmno"));
        assert!(has_enough_letters_for_detection("日本語のテキストを検出するためのテスト"));
    }

    #[test]
    fn every_whatlang_language_has_an_iso_639_1_code() {
        for lang in Lang::all() {
            let code = iso_639_1_code(*lang);
            assert!(code.is_some_and(|c| c.len() == 2), "{lang:?}");
        }
    }

    #[test]
    fn iso_codes_are_unique() {
        let mut codes: Vec<&str> = ISO_639_1_CODES.iter().map(|(_, code)| *code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), ISO_639_1_CODES.len());
    }
}
