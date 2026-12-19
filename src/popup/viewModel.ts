// Derives what the bubble displays from its state. Pure module: no Tauri or DOM access,
// so every rendering decision can be unit-tested without a browser.

import { canCopy, canExplainSimpler, canRate, type BubbleState } from "./bubbleState";
import { ACTION_LABELS, type BubbleActionId } from "./errorPresentation";

/** French UI labels that are not error messages. */
export const UI_LABELS = {
  noContextBadge: "sans contexte",
  loading: "Recherche de la définition…",
  copy: "Copier",
  copied: "Copié",
  simpler: "Plus simple",
  rateUp: "Utile",
  rateDown: "Pas utile",
  close: "Fermer",
} as const;

/** One button rendered next to an error message. */
export interface ErrorActionButton {
  id: BubbleActionId;
  label: string;
}

/** Flat description of the bubble, consumed by the DOM renderer. */
export interface BubbleViewModel {
  visible: boolean;
  title: string;
  showNoContextBadge: boolean;
  showLoading: boolean;
  definitionText: string;
  errorMessage: string | null;
  errorActions: ErrorActionButton[];
  showRating: boolean;
  ratedUp: boolean;
  ratedDown: boolean;
  showCopy: boolean;
  copyLabel: string;
  /** "Plus simple" button under a finished definition. */
  showSimpler: boolean;
}

/** Builds the full view model for one state. */
export function deriveBubbleViewModel(state: BubbleState): BubbleViewModel {
  return {
    visible: state.phase !== "hidden",
    title: state.term,
    showNoContextBadge: shouldShowNoContextBadge(state),
    showLoading: state.phase === "loading",
    definitionText: state.text,
    errorMessage: state.error?.message ?? null,
    errorActions: buildErrorActionButtons(state),
    showRating: canRate(state),
    ratedUp: state.rating === "up",
    ratedDown: state.rating === "down",
    showCopy: canCopy(state),
    copyLabel: state.copied ? UI_LABELS.copied : UI_LABELS.copy,
    showSimpler: canExplainSimpler(state),
  };
}

/** The "sans contexte" marker only qualifies a definition the AI was asked for. */
export function shouldShowNoContextBadge(state: BubbleState): boolean {
  return state.phase !== "hidden" && !state.hasContext && !state.captureFailed;
}

/** Maps the current error's action ids to labelled buttons (none without an error). */
export function buildErrorActionButtons(state: BubbleState): ErrorActionButton[] {
  if (state.error === null) return [];
  return state.error.actions.map((id) => ({ id, label: ACTION_LABELS[id] }));
}

/** Reads an action id back from a clicked button's attribute; null for anything unknown. */
export function parseBubbleActionId(raw: string | null | undefined): BubbleActionId | null {
  if (raw == null) return null;
  return Object.prototype.hasOwnProperty.call(ACTION_LABELS, raw) ? (raw as BubbleActionId) : null;
}

/** Stable key of a button list, used to skip rebuilding identical buttons. */
export function errorActionsKey(actions: ErrorActionButton[]): string {
  return actions.map((action) => action.id).join("|");
}
