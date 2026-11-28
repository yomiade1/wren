// Shell entry point. Shows the real version from the Rust side; nothing else is wired yet.

interface TauriGlobal {
  app: { getVersion(): Promise<string> };
}

declare global {
  interface Window {
    __TAURI__?: TauriGlobal;
  }
}

async function showVersion(): Promise<void> {
  const target = document.getElementById("version");
  const tauri = window.__TAURI__;
  if (!target || !tauri) return;
  try {
    target.textContent = await tauri.app.getVersion();
  } catch {
    // Leave "unknown" rather than inventing a value.
  }
}

void showVersion();

export {};
