import type { Page } from '@playwright/test';

/* Opens a page and waits until nothing moves any more. The page is scrolled
   through first, so that every section has been in view; then the fonts are
   loaded and every picture is there, the lazy ones included (made eager, as
   the demo's hidden chapters are never scrolled to). Scrolls are instant, so a
   capture is never taken while the page is still on its way back to the top.
   Reduced motion (playwright.config.ts) shows every section at once and keeps
   the demo on its first chapter. */
export async function openSettled(page: Page, path: string) {
  await page.goto(path, { waitUntil: 'load' });
  await page.evaluate(async () => {
    const pause = (milliseconds: number) =>
      new Promise((resolve) => setTimeout(resolve, milliseconds));
    for (let y = 0; y < document.documentElement.scrollHeight; y += window.innerHeight / 2) {
      window.scrollTo({ top: y, behavior: 'instant' });
      await pause(80);
    }
    window.scrollTo({ top: document.documentElement.scrollHeight, behavior: 'instant' });
    await pause(200);
    window.scrollTo({ top: 0, behavior: 'instant' });
    for (const image of document.images) image.loading = 'eager';
    await document.fonts.ready;
    await Promise.all(
      [...document.images].map((image) =>
        image.complete
          ? Promise.resolve()
          : new Promise((resolve) => {
              image.addEventListener('load', resolve, { once: true });
              image.addEventListener('error', resolve, { once: true });
              setTimeout(resolve, 5000);
            }),
      ),
    );
  });
  await page.waitForFunction(() => window.scrollY === 0);
  await page.waitForLoadState('networkidle');
}

/* Opens a page on its film, still on its first instant, once the island has woken: the page's
   clock is paused before it loads, so the film's frame loop (requestAnimationFrame) never runs
   and its time stays at 0, as do the window's dates. Nothing of the test reaches the shipped
   code. Needs motion allowed (`reducedMotion: 'no-preference'`) and a wide screen, where the home
   shows the film rather than its fallback. */
export async function openFilm(page: Page, path: string) {
  const start = new Date('2026-01-01T09:00:00Z');
  await page.clock.install({ time: start });
  await page.clock.pauseAt(start);
  await page.goto(path, { waitUntil: 'load' });
  const film = page.locator('[data-film]');
  await film.scrollIntoViewIfNeeded();
  // Astro takes `ssr` off the island once it is hydrated.
  await page.locator('[data-film] astro-island:not([ssr])').waitFor({ state: 'attached' });
  await page.evaluate(() => document.fonts.ready);
  await page.waitForLoadState('networkidle');
  return film;
}
