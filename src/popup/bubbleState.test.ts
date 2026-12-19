import { describe, expect, it } from "vitest";
import {
  INITIAL_BUBBLE_STATE,
  canExplainSimpler,
  canRate,
  canRetry,
  isAwaitingDefinition,
  isForCurrentLookup,
  planRatingSubmission,
  reduceBubbleState,
  shouldCloseAfterRating,
  type BubbleAction,
  type BubbleState,
  type ThumbRating,
} from "./bubbleState";
import type { BubbleShowPayload, CaptureErrorCode, DefinitionEvent } from "./contract";

const LOOKUP_ID = 5;

/** A show action for LOOKUP_ID, overridable field by field. */
function showAction(overrides: Partial<BubbleShowPayload> = {}): BubbleAction {
  return {
    type: "show",
    payload: { lookup_id: LOOKUP_ID, term: "ontologie", has_context: true, capture_error: null, ...overrides },
  };
}

/** A definition action, tagged with LOOKUP_ID unless told otherwise. */
function definitionAction(event: DefinitionEvent, lookupId = LOOKUP_ID): BubbleAction {
  return { type: "definition", lookupId, event };
}

/** Shorthand for a chunk action. */
function chunk(data: string, lookupId = LOOKUP_ID): BubbleAction {
  return definitionAction({ kind: "chunk", data }, lookupId);
}

const DONE: BubbleAction = definitionAction({ kind: "done" });

/** Runs a list of actions from the initial state. */
function reduceAll(actions: BubbleAction[], from: BubbleState = INITIAL_BUBBLE_STATE): BubbleState {
  return actions.reduce(reduceBubbleState, from);
}

/** State of a lookup whose stream finished with "Une définition.". */
function doneState(): BubbleState {
  return reduceAll([showAction(), chunk("Une définition."), DONE]);
}

/** State of a lookup that stopped at capture with the given error. */
function captureFailedState(error: CaptureErrorCode): BubbleState {
  return reduceAll([showAction({ capture_error: error })]);
}

describe("show", () => {
  // A clean show starts loading with the trimmed term.
  it("starts loading with a trimmed term", () => {
    const state = reduceAll([showAction({ term: "  ontologie \n" })]);
    expect(state).toEqual({
      ...INITIAL_BUBBLE_STATE,
      phase: "loading",
      lookupId: LOOKUP_ID,
      term: "ontologie",
      hasContext: true,
    });
  });

  // has_context false is kept for the badge.
  it("keeps has_context false", () => {
    expect(reduceAll([showAction({ has_context: false })]).hasContext).toBe(false);
  });

  // A new show replaces a lookup in progress, dropping its text and rating.
  it("replaces the previous lookup", () => {
    const previous = { ...doneState(), rating: "up" as const };
    const state = reduceBubbleState(previous, showAction({ lookup_id: 6, term: "autre" }));
    expect(state).toMatchObject({ phase: "loading", lookupId: 6, term: "autre", text: "", rating: "none" });
  });

  // Silent capture errors keep the bubble hidden but remember the failure.
  it.each<CaptureErrorCode>(["NothingSelected", "PasswordField", "ExcludedApp"])("stays hidden for %s", (error) => {
    expect(captureFailedState(error)).toMatchObject({
      phase: "hidden",
      captureFailed: true,
      error: null,
      lookupId: LOOKUP_ID,
    });
  });

  // Visible capture errors show the error without any AI request.
  it("shows a visible capture error", () => {
    expect(captureFailedState("SelectionTooLong")).toMatchObject({
      phase: "error",
      captureFailed: true,
      error: { visibility: "show", message: "Sélection trop longue", actions: [] },
    });
  });

  // A permission error offers to open the settings.
  it("shows a permission capture error with open_settings", () => {
    const state = captureFailedState({ PermissionMissing: "accessibility" });
    expect(state.error?.actions).toEqual(["open_settings"]);
  });
});

