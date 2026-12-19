// Step 2: API key entry, stored in the OS keychain by `save_api_key`.

import { hasApiKey, saveApiKey } from "../api";
import { button, element, feedbackArea, runWhileBusy, showFeedback } from "../dom";
import { describeInvokeError } from "../messages";
import { canLeaveApiKeyStep, validateApiKeyInput } from "../validation";
import { stepFooter, type StepContext, type StepView } from "./stepView";

/** Elements the step updates after rendering. */
interface ApiKeyElements {
  input: HTMLInputElement;
  saveButton: HTMLButtonElement;
  continueButton: HTMLButtonElement;
  storedNotice: HTMLParagraphElement;
  feedback: HTMLParagraphElement;
}

/** Renders the key form, then checks whether a key is already stored. */
export function renderApiKeyStep(context: StepContext): StepView {
  const elements = createApiKeyElements(context);
  const form = createApiKeyForm(elements);
  const intro = element("p", {
    text: "Colle la clé API du fournisseur IA. Elle est enregistrée une seule fois sur cet ordinateur, dans le trousseau du système.",
  });
  const footer = stepFooter(context, [elements.continueButton]);
  void refreshStoredKeyState(elements);
  return { root: element("section", { className: "step" }, [intro, elements.storedNotice, form, elements.feedback, footer]) };
}

/** Builds the input, buttons and feedback areas. */
function createApiKeyElements(context: StepContext): ApiKeyElements {
  const input = element("input", {
    className: "input",
    attributes: { type: "password", id: "api-key", autocomplete: "off", spellcheck: "false", placeholder: "sk-…" },
  });
  const storedNotice = element("p", { className: "notice", text: "Une clé est déjà enregistrée sur cet ordinateur. Tu peux la garder ou la remplacer." });
  storedNotice.hidden = true;
  const feedback = feedbackArea();
  feedback.hidden = true;
  const continueButton = button("Continuer", context.goNext);
  continueButton.disabled = true;
  const saveButton = element("button", { className: "button button--secondary", text: "Enregistrer la clé", attributes: { type: "submit" } });
  return { input, saveButton, continueButton, storedNotice, feedback };
}

/** Wraps the input in a form so Enter submits it. */
function createApiKeyForm(elements: ApiKeyElements): HTMLFormElement {
  const label = element("label", { className: "label", text: "Clé API", attributes: { for: "api-key" } });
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
    markStoredKey(elements, true);
    showFeedback(elements.feedback, "Clé enregistrée dans le trousseau.", "success");
  } catch (error) {
    showFeedback(elements.feedback, describeInvokeError(error), "error");
  }
}

/** Asks Rust whether a key exists and updates the notice and "Continuer". */
async function refreshStoredKeyState(elements: ApiKeyElements): Promise<void> {
  try {
    const stored = await hasApiKey();
    elements.storedNotice.hidden = !stored;
    markStoredKey(elements, stored);
  } catch (error) {
    showFeedback(elements.feedback, describeInvokeError(error), "error");
  }
}

/** Enables "Continuer" only once a key is stored. */
function markStoredKey(elements: ApiKeyElements, stored: boolean): void {
  elements.continueButton.disabled = !canLeaveApiKeyStep(stored);
}
