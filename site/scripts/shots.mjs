/**
 * Full-page screenshots of the built site, headless only.
 * Usage: node scripts/shots.mjs [base url] [output folder]
 * Without a base url: the dev server's address, as portless gives it (`portless get flottille`).
 */
import { execFileSync } from 'node:child_process';
import { chromium } from 'playwright';

function devURL() {
  try {
    return execFileSync('portless', ['get', 'flottille'], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
  } catch {
    return 'http://127.0.0.1:4321'; // Astro's own default, without portless.
  }
}

const [base = devURL(), out = 'shots'] = process.argv.slice(2);
const views = [
  { name: 'desktop', width: 1440, height: 900 },
  { name: 'mobile', width: 390, height: 844 },
];
const pages = [
  { name: 'en', path: '/' },
  { name: 'fr', path: '/fr/' },
];

const browser = await chromium.launch();
for (const page of pages) {
  for (const theme of ['dark', 'light']) {
    for (const view of views) {
      if (page.name === 'fr' && view.name === 'mobile' && theme === 'light') continue;
      const context = await browser.newContext({
        viewport: { width: view.width, height: view.height },
        deviceScaleFactor: 1,
        ignoreHTTPSErrors: true, // portless signs its https addresses with its own CA
        reducedMotion: 'reduce',
      });
      await context.addInitScript((t) => localStorage.setItem('flottille-theme', t), theme);
      const tab = await context.newPage();
      tab.on('pageerror', (e) => console.log(`${page.name} PAGE ERROR:`, e.message));
      tab.on(
        'console',
        (m) => m.type() === 'error' && console.log(`${page.name} CONSOLE:`, m.text()),
      );
      await tab.goto(base + page.path, { waitUntil: 'networkidle' });
      // Every lazy picture loaded, every section revealed, before the shot.
      await tab.evaluate(async () => {
        for (const img of document.querySelectorAll('img')) img.loading = 'eager';
        await Promise.all([...document.images].map((img) => img.decode().catch(() => {})));
      });
      await tab.waitForTimeout(400);
      const file = `${out}/landing-${page.name}-${theme}-${view.name}.png`;
      await tab.screenshot({ path: file, fullPage: true });
      console.log('shot', file);
      await context.close();
    }
  }
}
await browser.close();
