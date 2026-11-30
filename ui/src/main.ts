// Shell entry point. Shows the real version from the Rust side and, when enabled, the
// recording indicator's debug menu. The app pages arrive in M5.

import { tauri } from "./tauri.js";

const api = tauri();

async function showVersion(): Promise<void> {
  const target = document.getElementById("version");
  if (!target || !api) return;
  try {
    target.textContent = await api.app.getVersion();
  } catch {
    // Leave "unknown" rather than inventing a value.
  }
}

interface DebugInfo { enabled: boolean; states: [string, string][] }

async function debugMenu(): Promise<void> {
  if (!api) return;
  let info: DebugInfo;
  try {
    info = await api.core.invoke<DebugInfo>("debug_indicator_info");
  } catch {
    return;
  }
  const section = document.getElementById("debug");
  const states = document.getElementById("debug-states");
  const delay = document.getElementById("debug-delay") as HTMLInputElement | null;
  const position = document.getElementById("debug-position") as HTMLSelectElement | null;
  const size = document.getElementById("debug-size") as HTMLSelectElement | null;
  if (!info.enabled || !section || !states || !delay || !position || !size) return;

  for (const [id, label] of info.states) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.addEventListener("click", () => {
      void api.core.invoke("debug_indicator_show", { id, delayMs: delay.checked ? 3000 : 0 });
    });
    states.append(button);
  }
  const layout = (): void => {
    void api.core.invoke("debug_indicator_layout", { position: position.value, size: size.value });
  };
  position.addEventListener("change", layout);
  size.addEventListener("change", layout);
  section.hidden = false;
}

void showVersion();
void debugMenu();

export {};