describe("definition stream", () => {
  // loading → streaming → done, accumulating chunks.
  it("goes loading → streaming → done", () => {
    const loading = reduceAll([showAction()]);
    const streaming = reduceBubbleState(loading, chunk("Une "));
    const streamingMore = reduceBubbleState(streaming, chunk("définition."));
    const done = reduceBubbleState(streamingMore, DONE);
    expect(loading.phase).toBe("loading");
    expect(streaming).toMatchObject({ phase: "streaming", text: "Une " });
    expect(streamingMore.text).toBe("Une définition.");
    expect(done).toMatchObject({ phase: "done", text: "Une définition.", error: null });
  });

  // An empty first chunk changes nothing: still loading.
  it("ignores an empty chunk", () => {
    const loading = reduceAll([showAction()]);
    expect(reduceBubbleState(loading, chunk(""))).toBe(loading);
  });

  // Whitespace chunks are kept verbatim (they may separate words).
  it("keeps whitespace chunks", () => {
    expect(reduceAll([showAction(), chunk("a"), chunk(" "), chunk("b")]).text).toBe("a b");
  });

  // done without any text is reported as an empty answer.
  it("reports done without text as Réponse vide", () => {
    const state = reduceAll([showAction(), DONE]);
    expect(state).toMatchObject({ phase: "error", error: { message: "Réponse vide", actions: ["regenerate"] } });
  });

  // done with whitespace-only text is also an empty answer.
  it("reports whitespace-only text as Réponse vide", () => {
    const state = reduceAll([showAction(), chunk(" \n\t "), DONE]);
    expect(state).toMatchObject({ phase: "error", error: { message: "Réponse vide" } });
  });

  // A failure mid-stream keeps the partial text.
  it("keeps the text on a mid-stream failure", () => {
    const state = reduceAll([showAction(), chunk("Début"), definitionAction({ kind: "failed", data: "StreamInterrupted" })]);
    expect(state).toMatchObject({
      phase: "error",
      text: "Début",
      error: { message: "Flux interrompu", actions: ["retry"] },
    });
  });

  // A failure before any chunk shows the error with no text.
  it("fails from loading", () => {
    const state = reduceAll([showAction(), definitionAction({ kind: "failed", data: "MissingKey" })]);
    expect(state).toMatchObject({ phase: "error", text: "", error: { message: "Ajoute ta clé IA" } });
  });

  // Nothing is applied once the stream is done.
  it.each<DefinitionEvent>([{ kind: "chunk", data: "x" }, { kind: "done" }, { kind: "failed", data: "Offline" }])(
    "ignores %j after done",
    (event) => {
      const done = doneState();
      expect(reduceBubbleState(done, definitionAction(event))).toBe(done);
    },
  );

  // Nothing is applied once an error is shown.
  it("ignores chunks after an error", () => {
    const failed = reduceAll([showAction(), definitionAction({ kind: "failed", data: "Offline" })]);
    expect(reduceBubbleState(failed, chunk("tard"))).toBe(failed);
  });

  // Nothing is applied while hidden (initial state, lookupId null).
  it("ignores events while lookupId is null", () => {
    expect(reduceBubbleState(INITIAL_BUBBLE_STATE, chunk("x"))).toBe(INITIAL_BUBBLE_STATE);
    expect(reduceBubbleState(INITIAL_BUBBLE_STATE, DONE)).toBe(INITIAL_BUBBLE_STATE);
  });

  // Nothing is applied while hidden after a silent capture failure, even for the same id.
  it("ignores events while hidden after a silent capture failure", () => {
    const hidden = captureFailedState("NothingSelected");
    expect(reduceBubbleState(hidden, chunk("x"))).toBe(hidden);
  });

  // Events of a replaced lookup are dropped.
  it("ignores a stale lookup id", () => {
    const loading = reduceAll([showAction()]);
    expect(reduceBubbleState(loading, chunk("vieux", LOOKUP_ID - 1))).toBe(loading);
    expect(reduceBubbleState(loading, chunk("futur", LOOKUP_ID + 1))).toBe(loading);
  });

  // The reducer never mutates its input.
  it("does not mutate the previous state", () => {
    const loading = Object.freeze(reduceAll([showAction()]));
    const snapshot = { ...loading };
    reduceBubbleState(loading, chunk("x"));
    expect(loading).toEqual(snapshot);
  });
});

