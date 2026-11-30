// UI smoke test (`wren.exe --ui-smoke <report>`), run in CI. Walks first-run setup and every
// page at the default and the minimum window size, against the real backend, and checks:
// every control has an accessible name, nothing overflows sideways, no invented sample data,
// no script errors, and no backend call failed for a wiring reason (unknown command, bad
// arguments). Backend calls that fail because of the machine (no microphone on a CI runner)
// are listed but are not failures.

import { $, $$, call, failures as backendFailures } from "./lib.js";
import { checkNames } from "./a11y.js";
import { setupOpen, setupStep } from "./setup.js";

const PAGES = ["home", "dictation", "formatting", "vocab", "transcribe", "history", "prefs"];
const SIZES: [number, number][] = [[1040, 720], [400, 480]];

const wait = (ms: number): Promise<void> => new Promise((r) => window.setTimeout(r, ms));

function wiring(failures: string[]): void {
  for (const f of backendFailures) {
    if (/not found|invalid args|missing required|unknown variant|invalid type/i.test(f)) failures.push(`backend wiring: ${f}`);
  }
}

export async function runSmoke(goPage: (page: string) => Promise<void>): Promise<void> {
  const failures: string[] = [];
  const checked: string[] = [];
  window.addEventListener("error", (e) => failures.push(`script error: ${e.message}`));
  window.addEventListener("unhandledrejection", (e) => failures.push(`unhandled rejection: ${String(e.reason)}`));
  try {
    await wait(800);
    if (setupOpen()) {
      for (let i = 0; i < 5; i++) {
        await wait(500);
        const step = setupStep();
        if (!$("#su-h").textContent?.trim()) failures.push(`setup step ${step + 1}: no heading`);
        checkNames($("#setup"), `setup step ${step + 1}`, failures);
        checked.push(`setup step ${step + 1}`);
        if (step === 4) {
          // Never touch the real Run key from a test.
          $<HTMLInputElement>("#su-start").checked = false;
        }
        $("#su-next").click();
      }
      await wait(800);
      if (setupOpen()) failures.push("setup did not close after Finish");
    } else {
      failures.push("setup was not shown on first run");
    }
    for (const [w, h] of SIZES) {
      await call("smoke_resize", { width: w, height: h });
      await wait(400);
      for (const page of PAGES) {
        await goPage(page);
        await wait(500);
        const section = $(`.page[data-page="${page}"]`);
        if (section.hidden) failures.push(`${page}: not shown`);
        if (!section.querySelector("h2")?.textContent?.trim()) failures.push(`${page}: no heading`);
        const n = checkNames(document, `${page} at ${w}px`, failures);
        const content = $("#content");
        if (content.scrollWidth > content.clientWidth + 1) failures.push(`${page} at ${w}px: content scrolls sideways (${content.scrollWidth} > ${content.clientWidth})`);
        if (document.documentElement.scrollWidth > window.innerWidth + 1) failures.push(`${page} at ${w}px: the window scrolls sideways`);
        if (/sample data|lorem ipsum|Jabra|Priya/i.test(section.innerText)) failures.push(`${page}: shows invented sample data`);
        checked.push(`${page} at ${w}x${h} (${n} controls)`);
      }
    }
    // The text box in the vocabulary form and a toast round trip.
    await goPage("vocab");
    const term = "WrenSmokeTerm";
    $<HTMLInputElement>("#v-a").value = term;
    $<HTMLFormElement>("#v-form").requestSubmit();
    await wait(600);
    if (!$("#v-list").textContent?.includes(term)) failures.push("vocabulary: adding a term did not show it");
    const del = $$<HTMLElement>("#v-list [data-vd]").find((b) => b.getAttribute("aria-label") === `Delete ${term}`);
    del?.click();
    await wait(600);
    if ($("#v-list").textContent?.includes(term)) failures.push("vocabulary: deleting a term did not remove it");
    checked.push("vocabulary add and delete");
    wiring(failures);
  } catch (e) {
    failures.push(`smoke test stopped: ${String(e)}`);
  }
  await call("smoke_report", { report: { checked, failures, backend_errors: backendFailures } });
}
