// Tiny DOM builders; text always goes through `textContent`, never `innerHTML`.

/** Options accepted by `element`. */
export interface ElementOptions {
  className?: string;
  text?: string;
  attributes?: Record<string, string>;
}

/** Creates an element with optional class, text, attributes and children. */
export function element<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  options: ElementOptions = {},
  children: Node[] = [],
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (options.className) {
    node.className = options.className;
  }
  if (options.text !== undefined) {
    node.textContent = options.text;
  }
  for (const [name, value] of Object.entries(options.attributes ?? {})) {
    node.setAttribute(name, value);
  }
  node.append(...children);
  return node;
}

/** Visual weight of a button. */
export type ButtonVariant = "primary" | "secondary" | "link";

/** Creates a `type="button"` button wired to `onClick`. */
export function button(label: string, onClick: () => void, variant: ButtonVariant = "primary"): HTMLButtonElement {
  const node = element("button", { className: `button button--${variant}`, text: label });
  node.type = "button";
  node.addEventListener("click", onClick);
  return node;
}

/** Kind of feedback shown under a form or action. */
export type FeedbackTone = "info" | "success" | "error";

/** Live region announcing feedback to screen readers too. */
export function feedbackArea(): HTMLParagraphElement {
  return element("p", { className: "feedback", attributes: { role: "status", "aria-live": "polite" } });
}

/** Replaces the feedback text and tone (empty text hides it). */
export function showFeedback(area: HTMLElement, text: string, tone: FeedbackTone): void {
  area.textContent = text;
  area.dataset.tone = tone;
  area.hidden = text.length === 0;
}

/** Disables a button and shows a busy label while `task` runs, then restores it. */
export async function runWhileBusy<T>(target: HTMLButtonElement, busyLabel: string, task: () => Promise<T>): Promise<T> {
  const idleLabel = target.textContent ?? "";
  target.disabled = true;
  target.textContent = busyLabel;
  try {
    return await task();
  } finally {
    target.disabled = false;
    target.textContent = idleLabel;
  }
}
