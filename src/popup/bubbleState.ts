// Bubble state machine: one pure reducer driven by Rust events and user clicks.
//
//   hidden --show--> loading --chunk--> streaming --done--> done
//      ^               |                   |
//      |               +------failed-------+--> error --retry--> loading
//      |                                        done --simpler--> loading (once per lookup)
//      +------------------- hide (from any phase) ------------------+

import type { BubbleShowPayload, DefinitionEvent, Rating } from "./contract";
import { presentAiError, presentCaptureError, type ErrorPresentation } from "./errorPresentation";

export type BubblePhase = "hidden" | "loading" | "streaming" | "done" | "error";

/** Visible error (hidden errors never reach the state: they hide the bubble). */
export type VisibleError = Extract<ErrorPresentation, { visibility: "show" }>;

export interface BubbleState {
  phase: BubblePhase;
  /** Id of the current lookup, echoed to rate_definition / retry_lookup. */
  lookupId: number | null;
  term: string;
  hasContext: boolean;
  /** Definition text received so far (kept when the stream fails). */
  text: string;
  error: VisibleError | null;
  /** True when the lookup stopped at capture (no AI request: no retry, no "sans contexte"). */
  captureFailed: boolean;
  rating: Rating;
  /** True once "Plus simple" was requested for this lookup (Rust keeps that level on retry). */
  simplified: boolean;
}

export type BubbleAction =
  | { type: "show"; payload: BubbleShowPayload }
  | { type: "definition"; lookupId: number; event: DefinitionEvent }
  | { type: "hide" }
  | { type: "retry_requested" }
  | { type: "retry_failed" }
  | { type: "simpler_requested" }
  | { type: "simpler_failed" }
  | { type: "rated"; rating: Rating };

export const INITIAL_BUBBLE_STATE: BubbleState = {
  phase: "hidden",
  lookupId: null,
  term: "",
  hasContext: true,
  text: "",
  error: null,
  captureFailed: false,
  rating: "none",
  simplified: false,
};

/** Applies one action and returns the next state (never mutates the input). */
export function reduceBubbleState(state: BubbleState, action: BubbleAction): BubbleState {
  switch (action.type) {
    case "show":
      return applyShow(action.payload);
    case "definition":
      return isForCurrentLookup(state, action.lookupId) ? applyDefinitionEvent(state, action.event) : state;
    case "hide":
      return INITIAL_BUBBLE_STATE;
    case "retry_requested":
      return applyRetryRequested(state);
    case "retry_failed":
      return applyFailure(state, presentAiError("Unknown"));
    case "simpler_requested":
      return applySimplerRequested(state);
    case "simpler_failed":
      return applySimplerFailed(state);
    case "rated":
      return canRate(state) ? { ...state, rating: action.rating } : state;
  }
}

/** A new lookup replaces whatever was displayed. */
function applyShow(payload: BubbleShowPayload): BubbleState {
  const fresh: BubbleState = {
    ...INITIAL_BUBBLE_STATE,
    lookupId: payload.lookup_id,
    term: payload.term.trim(),
    hasContext: payload.has_context,
  };
  if (payload.capture_error === null) {
    return { ...fresh, phase: "loading" };
  }
  // Capture failed: show the error, or hide silently (nothing selected, password, excluded app).
  const presentation = presentCaptureError(payload.capture_error);
  return presentation.visibility === "hide"
    ? { ...fresh, phase: "hidden", captureFailed: true }
    : { ...fresh, phase: "error", error: presentation, captureFailed: true };
}

/** True when an event belongs to the lookup on screen (events of a replaced lookup are dropped). */
export function isForCurrentLookup(state: BubbleState, lookupId: number): boolean {
  return state.lookupId !== null && state.lookupId === lookupId;
}

/** True while a definition is expected (stale events from a cancelled lookup are ignored). */
export function isAwaitingDefinition(state: BubbleState): boolean {
  return state.phase === "loading" || state.phase === "streaming";
}

/** Routes a streamed event, ignoring it when no definition is expected. */
function applyDefinitionEvent(state: BubbleState, event: DefinitionEvent): BubbleState {
  if (!isAwaitingDefinition(state)) return state;
  switch (event.kind) {
    case "chunk":
      return applyChunk(state, event.data);
    case "done":
      return applyDone(state);
    case "failed":
      return applyFailure(state, presentAiError(event.data));
  }
}

