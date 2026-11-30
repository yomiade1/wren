// History: paged from the database as you scroll (rows off screen are not rendered),
// searchable, filterable by app; each entry can be replayed, copied, pasted into the last
// app, or deleted with undo. Clear all asks first.

import { $, call, esc, icon, toast, errorText, dialog, ago, copyText, type Entry, type Page } from "./lib.js";
import { ctx, on } from "./ctx.js";

const PAGE = 50;
let entries: Entry[] = [];
let next: number | null = null;
let loading = false;
let generation = 0;
let timer = 0;
const hidden = new Set<number>();
let audio: HTMLAudioElement | null = null;
let audioUrl = "";
let observer: IntersectionObserver | null = null;

const RETENTION: Record<string, string> = {
  hours24: "for 24 hours", days7: "for 7 days", days30: "for 30 days", latest50: "for the latest 50 dictations", keep: "until you delete it",
};

function lede(): string {
  const p = ctx.config.settings.privacy ?? {};
  if (!p.keep_history) return "History is off: Wren keeps nothing after inserting. Entries from before stay until you clear them.";
  const where = p.encrypt ? "Everything stays on this PC, encrypted for your Windows account." : "Everything stays on this PC.";
  const sound = p.keep_audio ? `Audio is kept ${RETENTION[String(p.audio_retention)] ?? ""}` : "Audio is not kept";
  return `${where} ${sound}; text until you clear it.`;
}

function itemHtml(e: Entry): string {
  const badge = e.outcome === "not_inserted" ? ` · <span class="pill warn">Not inserted</span>` : e.outcome === "copied" ? ` · <span class="pill">Copied</span>` : "";
  return `<div class="item" data-id="${e.id}"><div><div class="m">${esc(ago(e.at_ms))}${e.app ? ` · ${esc(e.app)}` : ""} · ${e.words} word${e.words === 1 ? "" : "s"}${badge}</div><div class="txt">${esc(e.text)}</div>${
    e.raw && e.raw !== e.text ? `<details class="asheard"><summary class="m">As heard</summary><div class="m mono">${esc(e.raw)}</div></details>` : ""
  }</div><div class="a">${
    e.has_audio ? `<button class="btn ghost icon" type="button" aria-label="Play recording" data-play="${e.id}">${icon("play")}</button>` : ""
  }<button class="btn ghost icon" type="button" aria-label="Copy" data-copy="${e.id}">${icon("copy")}</button><button class="btn ghost" type="button" data-paste="${e.id}" aria-label="Paste into the app you were using">Paste</button><button class="btn ghost icon" type="button" aria-label="Delete this dictation" data-del="${e.id}">${icon("trash-2")}</button></div></div>`;
}

function draw(append: Entry[] | null, total: number | null): void {
  const list = $("#h-list");
  const visible = entries.filter((e) => !hidden.has(e.id));
  if (append) {
    list.insertAdjacentHTML("beforeend", append.filter((e) => !hidden.has(e.id)).map(itemHtml).join(""));
  } else {
    const q = $<HTMLInputElement>("#h-q").value.trim();
    const app = $<HTMLSelectElement>("#h-app").value;
    list.innerHTML =
      visible.map(itemHtml).join("") ||
      `<div class="empty">${q || app ? "No dictations match. Try a different word or app." : ctx.config.settings.privacy?.keep_history ? "No history yet. Your dictations will appear here." : "History is off, and nothing is kept."}</div>`;
  }
  if (total !== null) $("#h-count").textContent = total ? `${total.toLocaleString()} dictation${total === 1 ? "" : "s"} kept` : "";
  $("#h-more").textContent = next !== null ? "Loading more as you scroll…" : "";
}

async function load(reset: boolean): Promise<void> {
  if (loading && !reset) return;
  if (!reset && next === null) return;
  const gen = reset ? ++generation : generation;
  loading = true;
  try {
    const page = await call<Page>("history_page", {
      query: {
        text: $<HTMLInputElement>("#h-q").value,
        app: $<HTMLSelectElement>("#h-app").value || null,
        before_id: reset ? null : next,
        limit: PAGE,
      },
    });
    if (gen !== generation) return;
    next = page.next_before_id;
    if (reset) {
      entries = page.entries;
      draw(null, page.total);
    } else {
      entries = entries.concat(page.entries);
      draw(page.entries, page.total);
    }
  } catch (e) {
    $("#h-list").innerHTML = `<div class="empty">${esc(errorText(e))}</div>`;
    next = null;
  } finally {
    loading = false;
  }
}

