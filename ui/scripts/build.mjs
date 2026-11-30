// Copies static files next to the compiled TypeScript in ui/dist. Fonts come from the repo's
// assets/Fonts and are bundled locally; the UI never fetches anything from the network.
import { cpSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const dist = join(ui, "dist");
const fonts = join(ui, "..", "assets", "Fonts");

mkdirSync(join(dist, "fonts"), { recursive: true });
for (const file of ["index.html", "styles.css", "indicator.html", "indicator.css"]) cpSync(join(ui, "src", file), join(dist, file));
for (const file of ["Geist.ttf", "DMSerifDisplay-Regular.ttf", "LICENSE-Geist-OFL.txt", "LICENSE-DMSerifDisplay-OFL.txt"]) {
  cpSync(join(fonts, file), join(dist, "fonts", file));
}
console.log("ui: built to", dist);
