// Dictation page: the key (chosen from a list or by pressing it), mode, microphone with a live
// level meter, indicator position and size, and what happens after speaking.

import { $, $$, call, esc, listen, toast, errorText, micOptions, keyFromCode, type Device } from "./lib.js";
import { ctx, on, save, keyLabel } from "./ctx.js";

let capturing = false;
let wasPaused = false;
let meterRun = 0;

const MODE_TEXT: Record<string, string> = {
  hold: "Hold: speak while the key is down, release to insert.",
  hold_and_lock: "Hold: speak while the key is down. Lock: double-tap to keep listening, tap once to finish.",
  tap_toggle: "Tap once to start listening, tap again to finish.",
};

const POSITIONS: Record<string, string> = {
  top_edge: "Top edge", top_left: "Top left", top_center: "Top center", top_right: "Top right",
  bottom_left: "Bottom left", bottom_center: "Bottom center", bottom_right: "Bottom right",
};

export function render(): void {
  const d = ctx.config.settings.dictation ?? {};
  const keySel = $<HTMLSelectElement>("#key-sel");
  if (!keySel.options.length) {
    keySel.innerHTML = ctx.info.keys.map((k) => `<option value="${esc(k.id)}">${esc(k.label)}</option>`).join("");
  }
  keySel.value = String(d.shortcut_key);
  const warning = ctx.info.keys.find((k) => k.id === d.shortcut_key)?.warning;
  $("#key-warn").hidden = !warning;
  $("#key-warn-t").textContent = warning ?? "";
  for (const r of $$<HTMLInputElement>("input[name=mode]")) r.checked = r.value === d.shortcut_mode;
  $("#mode-d").textContent = MODE_TEXT[String(d.shortcut_mode)] ?? "";
  for (const r of $$<HTMLInputElement>("input[name=pos]")) r.checked = r.value === d.indicator_position;
  $("#pos-l").textContent = POSITIONS[String(d.indicator_position)] ?? "";
  for (const r of $$<HTMLInputElement>("input[name=hsz]")) r.checked = r.value === d.indicator_size;
  $<HTMLSelectElement>("#sil").value = d.silence_stop_ms === null ? "never" : nearest(Number(d.silence_stop_ms), [1000, 2000, 5000]);
  $<HTMLSelectElement>("#maxlen").value = nearest(Number(d.max_session_seconds), [60, 180, 600]);
}

/** The closest listed value, so a hand-edited setting still shows sensibly. */
function nearest(value: number, list: number[]): string {
  return String(list.reduce((best, v) => (Math.abs(v - value) < Math.abs(best - value) ? v : best), list[0] ?? value));
}

async function loadMics(): Promise<void> {
  const select = $<HTMLSelectElement>("#mic");
  try {
    const devices = await call<Device[]>("microphones");
    micOptions(select, devices, (ctx.config.settings.dictation?.microphone as string | null) ?? null);
    $("#meter-d").textContent = devices.length
      ? "Speak to check. A flat meter means Windows is not giving Wren any signal."
      : "No microphone found. Connect one, or allow desktop apps to use it in Windows privacy settings.";
  } catch (e) {
    select.innerHTML = `<option value="">Windows default</option>`;
    $("#meter-d").textContent = errorText(e);
  }
}

export async function startMeter(meter: HTMLElement, microphone: string | null, note?: HTMLElement): Promise<void> {
  try {
    meterRun = await call<number>("mic_monitor_start", { microphone });
    meter.dataset.run = String(meterRun);
  } catch (e) {
    if (note) note.textContent = errorText(e);
  }
}

export function stopMeter(): void {
  meterRun = 0;
  void call("mic_monitor_stop").catch(() => undefined);
}

export function setMeter(meter: HTMLElement, value: number): void {
  const pct = Math.round(Math.min(1, Math.max(0, value)) * 100);
  const bar = meter.querySelector<HTMLElement>("i");
  if (bar) bar.style.width = `${pct}%`;
  meter.setAttribute("aria-valuenow", String(pct));
}

