// What every page of the app window shares: the app info, the saved settings and the
// session status, kept fresh from `wren:changed` events.

import { call, type Config, type Info, type Json, type Status, patchFor, applyTheme, toast, errorText } from "./lib.js";

export const ctx = {
  info: null as unknown as Info,
  config: null as unknown as Config,
  status: null as Status | null,
  page: "home",
};

type Listener = () => void;
const listeners = new Map<string, Set<Listener>>();

/** Runs `fn` when `what` changes (`config`, `status`, `health`, `history`, `suggestions`, `notices`). */
export function on(what: string, fn: Listener): void {
  if (!listeners.has(what)) listeners.set(what, new Set());
  listeners.get(what)?.add(fn);
}

export async function changed(what: string): Promise<void> {
  if (what === "config") {
    ctx.config = await call<Config>("get_config");
    applyTheme(String(ctx.config.settings.general?.theme ?? "system"));
  } else if (what === "status") {
    ctx.status = await call<Status>("get_status");
  }
  for (const fn of listeners.get(what) ?? []) {
    try {
      fn();
    } catch (e) {
      console.error(e);
    }
  }
}

/** Saves one setting; on failure shows why and puts the controls back. */
export async function save(path: string, value: Json): Promise<boolean> {
  try {
    ctx.config = await call<Config>("update_config", { patch: patchFor(path, value) });
    return true;
  } catch (e) {
    toast(errorText(e));
    await changed("config");
    return false;
  }
}

export async function savePatch(patch: Json): Promise<boolean> {
  try {
    ctx.config = await call<Config>("update_config", { patch });
    return true;
  } catch (e) {
    toast(errorText(e));
    await changed("config");
    return false;
  }
}

export function keyLabel(id?: string): string {
  const key = id ?? String(ctx.config.settings.dictation?.shortcut_key ?? "right_ctrl");
  return ctx.info.keys.find((k) => k.id === key)?.label ?? key;
}