/** Appends a piece of text; an empty piece changes nothing (stays "loading" if first). */
function applyChunk(state: BubbleState, chunk: string): BubbleState {
  if (chunk.length === 0) return state;
  return { ...state, phase: "streaming", text: state.text + chunk };
}

/** Ends the stream; a blank answer is reported as "Réponse vide". */
function applyDone(state: BubbleState): BubbleState {
  if (state.text.trim().length === 0) {
    return applyFailure(state, presentAiError("EmptyResponse"));
  }
  return { ...state, phase: "done" };
}

/** Shows an error while keeping any text already received. */
function applyFailure(state: BubbleState, presentation: ErrorPresentation): BubbleState {
  // AI errors are always visible; a "hide" presentation here would be a mapping bug.
  if (presentation.visibility === "hide") return { ...state, phase: "hidden" };
  return { ...state, phase: "error", error: presentation };
}

/** Restarts the current lookup from a clean loading state. */
function applyRetryRequested(state: BubbleState): BubbleState {
  if (!canRetry(state)) return state;
  return restartedLoadingState(state);
}

/** "Plus simple": clears the definition and waits for the simpler one, at most once per lookup. */
function applySimplerRequested(state: BubbleState): BubbleState {
  if (!canExplainSimpler(state)) return state;
  return { ...restartedLoadingState(state), simplified: true };
}

/** The command was refused: Rust kept the standard level, so the button may come back after a retry. */
function applySimplerFailed(state: BubbleState): BubbleState {
  // Only a pending "Plus simple" can fail; anything else is a stale answer.
  if (!state.simplified || state.phase !== "loading") return state;
  return applyFailure({ ...state, simplified: false }, presentAiError("Unknown"));
}

/** Same lookup, fresh attempt: no text, error or rating left over. */
function restartedLoadingState(state: BubbleState): BubbleState {
  return { ...state, phase: "loading", text: "", error: null, rating: "none" };
}

/** Retry applies only to a finished AI lookup (a capture failure has nothing to resend). */
export function canRetry(state: BubbleState): boolean {
  if (state.lookupId === null || state.captureFailed) return false;
  return state.phase === "done" || state.phase === "error";
}

/**
 * "Plus simple" is offered only under a complete, non-empty AI definition (not while loading,
 * streaming or on errors), and only once: a second press could not be simpler than the first.
 */
export function canExplainSimpler(state: BubbleState): boolean {
  if (state.lookupId === null || state.captureFailed || state.simplified) return false;
  return state.phase === "done" && state.text.trim().length > 0;
}

/** Ratings make sense only for a finished (or interrupted) non-empty definition. */
export function canRate(state: BubbleState): boolean {
  const finished = state.phase === "done" || state.phase === "error";
  return finished && state.lookupId !== null && state.text.trim().length > 0;
}

/** A thumb the user can click (no toggle-off: rating closes the bubble). */
export type ThumbRating = Exclude<Rating, "none">;

/** Rating to send to rate_definition for one lookup. */
export interface RatingSubmission {
  lookupId: number;
  rating: ThumbRating;
}

/**
 * Decides whether a 👍/👎 click sends a rating; null when the click must be ignored.
 * `submittedLookupId` is the lookup already rated (one rating per lookup, the bubble closes after).
 */
export function planRatingSubmission(
  state: BubbleState,
  clicked: ThumbRating,
  submittedLookupId: number | null,
): RatingSubmission | null {
  // Nothing to rate: no finished, non-empty definition on screen.
  if (!canRate(state) || state.lookupId === null) return null;
  // Double click: this lookup's rating is already sent and the bubble is closing.
  if (submittedLookupId === state.lookupId) return null;
  return { lookupId: state.lookupId, rating: clicked };
}

/** After rating (success or failure), close only if the rated lookup is still on screen. */
export function shouldCloseAfterRating(state: BubbleState, ratedLookupId: number): boolean {
  // A new lookup arrived meanwhile, or Rust already hid the bubble: leave it alone.
  return state.phase !== "hidden" && isForCurrentLookup(state, ratedLookupId);
}
