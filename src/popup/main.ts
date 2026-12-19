// Bubble entry point: wires Rust events and mouse clicks to the pure reducer, then repaints.
// Mouse-only by design: the bubble window never receives keyboard focus.

import { listen } from "@tauri-apps/api/event";
import {
  INITIAL_BUBBLE_STATE,
  canExplainSimpler,
  canRetry,
  isForCurrentLookup,
  planRatingSubmission,
  reduceBubbleState,
  shouldCloseAfterRating,
  type BubbleAction,
  type BubbleState,
  type RatingSubmission,
  type ThumbRating,
} from "./bubbleState";
import * as commands from "./commands";
import {
  EVENT_BUBBLE_HIDE,
  EVENT_BUBBLE_SHOW,
  EVENT_DEFINITION,
  parseBubbleShowPayload,
  parseDefinitionEventPayload,
} from "./contract";
import type { BubbleActionId } from "./errorPresentation";
import { ERROR_ACTION_ATTRIBUTE, queryBubbleElements, renderBubble, type BubbleElements } from "./view";
import { deriveBubbleViewModel, parseBubbleActionId } from "./viewModel";

/** Mutable shell around the pure state: current state and DOM handles. */
let state: BubbleState = INITIAL_BUBBLE_STATE;
let elements: BubbleElements | null = null;

/** Applies an action, repaints, and returns the new state. */
function dispatch(action: BubbleAction): BubbleState {
  state = reduceBubbleState(state, action);
  if (elements !== null) renderBubble(elements, deriveBubbleViewModel(state));
  return state;
}

/** Logs a failed command; the bubble must never crash on an IPC error. */
function logCommandFailure(command: string, error: unknown): void {
  console.error(`[bubble] ${command} failed:`, error);
}

// --- Rust -> bubble events ---

/** New lookup: reset the bubble; close the window when the error is silent. */
function handleShowEvent(raw: unknown): void {
  const payload = parseBubbleShowPayload(raw);
  if (payload === null) {
    console.warn("[bubble] ignored malformed bubble://show payload:", raw);
    return;
  }
  const next = dispatch({ type: "show", payload });
  // Nothing selected / password field / excluded app: hide without a message.
  if (next.phase === "hidden") closeBubbleWindow();
}

/** Streamed definition step (chunk, done, failed); the reducer drops other lookups' steps. */
function handleDefinitionEvent(raw: unknown): void {
  const payload = parseDefinitionEventPayload(raw);
  if (payload === null) {
    console.warn("[bubble] ignored malformed definition://event payload:", raw);
    return;
  }
  dispatch({ type: "definition", lookupId: payload.lookup_id, event: payload.event });
}

/** Rust hid the window: drop the state so a stale answer never flashes on the next show. */
function handleHideEvent(): void {
  dispatch({ type: "hide" });
}

/** Subscribes to the three bubble events (any target: works with emit and emit_to). */
async function listenToRustEvents(): Promise<void> {
  await listen<unknown>(EVENT_BUBBLE_SHOW, (event) => handleShowEvent(event.payload));
  await listen<unknown>(EVENT_DEFINITION, (event) => handleDefinitionEvent(event.payload));
  await listen<unknown>(EVENT_BUBBLE_HIDE, () => handleHideEvent());
}

// --- User actions ---

/** Lookup whose rating was already sent; blocks a double click from rating/closing twice. */
let submittedRatingLookupId: number | null = null;

/** 👍/👎: records the clicked rating, then closes the bubble (even if recording failed). */
async function rateCurrentDefinition(clicked: ThumbRating): Promise<void> {
  const submission = planRatingSubmission(state, clicked, submittedRatingLookupId);
  if (submission === null) return;
  submittedRatingLookupId = submission.lookupId;
  // Rating first: close_bubble writes the usage log line that includes it.
  await recordRating(submission);
  // Never close a newer lookup that replaced this one while awaiting.
  if (shouldCloseAfterRating(state, submission.lookupId)) closeBubbleWindow();
}

