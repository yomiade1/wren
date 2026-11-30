// The tray flyout: status, pause, start dictating, microphone, and the latest dictations to
// copy or paste into the app you were using (R7). Closes on Esc or when it loses focus.

import { $, call, esc, icon, listen, toast, initToast, errorText, applyTheme, ago, copyText, micOptions, type Config, type Status, type Page, type Device, type Entry } from "./lib.js";
import { checkNames } from "./a11y.js";

let status: Status | null = null;
let config: Config | null = null;
let entries: Entry[] = [];

function renderStatus(): void {
  const s = status;
  const pill = $("#fly-st");
  const working = s && s.engine_ready && s.shortcut_ok;
  pill.className = "pill " + (!s ? "" : !working ? "bad" : s.paused ? "warn" : "ok");
  pill.innerHTML = s ? `${working && !s.paused ? `<i class="dot ok"></i>` : ""}${esc(s.summary.split(" · ")[0] ?? s.summary)}` : "Starting";
  pill.title = s?.summary ?? "";
  const pause = $("#fly-pause");
  const paused = s?.paused ?? false;
  pause.setAttribute("aria-pressed", String(paused));
  pause.innerHTML = icon(paused ? "play" : "pause");
  const label = paused ? "Resume the shortcut" : "Pause the shortcut";
  pause.title = label;
  pause.setAttribute("aria-label", label);
  $("#fly-key").textContent = s?.key_label ?? "";
  const start = $<HTMLButtonElement>("#fly-start");
  start.disabled = !working;
  const problem = $("#fly-problem");
  problem.hidden = !!working || !s;
  problem.textContent = s && !working ? `${s.summary}. Open Wren for details.` : "";
}

function renderHistory(page: Page | null, error: string | null): void {
  const last = $("#fly-last");
  const earlier = $("#fly-earlier");
  if (error) {
    last.innerHTML = `<h4>Last dictation</h4><p class="hint">${esc(error)}</p>`;
    earlier.hidden = true;
    return;
  }
  entries = page?.entries ?? [];
  const first = entries[0];
  if (!first) {
    last.innerHTML = `<h4>Last dictation</h4><p class="hint">${page?.keep_history === false ? "History is off, so nothing is listed here." : "Nothing dictated yet."}</p>`;
    earlier.hidden = true;
    return;
  }
  last.innerHTML = `<h4>Last dictation${first.app ? ` · ${esc(first.app)}` : ""} · ${esc(ago(first.at_ms))}</h4><p>${esc(first.text)}</p>
    <div class="bar2"><button class="btn" type="button" data-copy="0">${icon("copy")}Copy</button><button class="btn" type="button" data-paste="0" aria-label="Paste into the app you were using">Paste</button></div>`;
  const rest = entries.slice(1, 4);
  earlier.hidden = rest.length === 0;
  earlier.innerHTML = `<h4>Earlier</h4>${rest
    .map((e, i) => `<div class="rc"><span title="${esc(e.text)}">${esc(e.text)}</span><button class="btn ghost icon" type="button" aria-label="Copy: ${esc(e.text.slice(0, 40))}" data-copy="${i + 1}">${icon("copy")}</button></div>`)
    .join("")}`;
}

function measure(): void {
  void call("flyout_measured", { height: Math.ceil($("#fly").scrollHeight) }).catch(() => undefined);
}

async function refresh(): Promise<void> {
  const [s, c, devices] = await Promise.all([
    call<Status>("get_status").catch(() => null),
    call<Config>("get_config").catch(() => null),
    call<Device[]>("microphones").catch(() => [] as Device[]),
  ]);
  status = s;
  config = c;
  if (c) applyTheme(String(c.settings.general?.theme ?? "system"));
  renderStatus();
  micOptions($<HTMLSelectElement>("#fly-mic"), devices, (c?.settings.dictation?.microphone as string | null) ?? null);
  try {
    renderHistory(await call<Page>("history_page", { query: { limit: 4 } }), null);
  } catch (e) {
    renderHistory(null, errorText(e));
  }
  measure();
}

async function init(): Promise<void> {
  initToast();
  $("#fly-pause").addEventListener("click", async () => {
    const paused = !(status?.paused ?? false);
    try {
      await call("set_paused", { paused });
      toast(paused ? `Shortcut paused. ${status?.key_label ?? "The key"} works normally again.` : "Shortcut resumed");
    } catch (e) {
      toast(errorText(e));
    }
  });
  $("#fly-start").addEventListener("click", () => void call("start_dictation").catch((e) => toast(errorText(e))));
  $<HTMLSelectElement>("#fly-mic").addEventListener("change", async (e) => {
    const v = (e.target as HTMLSelectElement).value;
    await call("update_config", { patch: { settings: { dictation: { microphone: v || null } } } }).catch((err) => toast(errorText(err)));
  });
  document.addEventListener("click", async (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-copy],[data-paste]");
    if (!b) return;
    const entry = entries[Number(b.dataset.copy ?? b.dataset.paste)];
    if (!entry) return;
    if (b.dataset.copy !== undefined) toast((await copyText(entry.text)) ? "Copied" : "Could not copy. Try again.");
    else void call("paste_text", { text: entry.text }).catch((err) => toast(errorText(err)));
  });
  $("#fly-open").addEventListener("click", () => void call("show_main", { page: null }));
  $("#fly-file").addEventListener("click", () => void call("show_main", { page: "transcribe" }));
  $("#fly-quit").addEventListener("click", () => void call("quit_app"));
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") void call("hide_window");
  });
  await listen("flyout:open", () => {
    void refresh().then(() => $("#fly-start").focus());
  });
  await listen<string>("wren:changed", (what) => {
    if (what === "status" || what === "health") {
      void call<Status>("get_status").then((s) => {
        status = s;
        renderStatus();
      });
    } else if (what === "history" || what === "config") {
      void refresh();
    }
  });
  new ResizeObserver(measure).observe($("#fly"));
  await refresh();
  const info = await call<{ smoke: boolean }>("app_info").catch(() => ({ smoke: false }));
  if (info.smoke) {
    await new Promise((r) => window.setTimeout(r, 1500));
    const failures: string[] = [];
    checkNames(document, "flyout", failures);
    if (!$("#fly-st").textContent?.trim()) failures.push("flyout: no status");
    if (/sample data|Jabra|Priya/i.test(document.body.innerText)) failures.push("flyout: shows invented sample data");
    if (!config) failures.push("flyout: settings did not load");
    await call("smoke_report", { report: { checked: ["flyout"], failures } });
  }
}

void init();
