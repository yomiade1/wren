// The app window: navigation, settings bound to controls, and the status line, all fed by
// the backend. Pages live in their own modules.

import { $, $$, call, listen, initToast, flushToast, applyTheme, type Config, type Info, type Status, type Json } from "./lib.js";
import { ctx, changed, save, on } from "./ctx.js";
import { initHome, showHome } from "./home.js";
import { initDictation, showDictation, hideDictation } from "./dictation.js";
import { initFormatting, render as renderFormatting } from "./formatting.js";
import { initVocab, showVocab } from "./vocab.js";
import { initTranscribe, transcribeFile } from "./transcribe.js";
import { initHistory, showHistory, hideHistory } from "./history.js";
import { initSettings, showSettings } from "./settings.js";
import { initSetup, openSetup, setupOpen } from "./setup.js";
import { runSmoke } from "./smoke.js";

const PAGES = ["home", "dictation", "formatting", "vocab", "transcribe", "history", "prefs"];

function bindSettings(): void {
  for (const el of $$<HTMLInputElement | HTMLSelectElement>("[data-set]")) {
    const path = el.dataset.set ?? "";
    el.addEventListener("change", () => {
      const value: Json = el instanceof HTMLInputElement && el.type === "checkbox" ? el.checked : el.value;
      void save(path, value);
    });
  }
}

function renderSettings(): void {
  for (const el of $$<HTMLInputElement | HTMLSelectElement>("[data-set]")) {
    let node: unknown = ctx.config;
    for (const part of (el.dataset.set ?? "").split(".")) node = (node as Record<string, unknown> | undefined)?.[part];
    if (el instanceof HTMLInputElement && el.type === "checkbox") el.checked = node === true;
    else el.value = String(node ?? "");
  }
  const keepAudio = ctx.config.settings.privacy?.keep_audio === true;
  $<HTMLSelectElement>("#p-keep").disabled = !keepAudio;
}

function renderStatus(): void {
  const s = ctx.status;
  $("#nav-state-t").textContent = s?.summary ?? "Starting";
  $("#nav-state").title = s?.summary ?? "";
  const dot = $("#nav-dot");
  dot.className = "dot " + (!s ? "" : !s.engine_ready || !s.shortcut_ok ? "bad" : s.paused ? "warn" : ["listening", "locked", "transcribing", "inserting"].includes(s.state) ? "rec" : "ok");
}

let current = "";

async function go(page: string): Promise<void> {
  if (!PAGES.includes(page)) page = "home";
  if (page === current) return;
  if (current === "dictation") hideDictation();
  if (current === "history") hideHistory();
  current = page;
  ctx.page = page;
  for (const p of $$<HTMLElement>(".page")) p.hidden = p.dataset.page !== page;
  for (const b of $$<HTMLElement>(".nav button")) {
    if (b.dataset.p === page) b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
  }
  $("#content").scrollTop = 0;
  renderSettings();
  switch (page) {
    case "home": await showHome(); break;
    case "dictation": await showDictation(); break;
    case "formatting": renderFormatting(); break;
    case "vocab": showVocab(); break;
    case "history": await showHistory(); break;
    case "prefs": await showSettings(); break;
    default: break;
  }
}

export async function goPage(page: string): Promise<void> {
  if (location.hash.slice(1) !== page) location.hash = page;
  await go(page);
}

async function start(): Promise<void> {
  initToast();
  ctx.info = await call<Info>("app_info");
  ctx.config = await call<Config>("get_config");
  ctx.status = await call<Status>("get_status").catch(() => null);
  applyTheme(String(ctx.config.settings.general?.theme ?? "system"));

  bindSettings();
  initHome();
  initDictation();
  initFormatting();
  initVocab();
  initTranscribe();
  initHistory();
  initSettings();
  initSetup();

  document.addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-p]");
    if (b?.dataset.p) void goPage(b.dataset.p);
  });
  window.addEventListener("hashchange", () => void go(location.hash.slice(1)));
  await listen<string>("wren:changed", (what) => void changed(what));
  await listen<string>("wren:go", (page) => void goPage(page));
  // A file from Explorer's "Transcribe with Wren" or a second start. Also asked for once
  // below, in case it was handed over before this page was listening.
  const openHandedOver = async (): Promise<void> => {
    const path = await call<string | null>("take_pending_file").catch(() => null);
    if (!path) return;
    await goPage("transcribe");
    transcribeFile(path);
  };
  await listen("wren:open-file", () => void openHandedOver());
  on("status", renderStatus);
  on("config", renderSettings);
  // A pending undo is committed if the window is hidden to the tray.
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      flushToast();
      hideDictation();
    } else if (current === "dictation") {
      void showDictation();
    }
  });
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !setupOpen() && $("#modal").hidden && document.activeElement === document.body) {
      void call("hide_window");
    }
  });

  renderStatus();
  await go(location.hash.slice(1) || "home");
  if (!ctx.config.settings.general?.setup_completed) openSetup(() => void go("home"));
  $("#setup-again").addEventListener("click", () => openSetup(() => void showSettings()));
  void openHandedOver();
  if (ctx.info.smoke) void runSmoke(goPage);
}

void start().catch((e) => {
  document.body.textContent = `Wren could not start its window: ${String(e)}`;
});
