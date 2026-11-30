// Formatting page: cleanup level with a live preview from the real formatter, rule switches,
// and the per-app style rules (add, edit, remove with undo).

import { $, $$, call, esc, icon, toast, dialog, type Json } from "./lib.js";
import { ctx, on, save, savePatch } from "./ctx.js";

interface Rule { process: string; name: string; category: string; tone: string; lowercase_start: boolean; drop_trailing_period: boolean }

let timer = 0;

function rules(): Rule[] {
  return ((ctx.config.settings.formatting?.app_rules as unknown as Rule[]) ?? []).map((r) => ({ ...r }));
}

const label = (list: [string, string][], id: string): string => list.find(([k]) => k === id)?.[1] ?? id;

function drawRules(): void {
  const list = rules();
  $("#rules").innerHTML =
    list
      .map((r, i) => {
        const opts = [r.lowercase_start ? "Lowercase start" : "", r.drop_trailing_period ? "No trailing period" : ""].filter(Boolean).join(", ") || "—";
        const name = r.name || r.process;
        return `<tr><td><b class="t">${esc(name)}</b><div class="hint">${esc(r.process)}</div></td><td>${esc(label(ctx.info.categories, r.category))}</td><td>${esc(label(ctx.info.tones, r.tone))}</td><td>${esc(opts)}</td><td class="act"><button class="btn ghost icon" type="button" aria-label="Edit ${esc(name)}" data-re="${i}">${icon("pencil")}</button><button class="btn ghost icon" type="button" aria-label="Remove ${esc(name)}" data-rd="${i}">${icon("trash-2")}</button></td></tr>`;
      })
      .join("") || `<tr><td colspan="5" class="empty">No per-app rules. Every app uses the default style.</td></tr>`;
}

async function editRule(index: number | null): Promise<void> {
  const list = rules();
  const r: Rule = index === null ? { process: "", name: "", category: "standard_prose", tone: "auto", lowercase_start: false, drop_trailing_period: false } : (list[index] as Rule);
  const options = (items: [string, string][], value: string): string =>
    items.map(([k, v]) => `<option value="${esc(k)}"${k === value ? " selected" : ""}>${esc(v)}</option>`).join("");
  let problem = "";
  const body = (): string => `<label class="field"><span>Program file</span><input class="input" id="r-proc" value="${esc(r.process)}" placeholder="for example slack.exe" autocomplete="off"></label>
    <label class="field"><span>Name shown here</span><input class="input" id="r-name" value="${esc(r.name)}" placeholder="for example Slack" autocomplete="off"></label>
    <label class="field"><span>Style</span><select id="r-cat">${options(ctx.info.categories, r.category)}</select></label>
    <label class="field"><span>Tone</span><select id="r-tone">${options(ctx.info.tones, r.tone)}</select></label>
    <label class="checkline"><input type="checkbox" id="r-lower"${r.lowercase_start ? " checked" : ""}> Start with a lowercase letter</label>
    <label class="checkline"><input type="checkbox" id="r-period"${r.drop_trailing_period ? " checked" : ""}> Leave off the final full stop</label>
    <div class="err" id="r-err" role="alert">${esc(problem)}</div>`;
  for (;;) {
    const { value, box } = await dialog(index === null ? "Add an app" : `Edit ${r.name || r.process}`, body(), [
      { label: "Cancel", value: "cancel" },
      { label: "Save", value: "save", kind: "primary" },
    ]);
    if (value !== "save") return;
    const get = (id: string): HTMLInputElement => $<HTMLInputElement>(id, box);
    const next: Rule = {
      process: get("#r-proc").value.trim(),
      name: get("#r-name").value.trim(),
      category: $<HTMLSelectElement>("#r-cat", box).value,
      tone: $<HTMLSelectElement>("#r-tone", box).value,
      lowercase_start: get("#r-lower").checked,
      drop_trailing_period: get("#r-period").checked,
    };
    problem = "";
    if (!/^[^\\/:*?"<>|]+\.exe$/i.test(next.process)) problem = "Type the program’s file name, ending in .exe (Task Manager › Details shows it).";
    else if (list.some((x, i) => i !== index && x.process.toLowerCase() === next.process.toLowerCase())) problem = `${next.process} already has a rule.`;
    if (!problem) {
      if (index === null) list.push(next);
      else list[index] = next;
      if (await save("settings.formatting.app_rules", list as unknown as Json)) {
        drawRules();
        toast(index === null ? `Added ${next.name || next.process}` : "Saved");
      }
      return;
    }
    // Show the form again with what was typed and the reason.
    r.process = next.process;
    r.name = next.name;
    r.category = next.category;
    r.tone = next.tone;
    r.lowercase_start = next.lowercase_start;
    r.drop_trailing_period = next.drop_trailing_period;
  }
}

async function preview(): Promise<void> {
  const text = $<HTMLInputElement>("#fmt-in").value;
  const out = $("#fmt-out");
  if (!text.trim()) {
    out.innerHTML = `<span class="hint">Nothing to format yet.</span>`;
    $("#fmt-chips").innerHTML = "";
    return;
  }
  try {
    const r = await call<{ text: string; rules: string[] }>("format_preview", { text });
    out.textContent = r.text;
    $("#fmt-chips").innerHTML = r.rules.map((x) => `<span class="pill">${esc(x)}</span>`).join("");
  } catch (e) {
    out.textContent = String(e);
  }
}

export function render(): void {
  const f = ctx.config.settings.formatting ?? {};
  for (const r of $$<HTMLInputElement>("input[name=pol]")) r.checked = r.value === f.polish;
  drawRules();
  void preview();
}

export function initFormatting(): void {
  for (const r of $$<HTMLInputElement>("input[name=pol]")) r.addEventListener("change", () => void save("settings.formatting.polish", r.value).then(() => preview()));
  $("#fmt-in").addEventListener("input", () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => void preview(), 150);
  });
  $("#rule-add").addEventListener("click", () => void editRule(null));
  $("#rules").addEventListener("click", (e) => {
    const t = e.target as HTMLElement;
    const edit = t.closest<HTMLElement>("[data-re]");
    if (edit) {
      void editRule(Number(edit.dataset.re));
      return;
    }
    const del = t.closest<HTMLElement>("[data-rd]");
    if (!del) return;
    const list = rules();
    const i = Number(del.dataset.rd);
    const [old] = list.splice(i, 1);
    if (!old) return;
    void savePatch({ settings: { formatting: { app_rules: list as unknown as Json } } }).then((ok) => {
      if (!ok) return;
      drawRules();
      toast(`Removed ${old.name || old.process}`, () => {
        const back = rules();
        back.splice(Math.min(i, back.length), 0, old);
        void save("settings.formatting.app_rules", back as unknown as Json).then(drawRules);
      });
    });
  });
  on("config", () => {
    if (ctx.page === "formatting") render();
  });
}