/** Sends the rating to Rust; a failure is only logged since the user still wants to dismiss. */
async function recordRating({ lookupId, rating }: RatingSubmission): Promise<void> {
  try {
    await commands.rateDefinition(lookupId, rating);
    // Ignore the answer if another lookup replaced this one meanwhile.
    if (isForCurrentLookup(state, lookupId)) dispatch({ type: "rated", rating });
  } catch (error) {
    logCommandFailure("rate_definition", error);
  }
}

/** Réessayer / Régénérer: switch to loading, then ask Rust to rerun the lookup. */
async function retryCurrentLookup(): Promise<void> {
  if (!canRetry(state) || state.lookupId === null) return;
  const lookupId = state.lookupId;
  dispatch({ type: "retry_requested" });
  try {
    await commands.retryLookup(lookupId);
  } catch (error) {
    logCommandFailure("retry_lookup", error);
    // Only report the failure if the bubble still waits for this lookup.
    if (state.lookupId === lookupId) dispatch({ type: "retry_failed" });
  }
}

/** Plus simple: switch to loading, then ask Rust to re-explain the lookup in simpler terms. */
async function explainCurrentDefinitionSimpler(): Promise<void> {
  if (!canExplainSimpler(state) || state.lookupId === null) return;
  const lookupId = state.lookupId;
  dispatch({ type: "simpler_requested" });
  try {
    await commands.explainSimpler(lookupId);
  } catch (error) {
    logCommandFailure("explain_simpler", error);
    // Same rule as a failed retry: only the lookup still on screen shows the error.
    if (state.lookupId === lookupId) dispatch({ type: "simpler_failed" });
  }
}

/** Ouvrir les réglages: opens onboarding and closes the bubble that would hide it. */
async function openSettings(): Promise<void> {
  try {
    await commands.openOnboarding();
    closeBubbleWindow();
  } catch (error) {
    logCommandFailure("open_onboarding", error);
  }
}

/** Asks Rust to hide the window; Rust answers with bubble://hide which resets the state. */
function closeBubbleWindow(): void {
  commands.closeBubble().catch((error) => logCommandFailure("close_bubble", error));
}

/** Runs the button attached to an error message. */
function runErrorAction(action: BubbleActionId): void {
  switch (action) {
    case "retry":
    case "regenerate":
      void retryCurrentLookup();
      return;
    case "open_settings":
      void openSettings();
      return;
  }
}

// --- Wiring ---

/** Finds which error button was clicked inside the actions container. */
function handleErrorActionsClick(event: MouseEvent): void {
  const target = event.target instanceof Element ? event.target : null;
  const button = target?.closest(`[${ERROR_ACTION_ATTRIBUTE}]`);
  const action = parseBubbleActionId(button?.getAttribute(ERROR_ACTION_ATTRIBUTE));
  if (action !== null) runErrorAction(action);
}

/** Keeps clicks from moving focus into the bubble (mouse-only, never steal the keyboard). */
function preventFocusOnMouseDown(root: HTMLElement): void {
  root.addEventListener("mousedown", (event) => {
    if (event.target instanceof HTMLButtonElement) event.preventDefault();
  });
}

/** Attaches every click handler to the static markup. */
function bindUserControls(view: BubbleElements): void {
  preventFocusOnMouseDown(view.root);
  view.closeButton.addEventListener("click", () => closeBubbleWindow());
  view.simpler.addEventListener("click", () => void explainCurrentDefinitionSimpler());
  view.rateUp.addEventListener("click", () => void rateCurrentDefinition("up"));
  view.rateDown.addEventListener("click", () => void rateCurrentDefinition("down"));
  view.errorActions.addEventListener("click", handleErrorActionsClick);
}

/** Boots the bubble once the DOM is parsed. */
async function startBubble(): Promise<void> {
  elements = queryBubbleElements(document);
  if (elements === null) {
    console.error("[bubble] markup incomplete: index.html is missing bubble elements");
    return;
  }
  bindUserControls(elements);
  renderBubble(elements, deriveBubbleViewModel(state));
  await listenToRustEvents();
}

startBubble().catch((error) => console.error("[bubble] failed to start:", error));
