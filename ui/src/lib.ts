// Shared helpers for the app window and the tray flyout: DOM shortcuts, the backend calls,
// toasts and the confirm dialog. Nothing here talks to the network.

import { tauri } from "./tauri.js";

export const api = tauri();

export const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document): T => {
  const el = root.querySelector<T>(sel);
  if (!el) throw new Error(`missing element ${sel}`);
  return el;
};
export const $$ = <T extends Element = HTMLElement>(sel: string, root: ParentNode = document): T[] =>
  [...root.querySelectorAll<T>(sel)];

export const esc = (s: unknown): string =>
  String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c] ?? c);

export const icon = (name: string): string => `<svg class="i" aria-hidden="true"><use href="#i-${name}"/></svg>`;

/** Every backend failure seen, for the smoke test. */
export const failures: string[] = [];

/** Calls a backend command. Rejections carry a sentence for people. */
export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!api) throw new Error("Wren's backend is not available.");
  try {
    return await api.core.invoke<T>(command, args);
  } catch (e) {
    const message = typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
    failures.push(`${command}: ${message}`);
    throw new Error(message);
  }
}

export async function listen<T>(event: string, handler: (payload: T) => void): Promise<void> {
  if (!api) return;
  await api.event.listen<T>(event, (e) => handler(e.payload));
}

export function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

// --- Settings ------------------------------------------------------------------------------

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
export type Config = { settings: Record<string, Record<string, Json>>; vocabulary: Record<string, Json[]> } & Record<string, Json>;

/** `settings.dictation.sound_cues` -> value. */
export function getPath(config: Config, path: string): Json | undefined {
  let node: Json | undefined = config as unknown as Json;
  for (const part of path.split(".")) {
    if (node === null || typeof node !== "object" || Array.isArray(node)) return undefined;
    node = (node as Record<string, Json>)[part];
  }
  return node;
}

/** A patch that sets one path. */
export function patchFor(path: string, value: Json): Json {
  return path
    .split(".")
    .reverse()
    .reduce<Json>((inner, key) => ({ [key]: inner }), value);
}

export function applyTheme(theme: string): void {
  const root = document.documentElement;
  if (theme === "light" || theme === "dark") root.dataset.theme = theme;
  else delete root.dataset.theme;
}

// --- Toast and dialog ---------------------------------------------------------------------

let toastTimer = 0;
let undoFn: (() => void) | null = null;
let expireFn: (() => void) | null = null;

/** Shows a short message. With `undo`, offers Undo for 5 s; `expire` runs if not undone. */
export function toast(message: string, undo?: () => void, expire?: () => void): void {
  const el = document.getElementById("toast");
  if (!el) return;
  // A previous pending action happens now.
  if (expireFn) {
    const run = expireFn;
    expireFn = null;
    run();
  }
  $("#toast-t").textContent = message;
  undoFn = undo ?? null;
  expireFn = expire ?? null;
  $("#toast-u").hidden = !undo;
  el.hidden = false;
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    el.hidden = true;
    if (expireFn) {
      const run = expireFn;
      expireFn = null;
      run();
    }
  }, undo ? 5000 : 2600);
}

export function initToast(): void {
  const u = document.getElementById("toast-u");
  u?.addEventListener("click", () => {
    expireFn = null;
    undoFn?.();
    undoFn = null;
    $("#toast").hidden = true;
  });
}

/** Runs any pending toast action now (before the window hides). */
export function flushToast(): void {
  if (expireFn) {
    const run = expireFn;
    expireFn = null;
    run();
  }
}

interface DialogButton { label: string; value: string; kind?: "primary" | "danger" }

/** A modal dialog; resolves with the chosen value, or null on Esc. Focus is kept inside it
 * and returned to where it was. `body` is trusted HTML built by the caller. */
