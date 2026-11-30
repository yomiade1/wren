// First-run setup: five steps that check what dictation depends on, for real. The
// microphone step shows the live level and says when a voice was heard; the key step
// checks the key reaches Wren; the try-it step runs a real dictation into a text box here.

import { $, $$, call, esc, icon, listen, toast, errorText, micOptions, keyFromCode, type Device } from "./lib.js";
import { ctx, save, keyLabel } from "./ctx.js";
import { startMeter, stopMeter, setMeter, currentMeterRun } from "./dictation.js";

let step = 0;
let heard = false;
let keySeen: string | null = null;
/** Whether the person had paused the shortcut before setup, and what setup last asked for. */
let pausedBefore = false;
let requested: boolean | null = null;
let onDone: (() => void) | null = null;

const COUNT = 5;

function keyCards(current: string): string {
  const cards: [string, string, string][] = [
    ["right_ctrl", "Right Ctrl", "Recommended. Works on every layout."],
    ["caps_lock", "Caps Lock", "Easy to reach. Caps Lock itself stops working while it is Wren’s key."],
  ];
  const other = !cards.some(([id]) => id === current);
  return `<div class="cards" role="radiogroup" aria-label="Dictation key">${cards
    .map(([id, name, note]) => `<label class="card"><input type="radio" name="su-key" value="${id}"${current === id ? " checked" : ""}><b>${name}</b><small>${note}</small></label>`)
    .join("")}<label class="card"><input type="radio" name="su-key" value="other"${other ? " checked" : ""}><b>Another key</b><small>Choose below.</small></label></div>
    <select id="su-other" aria-label="Another dictation key"${other ? "" : " hidden"}>${ctx.info.keys
      .filter((k) => !cards.some(([id]) => id === k.id))
      .map((k) => `<option value="${esc(k.id)}"${k.id === current ? " selected" : ""}>${esc(k.label)}</option>`)
      .join("")}</select>`;
}

