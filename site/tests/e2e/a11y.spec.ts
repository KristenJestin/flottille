import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { colorSchemes, pages } from './pages';
import { openSettled } from './settle';

/* axe on each page; only the serious and critical violations fail. */
const failing = ['serious', 'critical'];

/* Rules broken in the site and left alone on purpose, each with its reason.
   None today. */
const known: string[] = [];

async function expectNoSeriousViolation(page: Page) {
  const { violations } = await new AxeBuilder({ page }).analyze();
  const serious = violations
    .filter((violation) => failing.includes(violation.impact ?? ''))
    .filter((violation) => !known.includes(violation.id));
  const message = serious
    .map((violation) =>
      [
        `${violation.impact}: ${violation.id}: ${violation.help} (${violation.helpUrl})`,
        ...violation.nodes.map((node) => `    ${node.target.join(' ')}`),
      ].join('\n'),
    )
    .join('\n');
  expect(serious.length, `\n${message}\n`).toBe(0);
}

/* Under reduced motion (playwright.config.ts): the home shows the demo's
   fallback, the slideshow of screenshots. */
for (const colorScheme of colorSchemes) {
  test.describe(colorScheme, () => {
    test.use({ colorScheme });
    for (const { name, path } of pages) {
      test(name, async ({ page }) => {
        await openSettled(page, path);
        await expectNoSeriousViolation(page);
      });
    }
  });
}

/* With motion allowed: on a wide screen the home shows the film, playing, and
   on a phone still the fallback. */
test.describe('motion', () => {
  test.use({ reducedMotion: 'no-preference' });
  for (const colorScheme of colorSchemes) {
    test.describe(colorScheme, () => {
      test.use({ colorScheme });
      for (const { name, path } of pages.filter((each) => each.screenshot)) {
        test(name, async ({ page }, testInfo) => {
          await openSettled(page, path);
          const film = page.locator('[data-film]');
          if (testInfo.project.name === 'desktop') {
            await expect(film).toBeVisible();
            await page
              .locator('[data-film] astro-island:not([ssr])')
              .waitFor({ state: 'attached' });
          } else {
            await expect(film).toBeHidden();
          }
          await expectNoSeriousViolation(page);
        });
      }
    });
  }
});