describe("hide", () => {
  // hide resets everything, from any phase.
  it.each<[string, () => BubbleState]>([
    ["loading", () => reduceAll([showAction()])],
    ["streaming", () => reduceAll([showAction(), chunk("x")])],
    ["done", doneState],
    ["error", () => captureFailedState("Unreadable")],
    ["hidden", () => INITIAL_BUBBLE_STATE],
  ])("resets from %s", (_phase, build) => {
    expect(reduceBubbleState(build(), { type: "hide" })).toEqual(INITIAL_BUBBLE_STATE);
  });

  // After hide, late events of the old lookup are ignored.
  it("drops late events after hide", () => {
    const hidden = reduceAll([showAction(), chunk("x"), { type: "hide" }]);
    expect(reduceBubbleState(hidden, chunk("tard"))).toEqual(INITIAL_BUBBLE_STATE);
  });
});

describe("retry", () => {
  const RETRY: BubbleAction = { type: "retry_requested" };

  // Retry from done resets the text and feedback but keeps the lookup.
  it("resets a done lookup to loading", () => {
    const done = { ...doneState(), rating: "down" as const };
    expect(reduceBubbleState(done, RETRY)).toEqual({ ...done, phase: "loading", text: "", error: null, rating: "none" });
  });

  // Retry from an AI error clears the error.
  it("resets an AI error to loading", () => {
    const failed = reduceAll([showAction(), chunk("x"), definitionAction({ kind: "failed", data: "Timeout" })]);
    expect(reduceBubbleState(failed, RETRY)).toMatchObject({ phase: "loading", text: "", error: null, lookupId: LOOKUP_ID });
  });

  // After retry, chunks with the same lookup id are applied again.
  it("applies same-id chunks after retry", () => {
    const state = reduceAll([RETRY, chunk("Nouvelle"), DONE], doneState());
    expect(state).toMatchObject({ phase: "done", text: "Nouvelle" });
  });

  // Retry is refused while a definition is still expected.
  it.each<[string, () => BubbleState]>([
    ["loading", () => reduceAll([showAction()])],
    ["streaming", () => reduceAll([showAction(), chunk("x")])],
    ["hidden", () => INITIAL_BUBBLE_STATE],
  ])("is refused while %s", (_phase, build) => {
    const state = build();
    expect(reduceBubbleState(state, RETRY)).toBe(state);
  });

  // Retry is refused after a capture failure, visible or silent.
  it.each<CaptureErrorCode>(["SelectionTooLong", "Unreadable", "NothingSelected", { PermissionMissing: "accessibility" }])(
    "is refused after the capture error %j",
    (error) => {
      const state = captureFailedState(error);
      expect(reduceBubbleState(state, RETRY)).toBe(state);
    },
  );

  // A failed retry command shows the unexpected error, keeping the lookup.
  it("shows Erreur inattendue when the retry command fails", () => {
    const state = reduceAll([RETRY, { type: "retry_failed" }], doneState());
    expect(state).toMatchObject({ phase: "error", lookupId: LOOKUP_ID, error: { message: "Erreur inattendue", actions: ["retry"] } });
  });
});

