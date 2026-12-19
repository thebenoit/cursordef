//! Pure decisions of the lookup flow: which capture errors stay silent, and how a captured
//! selection becomes a `DefinitionRequest` plus the bubble's "sans contexte" flag.

use crate::ai::prompt::{detect_answer_language, usable_context};
use crate::domain::{
    BubbleShowPayload, CaptureError, CapturedSelection, DefinitionRequest, ExplanationLevel,
};

/// What the bubble needs to start streaming a definition.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedDefinition {
    pub request: DefinitionRequest,
    /// False shows the "sans contexte" marker.
    pub has_context: bool,
}

/// Errors after which nothing is shown (design: empty selection, password field, excluded app).
pub fn is_silent_capture_error(error: &CaptureError) -> bool {
    matches!(
        error,
        CaptureError::NothingSelected | CaptureError::PasswordField | CaptureError::ExcludedApp
    )
}

/// Builds the request; the context check uses the same rule as the prompt builder.
pub fn prepare_definition(selection: &CapturedSelection) -> PreparedDefinition {
    let cleaned_context = usable_context(selection.context.as_deref(), &selection.term);
    let language = detect_answer_language(cleaned_context.as_deref(), &selection.term);
    PreparedDefinition {
        request: DefinitionRequest {
            term: selection.term.clone(),
            // The client cleans and clamps the raw context itself.
            context: selection.context.clone(),
            language,
            // Every shortcut press starts at the regular level; only "Plus simple" changes it.
            level: ExplanationLevel::Standard,
        },
        has_context: cleaned_context.is_some(),
    }
}

/// `bubble://show` payload of a lookup whose definition is about to stream.
pub fn show_payload_for_definition(
    lookup_id: u64,
    prepared: &PreparedDefinition,
) -> BubbleShowPayload {
    BubbleShowPayload {
        lookup_id,
        term: prepared.request.term.clone(),
        has_context: prepared.has_context,
        capture_error: None,
    }
}

/// `bubble://show` payload of a lookup that stopped at capture with a visible error.
pub fn show_payload_for_capture_error(lookup_id: u64, error: CaptureError) -> BubbleShowPayload {
    BubbleShowPayload {
        lookup_id,
        term: String::new(),
        // No AI request: the "sans contexte" marker must not appear.
        has_context: true,
        capture_error: Some(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Selection with an optional context.
    fn selection(term: &str, context: Option<&str>) -> CapturedSelection {
        CapturedSelection {
            term: term.into(),
            context: context.map(str::to_string),
            source_app: "com.apple.mail".into(),
            anchor: None,
        }
    }

    #[test]
    fn silent_errors_are_the_three_from_the_design() {
        assert!(is_silent_capture_error(&CaptureError::NothingSelected));
        assert!(is_silent_capture_error(&CaptureError::PasswordField));
        assert!(is_silent_capture_error(&CaptureError::ExcludedApp));
    }

    #[test]
    fn other_capture_errors_are_shown() {
        assert!(!is_silent_capture_error(&CaptureError::Unreadable));
        assert!(!is_silent_capture_error(&CaptureError::SelectionTooLong));
        assert!(!is_silent_capture_error(&CaptureError::PermissionMissing(
            "accessibility".into()
        )));
    }

    #[test]
    fn context_present_sets_has_context() {
        let prepared = prepare_definition(&selection(
            "burn rate",
            Some("Notre burn rate a doublé depuis le dernier trimestre, il faut réagir vite."),
        ));
        assert!(prepared.has_context);
        assert_eq!(prepared.request.term, "burn rate");
        assert!(prepared.request.context.is_some());
    }

    #[test]
    fn missing_context_clears_has_context() {
        let prepared = prepare_definition(&selection("burn rate", None));
        assert!(!prepared.has_context);
    }

    #[test]
    fn blank_context_counts_as_no_context() {
        let prepared = prepare_definition(&selection("burn rate", Some("   \n\t ")));
        assert!(!prepared.has_context);
    }

    #[test]
    fn language_follows_the_context() {
        let prepared = prepare_definition(&selection(
            "runway",
            Some("We only have six months of runway left, so the board wants a plan by Friday."),
        ));
        assert_eq!(prepared.request.language, "en");
    }

    #[test]
    fn new_lookups_start_at_the_standard_level() {
        let with_context = prepare_definition(&selection("KPI", Some("Nos KPI baissent.")));
        let without_context = prepare_definition(&selection("KPI", None));
        assert_eq!(with_context.request.level, ExplanationLevel::Standard);
        assert_eq!(without_context.request.level, ExplanationLevel::Standard);
    }

    #[test]
    fn language_falls_back_to_french_without_signal() {
        let prepared = prepare_definition(&selection("KPI", None));
        assert_eq!(prepared.request.language, "fr");
    }

    #[test]
    fn definition_payload_carries_the_lookup_and_context_flag() {
        let prepared = prepare_definition(&selection("KPI", None));
        let payload = show_payload_for_definition(9, &prepared);
        assert_eq!(payload.lookup_id, 9);
        assert_eq!(payload.term, "KPI");
        assert!(!payload.has_context);
        assert_eq!(payload.capture_error, None);
    }

    #[test]
    fn capture_error_payload_has_no_term_and_no_context_marker() {
        let payload = show_payload_for_capture_error(3, CaptureError::Unreadable);
        assert_eq!(payload.lookup_id, 3);
        assert!(payload.term.is_empty());
        assert!(payload.has_context);
        assert_eq!(payload.capture_error, Some(CaptureError::Unreadable));
    }
}
