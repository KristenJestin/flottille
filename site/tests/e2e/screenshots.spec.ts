import { expect, test, type Page } from '@playwright/test';
import { colorSchemes, pages } from './pages';
import { openFilm, openSettled } from './settle';

/* Whole-page captures compared to the baselines committed in baselines/.
   `bun run test:screenshots:update` replaces them after a change on purpose.
   Under reduced motion (playwright.config.ts), the home shows the demo's
   fallback, the slideshow of screenshots.

   The install commands name the page's own origin (CodeBlock.astro rewrites them with
   `location.origin`), which is the worktree's address under portless: they are masked,
   so that a capture depends on no address, no port. */
const origins = (page: Page) => [page.locator('[data-origin]')];

for (const colorScheme of colorSchemes) {
  test.describe(colorScheme, () => {
    test.use({ colorScheme });
    for (const { name, path } of pages.filter((each) => each.screenshot)) {
      test(name, async ({ page }) => {
        await openSettled(page, path);
        await expect(page).toHaveScreenshot(`${name}-${colorScheme}.png`, {
          fullPage: true,
          mask: origins(page),
        });
      });
    }
  });
}

/* The film the home shows in place of the slideshow, on a wide screen with
   motion allowed: still on its first instant (see openFilm). Desktop only: a
   phone gets the fallback, which the captures above already show. */
test.describe('film', () => {
  test.use({ reducedMotion: 'no-preference' });
  for (const colorScheme of colorSchemes) {
    test.describe(colorScheme, () => {
      test.use({ colorScheme });
      for (const { name, path } of pages.filter((each) => each.screenshot)) {
        test(name, async ({ page }, testInfo) => {
          test.skip(testInfo.project.name !== 'desktop', 'a phone shows the fallback');
          const film = await openFilm(page, path);
          // Still at 0 a while later: the first chapter's bar has not started filling.
          await page.waitForTimeout(300);
          await expect(film.locator('[aria-current="step"] span span')).toHaveAttribute(
            'style',
            /scaleX\(0\)/,
          );
          await expect(film).toHaveScreenshot(`film-${name}-${colorScheme}.png`, {
            mask: origins(page),
          });
        });
      }
    });
  }
});
