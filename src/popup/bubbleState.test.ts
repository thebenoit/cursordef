import { describe, expect, it } from "vitest";
import {
  INITIAL_BUBBLE_STATE,
  canCopy,
  canRate,
  canRetry,
  isAwaitingDefinition,
  isForCurrentLookup,
  nextRating,
  reduceBubbleState,
  type BubbleAction,
  type BubbleState,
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
    const previous = { ...doneState(), rating: "up" as const, copied: true };
    const state = reduceBubbleState(previous, showAction({ lookup_id: 6, term: "autre" }));
    expect(state).toMatchObject({ phase: "loading", lookupId: 6, term: "autre", text: "", rating: "none", copied: false });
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
    const done = { ...doneState(), rating: "down" as const, copied: true };
    expect(reduceBubbleState(done, RETRY)).toEqual({ ...done, phase: "loading", text: "", error: null, rating: "none", copied: false });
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

describe("nextRating", () => {
  // Clicking the active thumb toggles it off; another thumb replaces it.
  it.each([
    ["none", "up", "up"],
    ["none", "down", "down"],
    ["up", "up", "none"],
    ["down", "down", "none"],
    ["up", "down", "down"],
    ["down", "up", "up"],
  ] as const)("from %s clicking %s gives %s", (current, clicked, expected) => {
    expect(nextRating(current, clicked)).toBe(expected);
  });
});

describe("copy", () => {
  // Copy is accepted once text is visible, during or after the stream.
  it("marks copied while streaming and when done", () => {
    expect(reduceAll([showAction(), chunk("x"), { type: "copied" }]).copied).toBe(true);
    expect(reduceBubbleState(doneState(), { type: "copied" }).copied).toBe(true);
  });

  // Copy is refused when there is no text, or only whitespace.
  it.each<[string, () => BubbleState]>([
    ["loading", () => reduceAll([showAction()])],
    ["whitespace only", () => reduceAll([showAction(), chunk("  ")])],
    ["capture error", () => captureFailedState("SelectionTooLong")],
    ["hidden", () => INITIAL_BUBBLE_STATE],
  ])("is refused while %s", (_label, build) => {
    const state = build();
    expect(reduceBubbleState(state, { type: "copied" })).toBe(state);
  });

  // The copy feedback expires.
  it("clears copied when the feedback expires", () => {
    const copied = reduceBubbleState(doneState(), { type: "copied" });
    expect(reduceBubbleState(copied, { type: "copy_feedback_expired" }).copied).toBe(false);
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

  // canRetry, canRate and canCopy on the main states.
  it("canRetry / canRate / canCopy", () => {
    expect([canRetry(doneState()), canRate(doneState()), canCopy(doneState())]).toEqual([true, true, true]);
    expect([canRetry(INITIAL_BUBBLE_STATE), canRate(INITIAL_BUBBLE_STATE), canCopy(INITIAL_BUBBLE_STATE)]).toEqual([
      false,
      false,
      false,
    ]);
  });
});
