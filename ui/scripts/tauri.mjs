// Runs the Tauri CLI with the app in crates/wren-app and the front end in ui/, so it works from
// any folder: `npm --prefix ui run tauri -- build`.
import { spawnSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const env = {
  ...process.env,
  TAURI_APP_PATH: join(ui, "..", "crates", "wren-app"),
  TAURI_FRONTEND_PATH: ui,
};
const cli = join(ui, "node_modules", "@tauri-apps", "cli", "tauri.js");
const result = spawnSync(process.execPath, [cli, ...process.argv.slice(2)], { cwd: ui, env, stdio: "inherit" });
process.exit(result.status ?? 1);
