import { describe, expect, it } from "vitest";
import {
  KNOWN_AI_ERRORS,
  KNOWN_CAPTURE_ERRORS,
  parseAiError,
  parseBubbleShowPayload,
  parseCaptureError,
  parseDefinitionEvent,
  parseDefinitionEventPayload,
} from "./contract";

/** A well-formed bubble://show payload, overridable field by field. */
function rawShowPayload(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return { lookup_id: 7, term: "ontologie", has_context: true, capture_error: null, ...overrides };
}

describe("parseCaptureError", () => {
  // Every unit variant round-trips unchanged.
  it.each(KNOWN_CAPTURE_ERRORS)("keeps the known variant %s", (variant) => {
    expect(parseCaptureError(variant)).toBe(variant);
  });

  // The tuple variant arrives as an object and keeps its kind.
  it("keeps PermissionMissing as an object", () => {
    expect(parseCaptureError({ PermissionMissing: "accessibility" })).toEqual({
      PermissionMissing: "accessibility",
    });
  });

  // Extra fields on the tuple variant are dropped.
  it("drops extra fields of PermissionMissing", () => {
    expect(parseCaptureError({ PermissionMissing: "screen_recording", extra: 1 })).toEqual({
      PermissionMissing: "screen_recording",
    });
  });

  // A PermissionMissing whose kind is not a string is unknown.
  it("rejects PermissionMissing with a non-string kind", () => {
    expect(parseCaptureError({ PermissionMissing: 3 })).toBe("Unknown");
    expect(parseCaptureError({ PermissionMissing: null })).toBe("Unknown");
  });

  // Unknown strings, wrong case and empty strings become Unknown.
  it.each(["Bogus", "nothingselected", "", "PermissionMissing"])("maps the string %j to Unknown", (raw) => {
    expect(parseCaptureError(raw)).toBe("Unknown");
  });

  // Non-string, non-object values become Unknown.
  it.each([null, undefined, 0, 42, true, [], ["NothingSelected"], {}])("maps %j to Unknown", (raw) => {
    expect(parseCaptureError(raw)).toBe("Unknown");
  });
});

describe("parseAiError", () => {
  // Every known variant round-trips unchanged.
  it.each(KNOWN_AI_ERRORS)("keeps the known variant %s", (variant) => {
    expect(parseAiError(variant)).toBe(variant);
  });

  // Anything else is Unknown.
  it.each(["Bogus", "", "timeout", null, undefined, 1, {}, { Timeout: null }, []])("maps %j to Unknown", (raw) => {
    expect(parseAiError(raw)).toBe("Unknown");
  });
});

describe("parseBubbleShowPayload", () => {
  // The nominal payload is returned field by field.
  it("accepts a valid payload without capture error", () => {
    expect(parseBubbleShowPayload(rawShowPayload())).toEqual({
      lookup_id: 7,
      term: "ontologie",
      has_context: true,
      capture_error: null,
    });
  });

  // lookup_id 0 is a valid u64.
  it("accepts lookup_id 0", () => {
    expect(parseBubbleShowPayload(rawShowPayload({ lookup_id: 0 }))?.lookup_id).toBe(0);
  });

  // A missing capture_error is treated like null.
  it("treats a missing capture_error as null", () => {
    const raw = rawShowPayload();
    delete raw.capture_error;
    expect(parseBubbleShowPayload(raw)?.capture_error).toBeNull();
  });

  // The capture error is normalised through parseCaptureError.
  it("parses a known capture error", () => {
    expect(parseBubbleShowPayload(rawShowPayload({ capture_error: "SelectionTooLong" }))?.capture_error).toBe(
      "SelectionTooLong",
    );
  });

  // An object capture error keeps its permission kind.
  it("parses a PermissionMissing capture error", () => {
    const parsed = parseBubbleShowPayload(rawShowPayload({ capture_error: { PermissionMissing: "accessibility" } }));
    expect(parsed?.capture_error).toEqual({ PermissionMissing: "accessibility" });
  });

  // An unrecognised capture error is kept as Unknown, not dropped.
  it("normalises an unknown capture error to Unknown", () => {
    expect(parseBubbleShowPayload(rawShowPayload({ capture_error: "Bogus" }))?.capture_error).toBe("Unknown");
    expect(parseBubbleShowPayload(rawShowPayload({ capture_error: 12 }))?.capture_error).toBe("Unknown");
  });

  // An empty term is still a string, so the payload is valid.
  it("accepts an empty term", () => {
    expect(parseBubbleShowPayload(rawShowPayload({ term: "" }))?.term).toBe("");
  });

  // lookup_id must be a non-negative integer number.
  it.each([-1, 1.5, "7", null, undefined, NaN, Infinity])("rejects lookup_id %j", (lookupId) => {
    expect(parseBubbleShowPayload(rawShowPayload({ lookup_id: lookupId }))).toBeNull();
  });

  // term must be a string.
  it.each([null, undefined, 3, ["a"]])("rejects term %j", (term) => {
    expect(parseBubbleShowPayload(rawShowPayload({ term }))).toBeNull();
  });

  // has_context must be a boolean.
  it.each([null, undefined, "true", 1])("rejects has_context %j", (hasContext) => {
    expect(parseBubbleShowPayload(rawShowPayload({ has_context: hasContext }))).toBeNull();
  });

  // Non-object payloads are rejected.
  it.each([null, undefined, 0, "payload", [], [rawShowPayload()]])("rejects the payload %j", (raw) => {
    expect(parseBubbleShowPayload(raw)).toBeNull();
  });
});