describe("simpler", () => {
  const SIMPLER: BubbleAction = { type: "simpler_requested" };
  const SIMPLER_FAILED: BubbleAction = { type: "simpler_failed" };
  const RETRY: BubbleAction = { type: "retry_requested" };

  /** State after "Plus simple" was requested on a finished definition. */
  function simplerLoadingState(): BubbleState {
    return reduceBubbleState(doneState(), SIMPLER);
  }

  // From done: same lookup, clean loading state, flagged as simplified.
  it("resets a done lookup to loading and marks it simplified", () => {
    const done = { ...doneState(), rating: "up" as const };
    expect(reduceBubbleState(done, SIMPLER)).toEqual({
      ...done,
      phase: "loading",
      text: "",
      error: null,
      rating: "none",
      simplified: true,
    });
  });

  // The simpler answer replaces the old text in the same bubble.
  it("replaces the text with the simpler stream of the same lookup", () => {
    const state = reduceAll([chunk("Plus "), chunk("simple."), DONE], simplerLoadingState());
    expect(state).toMatchObject({ phase: "done", text: "Plus simple.", lookupId: LOOKUP_ID, simplified: true });
  });

  // Events of another lookup do not leak into the simpler answer.
  it("ignores chunks of another lookup while simplifying", () => {
    const loading = simplerLoadingState();
    expect(reduceBubbleState(loading, chunk("autre", LOOKUP_ID + 1))).toBe(loading);
  });

  // Offered once per lookup: a second request is a no-op.
  it("is refused once the lookup was simplified", () => {
    const simplified = reduceAll([chunk("Plus simple."), DONE], simplerLoadingState());
    expect(canExplainSimpler(simplified)).toBe(false);
    expect(reduceBubbleState(simplified, SIMPLER)).toBe(simplified);
  });

  // Refused while a definition is expected, on errors, and when hidden.
  it.each<[string, () => BubbleState]>([
    ["loading", () => reduceAll([showAction()])],
    ["streaming", () => reduceAll([showAction(), chunk("x")])],
    ["AI error with text", () => reduceAll([showAction(), chunk("x"), definitionAction({ kind: "failed", data: "Timeout" })])],
    ["empty answer", () => reduceAll([showAction(), DONE])],
    ["hidden", () => INITIAL_BUBBLE_STATE],
  ])("is refused while %s", (_label, build) => {
    const state = build();
    expect(reduceBubbleState(state, SIMPLER)).toBe(state);
  });

  // Refused after any capture failure, visible or silent.
  it.each<CaptureErrorCode>(["SelectionTooLong", "Unreadable", "NothingSelected", { PermissionMissing: "accessibility" }])(
    "is refused after the capture error %j",
    (error) => {
      const state = captureFailedState(error);
      expect(reduceBubbleState(state, SIMPLER)).toBe(state);
    },
  );

  // Defensive: a "done" state without visible text (never produced by the reducer) is refused.
  it("is refused for a done state with blank text", () => {
    const blankDone: BubbleState = { ...doneState(), text: "  \n" };
    expect(canExplainSimpler(blankDone)).toBe(false);
  });

  // A refused command shows the same error as a failed retry and gives the button back.
  it("shows Erreur inattendue and clears simplified when the command fails", () => {
    const state = reduceBubbleState(simplerLoadingState(), SIMPLER_FAILED);
    expect(state).toMatchObject({
      phase: "error",
      lookupId: LOOKUP_ID,
      simplified: false,
      error: { message: "Erreur inattendue", actions: ["retry"] },
    });
    const retriedThenDone = reduceAll([RETRY, chunk("Encore."), DONE], state);
    expect(canExplainSimpler(retriedThenDone)).toBe(true);
  });

  // A stale failure (no pending "Plus simple") changes nothing.
  it.each<[string, () => BubbleState]>([
    ["done without simpler", () => doneState()],
    ["simpler already streaming", () => reduceBubbleState(simplerLoadingState(), chunk("x"))],
    ["simpler already done", () => reduceAll([chunk("x"), DONE], simplerLoadingState())],
    ["hidden", () => INITIAL_BUBBLE_STATE],
  ])("ignores simpler_failed when %s", (_label, build) => {
    const state = build();
    expect(reduceBubbleState(state, SIMPLER_FAILED)).toBe(state);
  });

  // An AI failure of the simpler stream keeps the flag: "Réessayer" retries the simpler level.
  it("keeps simplified through an AI failure and its retry", () => {
    const failed = reduceAll([chunk("x"), definitionAction({ kind: "failed", data: "StreamInterrupted" })], simplerLoadingState());
    expect(failed).toMatchObject({ phase: "error", simplified: true });
    const retried = reduceAll([RETRY, chunk("Encore."), DONE], failed);
    expect(retried).toMatchObject({ phase: "done", simplified: true });
    expect(canExplainSimpler(retried)).toBe(false);
  });

  // A new lookup or a hide starts over at the standard level.
  it("resets simplified on show and hide", () => {
    const simplified = simplerLoadingState();
    expect(reduceBubbleState(simplified, showAction({ lookup_id: LOOKUP_ID + 1 })).simplified).toBe(false);
    expect(reduceBubbleState(simplified, { type: "hide" }).simplified).toBe(false);
  });

  // Rating and retry follow the simpler answer like any other.
  it("allows rating and retrying the simpler answer", () => {
    const simplified = reduceAll([chunk("Simple."), DONE], simplerLoadingState());
    expect([canRate(simplified), canRetry(simplified)]).toEqual([true, true]);
  });
});

