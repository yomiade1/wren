// Settings: start with Windows (read back from Windows), appearance, speech model and
// language, privacy, diagnostics and about. Plus the indicator debug menu when enabled.

import { $, $$, call, esc, toast, errorText, copyText, type Check } from "./lib.js";
import { ctx, on, save } from "./ctx.js";
import { noticeClick } from "./home.js";

let checks: Check[] = [];

function renderSpeech(): void {
  const speech = ctx.config.settings.speech ?? {};
  const chosen = (speech.model as string | null) ?? null;
  const models = ctx.info.models;
  const current = models.find((m) => m.id === (chosen ?? "")) ?? models.find((m) => m.bundled);
  const select = $<HTMLSelectElement>("#model");
  select.innerHTML = models
    .filter((m) => m.installed || m.id === current?.id)
    .map((m) => `<option value="${m.bundled ? "" : esc(m.id)}">${esc(m.name)}${m.installed ? "" : " (not installed)"}</option>`)
    .join("");
  select.value = current?.bundled ? "" : current?.id ?? "";
  const missing = models.filter((m) => !m.installed).map((m) => `${m.name} (${m.size_mb} MB)`);
  $("#model-d").textContent = `${current?.attribution ?? ""}${missing.length ? ` Not installed: ${missing.join(", ")}.` : ""}`;
  const running = ctx.info.running_model ?? null;
  $("#restart").hidden = running === chosen;
  const lang = $<HTMLSelectElement>("#lang");
  const supported = ctx.info.languages.filter(([tag]) => current?.languages.includes(tag));
  lang.innerHTML = supported.map(([tag, name]) => `<option value="${esc(tag)}">${esc(name)}</option>`).join("");
  const primary = String(speech.language ?? "en").split(/[-_]/)[0] ?? "en";
  lang.value = supported.some(([t]) => t === primary) ? primary : supported[0]?.[0] ?? "en";
}

function renderHealth(): void {
  const speech = checks.find((c) => c.id === "speech");
  const pill = $("#engine-pill");
  pill.className = `pill ${speech?.level === "ok" ? "ok" : speech?.level === "bad" ? "bad" : "warn"}`;
  pill.textContent = speech ? (speech.level === "ok" ? "Ready" : speech.level === "pending" ? "Loading" : "Not working") : "Unknown";
  $("#engine-d").textContent = speech ? speech.detail : "";
  $("#health-pills").innerHTML = checks
    .map((c) => `<span class="pill ${c.level === "ok" ? "ok" : c.level === "bad" ? "bad" : "warn"}" title="${esc(c.detail)}">${esc(c.title)}</span>`)
    .join("");
  const startup = checks.find((c) => c.id === "startup");
  const box = $<HTMLInputElement>("#startup");
  box.checked = startup?.level === "ok";
  $("#startup-d").textContent = startup && startup.level !== "ok" && startup.title !== "Start with Windows is off" ? startup.detail : "Starts quietly in the tray.";
}

export function render(): void {
  const g = ctx.config.settings.general ?? {};
  for (const r of $$<HTMLInputElement>("input[name=thm]")) r.checked = r.value === g.theme;
  renderSpeech();
  $("#data-dir").textContent = ctx.info.data_dir;
  $("#about-t").textContent = `Wren ${ctx.info.version} for Windows`;
  $("#about-d").textContent = `${ctx.info.debug_build ? "Development build" : "Release build"}. Speech runs on this PC with ${ctx.info.models.find((m) => m.bundled)?.name ?? "the bundled model"}.`;
}

interface UpdateView {
  current: string;
  state: "unavailable" | "not_checked" | "checking" | "up_to_date" | "available" | "downloading" | "installing" | "failed";
  reason?: string;
  version?: string;
  notes?: string | null;
  percent?: number | null;
  message?: string;
}

