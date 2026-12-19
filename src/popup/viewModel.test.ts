import { describe, expect, it } from "vitest";
import { INITIAL_BUBBLE_STATE, reduceBubbleState, type BubbleAction, type BubbleState } from "./bubbleState";
import type { BubbleShowPayload } from "./contract";
import {
  UI_LABELS,
  buildErrorActionButtons,
  deriveBubbleViewModel,
  errorActionsKey,
  parseBubbleActionId,
  shouldShowNoContextBadge,
} from "./viewModel";

/** Runs a show for lookup 1 then the given actions. */
function stateAfter(show: Partial<BubbleShowPayload>, ...actions: BubbleAction[]): BubbleState {
  const payload: BubbleShowPayload = { lookup_id: 1, term: "mot", has_context: true, capture_error: null, ...show };
  return [{ type: "show", payload } as BubbleAction, ...actions].reduce(reduceBubbleState, INITIAL_BUBBLE_STATE);
}

const CHUNK: BubbleAction = { type: "definition", lookupId: 1, event: { kind: "chunk", data: "Définition." } };
const DONE: BubbleAction = { type: "definition", lookupId: 1, event: { kind: "done" } };

describe("deriveBubbleViewModel", () => {
  // The hidden bubble shows nothing.
  it("describes the hidden bubble", () => {
    expect(deriveBubbleViewModel(INITIAL_BUBBLE_STATE)).toEqual({
      visible: false,
      title: "",
      showNoContextBadge: false,
      showLoading: false,
      definitionText: "",
      errorMessage: null,
      errorActions: [],
      showRating: false,
      ratedUp: false,
      ratedDown: false,
      showCopy: false,
      copyLabel: "Copier",
      showSimpler: false,
    });
  });

  // While loading: title and loader, nothing else.
  it("describes loading", () => {
    expect(deriveBubbleViewModel(stateAfter({}))).toMatchObject({
      visible: true,
      title: "mot",
      showLoading: true,
      showRating: false,
      showCopy: false,
    });
  });

  // While streaming: text and copy, no rating yet.
  it("describes streaming", () => {
    expect(deriveBubbleViewModel(stateAfter({}, CHUNK))).toMatchObject({
      showLoading: false,
      definitionText: "Définition.",
      showCopy: true,
      showRating: false,
    });
  });

  // Done: rating and copy available.
  it("describes done", () => {
    expect(deriveBubbleViewModel(stateAfter({}, CHUNK, DONE))).toMatchObject({ showRating: true, showCopy: true, errorMessage: null });
  });

  // Rating flags follow the state.
  it("reflects the rating", () => {
    const up = deriveBubbleViewModel(stateAfter({}, CHUNK, DONE, { type: "rated", rating: "up" }));
    const down = deriveBubbleViewModel(stateAfter({}, CHUNK, DONE, { type: "rated", rating: "down" }));
    expect([up.ratedUp, up.ratedDown]).toEqual([true, false]);
    expect([down.ratedUp, down.ratedDown]).toEqual([false, true]);
  });

  // The copy label switches to Copié, then back.
  it("switches Copier / Copié", () => {
    const copied = stateAfter({}, CHUNK, DONE, { type: "copied" });
    expect(deriveBubbleViewModel(copied).copyLabel).toBe("Copié");
    expect(deriveBubbleViewModel(reduceBubbleState(copied, { type: "copy_feedback_expired" })).copyLabel).toBe("Copier");
  });

  // An AI error shows its message and labelled buttons.
  it("describes an AI error", () => {
    const failed = stateAfter({}, { type: "definition", lookupId: 1, event: { kind: "failed", data: "Offline" } });
    expect(deriveBubbleViewModel(failed)).toMatchObject({
      errorMessage: "Pas de connexion",
      errorActions: [{ id: "retry", label: "Réessayer" }],
    });
  });
});