export function currentMeterRun(): number {
  return meterRun;
}

async function setKey(id: string): Promise<void> {
  if (await save("settings.dictation.shortcut_key", id)) {
    toast(`Dictation key: ${keyLabel(id)}`);
  }
}

async function endCapture(): Promise<void> {
  if (!capturing) return;
  capturing = false;
  $("#key-set").textContent = "Press a key…";
  $("#key-msg").textContent = "";
  if (!wasPaused) await call("set_paused", { paused: false }).catch(() => undefined);
}

export function initDictation(): void {
  $<HTMLSelectElement>("#key-sel").addEventListener("change", (e) => void setKey((e.target as HTMLSelectElement).value));
  $("#key-set").addEventListener("click", async () => {
    if (capturing) {
      await endCapture();
      return;
    }
    // While choosing, the current key must reach this window, so the shortcut is paused.
    wasPaused = ctx.status?.paused ?? false;
    if (!wasPaused) await call("set_paused", { paused: true }).catch(() => undefined);
    capturing = true;
    $("#key-set").textContent = "Cancel";
    $("#key-msg").textContent = "Press the key you want to use, or Esc to cancel. The shortcut is paused until you do.";
  });
  document.addEventListener(
    "keydown",
    (e) => {
      if (!capturing) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        void endCapture();
        return;
      }
      const id = keyFromCode(e.code);
      if (!id) {
        $("#key-msg").textContent = `${e.code || e.key} cannot be the dictation key: it is used for typing. Try Right Ctrl, Caps Lock, the Menu key or F13 to F24.`;
        return;
      }
      void endCapture().then(() => setKey(id));
    },
    true,
  );
  window.addEventListener("blur", () => void endCapture());

  for (const r of $$<HTMLInputElement>("input[name=mode]")) r.addEventListener("change", () => void save("settings.dictation.shortcut_mode", r.value));
  for (const r of $$<HTMLInputElement>("input[name=pos]")) r.addEventListener("change", () => void save("settings.dictation.indicator_position", r.value));
  for (const r of $$<HTMLInputElement>("input[name=hsz]")) r.addEventListener("change", () => void save("settings.dictation.indicator_size", r.value));
  $<HTMLSelectElement>("#sil").addEventListener("change", (e) => {
    const v = (e.target as HTMLSelectElement).value;
    void save("settings.dictation.silence_stop_ms", v === "never" ? null : Number(v));
  });
  $<HTMLSelectElement>("#maxlen").addEventListener("change", (e) => void save("settings.dictation.max_session_seconds", Number((e.target as HTMLSelectElement).value)));
  $<HTMLSelectElement>("#mic").addEventListener("change", async (e) => {
    const v = (e.target as HTMLSelectElement).value;
    await save("settings.dictation.microphone", v || null);
    if (ctx.page === "dictation") void startMeter($("#dict-meter"), v || null, $("#meter-d"));
  });

  const meter = $("#dict-meter");
  void listen<{ run: number; meter: number }>("mic:level", (p) => {
    if (p.run === meterRun && ctx.page === "dictation") setMeter(meter, p.meter);
  });
  void listen<{ run: number; reason: string }>("mic:ended", (p) => {
    if (p.run !== meterRun || ctx.page !== "dictation") return;
    if (p.reason === "limit") void startMeter(meter, (ctx.config.settings.dictation?.microphone as string | null) ?? null);
    else {
      setMeter(meter, 0);
      $("#meter-d").textContent = p.reason === "device_lost" ? "The microphone was disconnected." : "Windows stopped the microphone.";
    }
  });
  on("config", () => {
    if (ctx.page === "dictation") render();
  });
}

export async function showDictation(): Promise<void> {
  render();
  await loadMics();
  setMeter($("#dict-meter"), 0);
  await startMeter($("#dict-meter"), (ctx.config.settings.dictation?.microphone as string | null) ?? null, $("#meter-d"));
}

export function hideDictation(): void {
  void endCapture();
  stopMeter();
}