function renderUpdates(u: UpdateView): void {
  const text: Record<UpdateView["state"], string> = {
    unavailable: u.reason ?? "",
    not_checked: `You have Wren ${u.current}.`,
    checking: "Checking…",
    up_to_date: `Wren ${u.current} is the newest version.`,
    available: `Wren ${u.version ?? ""} is available. You have ${u.current}.${u.notes ? ` ${u.notes}` : ""}`,
    downloading: `Downloading Wren ${u.version ?? ""}${u.percent != null ? ` (${u.percent}%)` : ""}…`,
    installing: `Installing Wren ${u.version ?? ""}. Wren closes and starts again.`,
    failed: u.message ?? "",
  };
  $("#update-d").textContent = text[u.state];
  const allowed = u.state !== "unavailable";
  const busy = u.state === "checking" || u.state === "downloading" || u.state === "installing";
  $("#update-check").hidden = !allowed || busy || u.state === "available";
  $("#update-install").hidden = u.state !== "available";
  $("#update-auto").hidden = !allowed;
}

async function loadUpdates(): Promise<void> {
  try {
    renderUpdates(await call<UpdateView>("update_state"));
  } catch {
    /* the row keeps its last text */
  }
}

async function loadHealth(): Promise<void> {
  checks = await call<Check[]>("get_health").catch(() => []);
  renderHealth();
}

interface DebugInfo { enabled: boolean; states: [string, string][] }

async function debugMenu(): Promise<void> {
  let info: DebugInfo;
  try {
    info = await call<DebugInfo>("debug_indicator_info");
  } catch {
    return;
  }
  if (!info.enabled) return;
  const states = $("#debug-states");
  states.innerHTML = info.states.map(([id, label]) => `<button class="btn" type="button" data-state="${esc(id)}">${esc(label)}</button>`).join("");
  states.addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-state]");
    if (b) void call("debug_indicator_show", { id: b.dataset.state, delayMs: $<HTMLInputElement>("#debug-delay").checked ? 3000 : 0 });
  });
  $("#debug").hidden = false;
}

export function initSettings(): void {
  $("#prefs-notices").addEventListener("click", (e) => void noticeClick(e));
  $<HTMLInputElement>("#startup").addEventListener("change", async (e) => {
    const on = (e.target as HTMLInputElement).checked;
    try {
      await call("startup_set", { on });
      toast(on ? "Wren will start when you sign in." : "Wren will not start when you sign in.");
    } catch (err) {
      toast(errorText(err));
    }
    void loadHealth();
  });
  for (const r of $$<HTMLInputElement>("input[name=thm]")) r.addEventListener("change", () => void save("settings.general.theme", r.value));
  $<HTMLSelectElement>("#model").addEventListener("change", (e) => {
    const v = (e.target as HTMLSelectElement).value;
    void save("settings.speech.model", v || null);
  });
  $<HTMLSelectElement>("#lang").addEventListener("change", (e) => void save("settings.speech.language", (e.target as HTMLSelectElement).value));
  $("#restart").addEventListener("click", () => void call("restart_app").catch((e) => toast(errorText(e))));
  $("#content").addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-open]");
    if (b) void call("open_place", { which: b.dataset.open }).catch((err) => toast(errorText(err)));
  });
  $("#copy-diag").addEventListener("click", async () => {
    try {
      const text = await call<string>("diagnostics");
      toast((await copyText(text)) ? "Diagnostics copied. They contain no dictated text." : "Could not copy. Try again.");
    } catch (e) {
      toast(errorText(e));
    }
  });
  $("#quit").addEventListener("click", () => void call("quit_app"));
  $("#update-check").addEventListener("click", async () => {
    try {
      renderUpdates(await call<UpdateView>("update_check"));
    } catch (e) {
      toast(errorText(e));
    }
  });
  $("#update-install").addEventListener("click", async () => {
    try {
      await call("update_install");
    } catch (e) {
      toast(errorText(e));
      void loadUpdates();
    }
  });
  on("updates", () => {
    if (ctx.page === "prefs") void loadUpdates();
  });
  on("config", () => {
    if (ctx.page === "prefs") render();
  });
  on("health", () => {
    if (ctx.page === "prefs") void loadHealth();
  });
  on("status", () => {
    if (ctx.page === "prefs") void loadHealth();
  });
  void debugMenu();
}

export async function showSettings(): Promise<void> {
  render();
  void loadUpdates();
  await loadHealth();
}