function body(): string {
  const key = String(ctx.config.settings.dictation?.shortcut_key ?? "right_ctrl");
  switch (step) {
    case 0:
      return `<h2 id="su-h">Type with your voice, anywhere in Windows</h2><p>Wren listens only while you hold a key, turns what you say into clean text on this PC, and puts it where your cursor is. Setup takes about a minute.</p>
      <div class="rows"><div class="check"><span class="s">${icon("lock")}</span><div><div class="t">Private by design</div><div class="d">Audio and text never leave this computer.</div></div></div><div class="check"><span class="s">${icon("keyboard")}</span><div><div class="t">One key</div><div class="d">Hold to talk, release to insert, Esc to cancel.</div></div></div></div>`;
    case 1:
      return `<h2 id="su-h">Check your microphone</h2><p>Say a few words. The meter should move.</p>
      <select id="su-mic" aria-label="Microphone"></select>
      <div class="meter wide" id="su-meter" role="meter" aria-label="Live input level" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><i></i></div>
      <div id="su-heard" role="status" aria-live="polite">${heard ? `<span class="pill ok">${icon("check")} We can hear you</span>` : `<span class="hint">Waiting for your voice…</span>`}</div>
      <p class="hint" id="su-mic-note">Silent? Allow desktop apps to use the microphone in Windows privacy settings. <button class="btn ghost link" type="button" id="su-privacy">Open privacy settings</button></p>`;
    case 2:
      return `<h2 id="su-h">Choose your dictation key</h2><p>Pick a key you do not use for typing. You can change it later.</p>${keyCards(key)}
      <div class="callout" id="su-warn" hidden>${icon("alert")}<span id="su-warn-t"></span></div>
      <div id="su-keycheck" role="status" aria-live="polite">${keySeen === key ? `<span class="pill ok">${icon("check")} Wren saw ${esc(keyLabel(key))}</span>` : `<span class="hint">Press ${esc(keyLabel(key))} once to check it reaches Wren.</span>`}</div>
      <div class="rows"><div class="row"><div><div class="t" id="su-lang-t">Spoken language</div><div class="d">Languages the speech model understands.</div></div><div class="c"><select id="su-lang" aria-labelledby="su-lang-t"></select></div></div></div>`;
    case 3:
      return `<h2 id="su-h">Try it</h2><p>Hold the button, say a sentence, and let go. Wren transcribes it on this PC and shows what it heard and what it would write. Nothing is typed anywhere.</p>
      <button class="btn primary hold" type="button" id="su-hold" aria-pressed="false" aria-describedby="su-hold-d">${icon("mic")}Hold to dictate</button>
      <p class="hint" id="su-hold-d">Hold with the mouse, or hold Space or Enter while the button is focused.</p>
      <div class="meter wide" id="su-pmeter" role="meter" aria-label="Live input level" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><i></i></div>
      <div id="su-result" role="status" aria-live="polite"><span class="hint">${ctx.status?.engine_ready ? "Waiting for you…" : "The speech engine is still loading. Try again in a moment."}</span></div>
      <div class="pair"><div class="pane heard"><small>As heard</small><span id="su-h1" class="hint">Waiting…</span></div><div class="pane"><small>Written</small><span id="su-w1" class="hint">Waiting…</span></div></div>
      <div class="chips" id="su-rules" aria-label="Rules applied"></div>
      <p class="hint">After setup, hold <kbd>${esc(keyLabel(key))}</kbd> in any app to put the text at your cursor.</p>`;
    default:
      return `<h2 id="su-h">You’re set</h2><p>Wren lives in the tray, next to the clock. Hold <kbd>${esc(keyLabel(key))}</kbd> in any app to dictate.</p>
      <div class="rows"><div class="row"><div><div class="t">Start Wren when I sign in</div><div class="d">Recommended, so the key always works.</div></div><div class="c"><input class="sw" type="checkbox" id="su-start" checked aria-label="Start Wren when I sign in"></div></div>
      <div class="row"><div><div class="t">Keep a history of dictations</div><div class="d">Text only, on this PC. Change any time.</div></div><div class="c"><input class="sw" type="checkbox" id="su-hist"${ctx.config.settings.privacy?.keep_history ? " checked" : ""} aria-label="Keep a history of dictations"></div></div></div>`;
  }
}

/** Setup pauses the shortcut only on the key step, so the key reaches this window. */
async function setPaused(paused: boolean): Promise<void> {
  const want = paused || pausedBefore;
  if (requested === want) return;
  requested = want;
  await call("set_paused", { paused: want }).catch(() => undefined);
}

function renderKeyCheck(): void {
  const key = String(ctx.config.settings.dictation?.shortcut_key ?? "right_ctrl");
  const el = document.getElementById("su-keycheck");
  if (el) el.innerHTML = keySeen === key ? `<span class="pill ok">${icon("check")} Wren saw ${esc(keyLabel(key))}</span>` : `<span class="hint">Press ${esc(keyLabel(key))} once to check it reaches Wren.</span>`;
  const warning = ctx.info.keys.find((k) => k.id === key)?.warning;
  const warn = document.getElementById("su-warn");
  if (warn) {
    warn.hidden = !warning;
    $("#su-warn-t").textContent = warning ?? "";
  }
}

