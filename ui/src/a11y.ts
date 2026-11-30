// Accessibility checks shared by the smoke tests of the app window and the flyout.

import { $$ } from "./lib.js";

export function accessibleName(el: HTMLElement): string {
  const aria = el.getAttribute("aria-label");
  if (aria?.trim()) return aria.trim();
  const by = el.getAttribute("aria-labelledby");
  if (by) {
    const text = by.split(/\s+/).map((id) => document.getElementById(id)?.textContent ?? "").join(" ").trim();
    if (text) return text;
  }
  const labels = (el as HTMLInputElement).labels;
  if (labels && labels.length) {
    const text = [...labels].map((l) => l.textContent ?? "").join(" ").trim();
    if (text) return text;
  }
  if (el.tagName === "BUTTON" || el.getAttribute("role") === "tab") {
    const text = (el.textContent ?? "").trim();
    if (text) return text;
  }
  return (el.getAttribute("title") ?? "").trim();
}

function visible(el: HTMLElement): boolean {
  return el.checkVisibility ? el.checkVisibility() : el.offsetParent !== null;
}

export function checkNames(scope: ParentNode, where: string, failures: string[]): number {
  let count = 0;
  for (const el of $$<HTMLElement>("button, input:not([type=hidden]), select, textarea, [role=tab]", scope)) {
    if (!visible(el) && !(el instanceof HTMLInputElement && el.type === "radio" && el.closest(".seg, .screen, .cards"))) continue;
    count++;
    if (!accessibleName(el)) failures.push(`${where}: a ${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ""} has no accessible name`);
  }
  return count;
}
