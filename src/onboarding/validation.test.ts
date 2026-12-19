import { describe, expect, it } from "vitest";
import { API_KEY_MAX_LENGTH, canLeaveApiKeyStep, normalizeApiKeyInput, validateApiKeyInput } from "./validation";

const EMPTY_MESSAGE = "Saisis ta clé API.";
const WHITESPACE_MESSAGE = "La clé ne doit pas contenir d'espaces ni de retours à la ligne.";
const TOO_LONG_MESSAGE = "Cette clé est trop longue : vérifie ce que tu as collé.";

describe("normalizeApiKeyInput", () => {
  // Surrounding spaces and line breaks are removed, inner ones are kept.
  it("trims around the key only", () => {
    expect(normalizeApiKeyInput("  sk-abc \n")).toBe("sk-abc");
    expect(normalizeApiKeyInput("\tsk a\t")).toBe("sk a");
  });
});

describe("validateApiKeyInput", () => {
  // Empty or whitespace-only input asks for a key.
  it.each(["", " ", "\n", " \t\r\n "])("rejects the blank input %j", (raw) => {
    expect(validateApiKeyInput(raw)).toEqual({ valid: false, message: EMPTY_MESSAGE });
  });

  // Inner spaces, tabs and line breaks are rejected.
  it.each(["sk-abc def", "sk-abc\ndef", "sk-abc\r\ndef", "sk-abc\tdef", "sk-abc\u00a0def"])(
    "rejects the inner whitespace in %j",
    (raw) => {
      expect(validateApiKeyInput(raw)).toEqual({ valid: false, message: WHITESPACE_MESSAGE });
    },
  );

  // A valid key is returned trimmed.
  it("accepts and trims a valid key", () => {
    expect(validateApiKeyInput("  sk-1234567890abcdef\n")).toEqual({ valid: true, key: "sk-1234567890abcdef" });
  });

  // A one-character key is accepted (only shape is checked here).
  it("accepts a single character", () => {
    expect(validateApiKeyInput("k")).toEqual({ valid: true, key: "k" });
  });

  // 512 characters is the maximum accepted length.
  it("accepts exactly 512 characters", () => {
    const key = "a".repeat(512);
    expect(API_KEY_MAX_LENGTH).toBe(512);
    expect(validateApiKeyInput(key)).toEqual({ valid: true, key });
  });

  // 513 characters is too long.
  it("rejects 513 characters", () => {
    expect(validateApiKeyInput("a".repeat(513))).toEqual({ valid: false, message: TOO_LONG_MESSAGE });
  });

  // The length limit applies after trimming.
  it("measures the length after trimming", () => {
    const key = "a".repeat(512);
    expect(validateApiKeyInput(`   ${key}\n`)).toEqual({ valid: true, key });
  });

  // Inner whitespace is reported before length.
  it("reports inner whitespace before length", () => {
    expect(validateApiKeyInput(`${"a".repeat(600)} b`)).toEqual({ valid: false, message: WHITESPACE_MESSAGE });
  });
});

describe("canLeaveApiKeyStep", () => {
  // The step can be left only once a key is stored.
  it("follows the stored key flag", () => {
    expect(canLeaveApiKeyStep(true)).toBe(true);
    expect(canLeaveApiKeyStep(false)).toBe(false);
  });
});