describe("parseDefinitionEvent", () => {
  // A chunk keeps its text.
  it("parses a chunk", () => {
    expect(parseDefinitionEvent({ kind: "chunk", data: "Un mot" })).toEqual({ kind: "chunk", data: "Un mot" });
  });

  // An empty chunk is still a valid chunk.
  it("parses an empty chunk", () => {
    expect(parseDefinitionEvent({ kind: "chunk", data: "" })).toEqual({ kind: "chunk", data: "" });
  });

  // Chunk data must be a string.
  it.each([null, undefined, 3, { text: "x" }, ["x"]])("rejects chunk data %j", (data) => {
    expect(parseDefinitionEvent({ kind: "chunk", data })).toBeNull();
  });

  // done carries no data; extra data is ignored.
  it("parses done, ignoring any data", () => {
    expect(parseDefinitionEvent({ kind: "done" })).toEqual({ kind: "done" });
    expect(parseDefinitionEvent({ kind: "done", data: "x" })).toEqual({ kind: "done" });
  });

  // failed keeps a known AI error.
  it("parses failed with a known error", () => {
    expect(parseDefinitionEvent({ kind: "failed", data: "Timeout" })).toEqual({ kind: "failed", data: "Timeout" });
  });

  // failed with an unknown or missing error becomes Unknown.
  it("parses failed with an unknown or missing error as Unknown", () => {
    expect(parseDefinitionEvent({ kind: "failed", data: "Bogus" })).toEqual({ kind: "failed", data: "Unknown" });
    expect(parseDefinitionEvent({ kind: "failed" })).toEqual({ kind: "failed", data: "Unknown" });
  });

  // Unknown or missing kinds are rejected.
  it.each(["Chunk", "started", "", undefined, 1])("rejects the kind %j", (kind) => {
    expect(parseDefinitionEvent({ kind, data: "x" })).toBeNull();
  });

  // Non-object events are rejected.
  it.each([null, undefined, "chunk", 1, [{ kind: "done" }]])("rejects the event %j", (raw) => {
    expect(parseDefinitionEvent(raw)).toBeNull();
  });
});

describe("parseDefinitionEventPayload", () => {
  // A valid payload is returned with its parsed event.
  it("accepts a valid payload", () => {
    expect(parseDefinitionEventPayload({ lookup_id: 3, event: { kind: "chunk", data: "a" } })).toEqual({
      lookup_id: 3,
      event: { kind: "chunk", data: "a" },
    });
  });

  // A failed event is normalised inside the payload.
  it("normalises the inner failed event", () => {
    expect(parseDefinitionEventPayload({ lookup_id: 0, event: { kind: "failed", data: "Nope" } })).toEqual({
      lookup_id: 0,
      event: { kind: "failed", data: "Unknown" },
    });
  });

  // A missing lookup_id is rejected.
  it("rejects a missing lookup_id", () => {
    expect(parseDefinitionEventPayload({ event: { kind: "done" } })).toBeNull();
  });

  // An invalid lookup_id is rejected.
  it.each([-1, 2.5, "3", null, NaN])("rejects lookup_id %j", (lookupId) => {
    expect(parseDefinitionEventPayload({ lookup_id: lookupId, event: { kind: "done" } })).toBeNull();
  });

  // A malformed or missing inner event is rejected.
  it.each([undefined, null, {}, { kind: "chunk", data: 5 }, { kind: "nope" }, "done"])(
    "rejects the inner event %j",
    (event) => {
      expect(parseDefinitionEventPayload({ lookup_id: 1, event })).toBeNull();
    },
  );

  // Non-object payloads are rejected.
  it.each([null, undefined, 1, "x", []])("rejects the payload %j", (raw) => {
    expect(parseDefinitionEventPayload(raw)).toBeNull();
  });
});
