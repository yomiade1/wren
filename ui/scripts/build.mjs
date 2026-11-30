// Copies static files next to the compiled TypeScript in ui/dist and puts the icon sprite
// (ui/src/icons.svg) into each page. Fonts come from the repo's assets/Fonts and are bundled
// locally; the UI never fetches anything from the network.
import { cpSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const src = join(ui, "src");
const dist = join(ui, "dist");
const fonts = join(ui, "..", "assets", "Fonts");

mkdirSync(join(dist, "fonts"), { recursive: true });
const icons = readFileSync(join(src, "icons.svg"), "utf8").replace('style="position:absolute" ', 'class="sprite" ');
for (const file of ["index.html", "flyout.html", "indicator.html"]) {
  writeFileSync(join(dist, file), readFileSync(join(src, file), "utf8").replace("<!--ICONS-->", icons));
}
for (const file of ["styles.css", "flyout.css", "indicator.css", "icon.png"]) cpSync(join(src, file), join(dist, file));
for (const file of ["Geist.ttf", "DMSerifDisplay-Regular.ttf", "LICENSE-Geist-OFL.txt", "LICENSE-DMSerifDisplay-OFL.txt"]) {
  cpSync(join(fonts, file), join(dist, "fonts", file));
}
console.log("ui: built to", dist);
