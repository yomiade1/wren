import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, '..');
const localAssets = path.resolve(rootDir, '../assets');
const fallbackAssets = path.resolve(rootDir, '../../assets');
const assetsSrc = fs.existsSync(localAssets) ? localAssets : fallbackAssets;
const uiAssetsDir = path.resolve(rootDir, 'assets');
const distDir = path.resolve(rootDir, 'dist');

fs.mkdirSync(uiAssetsDir, { recursive: true });
fs.mkdirSync(distDir, { recursive: true });

// Copy Wren assets into ui/assets
for (const f of ['AppIcon.ico', 'AppIcon.png', 'MenuBarBird.png']) {
  const srcFile = path.join(assetsSrc, f);
  if (fs.existsSync(srcFile)) {
    fs.copyFileSync(srcFile, path.join(uiAssetsDir, f));
  }
}

const geistPath = path.join(assetsSrc, 'Fonts', 'Geist.ttf');
const dmSerifPath = path.join(assetsSrc, 'Fonts', 'DMSerifDisplay-Regular.ttf');
const appIconPath = path.join(assetsSrc, 'AppIcon.png');
const birdIconPath = path.join(assetsSrc, 'MenuBarBird.png');

const geistB64 = fs.existsSync(geistPath) ? fs.readFileSync(geistPath).toString('base64') : '';
const dmSerifB64 = fs.existsSync(dmSerifPath) ? fs.readFileSync(dmSerifPath).toString('base64') : '';
const appIconB64 = fs.existsSync(appIconPath) ? fs.readFileSync(appIconPath).toString('base64') : '';
const birdIconB64 = fs.existsSync(birdIconPath) ? fs.readFileSync(birdIconPath).toString('base64') : '';

const iconsDir = path.join(assetsSrc, 'Icons');
const svgIcons = {};
if (fs.existsSync(iconsDir)) {
  for (const file of fs.readdirSync(iconsDir)) {
    if (file.endsWith('.svg')) {
      svgIcons[file.replace(/\.svg$/, '')] = fs.readFileSync(path.join(iconsDir, file), 'utf8');
    }
  }
}

const template = fs.readFileSync(path.join(rootDir, 'src', 'index.template.html'), 'utf8');
const builtHtml = template
  .replace('__GEIST_FONT_B64__', geistB64)
  .replace('__DMSERIF_FONT_B64__', dmSerifB64)
  .replace('__APP_ICON_B64__', appIconB64)
  .replace('__BIRD_ICON_B64__', birdIconB64)
  .replace('__SVG_ICONS_JSON__', JSON.stringify(svgIcons));

fs.writeFileSync(path.join(distDir, 'index.html'), builtHtml, 'utf8');
console.log('Built ui/dist/index.html:', fs.statSync(path.join(distDir, 'index.html')).size, 'bytes');
