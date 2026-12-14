import { rename, rm } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

/**
 * Astro writes the root 404 as /404.html but any other one as a directory page
 * (/fr/404/index.html). Cloudflare serves the nearest 404.html to an unknown
 * address (`not_found_handling` in wrangler.jsonc), so the French one is moved
 * to /fr/404.html.
 */
export default function localized404(locales = ['fr']) {
  return {
    name: 'flottille-localized-404',
    hooks: {
      'astro:build:done': async ({ dir, logger }) => {
        for (const locale of locales) {
          const from = fileURLToPath(new URL(`${locale}/404/index.html`, dir));
          const to = fileURLToPath(new URL(`${locale}/404.html`, dir));
          await rename(from, to);
          await rm(fileURLToPath(new URL(`${locale}/404/`, dir)), { recursive: true, force: true });
          logger.info(`/${locale}/404.html`);
        }
      },
    },
  };
}
