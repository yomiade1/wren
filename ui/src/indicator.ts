// Recording indicator page. Draws the view sent by the HUD thread (crates/wren-app/src/indicator.rs)
// and reports back: its height after drawing, and which button was used. All state lives in
// Rust; this page only renders it.

import { tauri } from "./tauri.js";

type Kind =
  | "listening" | "locked" | "transcribing" | "inserting" | "review" | "inserted"
  | "nothing_heard" | "cant_paste" | "no_microphone" | "recognition_failed";

interface Button { action: string; label: string; key: string | null; primary: boolean }
interface View {
  kind: Kind;
  title: string;
  meta: string | null;
  detail: string | null;
  text: string | null;
  buttons: Button[];
  announce: string;
  wants_focus: boolean;
  hide_after_ms: number | null;
}
interface Layout { width: number; caption_lines: number; edge: boolean }
interface ViewMsg { seq: number; view: View | null; layout: Layout; fresh: boolean }

const api = tauri();
const $ = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;
const hud = $<HTMLDivElement>("hud");
const icon = $<HTMLSpanElement>("icon");
const title = $<HTMLSpanElement>("title");
const meta = $<HTMLSpanElement>("meta");
const caption = $<HTMLDivElement>("caption");
const captionText = $<HTMLSpanElement>("caption-text");
const detail = $<HTMLParagraphElement>("detail");
const editor = $<HTMLDivElement>("editor");
const text = $<HTMLTextAreaElement>("text");
const kept = $<HTMLParagraphElement>("kept");
const acts = $<HTMLDivElement>("acts");
const announce = $<HTMLDivElement>("announce");

const BARS = 22;
const SVG_NS = "http://www.w3.org/2000/svg";
const GLYPHS: Record<string, string> = {
  check: "M9 12l2 2 4-4M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z",
  alert: "M12 9v4m0 4h.01M10.3 3.9L1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z",
};

let current: View | null = null;
let seq = 0;
let started = 0;
let clock: number | undefined;
let levels: number[] = [];
let wave: HTMLElement[] = [];
let meterFill: HTMLElement | null = null;

function invoke(command: string, args?: Record<string, unknown>): void {
  api?.core.invoke(command, args).catch(() => {
    // The HUD thread logs; nothing useful to do here.
  });
}

function glyph(name: string, cls: string): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", `glyph ${cls}`);
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "2");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  const path = document.createElementNS(SVG_NS, "path");
  path.setAttribute("d", GLYPHS[name] ?? "");
  svg.append(path);
  return svg;
}

function el(tag: string, cls: string): HTMLElement {
  const node = document.createElement(tag);
  node.className = cls;
  return node;
}

function drawIcon(kind: Kind): void {
  icon.replaceChildren();
  wave = [];
  meterFill = null;
  if (kind === "listening" || kind === "locked") {
    icon.append(el("span", "rec"));
    const w = el("span", "wave");
    for (let i = 0; i < BARS; i++) {
      const bar = el("i", "");
      w.append(bar);
      wave.push(bar);
    }
    const m = el("span", "meter");
    meterFill = el("i", "");
    m.append(meterFill);
    icon.append(w, m);
    drawLevels();
  } else if (kind === "transcribing" || kind === "inserting") {
    icon.append(el("span", "spin"));
  } else if (kind === "inserted") {
    icon.append(glyph("check", "ok"));
  } else if (kind !== "review") {
    icon.append(glyph("alert", "warn"));
  }
}

function drawLevels(): void {
  wave.forEach((bar, i) => {
    const level = levels[levels.length - BARS + i] ?? 0;
    bar.style.height = `${Math.round(15 + level * 85)}%`;
  });
  if (meterFill) meterFill.style.width = `${Math.round((levels[levels.length - 1] ?? 0) * 100)}%`;
}

function drawButtons(buttons: Button[]): void {
  acts.replaceChildren(
    ...buttons.map((b) => {
      const button = el("button", b.primary ? "hb p" : "hb") as HTMLButtonElement;
      button.type = "button";
      button.dataset.action = b.action;
      button.append(b.label);
      if (b.key) {
        const kbd = document.createElement("kbd");
        kbd.textContent = b.key;
        button.append(" ", kbd);
      }
      return button;
    }),
  );
}