describe("rating", () => {
  // A finished definition can be rated.
  it("rates a done definition", () => {
    expect(reduceBubbleState(doneState(), { type: "rated", rating: "up" }).rating).toBe("up");
  });

  // Rating "none" clears a previous rating.
  it("clears the rating back to none", () => {
    const rated = reduceBubbleState(doneState(), { type: "rated", rating: "down" });
    expect(reduceBubbleState(rated, { type: "rated", rating: "none" }).rating).toBe("none");
  });

  // An interrupted definition with text can still be rated.
  it("rates an interrupted definition with text", () => {
    const failed = reduceAll([showAction(), chunk("x"), definitionAction({ kind: "failed", data: "StreamInterrupted" })]);
    expect(reduceBubbleState(failed, { type: "rated", rating: "up" }).rating).toBe("up");
  });

  // Rating is refused while loading, streaming, without text, or hidden.
  it.each<[string, () => BubbleState]>([
    ["loading", () => reduceAll([showAction()])],
    ["streaming", () => reduceAll([showAction(), chunk("x")])],
    ["empty error", () => reduceAll([showAction(), DONE])],
    ["capture error", () => captureFailedState("Unreadable")],
    ["hidden", () => INITIAL_BUBBLE_STATE],
  ])("is refused while %s", (_label, build) => {
    const state = build();
    expect(reduceBubbleState(state, { type: "rated", rating: "up" })).toBe(state);
  });
});

describe("planRatingSubmission", () => {
  // Both thumbs send exactly the clicked rating for the current lookup.
  it.each<ThumbRating>(["up", "down"])("sends %s for a done definition", (clicked) => {
    expect(planRatingSubmission(doneState(), clicked, null)).toEqual({ lookupId: LOOKUP_ID, rating: clicked });
  });

  // No toggle-off: clicking the thumb already selected still sends it.
  it.each<ThumbRating>(["up", "down"])("re-sends %s when it is already the rating", (clicked) => {
    const rated = reduceBubbleState(doneState(), { type: "rated", rating: clicked });
    expect(planRatingSubmission(rated, clicked, null)).toEqual({ lookupId: LOOKUP_ID, rating: clicked });
  });

  // Switching thumbs sends the newly clicked one.
  it("sends the other thumb when switching", () => {
    const rated = reduceBubbleState(doneState(), { type: "rated", rating: "up" });
    expect(planRatingSubmission(rated, "down", null)).toEqual({ lookupId: LOOKUP_ID, rating: "down" });
  });

  // An interrupted definition with text can still be rated.
  it("sends a rating for an interrupted definition with text", () => {
    const failed = reduceAll([showAction(), chunk("x"), definitionAction({ kind: "failed", data: "StreamInterrupted" })]);
    expect(planRatingSubmission(failed, "down", null)).toEqual({ lookupId: LOOKUP_ID, rating: "down" });
  });

  // Rating not allowed: the click is ignored.
  it.each<[string, () => BubbleState]>([
    ["loading", () => reduceAll([showAction()])],
    ["streaming", () => reduceAll([showAction(), chunk("x")])],
    ["empty error", () => reduceAll([showAction(), DONE])],
    ["capture error", () => captureFailedState("Unreadable")],
    ["silent capture failure", () => captureFailedState("NothingSelected")],
    ["hidden", () => INITIAL_BUBBLE_STATE],
  ])("ignores the click while %s", (_label, build) => {
    expect(planRatingSubmission(build(), "up", null)).toBeNull();
  });

  // Double click: this lookup was already rated, the bubble is closing.
  it.each<ThumbRating>(["up", "down"])("ignores %s once this lookup was already submitted", (clicked) => {
    expect(planRatingSubmission(doneState(), clicked, LOOKUP_ID)).toBeNull();
  });

  // A previous lookup's submission does not block the new one.
  it("allows rating a new lookup after rating an older one", () => {
    expect(planRatingSubmission(doneState(), "up", LOOKUP_ID - 1)).toEqual({ lookupId: LOOKUP_ID, rating: "up" });
  });

  // Lookup id 0 is a valid id, not "nothing submitted".
  it("handles lookup id 0", () => {
    const done = reduceAll([showAction({ lookup_id: 0 }), chunk("x", 0), definitionAction({ kind: "done" }, 0)]);
    expect(planRatingSubmission(done, "up", null)).toEqual({ lookupId: 0, rating: "up" });
    expect(planRatingSubmission(done, "up", 0)).toBeNull();
  });

  // Planning is pure: the state is not modified.
  it("does not mutate the state", () => {
    const done = Object.freeze(doneState());
    const snapshot = { ...done };
    planRatingSubmission(done, "up", null);
    expect(done).toEqual(snapshot);
  });
});

