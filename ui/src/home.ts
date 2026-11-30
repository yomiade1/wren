// Home: what Wren can do right now (measured checks), spelling suggestions, the last
// dictation and the last seven days, all from real data.

import { $, call, esc, icon, toast, errorText, type Check, type Page } from "./lib.js";
import { ctx, on, changed, keyLabel } from "./ctx.js";

export interface Notice { id: string; message: string; actions: [string, string][] }
interface Suggestion { heard: string; corrected: string; app: string }
interface Stats { dictations: number; words: number; duration_ms: number }

let checks: Check[] = [];

export function renderNotices(target: HTMLElement, notices: Notice[]): void {
  target.innerHTML = notices
    .map(
      (n) => `<div class="callout" role="alert">${icon("alert")}<div><div>${esc(n.message)}</div><div class="acts">${n.actions
        .map(([a, label], i) => `<button type="button" class="btn${i === 0 ? " primary" : ""}" data-notice="${esc(n.id)}" data-act="${esc(a)}">${esc(label)}</button>`)
        .join("")}</div></div></div>`,
    )
    .join("");
  target.hidden = notices.length === 0;
}

export async function noticeClick(e: Event): Promise<void> {
  const b = (e.target as HTMLElement).closest<HTMLElement>("[data-notice]");
  if (!b) return;
  try {
    await call("notice_action", { id: b.dataset.notice, action: b.dataset.act });
    if (b.dataset.act === "restore_backup") toast("Your settings were restored from the backup.");
  } catch (err) {
    toast(errorText(err));
  }
  void loadNotices();
  void changed("config");
}

export async function loadNotices(): Promise<void> {
  const notices = await call<Notice[]>("get_notices").catch(() => []);
  renderNotices($("#home-notices"), notices);
  renderNotices($("#prefs-notices"), notices);
}

function lede(): string {
  const key = `<kbd>${esc(keyLabel(ctx.status?.key))}</kbd>`;
  switch (ctx.config.settings.dictation?.shortcut_mode) {
    case "tap_toggle":
      return `Tap ${key} in any app, speak, and tap it again. The text goes where your cursor is.`;
    case "hold":
      return `Hold ${key} in any app and speak. Release to insert the text where your cursor is.`;
    default:
      return `Hold ${key} in any app and speak. Release to insert the text where your cursor is. Double-tap to keep listening hands-free.`;
  }
}

function renderHero(): void {
  const bad = checks.some((c) => c.level === "bad");
  const pending = checks.some((c) => c.level === "pending");
  $("#h-home").textContent = bad ? "Wren needs your attention" : pending ? "Getting ready…" : ctx.status?.paused ? "Paused" : "Ready when you are";
  $("#home-lede").innerHTML = lede();
}

export async function loadChecks(): Promise<Check[]> {
  checks = await call<Check[]>("get_health").catch(() => []);
  const sym = (l: string): string => (l === "ok" ? icon("check") : l === "pending" ? icon("clock") : icon("alert"));
  $("#home-checks").innerHTML = checks
    .map(
      (c) => `<div class="check ${c.level}"><span class="s" role="img" aria-label="${c.level === "ok" ? "Working" : c.level === "pending" ? "Checking" : c.level === "bad" ? "Not working" : "Attention"}">${sym(c.level)}</span><div><div class="t">${esc(c.title)}</div><div class="d">${esc(c.detail)}</div></div>${
        c.fix ? `<button class="btn${c.level === "bad" || c.level === "warn" ? "" : " ghost"}" type="button" data-fix="${esc(c.fix.action)}" aria-label="${esc(c.fix.label)}: ${esc(c.title)}">${esc(c.fix.label)}</button>` : ""
      }</div>`,
    )
    .join("");
  renderHero();
  return checks;
}

export async function runFix(action: string): Promise<void> {
  if (action.startsWith("page:")) {
    location.hash = action.slice(5);
    return;
  }
  try {
    if (action === "startup_on") {
      await call("startup_set", { on: true });
      toast("Wren will start when you sign in.");
    } else if (action === "resume") {
      await call("set_paused", { paused: false });
    } else if (action === "open_startup_settings") {
      await call("open_place", { which: "startup_settings" });
    } else if (action === "refresh") {
      await loadChecks();
    }
  } catch (e) {
    toast(errorText(e));
  }
  void loadChecks();
}

async function loadSuggestions(): Promise<void> {
  const list = await call<Suggestion[]>("get_suggestions").catch(() => []);
  $("#home-sugg-g").hidden = list.length === 0;
  $("#home-sugg").innerHTML = list
    .map(
      (s) => `<div class="item"><div><span class="t">${esc(s.corrected)}</span> <span class="m">instead of “${esc(s.heard)}”${s.app ? ` · ${esc(s.app)}` : ""}</span></div><div class="a"><button class="btn" type="button" data-sugg="accept" data-h="${esc(s.heard)}" data-c="${esc(s.corrected)}">Remember</button><button class="btn ghost" type="button" data-sugg="dismiss" data-h="${esc(s.heard)}" data-c="${esc(s.corrected)}">Not now</button></div></div>`,
    )
    .join("");
}

