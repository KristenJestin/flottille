import { vitePreprocess } from '@astrojs/svelte';

/** The demo's components (src/demo/) are Svelte 5, with TypeScript in their scripts. */
export default {
  preprocess: vitePreprocess(),
};
