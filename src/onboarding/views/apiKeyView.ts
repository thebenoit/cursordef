// Step 2: API key entry, stored in the OS keychain by `save_api_key`.
// When a default key is bundled at build time, users can continue right away or override it.

import { deleteApiKey, getApiKeyStatus, saveApiKey, type ApiKeyStatus } from "../api";
import { button, element, feedbackArea, runWhileBusy, showFeedback } from "../dom";
import { describeInvokeError } from "../messages";
import { canLeaveApiKeyStep, validateApiKeyInput } from "../validation";
import { stepFooter, type StepContext, type StepView } from "./stepView";

/** Elements the step updates after rendering. */
interface ApiKeyElements {
  input: HTMLInputElement;
  saveButton: HTMLButtonElement;
  removeButton: HTMLButtonElement;
  continueButton: HTMLButtonElement;
  storedNotice: HTMLParagraphElement;
  feedback: HTMLParagraphElement;
}

/** Renders the key form, then checks whether a user key or bundled default key is active. */
export function renderApiKeyStep(context: StepContext): StepView {
  const elements = createApiKeyElements(context);
  const form = createApiKeyForm(elements);
  const intro = element("p", {
    text: "Tu peux utiliser la clé incluse par défaut (si disponible) ou enregistrer ta propre clé API dans le trousseau du système.",
  });
  const footer = stepFooter(context, [elements.removeButton, elements.continueButton]);
  void refreshStoredKeyState(elements);
  return { root: element("section", { className: "step" }, [intro, elements.storedNotice, form, elements.feedback, footer]) };
}

/** Builds the input, buttons and feedback areas. */
function createApiKeyElements(context: StepContext): ApiKeyElements {
  const input = element("input", {
    className: "input",
    attributes: { type: "password", id: "api-key", autocomplete: "off", spellcheck: "false", placeholder: "sk-…" },
  });
  const storedNotice = element("p", { className: "notice", text: "" });
  storedNotice.hidden = true;
  const feedback = feedbackArea();
  feedback.hidden = true;
  const continueButton = button("Continuer", context.goNext);
  continueButton.disabled = true;
  const saveButton = element("button", { className: "button button--secondary", text: "Enregistrer ma clé", attributes: { type: "submit" } });
  const removeButton = button("Supprimer ma clé", () => void removeUserApiKey(elements), "secondary");
  removeButton.hidden = true;
  const elements: ApiKeyElements = { input, saveButton, removeButton, continueButton, storedNotice, feedback };
  return elements;
}

/** Wraps the input in a form so Enter submits it. */
function createApiKeyForm(elements: ApiKeyElements): HTMLFormElement {
  const label = element("label", { className: "label", text: "Ta clé API (optionnel si clé par défaut incluse)", attributes: { for: "api-key" } });
  const row = element("div", { className: "form-row" }, [elements.input, elements.saveButton]);
  const form = element("form", { className: "form" }, [label, row]);
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void submitApiKey(elements);
  });
  return form;
}

/** Validates then saves the key, reporting success or the French error. */
async function submitApiKey(elements: ApiKeyElements): Promise<void> {
  const validation = validateApiKeyInput(elements.input.value);
  if (!validation.valid) {
    showFeedback(elements.feedback, validation.message, "error");
    return;
  }
  try {
    await runWhileBusy(elements.saveButton, "Enregistrement…", () => saveApiKey(validation.key));
    // Do not keep the secret in the DOM once it is in the keychain.
    elements.input.value = "";
    await refreshStoredKeyState(elements);
    showFeedback(elements.feedback, "Clé personnelle enregistrée dans le trousseau.", "success");
  } catch (error) {
    showFeedback(elements.feedback, describeInvokeError(error), "error");
  }
}

/** Removes the user's own key from the keychain, reverting to the bundled default if any. */
async function removeUserApiKey(elements: ApiKeyElements): Promise<void> {
  try {
    await runWhileBusy(elements.removeButton, "Suppression…", () => deleteApiKey());
    await refreshStoredKeyState(elements);
    showFeedback(elements.feedback, "Clé personnelle supprimée.", "success");
  } catch (error) {
    showFeedback(elements.feedback, describeInvokeError(error), "error");
  }
}

/** Asks Rust for key availability and updates the notice, remove button and "Continuer". */
async function refreshStoredKeyState(elements: ApiKeyElements): Promise<void> {
  try {
    const status = await getApiKeyStatus();
    applyApiKeyStatus(elements, status);
  } catch (error) {
    showFeedback(elements.feedback, describeInvokeError(error), "error");
  }
}

/** Updates UI text and controls from the current key status. */
function applyApiKeyStatus(elements: ApiKeyElements, status: ApiKeyStatus): void {
  const hasAnyKey = status.hasUserKey || status.hasDefaultKey;
  elements.removeButton.hidden = !status.hasUserKey;
  elements.continueButton.disabled = !canLeaveApiKeyStep(hasAnyKey);
  if (status.hasUserKey) {
    elements.storedNotice.textContent = "Ta propre clé API est enregistrée sur cet ordinateur. Tu peux la garder, la remplacer ou la supprimer.";
    elements.storedNotice.hidden = false;
  } else if (status.hasDefaultKey) {
    elements.storedNotice.textContent = "Une clé API par défaut est incluse : tu peux utiliser cursordef tout de suite, ou enregistrer ta propre clé ci-dessous.";
    elements.storedNotice.hidden = false;
  } else {
    elements.storedNotice.hidden = true;
  }
}
