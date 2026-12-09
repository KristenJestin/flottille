/**
 * Renders the social-preview SVGs from the Flottille brand folder to PNG at
 * 1280 × 640 and writes them to `public/`.
 *
 * Usage: node scripts/social-preview.mjs <path-to-brand-folder>
 *
 * Example:
 *   bun run brand:social ../flottille/assets/brand
 *
 * The brand folder must contain `social-preview.svg` and
 * `social-preview-fr.svg`. Playwright (already a devDependency) is used to
 * render the SVGs; the first run after a Playwright update needs:
 *   bunx playwright install chromium-headless-shell
 */
import { chromium } from 'playwright';
import { readFileSync, existsSync } from 'fs';
import { resolve, join } from 'path';

const [brandDir] = process.argv.slice(2);
if (!brandDir) {
  console.error('Usage: node scripts/social-preview.mjs <path-to-brand-folder>');
  process.exit(1);
}

const brand = resolve(brandDir);
const sources = [
  { svg: join(brand, 'social-preview.svg'), out: 'public/social-preview.png' },
  { svg: join(brand, 'social-preview-fr.svg'), out: 'public/social-preview-fr.png' },
];

for (const { svg } of sources) {
  if (!existsSync(svg)) {
    console.error(`Not found: ${svg}`);
    process.exit(1);
  }
}

const browser = await chromium.launch();

for (const { svg, out } of sources) {
  const content = readFileSync(svg, 'utf8');
  const page = await browser.newPage();
  await page.setViewportSize({ width: 1280, height: 640 });
  await page.setContent(
    `<!DOCTYPE html><html><head><style>* { margin: 0; padding: 0; overflow: hidden } body { width: 1280px; height: 640px }</style></head><body>${content}</body></html>`,
    { waitUntil: 'networkidle' },
  );
  await page.screenshot({ path: out, clip: { x: 0, y: 0, width: 1280, height: 640 } });
  await page.close();
  console.log('wrote', out);
}

await browser.close();