async function loadLast(): Promise<void> {
  const box = $("#home-last");
  let page: Page;
  try {
    page = await call<Page>("history_page", { query: { limit: 1 } });
  } catch (e) {
    box.innerHTML = `<p class="hint">${esc(errorText(e))}</p>`;
    return;
  }
  const last = page.entries[0];
  if (!last) {
    box.innerHTML = `<p class="hint">${page.keep_history ? "Nothing dictated yet. Your last dictation will show here, as heard and as written." : "History is off, so Wren keeps nothing after inserting."}</p>`;
    return;
  }
  const preview = await call<{ text: string; rules: string[] }>("format_preview", { text: last.raw }).catch(() => null);
  box.innerHTML = `<div class="pair"><div class="pane heard"><small>As heard</small>${esc(last.raw)}</div><div class="pane"><small>Written${last.app ? ` · ${esc(last.app)}` : ""}</small>${esc(last.text)}</div></div>${
    preview && preview.rules.length ? `<div class="chips" aria-label="Rules that apply with today’s settings">${preview.rules.map((r) => `<span class="pill">${esc(r)}</span>`).join("")}</div>` : ""
  }`;
}

function dayRanges(): [number, number][] {
  const ranges: [number, number][] = [];
  const start = new Date();
  start.setHours(0, 0, 0, 0);
  for (let i = 6; i >= 0; i--) {
    const from = new Date(start);
    from.setDate(start.getDate() - i);
    const to = new Date(from);
    to.setDate(from.getDate() + 1);
    ranges.push([from.getTime(), to.getTime()]);
  }
  return ranges;
}

async function loadWeek(): Promise<void> {
  const box = $("#home-week");
  const ranges = dayRanges();
  let days: Stats[];
  try {
    days = await call<Stats[]>("history_stats", { ranges });
  } catch (e) {
    box.innerHTML = `<p class="hint">${esc(errorText(e))}</p>`;
    return;
  }
  const words = days.reduce((a, d) => a + d.words, 0);
  const count = days.reduce((a, d) => a + d.dictations, 0);
  const minutes = days.reduce((a, d) => a + d.duration_ms, 0) / 60000;
  if (count === 0) {
    box.innerHTML = `<p class="hint">${ctx.config.settings.privacy?.keep_history ? "No dictations in the last 7 days." : "History is off, so there is nothing to count."}</p>`;
    return;
  }
  const wpm = minutes > 0 ? Math.round(words / minutes) : 0;
  const saved = Math.max(0, Math.round(words / 40 - minutes));
  const max = Math.max(1, ...days.map((d) => d.words));
  const names = ranges.map(([from]) => new Date(from).toLocaleDateString(undefined, { weekday: "short" }));
  const long = ranges.map(([from]) => new Date(from).toLocaleDateString(undefined, { weekday: "long" }));
  box.innerHTML = `<div class="stats"><div><b>${words.toLocaleString()}</b><span>words dictated</span></div><div><b>${count.toLocaleString()}</b><span>dictations</span></div><div><b>${wpm || "–"}</b><span>words per minute spoken</span></div><div><b>${saved} min</b><span>saved vs typing at 40 wpm</span></div></div>
  <div class="bars" role="img" aria-label="Words dictated per day: ${days.map((d, i) => `${long[i]} ${d.words}`).join(", ")}">${days
    .map((d, i) => `<div>${d.words}<i data-h="${Math.round((d.words / max) * 100)}"></i>${esc(names[i])}</div>`)
    .join("")}</div>`;
  // Heights through the CSSOM: the content security policy allows no inline styles.
  for (const bar of box.querySelectorAll<HTMLElement>("i[data-h]")) bar.style.height = `${bar.dataset.h}%`;
}

export function initHome(): void {
  $("#home-checks").addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-fix]");
    if (b?.dataset.fix) void runFix(b.dataset.fix);
  });
  $("#home-notices").addEventListener("click", (e) => void noticeClick(e));
  $("#home-sugg").addEventListener("click", async (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-sugg]");
    if (!b) return;
    const args = { heard: b.dataset.h, corrected: b.dataset.c };
    try {
      if (b.dataset.sugg === "accept") {
        await call("suggestion_accept", args);
        toast(`Wren will write “${b.dataset.c}” from now on.`);
      } else {
        await call("suggestion_dismiss", args);
      }
    } catch (err) {
      toast(errorText(err));
    }
  });
  on("health", () => void loadChecks());
  on("status", () => {
    renderHero();
    void loadChecks();
  });
  on("config", renderHero);
  on("history", () => {
    if (ctx.page === "home") {
      void loadLast();
      void loadWeek();
    }
  });
  on("suggestions", () => void loadSuggestions());
  on("notices", () => void loadNotices());
}

export async function showHome(): Promise<void> {
  await Promise.all([loadNotices(), loadChecks(), loadSuggestions(), loadLast(), loadWeek()]);
}
