// DOM side of the bubble: finds the static elements of index.html and paints a view model
// onto them. No Tauri access and no decisions: all logic lives in viewModel.ts.

import { errorActionsKey, type BubbleViewModel, type ErrorActionButton } from "./viewModel";

/** Static elements of the bubble markup. */
export interface BubbleElements {
  root: HTMLElement;
  term: HTMLElement;
  noContextBadge: HTMLElement;
  closeButton: HTMLButtonElement;
  loading: HTMLElement;
  text: HTMLElement;
  error: HTMLElement;
  errorActions: HTMLElement;
  simpler: HTMLButtonElement;
  rateUp: HTMLButtonElement;
  rateDown: HTMLButtonElement;
  copy: HTMLButtonElement;
}

/** Data attribute carrying the action id on dynamically built error buttons. */
export const ERROR_ACTION_ATTRIBUTE = "data-action";

/** Returns the element with this id, or null when the markup is incomplete. */
function findElement<T extends HTMLElement>(doc: Document, id: string): T | null {
  return doc.getElementById(id) as T | null;
}

/** Collects every bubble element; null if any is missing (the caller logs and gives up). */
export function queryBubbleElements(doc: Document): BubbleElements | null {
  const elements = {
    root: findElement(doc, "bubble"),
    term: findElement(doc, "bubble-term"),
    noContextBadge: findElement(doc, "bubble-no-context"),
    closeButton: findElement<HTMLButtonElement>(doc, "bubble-close"),
    loading: findElement(doc, "bubble-loading"),
    text: findElement(doc, "bubble-text"),
    error: findElement(doc, "bubble-error"),
    errorActions: findElement(doc, "bubble-error-actions"),
    simpler: findElement<HTMLButtonElement>(doc, "bubble-simpler"),
    rateUp: findElement<HTMLButtonElement>(doc, "bubble-rate-up"),
    rateDown: findElement<HTMLButtonElement>(doc, "bubble-rate-down"),
    copy: findElement<HTMLButtonElement>(doc, "bubble-copy"),
  };
  // Every field must exist for the renderer to work.
  const complete = Object.values(elements).every((element) => element !== null);
  return complete ? (elements as BubbleElements) : null;
}

/** Paints the whole view model onto the bubble. */
export function renderBubble(elements: BubbleElements, view: BubbleViewModel): void {
  elements.root.hidden = !view.visible;
  renderHeader(elements, view);
  renderBody(elements, view);
  renderFooter(elements, view);
}

/** Title and "sans contexte" badge. */
function renderHeader(elements: BubbleElements, view: BubbleViewModel): void {
  elements.term.textContent = view.title;
  // An empty term (some capture errors) would leave a blank title line.
  elements.term.hidden = view.title.length === 0;
  elements.noContextBadge.hidden = !view.showNoContextBadge;
}

/** Loading line, streamed text and error block. */
function renderBody(elements: BubbleElements, view: BubbleViewModel): void {
  elements.loading.hidden = !view.showLoading;
  // textContent (never innerHTML): the AI answer is untrusted text.
  elements.text.textContent = view.definitionText;
  elements.text.hidden = view.definitionText.length === 0;
  elements.error.textContent = view.errorMessage ?? "";
  elements.error.hidden = view.errorMessage === null;
  renderErrorActions(elements.errorActions, view.errorActions);
}

/** Rebuilds the error buttons only when the set of actions changed. */
function renderErrorActions(container: HTMLElement, actions: ErrorActionButton[]): void {
  const key = errorActionsKey(actions);
  if (container.dataset.actionsKey === key) return;
  container.dataset.actionsKey = key;
  container.replaceChildren(...actions.map(createErrorActionButton));
  container.hidden = actions.length === 0;
}

/** Creates one mouse-only error button tagged with its action id. */
function createErrorActionButton(action: ErrorActionButton): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "bubble__button";
  button.tabIndex = -1;
  button.textContent = action.label;
  button.setAttribute(ERROR_ACTION_ATTRIBUTE, action.id);
  return button;
}

/** "Plus simple", rating thumbs (with pressed state) and copy button. */
function renderFooter(elements: BubbleElements, view: BubbleViewModel): void {
  elements.simpler.hidden = !view.showSimpler;
  renderToggleButton(elements.rateUp, view.showRating, view.ratedUp);
  renderToggleButton(elements.rateDown, view.showRating, view.ratedDown);
  elements.copy.hidden = !view.showCopy;
  elements.copy.textContent = view.copyLabel;
}

/** Shows/hides a toggle button and reflects whether it is pressed. */
function renderToggleButton(button: HTMLButtonElement, visible: boolean, pressed: boolean): void {
  button.hidden = !visible;
  button.setAttribute("aria-pressed", String(pressed));
  button.classList.toggle("is-pressed", pressed);
}