async function draw(): Promise<void> {
  if (holding) {
    holding = false;
    void call("practice_cancel").catch(() => undefined);
  }
  $("#su-bd").innerHTML = body();
  $("#su-n").textContent = `Step ${step + 1} of ${COUNT}`;
  $$("#su-steps li").forEach((l, i) => l.classList.toggle("done", i <= step));
  $("#su-back").classList.toggle("invisible", step === 0);
  $("#su-next").textContent = step === COUNT - 1 ? "Finish" : step === 0 ? "Get started" : "Continue";
  stopMeter();
  // The key check needs the key to reach this window, so the shortcut is paused on that step.
  await setPaused(step === 2);
  if (step === 1) {
    const select = $<HTMLSelectElement>("#su-mic");
    const chosen = (ctx.config.settings.dictation?.microphone as string | null) ?? null;
    try {
      const devices = await call<Device[]>("microphones");
      micOptions(select, devices, chosen);
      if (!devices.length) $("#su-heard").innerHTML = `<span class="pill bad">${icon("alert")} No microphone found</span>`;
    } catch (e) {
      $("#su-mic-note").textContent = errorText(e);
    }
    select.addEventListener("change", async () => {
      await save("settings.dictation.microphone", select.value || null);
      heard = false;
      void startMeter($("#su-meter"), select.value || null, $("#su-mic-note"));
    });
    $("#su-privacy").addEventListener("click", () => void call("open_place", { which: "microphone_privacy" }));
    void startMeter($("#su-meter"), chosen, $("#su-mic-note"));
  } else if (step === 2) {
    for (const r of $$<HTMLInputElement>("input[name=su-key]")) {
      r.addEventListener("change", async () => {
        const other = $<HTMLSelectElement>("#su-other");
        other.hidden = r.value !== "other";
        await save("settings.dictation.shortcut_key", r.value === "other" ? other.value : r.value);
        renderKeyCheck();
      });
    }
    $<HTMLSelectElement>("#su-other").addEventListener("change", async (e) => {
      await save("settings.dictation.shortcut_key", (e.target as HTMLSelectElement).value);
      renderKeyCheck();
    });
    const lang = $<HTMLSelectElement>("#su-lang");
    const model = ctx.info.models.find((m) => m.id === (ctx.config.settings.speech?.model ?? "")) ?? ctx.info.models.find((m) => m.bundled);
    const langs = ctx.info.languages.filter(([t]) => model?.languages.includes(t));
    lang.innerHTML = langs.map(([t, n]) => `<option value="${esc(t)}">${esc(n)}</option>`).join("");
    lang.value = String(ctx.config.settings.speech?.language ?? "en").split(/[-_]/)[0] ?? "en";
    lang.addEventListener("change", () => void save("settings.speech.language", lang.value));
    renderKeyCheck();
  } else if (step === 3) {
    bindHold();
  }
}

let holding = false;

async function holdStart(): Promise<void> {
  if (holding) return;
  holding = true;
  const b = $("#su-hold");
  b.setAttribute("aria-pressed", "true");
  $("#su-result").innerHTML = `<span class="pill warn">${icon("mic")} Listening… let go when you are done</span>`;
  try {
    await call("practice_start");
  } catch (e) {
    holding = false;
    b.setAttribute("aria-pressed", "false");
    $("#su-result").innerHTML = `<span class="pill bad">${icon("alert")} ${esc(errorText(e))}</span>`;
  }
}

async function holdEnd(): Promise<void> {
  if (!holding) return;
  holding = false;
  const b = document.getElementById("su-hold");
  b?.setAttribute("aria-pressed", "false");
  const meter = document.getElementById("su-pmeter");
  if (meter) setMeter(meter, 0);
  $("#su-result").innerHTML = `<span class="hint">Transcribing…</span>`;
  try {
    const r = await call<{ heard: string; written: string; rules: string[]; seconds: number }>("practice_stop");
    if (step !== 3) return;
    if (!r.heard) {
      $("#su-result").innerHTML = `<span class="pill warn">${icon("alert")} Didn’t catch anything${r.seconds < 0.6 ? ": hold the button a little longer while you speak" : ". Check the microphone in the step before"}.</span>`;
      return;
    }
    $("#su-result").innerHTML = `<span class="pill ok">${icon("check")} It works</span>`;
    const h = $("#su-h1");
    const w = $("#su-w1");
    h.className = "";
    w.className = "";
    h.textContent = r.heard;
    w.textContent = r.written;
    $("#su-rules").innerHTML = r.rules.map((x) => `<span class="pill">${esc(x)}</span>`).join("");
  } catch (e) {
    if (step === 3) $("#su-result").innerHTML = `<span class="pill bad">${icon("alert")} ${esc(errorText(e))}</span>`;
  }
}

