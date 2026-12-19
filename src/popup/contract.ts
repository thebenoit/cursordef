// Bubble side of the Rust contract (src-tauri/src/domain.rs): event names, payload types
// and defensive parsers. Pure module: no Tauri or DOM access.

/** Rust -> bubble: a new lookup started (payload: BubbleShowPayload). */
export const EVENT_BUBBLE_SHOW = "bubble://show";
/** Rust -> bubble: one streamed step of the definition (payload: DefinitionEventPayload). */
export const EVENT_DEFINITION = "definition://event";
/** Rust -> bubble: close the bubble (no payload). */
export const EVENT_BUBBLE_HIDE = "bubble://hide";

/** Capture errors serialized by serde (unit variants are plain strings). */
export const KNOWN_CAPTURE_ERRORS = [
  "NothingSelected",
  "Unreadable",
  "SelectionTooLong",
  "PasswordField",
  "ExcludedApp",
] as const;

/** AI errors serialized by serde (all unit variants). */
export const KNOWN_AI_ERRORS = [
  "MissingKey",
  "Offline",
  "Timeout",
  "InvalidKey",
  "RateLimited",
  "ProviderUnavailable",
  "StreamInterrupted",
  "EmptyResponse",
] as const;

export type SimpleCaptureError = (typeof KNOWN_CAPTURE_ERRORS)[number];
/** `PermissionMissing(String)` serializes as `{ "PermissionMissing": "<kind>" }`. */
export type PermissionMissingError = { PermissionMissing: string };
/** Any value the bubble does not recognise is normalised to "Unknown". */
export type CaptureErrorCode = SimpleCaptureError | PermissionMissingError | "Unknown";
export type AiErrorCode = (typeof KNOWN_AI_ERRORS)[number] | "Unknown";

/** Payload of EVENT_BUBBLE_SHOW (snake_case: serde default, no rename on the Rust struct). */
export interface BubbleShowPayload {
  lookup_id: number;
  term: string;
  has_context: boolean;
  capture_error: CaptureErrorCode | null;
}

/** One streamed step (`#[serde(tag = "kind", content = "data")]`). */
export type DefinitionEvent =
  | { kind: "chunk"; data: string }
  | { kind: "done" }
  | { kind: "failed"; data: AiErrorCode };

/** Payload of EVENT_DEFINITION: the step tagged with its lookup ("Réessayer" keeps the id). */
export interface DefinitionEventPayload {
  lookup_id: number;
  event: DefinitionEvent;
}

/** Rating sent to `rate_definition`. */
export type Rating = "up" | "down" | "none";

/** True for non-null, non-array objects. */
function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Normalises a serialized CaptureError; unknown shapes become "Unknown". */
export function parseCaptureError(raw: unknown): CaptureErrorCode {
  // Unit variants arrive as their variant name.
  if (typeof raw === "string") {
    return (KNOWN_CAPTURE_ERRORS as readonly string[]).includes(raw)
      ? (raw as SimpleCaptureError)
      : "Unknown";
  }
  // The only tuple variant: { PermissionMissing: "accessibility" }.
  if (isRecord(raw) && typeof raw.PermissionMissing === "string") {
    return { PermissionMissing: raw.PermissionMissing };
  }
  return "Unknown";
}

/** Normalises a serialized AiError; unknown values become "Unknown". */
export function parseAiError(raw: unknown): AiErrorCode {
  if (typeof raw === "string" && (KNOWN_AI_ERRORS as readonly string[]).includes(raw)) {
    return raw as AiErrorCode;
  }
  return "Unknown";
}

/** lookup_id is a u64 in Rust: it must be a non-negative integer here. */
function isLookupId(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 0;
}

/** Validates the show payload; returns null when a required field is missing or mistyped. */
export function parseBubbleShowPayload(raw: unknown): BubbleShowPayload | null {
  if (!isRecord(raw)) return null;
  const { lookup_id, term, has_context, capture_error } = raw;
  if (!isLookupId(lookup_id)) return null;
  if (typeof term !== "string" || typeof has_context !== "boolean") return null;
  return {
    lookup_id,
    term,
    has_context,
    capture_error: capture_error == null ? null : parseCaptureError(capture_error),
  };
}

/** Validates a definition event; returns null for unknown kinds or mistyped data. */
export function parseDefinitionEvent(raw: unknown): DefinitionEvent | null {
  if (!isRecord(raw)) return null;
  switch (raw.kind) {
    case "chunk":
      return typeof raw.data === "string" ? { kind: "chunk", data: raw.data } : null;
    case "done":
      return { kind: "done" };
    case "failed":
      return { kind: "failed", data: parseAiError(raw.data) };
    default:
      return null;
  }
}

/** Validates a tagged definition event; returns null when the id or the event is invalid. */
export function parseDefinitionEventPayload(raw: unknown): DefinitionEventPayload | null {
  if (!isRecord(raw) || !isLookupId(raw.lookup_id)) return null;
  const event = parseDefinitionEvent(raw.event);
  return event === null ? null : { lookup_id: raw.lookup_id, event };
}