function tick(): void {
  const s = Math.floor((performance.now() - started) / 1000);
  meta.textContent = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

function stopClock(): void {
  if (clock !== undefined) window.clearInterval(clock);
  clock = undefined;
}

function say(sentence: string): void {
  // Clear first so the same sentence twice is still announced.
  announce.textContent = "";
  window.requestAnimationFrame(() => {
    announce.textContent = sentence;
  });
}

function render(msg: ViewMsg): void {
  seq = msg.seq;
  const view = msg.view;
  const before = current;
  current = view;
  document.documentElement.style.setProperty("--lines", String(msg.layout.caption_lines));
  hud.classList.toggle("edge", msg.layout.edge);

  if (!view) {
    // Hidden: stop everything that moves.
    stopClock();
    levels = [];
    hud.hidden = true;
    icon.replaceChildren();
    wave = [];
    meterFill = null;
    announce.textContent = "";
    return;
  }

  const listening = view.kind === "listening" || view.kind === "locked";
  const wasListening = before?.kind === "listening" || before?.kind === "locked";
  if (listening && (msg.fresh || !wasListening)) {
    started = performance.now();
    levels = [];
    captionText.textContent = "Speak now…";
  }
  if (before?.kind !== view.kind || msg.fresh) drawIcon(view.kind);

  title.textContent = view.title;
  if (listening) {
    if (clock === undefined) clock = window.setInterval(tick, 500);
    tick();
  } else {
    stopClock();
    meta.textContent = view.meta ?? "";
  }
  caption.hidden = !listening;
  detail.hidden = !view.detail;
  detail.textContent = view.detail ?? "";

  const review = view.kind === "review";
  editor.hidden = !review;
  if (review && (before?.kind !== "review" || msg.fresh)) {
    text.value = view.text ?? "";
  }
  kept.hidden = review || !view.text;
  kept.textContent = review ? "" : view.text ?? "";

  drawButtons(view.buttons);
  hud.hidden = false;
  if (before?.announce !== view.announce || msg.fresh) say(view.announce);
  measure();
}

function measure(): void {
  const height = Math.ceil(hud.getBoundingClientRect().height);
  if (height > 0) invoke("hud_measured", { seq, height });
}

function setCaption(partial: string): void {
  const words = partial.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return;
  const head = words.slice(0, -2).join(" ");
  const tail = words.slice(-2).join(" ");
  const bold = document.createElement("b");
  bold.textContent = tail;
  captionText.replaceChildren(head ? `${head} ` : "", bold);
}

function act(action: string): void {
  if (!current?.buttons.some((b) => b.action === action)) return;
  const withText = action === "insert" || action === "copy";
  invoke("hud_action", { action, text: withText ? text.value : null });
}

acts.addEventListener("click", (event) => {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>("button[data-action]");
  if (button?.dataset.action) act(button.dataset.action);
});

document.addEventListener("keydown", (event) => {
  if (current?.kind !== "review") return;
  if (event.key === "Enter" && event.target === text && !event.shiftKey) {
    event.preventDefault();
    act("insert");
  } else if (event.key === "Escape") {
    // Normally the keyboard hook takes Esc first and cancels the session.
    event.preventDefault();
    act("discard");
  }
});

function focusEditor(): void {
  if (current?.kind !== "review") return;
  text.focus();
  text.setSelectionRange(text.value.length, text.value.length);
}

window.addEventListener("focus", focusEditor);
new ResizeObserver(() => {
  if (!hud.hidden) measure();
}).observe(hud);

async function start(): Promise<void> {
  if (!api) return;
  await api.event.listen<ViewMsg>("hud:view", (e) => render(e.payload));
  await api.event.listen<number>("hud:level", (e) => {
    levels.push(Math.max(0, Math.min(1, e.payload)));
    if (levels.length > BARS) levels = levels.slice(-BARS);
    drawLevels();
  });
  await api.event.listen<string>("hud:caption", (e) => setCaption(e.payload));
  await api.event.listen<boolean>("hud:focus", () => focusEditor());
  invoke("hud_ready");
}

void start();

export {};
