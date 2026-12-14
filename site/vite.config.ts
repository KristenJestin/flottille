import { defineConfig } from 'vite-plus';

/**
 * Vite+ blocks only. Astro owns the build (`astro.config.mjs`); this file is
 * what `vp fmt` / `vp lint` / `vp check` read.
 */
export default defineConfig({
  fmt: {
    ignorePatterns: ['dist/**', '.astro/**'],
    singleQuote: true,
    semi: true,
    sortPackageJson: true,
  },
  lint: {
    ignorePatterns: ['dist/**', '.astro/**'],
    options: {
      typeAware: true,
      typeCheck: true,
    },
  },
});
