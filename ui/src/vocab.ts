// Vocabulary: terms, replacements and snippets. Add, edit in place, delete with undo,
// search, import and export (gap 4, U4).

import { $, $$, call, esc, icon, toast, errorText, type Json } from "./lib.js";
import { ctx, on, savePatch } from "./ctx.js";

type Kind = "terms" | "replacements" | "snippets";
type Item = Record<string, Json>;

const KINDS: Record<Kind, { a: string; b: string | null; keyA: string; keyB: string | null; noun: string }> = {
  terms: { a: "Term, for example Supabase", b: null, keyA: "text", keyB: null, noun: "term" },
  replacements: { a: "When Wren hears…", b: "…write", keyA: "heard", keyB: "written", noun: "replacement" },
  snippets: { a: "When I say…", b: "…insert", keyA: "trigger", keyB: "expansion", noun: "snippet" },
};

let kind: Kind = "terms";
let editing: number | null = null;

function items(k: Kind = kind): Item[] {
  return ((ctx.config.vocabulary?.[k] as Item[] | undefined) ?? []).map((x) => ({ ...x }));
}

async function store(k: Kind, list: Item[]): Promise<boolean> {
  return savePatch({ vocabulary: { [k]: list } });
}

function draw(): void {
  for (const k of Object.keys(KINDS) as Kind[]) $(`#vc-${k}`).textContent = String(items(k).length);
  for (const b of $$<HTMLElement>(".subtabs [role=tab]")) b.setAttribute("aria-selected", String(b.dataset.v === kind));
  $("#v-panel").setAttribute("aria-labelledby", `vt-${kind}`);
  const L = KINDS[kind];
  const a = $<HTMLInputElement>("#v-a");
  const b = $<HTMLInputElement>("#v-b");
  a.placeholder = L.a;
  a.setAttribute("aria-label", L.a);
  b.hidden = !L.b;
  if (L.b) {
    b.placeholder = L.b;
    b.setAttribute("aria-label", L.b);
  }
  const q = $<HTMLInputElement>("#v-q").value.trim().toLowerCase();
  const rows = items()
    .map((r, i) => [r, i] as const)
    .filter(([r]) => !q || Object.values(r).join(" ").toLowerCase().includes(q));
  $("#v-list").innerHTML =
    rows
      .map(([r, i]) => {
        const first = String(r[L.keyA] ?? "");
        const second = L.keyB ? String(r[L.keyB] ?? "") : "";
        if (editing === i) {
          return `<form class="item" data-edit="${i}"><div class="edit"><input class="input" name="a" value="${esc(first)}" aria-label="${esc(L.a)}">${
            L.keyB ? `<input class="input" name="b" value="${esc(second)}" aria-label="${esc(L.b ?? "")}">` : ""
          }</div><div class="a"><button class="btn primary" type="submit">Save</button><button class="btn ghost" type="button" data-cancel>Cancel</button></div></form>`;
        }
        return `<div class="item"><div class="txt"><span class="t">${esc(first)}</span>${L.keyB ? ` <span class="m">→</span> ${esc(second).replace(/\n/g, " ↵ ")}` : ""}</div><div class="a"><button class="btn ghost icon" type="button" aria-label="Edit ${esc(first)}" data-ve="${i}">${icon("pencil")}</button><button class="btn ghost icon" type="button" aria-label="Delete ${esc(first)}" data-vd="${i}">${icon("trash-2")}</button></div></div>`;
      })
      .join("") || `<div class="empty">${q ? `Nothing matches “${esc(q)}”.` : `No ${L.noun}s yet. Add your first one above.`}</div>`;
  const form = document.querySelector<HTMLFormElement>("#v-list form");
  form?.querySelector<HTMLInputElement>("input")?.focus();
}

function duplicate(list: Item[], key: string, value: string, except: number | null): boolean {
  return list.some((r, i) => i !== except && String(r[key] ?? "").toLowerCase() === value.toLowerCase());
}

