// Transcribe a file: drop or choose a file, watch progress, cancel, read the timed
// segments, copy them or save them in five formats.

import { $, call, esc, listen, toast, errorText, clock, bytes } from "./lib.js";

interface Started { job: number; name: string; bytes: number }
interface Segment { start_ms: number; end_ms: number; text: string }
type Event =
  | { kind: "progress"; job: number; fraction: number | null; done_ms: number; total_ms: number | null; seconds_left: number | null }
  | { kind: "done"; job: number; result: { name: string; duration_ms: number; segments: Segment[]; model: string } }
  | { kind: "failed"; job: number; message: string }
  | { kind: "cancelled"; job: number };

let job = 0;
let segments: Segment[] = [];

function view(which: "drop" | "run" | "res"): void {
  $("#tr-drop").hidden = which !== "drop";
  $("#tr-run").hidden = which !== "run";
  $("#tr-res").hidden = which !== "res";
}

function started(s: Started): void {
  job = s.job;
  $("#tr-err").textContent = "";
  $("#tr-name").textContent = s.name;
  $("#tr-size").textContent = bytes(s.bytes);
  const p = $<HTMLProgressElement>("#tr-p");
  p.removeAttribute("value");
  $("#tr-s").textContent = "Reading the file…";
  view("run");
  $("#tr-cancel").focus();
}

async function start(path: string | null): Promise<void> {
  try {
    const s = path ? await call<Started>("transcribe_start", { path }) : await call<Started | null>("transcribe_pick");
    if (s) started(s);
  } catch (e) {
    view("drop");
    $("#tr-err").textContent = errorText(e);
  }
}

function onEvent(e: Event): void {
  if (e.job !== job) return;
  if (e.kind === "progress") {
    const p = $<HTMLProgressElement>("#tr-p");
    if (e.fraction !== null) p.value = Math.round(e.fraction * 100);
    const pct = e.fraction !== null ? `${Math.round(e.fraction * 100)}%` : `${clock(e.done_ms)} done`;
    const left = e.seconds_left !== null && e.fraction !== null && e.fraction > 0.02 ? ` · about ${e.seconds_left < 60 ? `${Math.max(1, e.seconds_left)} s` : `${Math.round(e.seconds_left / 60)} min`} left` : "";
    $("#tr-s").textContent = `Transcribing… ${pct}${left}`;
  } else if (e.kind === "done") {
    segments = e.result.segments;
    $("#tr-res-name").textContent = e.result.name;
    $("#tr-res-pill").textContent = `Done · ${segments.length} segment${segments.length === 1 ? "" : "s"} · ${clock(e.result.duration_ms)}`;
    $("#tr-segs").innerHTML =
      segments.map((s) => `<div class="tr-row"><span class="seg-t">${clock(s.start_ms)} → ${clock(s.end_ms)}</span><span>${esc(s.text)}</span></div>`).join("") ||
      `<div class="empty">No speech was found in this file.</div>`;
    view("res");
    $("#tr-copy").focus();
  } else if (e.kind === "failed") {
    view("drop");
    $("#tr-err").textContent = e.message;
  } else {
    view("drop");
    toast("Transcription cancelled. Nothing was saved.");
  }
}

/** Transcribes a file handed over by Explorer ("Transcribe with Wren") or a second start. */
export function transcribeFile(path: string): void {
  void start(path);
}

export function initTranscribe(): void {
  $("#tr-browse").addEventListener("click", () => void start(null));
  $("#tr-cancel").addEventListener("click", () => void call("transcribe_cancel").catch(() => undefined));
  $("#tr-new").addEventListener("click", () => {
    view("drop");
    $("#tr-browse").focus();
  });
  $("#tr-copy").addEventListener("click", async () => {
    const ok = await navigator.clipboard.writeText(segments.map((s) => s.text).join("\n")).then(() => true, () => false);
    toast(ok ? "Transcript copied" : "Could not copy. Try again.");
  });
  $("#tr-res").addEventListener("click", async (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-save]");
    if (!b) return;
    try {
      const name = await call<string | null>("transcribe_save", { format: b.dataset.save });
      if (name) toast(`Saved ${name}`);
    } catch (err) {
      toast(errorText(err));
    }
  });
  void listen<Event>("transcribe:event", onEvent);
  // Files dropped on the window (Tauri reports the paths).
  const drop = $("#tr-drop");
  void listen<{ paths: string[] }>("tauri://drag-enter", () => drop.classList.add("over"));
  void listen("tauri://drag-leave", () => drop.classList.remove("over"));
  void listen<{ paths: string[] }>("tauri://drag-drop", (p) => {
    drop.classList.remove("over");
    const path = p.paths?.[0];
    if (!path) return;
    location.hash = "transcribe";
    if (p.paths.length > 1) toast("One file at a time: transcribing the first.");
    void start(path);
  });
}
