// @ts-check
import svelte from '@astrojs/svelte';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'astro/config';
import localized404 from './integrations/localized-404.mjs';

export default defineConfig({
  // The address the site is served at: it feeds the canonical, alternate and
  // Open Graph links, and the install commands of the static HTML (the browser
  // puts the page's own origin in their place). `SITE_URL` (a
  // build variable, see the README) moves it without touching the code.
  site: process.env.SITE_URL || 'https://flottille.kristenjestin.fr',
  i18n: {
    defaultLocale: 'en',
    locales: ['en', 'fr'],
    routing: {
      prefixDefaultLocale: false,
    },
  },
  // Astro 7's default, 'jsx', drops the whitespace between elements on separate
  // lines, as React does: it would glue the words of this prose-heavy page
  // (`text <span>more</span>`). `true` is HTML-aware compression: it keeps one
  // space wherever HTML would show one.
  compressHTML: true,
  integrations: [
    // /fr/404/index.html moved to /fr/404.html, where Cloudflare looks for it.
    localized404(['fr']),
    // The demo of the window is the one island: Svelte 5 (src/demo/).
    svelte(),
  ],
  vite: {
    plugins: [tailwindcss()],
  },
});