export function initVocab(): void {
  for (const b of $$<HTMLElement>(".subtabs [role=tab]")) {
    b.addEventListener("click", () => {
      kind = b.dataset.v as Kind;
      editing = null;
      $("#v-err").textContent = "";
      draw();
    });
    b.addEventListener("keydown", (e) => {
      if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
      const tabs = $$<HTMLElement>(".subtabs [role=tab]");
      const i = tabs.indexOf(b);
      const next = tabs[(i + (e.key === "ArrowRight" ? 1 : tabs.length - 1)) % tabs.length];
      next?.focus();
      next?.click();
    });
  }
  $("#v-q").addEventListener("input", draw);
  $<HTMLFormElement>("#v-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const L = KINDS[kind];
    const a = $<HTMLInputElement>("#v-a").value.trim();
    const b = $<HTMLInputElement>("#v-b").value.trim();
    if (!a || (L.keyB && !b)) {
      $("#v-err").textContent = L.keyB ? "Fill in both fields." : "Type a term first.";
      return;
    }
    const list = items();
    if (duplicate(list, L.keyA, a, null)) {
      $("#v-err").textContent = `“${a}” is already in the list.`;
      return;
    }
    $("#v-err").textContent = "";
    const item: Item = L.keyB ? { [L.keyA]: a, [L.keyB]: b, enabled: true } : { [L.keyA]: a };
    list.unshift(item);
    if (await store(kind, list)) {
      $<HTMLInputElement>("#v-a").value = "";
      $<HTMLInputElement>("#v-b").value = "";
      draw();
      toast(`Added “${a}”`);
      $("#v-a").focus();
    }
  });
  $("#v-list").addEventListener("click", (e) => {
    const t = e.target as HTMLElement;
    const edit = t.closest<HTMLElement>("[data-ve]");
    if (edit) {
      editing = Number(edit.dataset.ve);
      draw();
      return;
    }
    if (t.closest("[data-cancel]")) {
      editing = null;
      draw();
      return;
    }
    const del = t.closest<HTMLElement>("[data-vd]");
    if (!del) return;
    const k = kind;
    const list = items(k);
    const i = Number(del.dataset.vd);
    const [old] = list.splice(i, 1);
    if (!old) return;
    void store(k, list).then((ok) => {
      if (!ok) return;
      draw();
      toast(`Deleted “${String(old[KINDS[k].keyA])}”`, () => {
        const back = items(k);
        back.splice(Math.min(i, back.length), 0, old);
        void store(k, back).then(draw);
      });
    });
  });
  $("#v-list").addEventListener("submit", async (e) => {
    e.preventDefault();
    const form = e.target as HTMLFormElement;
    const i = Number(form.dataset.edit);
    const L = KINDS[kind];
    const a = (form.elements.namedItem("a") as HTMLInputElement).value.trim();
    const b = L.keyB ? (form.elements.namedItem("b") as HTMLInputElement).value.trim() : "";
    const list = items();
    if (!a || (L.keyB && !b)) {
      $("#v-err").textContent = L.keyB ? "Fill in both fields." : "A term cannot be empty.";
      return;
    }
    if (duplicate(list, L.keyA, a, i)) {
      $("#v-err").textContent = `“${a}” is already in the list.`;
      return;
    }
    const item = list[i];
    if (!item) return;
    item[L.keyA] = a;
    if (L.keyB) item[L.keyB] = b;
    $("#v-err").textContent = "";
    if (await store(kind, list)) {
      editing = null;
      draw();
      toast("Saved");
    }
  });
  $("#v-list").addEventListener("keydown", (e) => {
    if (e.key === "Escape" && editing !== null) {
      editing = null;
      draw();
    }
  });
  $("#v-import").addEventListener("click", async () => {
    try {
      const r = await call<{ added: number; duplicates: number; bad_lines: number[]; over_limit: number } | null>("vocab_import", { kind });
      if (!r) return;
      const parts = [`Added ${r.added}`];
      if (r.duplicates) parts.push(`${r.duplicates} already in the list`);
      if (r.over_limit) parts.push(`${r.over_limit} left out because the list is full`);
      if (r.bad_lines.length) parts.push(`could not read line${r.bad_lines.length > 1 ? "s" : ""} ${r.bad_lines.slice(0, 5).join(", ")}${r.bad_lines.length > 5 ? "…" : ""}`);
      toast(parts.join(" · "));
    } catch (e) {
      toast(errorText(e));
    }
  });
  $("#v-export").addEventListener("click", async () => {
    try {
      const name = await call<string | null>("vocab_export");
      if (name) toast(`Saved ${name}`);
    } catch (e) {
      toast(errorText(e));
    }
  });
  on("config", () => {
    if (ctx.page === "vocab" && editing === null) draw();
  });
}

export function showVocab(): void {
  editing = null;
  draw();
}