export function dialog(title: string, body: string, buttons: DialogButton[], focusFirst = true): Promise<{ value: string | null; box: HTMLElement }> {
  const modal = $("#modal");
  const box = $("#md-box");
  const before = document.activeElement as HTMLElement | null;
  $("#md-h").textContent = title;
  $("#md-d").innerHTML = body;
  $("#md-acts").innerHTML = buttons
    .map((b) => `<button type="button" class="btn${b.kind ? " " + b.kind : ""}" data-v="${esc(b.value)}">${esc(b.label)}</button>`)
    .join("");
  modal.hidden = false;
  const focusables = (): HTMLElement[] =>
    $$<HTMLElement>("input,select,textarea,button", box).filter((e) => !e.hidden && !(e as HTMLButtonElement).disabled);
  const first = focusFirst ? focusables()[0] : $$<HTMLElement>("#md-acts button", box)[0];
  first?.focus();
  return new Promise((resolve) => {
    const done = (value: string | null): void => {
      modal.hidden = true;
      box.removeEventListener("keydown", onKey);
      $("#md-acts").removeEventListener("click", onClick);
      before?.focus();
      resolve({ value, box });
    };
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === "Escape") {
        e.preventDefault();
        done(null);
      } else if (e.key === "Tab") {
        const list = focusables();
        if (list.length === 0) return;
        const i = list.indexOf(document.activeElement as HTMLElement);
        const next = e.shiftKey ? (i <= 0 ? list.length - 1 : i - 1) : (i + 1) % list.length;
        e.preventDefault();
        list[next]?.focus();
      }
    };
    const onClick = (e: Event): void => {
      const b = (e.target as HTMLElement).closest<HTMLElement>("[data-v]");
      if (b) done(b.dataset.v ?? null);
    };
    box.addEventListener("keydown", onKey);
    $("#md-acts").addEventListener("click", onClick);
  });
}

// --- Formatting helpers --------------------------------------------------------------------

export function ago(ms: number, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  const d = new Date(ms);
  const today = new Date(now);
  const time = d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  if (d.toDateString() === today.toDateString()) return time;
  const yesterday = new Date(now - 86_400_000);
  if (d.toDateString() === yesterday.toDateString()) return `Yesterday ${time}`;
  return `${d.toLocaleDateString(undefined, { day: "numeric", month: "short" })} ${time}`;
}

export function clock(ms: number): string {
  const total = Math.floor(ms / 100);
  const tenths = total % 10;
  const secs = Math.floor(total / 10);
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  const h = Math.floor(m / 60);
  const mm = String(m % 60).padStart(2, "0");
  return `${h ? h + ":" : ""}${mm}:${String(s).padStart(2, "0")}.${tenths}`;
}

export function bytes(n: number): string {
  if (n < 1024 * 1024) return `${Math.max(1, Math.round(n / 1024))} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

export interface KeyInfo { id: string; label: string; warning: string | null }
export interface Info {
  version: string; debug_build: boolean; data_dir: string; logs_dir: string;
  keys: KeyInfo[];
  models: { id: string; name: string; languages: string[]; bundled: boolean; installed: boolean; size_mb: number; attribution: string }[];
  languages: [string, string][];
  running_model: string | null; smoke: boolean; debug_indicator: boolean;
  categories: [string, string][]; tones: [string, string][];
}
export interface Status { summary: string; state: string; paused: boolean; key: string; key_label: string; shortcut_ok: boolean; engine_ready: boolean }
export interface Check { id: string; title: string; detail: string; level: "ok" | "warn" | "bad" | "pending"; fix: { label: string; action: string } | null }
export interface Entry { id: number; at_ms: number; app: string; text: string; raw: string; words: number; duration_ms: number; has_audio: boolean; outcome: "inserted" | "copied" | "not_inserted" }
export interface Page { entries: Entry[]; next_before_id: number | null; total: number; keep_history: boolean }
export interface Device { id: string; name: string; is_default: boolean }

/** Maps KeyboardEvent.code to the dictation key ids Wren supports. */
export function keyFromCode(code: string): string | null {
  const map: Record<string, string> = {
    ControlRight: "right_ctrl", AltRight: "right_alt", ShiftRight: "right_shift", MetaRight: "right_win",
    ContextMenu: "menu", CapsLock: "caps_lock", ScrollLock: "scroll_lock",
  };
  if (map[code]) return map[code] ?? null;
  const f = /^F(1[3-9]|2[0-4])$/.exec(code);
  return f ? `f${f[1]}` : null;
}

export function micOptions(select: HTMLSelectElement, devices: Device[], chosen: string | null): void {
  const def = devices.find((d) => d.is_default);
  const opts = [`<option value="">Windows default${def ? ` (${esc(def.name)})` : ""}</option>`];
  for (const d of devices) opts.push(`<option value="${esc(d.id)}">${esc(d.name)}</option>`);
  if (chosen && !devices.some((d) => d.id === chosen)) opts.push(`<option value="${esc(chosen)}">Chosen microphone (not connected)</option>`);
  select.innerHTML = opts.join("");
  select.value = chosen ?? "";
}