describe("showSimpler", () => {
  const SIMPLER: BubbleAction = { type: "simpler_requested" };
  const FAILED: BubbleAction = { type: "definition", lookupId: 1, event: { kind: "failed", data: "Timeout" } };

  // Shown only under a finished definition.
  it("shows Plus simple when the definition is done", () => {
    expect(deriveBubbleViewModel(stateAfter({}, CHUNK, DONE)).showSimpler).toBe(true);
  });

  // Hidden while loading, streaming, on errors and after capture failures.
  it.each<[string, () => BubbleState]>([
    ["loading", () => stateAfter({})],
    ["streaming", () => stateAfter({}, CHUNK)],
    ["AI error", () => stateAfter({}, CHUNK, FAILED)],
    ["empty answer", () => stateAfter({}, DONE)],
    ["capture error", () => stateAfter({ capture_error: "Unreadable" })],
    ["simpler loading", () => stateAfter({}, CHUNK, DONE, SIMPLER)],
    ["simpler streaming", () => stateAfter({}, CHUNK, DONE, SIMPLER, CHUNK)],
  ])("hides Plus simple while %s", (_label, build) => {
    expect(deriveBubbleViewModel(build()).showSimpler).toBe(false);
  });

  // Not offered again under the simpler answer.
  it("hides Plus simple under the simpler answer", () => {
    const simplified = stateAfter({}, CHUNK, DONE, SIMPLER, CHUNK, DONE);
    expect(deriveBubbleViewModel(simplified)).toMatchObject({ showSimpler: false, showRating: true, definitionText: "Définition." });
  });

  // Loading line shown while the simpler answer is requested; old text gone.
  it("shows the loader and no old text while simplifying", () => {
    expect(deriveBubbleViewModel(stateAfter({}, CHUNK, DONE, SIMPLER))).toMatchObject({
      showLoading: true,
      definitionText: "",
      showRating: false,
      showCopy: false,
    });
  });

  // The label is the exact French text.
  it("uses the French label", () => {
    expect(UI_LABELS.simpler).toBe("Plus simple");
  });
});

describe("shouldShowNoContextBadge", () => {
  // Shown when the AI answers without context.
  it("shows the badge without context", () => {
    expect(shouldShowNoContextBadge(stateAfter({ has_context: false }))).toBe(true);
  });

  // Hidden when context exists.
  it("hides the badge with context", () => {
    expect(shouldShowNoContextBadge(stateAfter({ has_context: true }))).toBe(false);
  });

  // Hidden after a capture failure: no AI was asked.
  it("hides the badge after a capture failure", () => {
    expect(shouldShowNoContextBadge(stateAfter({ has_context: false, capture_error: "Unreadable" }))).toBe(false);
  });

  // Hidden while the bubble is hidden, even with has_context false.
  it("hides the badge while hidden", () => {
    expect(shouldShowNoContextBadge({ ...INITIAL_BUBBLE_STATE, hasContext: false })).toBe(false);
    expect(shouldShowNoContextBadge(stateAfter({ has_context: false, capture_error: "NothingSelected" }))).toBe(false);
  });

  // The label is the exact French text.
  it("uses the French label", () => {
    expect(UI_LABELS.noContextBadge).toBe("sans contexte");
  });
});

describe("buildErrorActionButtons", () => {
  // No error, no buttons.
  it("returns no buttons without an error", () => {
    expect(buildErrorActionButtons(INITIAL_BUBBLE_STATE)).toEqual([]);
  });

  // An error without actions gives an empty list.
  it("returns no buttons for an error without actions", () => {
    expect(buildErrorActionButtons(stateAfter({ capture_error: "SelectionTooLong" }))).toEqual([]);
  });

  // Each action id gets its French label.
  it("labels every action", () => {
    const state: BubbleState = {
      ...stateAfter({}),
      phase: "error",
      error: { visibility: "show", message: "m", actions: ["retry", "regenerate", "open_settings"] },
    };
    expect(buildErrorActionButtons(state)).toEqual([
      { id: "retry", label: "Réessayer" },
      { id: "regenerate", label: "Régénérer" },
      { id: "open_settings", label: "Ouvrir les réglages" },
    ]);
  });
});

describe("parseBubbleActionId", () => {
  // Known ids are accepted.
  it.each(["retry", "regenerate", "open_settings"])("accepts %s", (raw) => {
    expect(parseBubbleActionId(raw)).toBe(raw);
  });

  // Inherited Object properties and other strings are rejected.
  it.each(["toString", "constructor", "__proto__", "hasOwnProperty", "", "Retry", " retry"])("rejects %j", (raw) => {
    expect(parseBubbleActionId(raw)).toBeNull();
  });

  // Missing attributes are rejected.
  it("rejects null and undefined", () => {
    expect(parseBubbleActionId(null)).toBeNull();
    expect(parseBubbleActionId(undefined)).toBeNull();
  });
});

describe("errorActionsKey", () => {
  // The key depends only on the ids, in order.
  it("is stable for the same ids", () => {
    const first = errorActionsKey([{ id: "retry", label: "Réessayer" }]);
    const second = errorActionsKey([{ id: "retry", label: "autre libellé" }]);
    expect(first).toBe(second);
    expect(first).toBe("retry");
  });

  // Different order or content gives different keys.
  it("distinguishes order and content", () => {
    const retryThenSettings = errorActionsKey([
      { id: "retry", label: "" },
      { id: "open_settings", label: "" },
    ]);
    const settingsThenRetry = errorActionsKey([
      { id: "open_settings", label: "" },
      { id: "retry", label: "" },
    ]);
    expect(retryThenSettings).toBe("retry|open_settings");
    expect(retryThenSettings).not.toBe(settingsThenRetry);
  });

  // No buttons gives the empty key.
  it("is empty for no buttons", () => {
    expect(errorActionsKey([])).toBe("");
  });
});
