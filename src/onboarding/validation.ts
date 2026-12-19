// Pure validation of the API key typed by the user, before it is sent to Rust.

/** Longer input is almost certainly a wrong paste (whole file, several keys). */
export const API_KEY_MAX_LENGTH = 512;

/** Result of validating the API key field. */
export type ApiKeyValidation =
  | { valid: true; key: string }
  | { valid: false; message: string };

/** Removes the spaces and line breaks a copy-paste commonly adds around the key. */
export function normalizeApiKeyInput(rawInput: string): string {
  return rawInput.trim();
}

/** Checks the key is non-empty, single-token and of plausible length. */
export function validateApiKeyInput(rawInput: string): ApiKeyValidation {
  const key = normalizeApiKeyInput(rawInput);
  // Empty or whitespace-only input.
  if (key.length === 0) {
    return { valid: false, message: "Saisis ta clé API." };
  }
  // Inner spaces or line breaks mean two values or a sentence were pasted.
  if (/\s/.test(key)) {
    return { valid: false, message: "La clé ne doit pas contenir d'espaces ni de retours à la ligne." };
  }
  if (key.length > API_KEY_MAX_LENGTH) {
    return { valid: false, message: "Cette clé est trop longue : vérifie ce que tu as collé." };
  }
  return { valid: true, key };
}

/** The API key step can be left once a key is stored on this machine. */
export function canLeaveApiKeyStep(hasStoredKey: boolean): boolean {
  return hasStoredKey;
}
