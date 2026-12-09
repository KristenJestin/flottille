import { execFileSync } from 'node:child_process';
import { defineConfig } from '@playwright/test';

/* The tests serve dist/ through portless, which gives the server a free port and a
   name: https://<worktree>.flottille-test.localhost in a git worktree, so that two
   workspaces can test at the same time. `portless get` prints that address, worktree
   prefix included, without the server running. Without portless (PORTLESS=0, or no
   binary), the server runs by itself on its fallback port, 4399. */
const name = 'flottille-test';
const fallbackURL = 'http://127.0.0.1:4399';

function portlessURL(): string | undefined {
  if (process.env.PORTLESS === '0') return undefined;
  try {
    const url = execFileSync('portless', ['get', name], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
      timeout: 10_000,
    }).trim();
    return /^https?:\/\/\S+$/.test(url) ? url : undefined;
  } catch {
    return undefined;
  }
}

const portless = portlessURL();
const baseURL = portless ?? fallbackURL;

/* Screenshots and accessibility checks, run on the built site: `bun run build`
   first, then `bun run test:screenshots` or `bun run test:a11y`. dist/ is
   served by tests/serve.mjs. Reduced motion stills the animations, the reveal
   and the demo, so a capture does not depend on when it is taken. */
export default defineConfig({
  testDir: 'tests/e2e',
  /* Baselines are committed next to the specs, one folder per spec. */
  snapshotPathTemplate: '{testDir}/baselines/{testFileName}/{arg}-{projectName}{ext}',
  fullyParallel: false,
  workers: 1,
  reporter: [['list']],
  expect: {
    toHaveScreenshot: {
      animations: 'disabled',
      /* Anti-aliasing varies a little from one run to the next: a pixel may
         differ a little in colour, and a few of them may differ altogether. */
      threshold: 0.2,
      maxDiffPixelRatio: 0.005,
    },
  },
  use: {
    baseURL,
    /* portless signs its https addresses with its own CA, which the browser may not know. */
    ignoreHTTPSErrors: portless !== undefined,
    contextOptions: { reducedMotion: 'reduce' },
  },
  projects: [
    { name: 'desktop', use: { browserName: 'chromium', viewport: { width: 1440, height: 900 } } },
    {
      name: 'phone',
      use: { browserName: 'chromium', viewport: { width: 390, height: 844 }, hasTouch: true },
    },
  ],
  webServer: {
    command: portless ? `portless run --name ${name} node tests/serve.mjs` : 'node tests/serve.mjs',
    url: `${baseURL}/`,
    ignoreHTTPSErrors: portless !== undefined,
    /* portless runs the server in a session of its own: only a SIGTERM to portless stops both,
       the default SIGKILL would leave the server running, orphaned. */
    gracefulShutdown: { signal: 'SIGTERM', timeout: 5_000 },
    reuseExistingServer: false,
    timeout: 20_000,
  },
});
