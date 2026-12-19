// Typed wrappers around the Tauri commands the bubble may invoke (names and args are fixed
// by the integration contract). The only module of the bubble that calls `invoke`.

import { invoke } from "@tauri-apps/api/core";
import type { Rating } from "./contract";

/** Records the user's rating of a definition in the local usage log. */
export function rateDefinition(lookupId: number, rating: Rating): Promise<void> {
  return invoke<void>("rate_definition", { lookupId, rating });
}

/** Asks Rust to run the same lookup again (Réessayer / Régénérer). */
export function retryLookup(lookupId: number): Promise<void> {
  return invoke<void>("retry_lookup", { lookupId });
}

/** Asks Rust to re-explain the same lookup in simpler terms (Plus simple). */
export function explainSimpler(lookupId: number): Promise<void> {
  return invoke<void>("explain_simpler", { lookupId });
}

/** Copies the definition text to the clipboard (done in Rust: the bubble has no focus). */
export function copyText(text: string): Promise<void> {
  return invoke<void>("copy_text", { text });
}

/** Opens the onboarding window (API key and permissions settings). */
export function openOnboarding(): Promise<void> {
  return invoke<void>("open_onboarding");
}

/** Hides the bubble (Rust also stops the Escape shortcut and click-outside monitor). */
export function closeBubble(): Promise<void> {
  return invoke<void>("close_bubble");
}