async function loadApps(): Promise<void> {
  const select = $<HTMLSelectElement>("#h-app");
  const current = select.value;
  const apps = await call<string[]>("history_apps").catch((): string[] => []);
  select.innerHTML = `<option value="">All apps</option>` + apps.map((a) => `<option>${esc(a)}</option>`).join("");
  select.value = apps.includes(current) ? current : "";
}

function find(id: number): Entry | undefined {
  return entries.find((e) => e.id === id);
}

async function play(id: number, button: HTMLElement): Promise<void> {
  if (audio) {
    audio.pause();
    URL.revokeObjectURL(audioUrl);
    const wasThis = audio.dataset.id === String(id);
    audio = null;
    for (const b of document.querySelectorAll<HTMLElement>("[data-play]")) {
      b.innerHTML = icon("play");
      b.setAttribute("aria-label", "Play recording");
    }
    if (wasThis) return;
  }
  try {
    const buffer = await call<ArrayBuffer>("history_recording", { id });
    audioUrl = URL.createObjectURL(new Blob([buffer], { type: "audio/wav" }));
    audio = new Audio(audioUrl);
    audio.dataset.id = String(id);
    button.innerHTML = icon("square");
    button.setAttribute("aria-label", "Stop playing");
    audio.addEventListener("ended", () => {
      button.innerHTML = icon("play");
      button.setAttribute("aria-label", "Play recording");
      URL.revokeObjectURL(audioUrl);
      audio = null;
    });
    await audio.play();
  } catch (e) {
    toast(errorText(e));
  }
}

function remove(id: number): void {
  hidden.add(id);
  document.querySelector(`#h-list .item[data-id="${id}"]`)?.remove();
  // Deleted for real when the Undo offer runs out.
  toast(
    "Dictation deleted",
    () => {
      hidden.delete(id);
      draw(null, null);
    },
    () => {
      hidden.delete(id);
      entries = entries.filter((e) => e.id !== id);
      void call("history_delete", { id }).catch((e) => toast(errorText(e)));
    },
  );
}

export function initHistory(): void {
  $("#h-q").addEventListener("input", () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => void load(true), 200);
  });
  $("#h-app").addEventListener("change", () => void load(true));
  $("#h-list").addEventListener("click", async (ev) => {
    const t = ev.target as HTMLElement;
    const b = t.closest<HTMLElement>("[data-play],[data-copy],[data-paste],[data-del]");
    if (!b) return;
    const id = Number(b.dataset.play ?? b.dataset.copy ?? b.dataset.paste ?? b.dataset.del);
    const entry = find(id);
    if (b.dataset.play) void play(id, b);
    else if (b.dataset.copy && entry) toast((await copyText(entry.text)) ? "Copied" : "Could not copy. Try again.");
    else if (b.dataset.paste && entry) {
      try {
        await call("paste_text", { text: entry.text });
      } catch (e) {
        toast(errorText(e));
      }
    } else if (b.dataset.del) remove(id);
  });
  $("#h-clear").addEventListener("click", async () => {
    const total = await call<Page>("history_page", { query: { limit: 1 } }).then((p) => p.total).catch(() => 0);
    if (!total) {
      toast("History is already empty.");
      return;
    }
    const { value } = await dialog(
      "Clear all history?",
      `<p>This deletes ${total.toLocaleString()} dictation${total === 1 ? "" : "s"} and their recordings from this PC. It cannot be undone.</p>`,
      [
        { label: "Keep history", value: "no" },
        { label: "Delete everything", value: "yes", kind: "danger" },
      ],
    );
    if (value !== "yes") return;
    try {
      await call("history_clear");
      toast("History cleared");
    } catch (e) {
      toast(errorText(e));
    }
    void load(true);
    void loadApps();
  });
  observer = new IntersectionObserver((list) => {
    if (list.some((e) => e.isIntersecting) && ctx.page === "history") void load(false);
  });
  observer.observe($("#h-more"));
  on("history", () => {
    if (ctx.page === "history") {
      void load(true);
      void loadApps();
    }
  });
  on("config", () => {
    if (ctx.page === "history") $("#h-lede").textContent = lede();
  });
}

export async function showHistory(): Promise<void> {
  $("#h-lede").textContent = lede();
  await Promise.all([loadApps(), load(true)]);
}

export function hideHistory(): void {
  if (audio) {
    audio.pause();
    audio = null;
    URL.revokeObjectURL(audioUrl);
  }
}
