// The parts of Tauri's global API (withGlobalTauri) that the pages use. No other access to
// Tauri; nothing here touches the network.

export interface TauriApi {
  app: { getVersion(): Promise<string> };
  core: { invoke<T = unknown>(command: string, args?: Record<string, unknown>): Promise<T> };
  event: {
    listen<T>(event: string, handler: (event: { payload: T }) => void): Promise<() => void>;
  };
}

export function tauri(): TauriApi | undefined {
  return (window as unknown as { __TAURI__?: TauriApi }).__TAURI__;
}