function bindHold(): void {
  const b = $("#su-hold");
  b.addEventListener("pointerdown", (e) => {
    try {
      b.setPointerCapture(e.pointerId);
    } catch {
      // Not every pointer can be captured; release still ends the take.
    }
    void holdStart();
  });
  b.addEventListener("pointerup", () => void holdEnd());
  b.addEventListener("pointercancel", () => void holdEnd());
  b.addEventListener("blur", () => void holdEnd());
  b.addEventListener("keydown", (e) => {
    if ((e.key === " " || e.key === "Enter") && !e.repeat) {
      e.preventDefault();
      void holdStart();
    }
  });
  b.addEventListener("keyup", (e) => {
    if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      void holdEnd();
    }
  });
}

async function finish(): Promise<void> {
  const start = $<HTMLInputElement>("#su-start").checked;
  const history = $<HTMLInputElement>("#su-hist").checked;
  try {
    await save("settings.privacy.keep_history", history);
    await call("startup_set", { on: start });
  } catch (e) {
    toast(errorText(e));
  }
  await call("setup_done").catch(() => undefined);
  close();
  toast("Setup complete");
}

function close(): void {
  stopMeter();
  if (holding) {
    holding = false;
    void call("practice_cancel").catch(() => undefined);
  }
  void setPaused(false);
  requested = null;
  $("#setup").hidden = true;
  $("#app").removeAttribute("aria-hidden");
  $("#app").inert = false;
  onDone?.();
}

export function openSetup(done?: () => void): void {
  onDone = done ?? null;
  step = 0;
  heard = false;
  keySeen = null;
  pausedBefore = ctx.status?.paused ?? false;
  requested = null;
  $("#setup").hidden = false;
  $("#app").setAttribute("aria-hidden", "true");
  $("#app").inert = true;
  void draw().then(() => $("#su-next").focus());
}

export function setupOpen(): boolean {
  return !$("#setup").hidden;
}

export function setupStep(): number {
  return step;
}

export function initSetup(): void {
  $("#su-next").addEventListener("click", () => {
    if (step === COUNT - 1) {
      void finish();
      return;
    }
    step++;
    void draw().then(() => (step === 3 ? $("#su-hold") : $("#su-next")).focus());
  });
  $("#su-back").addEventListener("click", () => {
    if (step === 0) return;
    step--;
    void draw();
  });
  void listen<{ run: number; meter: number; voice: boolean }>("mic:level", (p) => {
    if (!setupOpen() || step !== 1 || p.run !== currentMeterRun()) return;
    const meter = document.getElementById("su-meter");
    if (meter) setMeter(meter, p.meter);
    if (p.voice && !heard) {
      heard = true;
      $("#su-heard").innerHTML = `<span class="pill ok">${icon("check")} We can hear you</span>`;
    }
  });
  document.addEventListener("keydown", (e) => {
    if (!setupOpen() || step !== 2) return;
    const id = keyFromCode(e.code);
    const key = String(ctx.config.settings.dictation?.shortcut_key ?? "right_ctrl");
    if (id && id === key) {
      e.preventDefault();
      keySeen = key;
      renderKeyCheck();
    }
  });
  window.addEventListener("blur", () => {
    if (setupOpen() && step === 2) void setPaused(false);
  });
  window.addEventListener("focus", () => {
    if (setupOpen() && step === 2) void setPaused(true);
  });
  void listen<number>("practice:level", (level) => {
    const meter = document.getElementById("su-pmeter");
    if (meter && holding) setMeter(meter, level);
  });
}