describe("shouldCloseAfterRating", () => {
  // Same lookup still on screen (rating recorded or failed): close.
  it("closes when the rated lookup is still displayed", () => {
    expect(shouldCloseAfterRating(doneState(), LOOKUP_ID)).toBe(true);
  });

  // The rated state after a successful rate_definition still closes.
  it("closes after the rated action was applied", () => {
    const rated = reduceBubbleState(doneState(), { type: "rated", rating: "down" });
    expect(shouldCloseAfterRating(rated, LOOKUP_ID)).toBe(true);
  });

  // rate_definition failed: state unchanged, the bubble still closes (user wants to dismiss).
  it("closes when the rating failed and the state is unchanged", () => {
    const failed = reduceAll([showAction(), chunk("x"), definitionAction({ kind: "failed", data: "StreamInterrupted" })]);
    expect(shouldCloseAfterRating(failed, LOOKUP_ID)).toBe(true);
  });

  // A new lookup replaced the rated one while awaiting: never close it.
  it.each<[string, () => BubbleState]>([
    ["loading", () => reduceBubbleState(doneState(), showAction({ lookup_id: LOOKUP_ID + 1 }))],
    ["done", () => reduceAll([showAction({ lookup_id: LOOKUP_ID + 1 }), chunk("y", LOOKUP_ID + 1), definitionAction({ kind: "done" }, LOOKUP_ID + 1)])],
    ["capture error", () => reduceBubbleState(doneState(), showAction({ lookup_id: LOOKUP_ID + 1, capture_error: "SelectionTooLong" }))],
  ])("keeps a newer %s lookup open", (_label, build) => {
    expect(shouldCloseAfterRating(build(), LOOKUP_ID)).toBe(false);
  });

  // Rust already hid the bubble meanwhile: no second close.
  it("does not close an already hidden bubble", () => {
    const hidden = reduceBubbleState(doneState(), { type: "hide" });
    expect(shouldCloseAfterRating(hidden, LOOKUP_ID)).toBe(false);
  });

  // A silent capture failure reusing the id stays hidden: nothing to close.
  it("does not close a hidden state with the same lookup id", () => {
    expect(shouldCloseAfterRating(captureFailedState("NothingSelected"), LOOKUP_ID)).toBe(false);
  });
});

describe("guards", () => {
  // isForCurrentLookup needs a current id equal to the event's.
  it("isForCurrentLookup", () => {
    expect(isForCurrentLookup(INITIAL_BUBBLE_STATE, 0)).toBe(false);
    expect(isForCurrentLookup(reduceAll([showAction({ lookup_id: 0 })]), 0)).toBe(true);
    expect(isForCurrentLookup(reduceAll([showAction()]), LOOKUP_ID + 1)).toBe(false);
  });

  // isAwaitingDefinition is true only while loading or streaming.
  it("isAwaitingDefinition", () => {
    expect(isAwaitingDefinition(reduceAll([showAction()]))).toBe(true);
    expect(isAwaitingDefinition(reduceAll([showAction(), chunk("x")]))).toBe(true);
    expect(isAwaitingDefinition(doneState())).toBe(false);
    expect(isAwaitingDefinition(INITIAL_BUBBLE_STATE)).toBe(false);
  });

  // canRetry and canRate on the main states.
  it("canRetry / canRate", () => {
    expect([canRetry(doneState()), canRate(doneState())]).toEqual([true, true]);
    expect([canRetry(INITIAL_BUBBLE_STATE), canRate(INITIAL_BUBBLE_STATE)]).toEqual([false, false]);
  });
});
