# Showcase site

The showcase site of Flottille (`docs/remote.md`, "The repository"): one static page, in
English (`/`) and French (`/fr/`), light and dark, with a scripted, animated film of the window in
its hero, and real screenshots of the window as its fallback. It started as a copy of the earlier nyx site; nothing of nyx is left but the page's
structure.

The copy lives in `src/data/copy/en.ts` and `src/data/copy/fr.ts`, and every claim there comes from
Flottille's public documents: `README.md`, `docs/design.md`, `docs/tools.md`, `docs/workspaces.md`,
`docs/forges.md`, `docs/tickets.md`, `docs/cli.md`, `docs/releases.md`, `docs/vault.md`, and for
Specs, its amendments and Review, `docs/extensions.md` with their issues (#336, #337, #338); the
Next block follows the repository's milestones. A change of what Flottille does is a change there
first.

It lives in this repository, under `site/`, and is not deployed by it yet (see Deployment). A
change under this folder, like one under `apps/android/`, does not run the Rust suite in CI, except
one under `oauth/`; the site's own checks (`bun run test:fast`, in a `site` job) run when it changes.

`oauth/client.json` is Flottille's client metadata document, the client id it signs in to MCP
servers with (`docs/reference/mcp-authorization.md`, §2). It is not part of the site: the `pages`
workflow publishes `oauth/` alone on GitHub Pages, at `https://kristenjestin.github.io/flottille/`,
on a push to `dev` that changes it and by hand, and nothing else of this folder
(none of the Astro sources). Its `client_id` is its own address: moving it makes every server see a
new client. A test of the daemon keeps it in agreement with the code.

## Stack

| Tool               | Version | Role                                                              |
| ------------------ | ------- | ----------------------------------------------------------------- |
| Astro              | 7.4     | static build, HTML-aware compression (`compressHTML: true`)       |
| Tailwind CSS       | 4.3     | through `@tailwindcss/vite`; every token in `global.css`          |
| `@lucide/astro`    | 1.70    | the icons, as inline SVG at build time                            |
| Svelte             | 5.57    | the film of the window, the page's one island (`@astrojs/svelte`) |
| Geist / Geist Mono | 5       | the window's two faces, served locally                            |
| Vite+ (`vp`)       | 1.5     | format (oxfmt), lint and type-aware lint (oxlint) of TypeScript   |
| TypeScript         | 6       | `astro check` refuses TypeScript 7 for now                        |
| Playwright         | 1.65    | the screenshot and accessibility tests (axe), the shots script    |
| Wrangler           | 4.158   | serves `dist/` as Cloudflare does (`bun run preview`), deploys    |

Bun is the package manager (`devEngines` pins 1.3.14). `@emnapi/runtime` 1.x is declared on
purpose: `astro check` loads `@astrojs/astro2tsx`, which needs it without declaring it, and bun
would otherwise hoist the 2.0 beta that rolldown's wasm binding pins, which breaks it.

## Commands

```sh
bun install
bun run dev         # dev server (astro dev; portless gives it its address, see Ports and addresses)
bun run build       # static build into dist/
bun run preview     # build, then serve dist/ as Cloudflare does (wrangler dev, through portless):
                    # redirects, rewrites, headers and 404 pages included
bun run check       # vp check (format, lint, types of the .ts), astro check (the .astro), svelte-check
bun run test:demo   # the film's unit and continuity tests (vitest, through vp test)
bun run test        # every check below, build included
bun run test:fast   # check, the film's tests, build, links, install scripts: what the CI's `site` job runs
bun run lint        # vp lint
bun run format      # vp fmt (oxfmt does not format .astro files)
bun run typecheck   # astro check
bun run shots -- [url] [folder]                   # headless full-page screenshots of a running site (the dev server by default)
bun run tokens -- <flottille checkout>            # regenerates src/styles/window-tokens.css
bun run tokens -- --check <flottille checkout>    # lists what differs from it, fails if anything does
```

`shots` takes English and French, dark and light, desktop (1440 px) and mobile (390 px) but for
French light mobile, with reduced motion; the first run after a Playwright update needs `bunx playwright install
chromium-headless-shell`. Keep the pictures outside the repository.

## Ports and addresses

No command here names a port. `portless` gives each server a free
port (in `PORT`) and a stable address, `https://<name>.localhost`, with the worktree's name in front in a git
worktree (`https://<worktree>.<name>.localhost`), so that two workspaces never collide. It is installed on the
machine (`npm install -g portless`), not a dependency of the project.

| Server             | Started by                                                                 | Name                | Address, once running            |
| ------------------ | -------------------------------------------------------------------------- | ------------------- | -------------------------------- |
| dev server         | `portless run --name flottille astro dev` (Flottille's `dev` task)         | `flottille`         | `portless get flottille`         |
| built site         | `portless run --name flottille-preview astro preview` (the `preview` task) | `flottille-preview` | `portless get flottille-preview` |
| Cloudflare preview | `bun run preview` (wrangler dev)                                           | `flottille-worker`  | `portless get flottille-worker`  |
| test server        | `bun run test:screenshots`, `bun run test:a11y`                            | `flottille-test`    | `portless get flottille-test`    |

`portless get <name>` prints the address, worktree prefix included, whether or not the server runs. Without
portless (`PORTLESS=0`, or no `portless` binary), the commands fall back to their tools' own defaults:
the test server listens on `127.0.0.1:4399`, wrangler on its own default port, Astro on its own.

## Layout of the code

```
src/
  pages/            index.astro (en), fr/index.astro: each renders LandingPage in its locale;
                    404.astro, fr/404.astro: NotFoundPage; install.sh.ts, install/beta.sh.ts:
                    the install scripts (see Install)
  layouts/Base.astro    head (canonical, hreflang, Open Graph), theme before paint, nav, footer
  components/       the page's sections: Hero, DemoSection (the film, or ShotDemo), ProblemSection,
                    LoopSection,
                    SpecsSection, FeatureSection (one idea, a picture beside it), ToolsMock,
                    FeatureGrid, ProviderStrip, NextSection, InstallSection, Nav, Footer,
                    Logo, Wordmark
  components/ui/    the shared pieces, with typed props: Section, SectionHeader, Label,
                    Button, IconButton, ThemeToggle, Badge, Icon, WindowFrame, Shot,
                    CellGrid, CodeBlock, Backdrop, GithubIcon
  data/             content.ts (copy by locale), copy/{en,fr}.ts, i18n.ts, links.ts,
                    install.ts (the install addresses, their channel and their script),
                    product.ts (tool and provider names), shots.ts (screenshots and their size)
  scripts/          theme.ts, theme-toggle.ts, reveal.ts: the page's client scripts
  styles/global.css the tokens and the few global rules
  styles/window-tokens.css  the window's own (`--w-*`), generated from its sources; global.css
                    feeds the site's tokens from them
  demo/             the film of the window (see The demo): player/, window/, acts/, state.ts,
                    world.ts, strings.ts, captions.ts, labels.ts, Film.svelte, DemoPage.astro
  pages/demo.astro, fr/demo.astro   the film full screen, noindex; demo/window/[shot].astro: the
                    window still, one page per example state, noindex
public/             _redirects (the install rewrites), _headers (their type), shots/, favicon
integrations/       localized-404.mjs: moves fr/404/index.html to fr/404.html
tests/              links.mjs, install.mjs, serve.mjs, e2e/ (Playwright: screenshots, axe)
wrangler.jsonc      the Worker: dist/ as static assets, 404 pages, previews
```

The components never write a value: colours, shadows, radii, type sizes, letter spacing and
timings are tokens declared once in `global.css` (those that are the window's taken from
`window-tokens.css`), and reached through Tailwind (`bg-surface`,
`shadow-window`, `rounded-xl`, `text-ui`, `tracking-label`, `duration-(--motion-panel)`…). The only
inline styles are computed from data (a picture's width, the demo's aspect ratio, a stagger). The
one place a colour is still written outside it is `public/favicon.svg`, a static file.

## The look

- **Colours**: both themes are the window's own palettes (`crates/flottille-ui/src/theme.rs`):
  light is `Palette::light`, dark is `Palette::base`. Neutral greys, a primary at the far end of the
  ink, and the four state colours, each with one meaning (blue runs, amber waits for the user, green
  is done, red failed). Each site token is one role of the window (`--background` is `body`,
  `--surface` is `bg`, `--surface-2` is `card`, `--border` is `line`…, written beside the values),
  so a palette generated from the window can feed them one for one. The glow, the blueprint grid,
  the shadows and the dark bezel around the screenshots are the page's own. A `.dark` wrapper forces
  the dark palette on a subtree: the tool list mock-up stays dark on a light page, as the window
  does.
- **Type**: Geist for text, Geist Mono for names, commands, labels and figures, as in the window;
  `text-ui` is the window's body size (13.5 px).
- **Radii**: the window's (`theme::radius`): a pill 5, a row or button 7, a field 11, a card 12,
  the composer 16.
- **Motion**: the window's grammar (`motion.rs`): ease-out cubic, hover 140 ms (the default of every
  `transition-*`), an entrance of 240 ms rising 6 px, a panel or state 280 ms, siblings 70 ms apart;
  reduced motion honoured.
- **Mark**: the hull and two sails, taken verbatim from the brand's `mark.svg`
  (`assets/brand/` of the flottille repository). The sails are filled right triangles and the hull
  a cubic curve, all using `currentColor` so the tile's colours drive them through Tailwind tokens
  (`bg-primary`, `text-primary-foreground`). `Logo.astro` is the only home of the inline mark;
  `Wordmark.astro` pairs it with the name. The favicon (`public/favicon.svg`) is the brand's
  `favicon.svg`, verbatim; it may hold hardcoded colours as a static file. The apple-touch-icon
  (`public/apple-touch-icon.png`) and the manifest icon (`public/icon-512.png`) come from the
  brand's `png/icon-full-512.png` and `png/icon-512.png`. The social-preview PNGs
  (`public/social-preview.png`, `public/social-preview-fr.png`, 1280 × 640) are rendered from the
  brand's SVGs by Playwright; they feed the `og:image` per locale in `Base.astro`. To regenerate
  them after a brand change, run `tools/brand.sh` in the brand folder, then:
  ```sh
  bun run brand:social <path-to-flottille/assets/brand>
  ```

## The demo

### The film

The hero plays a film of Flottille's window, drawn in Svelte 5 and scripted, in four acts
(`src/demo/acts/`): `launch`, a spec's last question answered, the spec made Ready and its
development launched; `split`, the lead splits the spec between two workers, their share of
context climbing in the rail, the mode moved from Ask to Auto, one worker reporting; `request`,
"Request #1 · Run pnpm test" waiting in "Waiting for you", allowed by the pointer; `run` and
`child`, a task's live output in its drawer, then a worker read in read-only. It loops. The window
stays in English, as the real one; the captions and the player's controls are in English and
French, by id (`captions.ts`, `labels.ts`). `/demo` and `/fr/demo` show it full screen.

- **The player** (`src/demo/player/`, generic): a script is written once with a director
  (`director.ts`: `chapter`, `wait`, `set`, `type`, `cursor`, `camera`, `caption`, `sound`) and
  compiled once into frozen snapshots that share every branch they do not change, from a seeded
  random (the hand's rhythm, the pointer's curves): the same seed gives the same film. The clock
  (`clock.svelte.ts`) is one number, every state a lookup at it, so a seek is an assignment; it
  stops out of view and in a hidden tab, and never starts by itself under reduced motion. The
  window is drawn at 1440 × 900 and scaled; the pointer aims at `data-cursor-target` elements, the
  camera frames `data-camera-region` ones.
- **The window** (`src/demo/window/`, `state.ts`) is drawn from a state alone, with the window's
  own tokens (`--w-*`) and the few sizes `window.css` names with their Rust source, and moves with
  its grammar (`window/motion.ts`). Seeking lands at once.
- **The world** (`world.ts`) is the screenshots' one: `ledgerline`, `tidepool`, invented agents,
  conversations, outputs.

### Keeping it faithful to the window

The film must show only what Flottille does. When the window changes:

- `bun run tokens -- --check <flottille checkout>` lists every colour, radius, timing or size of
  the window that moved; `bun run tokens -- <checkout>` takes them.
- Every text the window shows is in `src/demo/strings.ts`, each with the Rust file and function it
  comes from: search them there again. Act 1 shows Specs as on Flottille's `feat/specs` branch
  (`crates/flottille-window/src/extensions/specs.rs`), not yet released.
- `bun run test:demo` compiles the whole film and runs its continuity rules (`player/continuity.ts`,
  `acts/continuity.ts`): nothing disappears and comes back, typed text never shortens, each target
  the pointer aims at is drawn, a request waits until it is answered and only on a click, the bell
  counts what waits, a context share never goes down, each act ends where the next begins.
- `/demo/window/<shot>/` draws the window still for each example state of `world.ts`, at the
  screenshots' size, to compare with `public/shots/`. The screenshots are older than the window
  (2026-11-01): the tree now lists sessions flat, two lines each, the rail has no "Prepared" line,
  the run drawer has Restart and Expand, the model is a picker; the film follows the code.

### The fallback

Real screenshots of Flottille's window, in `public/shots/`, taken in a headless nested Weston on a
throwaway daemon with a scripted fake agent: the projects (`ledgerline`, `tidepool`), agents and
conversations are invented. The only retouch is the compositor's mouse pointer, painted over in an
empty corner of the sidebar. The section pictures are crops of the same captures at their own
pixel size (`src/data/shots.ts`). The demo shows them as chapters, a set of tabs that arrow keys
move through; it advances on its own while in sight, until the reader picks one, and never moves
under reduced motion. Its caption is announced to screen readers only once the reader drives it.

On the home page, that slideshow is the fallback of the film (`src/demo/Film.svelte`, the one
`/demo` plays): `DemoSection.astro` shows the film from `lg` (1024 px) up when motion is allowed,
the slideshow below it (the film's 13.5 px text would be drawn under 9 px) or under reduced motion.
The choice is CSS alone (`lg:motion-safe:`), and the one not shown is `display: none`: out of the
accessibility tree, and nothing of it loads. The film is a `client:visible` island, whose script
(about 180 KB, 60 KB gzipped) is fetched only once it is displayed and in view; its first instant
is in the static HTML, in a box its aspect ratio reserves, so nothing moves when it wakes. The
slideshow's pictures are all lazy, and a hidden lazy picture is never fetched. What both cost
everyone is the film's first instant in the HTML and its stylesheet (`world.css`, 9 KB gzipped).

### Sound

The film can be heard clicking, off by default: the speaker button of its controls turns it on.
Typing is silent: the keyboard recording the film once had (keyb's Keychron K2, as re-cut by the
nyx site) has no licence this repository can show, so it is not here, and the `key`, `backspace`
and `enter` sounds of the script (`director.type`) play nothing.

Each click of the pointer plays `public/sounds/click.ogg`, press then release: 0.11 s to 0.33 s of
Remotion's `mouse-click.wav` (the file nyx used), mono, 32 kHz, Vorbis, 5.5 KB. Remotion's page
for it (https://www.remotion.dev/docs/sfx/mouse-click) credits "Mouse Click Sound.mp3" by
Pixeliota, https://freesound.org/s/678248/, under Creative Commons 0, and says its sounds can be
used without attribution; the freesound page links the same CC0 1.0 deed. Its offsets and the
variation of each click are in `src/demo/player/sound-sprite.ts`, the Web Audio player in
`sound.ts`.

Nothing is downloaded and no `AudioContext` exists until the first click on the button; then the
file is fetched, once. Turned off, what rings is cut and the context suspended. A film out of
view, in a hidden tab or being sought through makes no sound. If the file cannot be loaded, the
button goes back to off.

| Sound                       | Source                                            | Licence                          |
| :-------------------------- | :------------------------------------------------ | :------------------------------- |
| click (`click.ogg`, 5.5 KB) | Pixeliota on freesound (678248), through Remotion | CC0 1.0 (freesound and Remotion) |

A sound added to the site is added with its source and its licence in this table; one whose
licence cannot be shown does not come in.

## Accessibility and languages

A skip link, `lang` on the page and on each link to the other language, `hreflang` alternates, one
`h1`, then an `h2` for each titled section (the footer's column titles too), visible focus (the primary, as the
window's focus ring), and every section visible without JavaScript: the reveal on scroll is only
armed once a script has run.

## Install

The page shows two tabs — Stable and Beta — each with its one-line command and a copy button,
built from `site` (so from `SITE_URL`) for the static HTML; in the browser, `CodeBlock` (its
`origin` prop) puts the page's own origin in its place, shown and copied alike, over http or
https only, so that a preview or a local build names itself. Beside it, a link to the script on GitHub and one to the
releases. Stable is the default tab.

| Address           | Built into               | Gives                                               |
| :---------------- | :----------------------- | :-------------------------------------------------- |
| `/install`        | `dist/install.sh`        | `defaultChannel` of `src/data/install.ts`: `stable` |
| `/install/stable` | `dist/install/stable.sh` | the stable                                          |
| `/install/beta`   | `dist/install/beta.sh`   | the beta                                            |

The installer stays one script, `install.sh` in Flottille's repository (its channels and arguments:
`docs/releases.md` there). What the site serves is a few lines of POSIX `sh`, generated at build by
the prerendered endpoints `src/pages/install.sh.ts`, `src/pages/install/stable.sh.ts` and
`src/pages/install/beta.sh.ts`: they
download `install.sh` from the `dev` branch of `KristenJestin/flottille` and run it with
`--channel <channel>`, then whatever follows `sh -s --`. Everything is inside a function called on
the last line, so a download cut short runs nothing.

- **The short addresses are rewrites**: a file cannot be both `dist/install` and the folder
  `dist/install/`, so `public/_redirects` serves `/install.sh` at `/install`,
  `/install/stable.sh` at `/install/stable`, and `/install/beta.sh` at `/install/beta`
  (status 200: the address stays). `public/_headers` gives them `text/plain; charset=utf-8`,
  shown in a browser rather than downloaded, cached five minutes.
- **Channels**: `/install` gives `defaultChannel` (currently `stable`); `/install/stable` and
  `/install/beta` give their channel explicitly. To add a channel: an endpoint under
  `src/pages/install/`, a rewrite in `public/_redirects`, and a line in `tests/install.mjs`.
- **Check it**: `bun run test:install` checks the built scripts (`sh -n`, channel, rewrite, type);
  `bun run preview`, then `curl -sSD - "$(portless get flottille-worker)/install/beta"` shows what the
  Worker answers. Never pipe it into `sh` to test: that installs Flottille.

## Tests

`bun run test` runs every check, on a build; each also runs alone:

| Command                    | Checks                                                                                                                               | Needs `dist/` |
| :------------------------- | :----------------------------------------------------------------------------------------------------------------------------------- | :-----------: |
| `bun run check`            | format, lint and types (`vp check`), then the `.astro` files (`astro check`), then the `.svelte` ones (`svelte-check`)               |      no       |
| `bun run test:demo`        | the film: its player, its compiled timeline, its continuity rules (vitest)                                                           |      no       |
| `bun run test:links`       | every internal link of `dist/`, its fragment, and every target of `public/_redirects`                                                |      yes      |
| `bun run test:install`     | the install scripts: rewrite, text type, `sh -n`, the channel, the installer they download                                           |      yes      |
| `bun run test:screenshots` | whole-page captures of both home pages, light and dark, desktop and phone, against baselines; the film on its first instant, desktop |      yes      |
| `bun run test:a11y`        | axe on both home pages and both 404 pages, light and dark, desktop and phone; the homes with motion too                              |      yes      |

`bun run test:fast` is check, the film's tests, build, links and install scripts; `bun run test` adds the
screenshots and axe.

- **Links**: a page is an address with a trailing slash, as Cloudflare serves it; an address
  without one goes through a redirect and fails. A link with a fragment (`/#install`) must find
  that id in its page. Absolute links to the site itself (canonical, alternates) are checked too,
  against `SITE_URL` as the build read it. External links are not tested.
- **How they run**: the two Playwright suites start `tests/serve.mjs` (a plain file server on
  `dist/`) with `portless run --name flottille-test node tests/serve.mjs`: portless gives it the port
  (`PORT`) and the address, and `playwright.config.ts` reads that address with
  `portless get flottille-test` for its `baseURL`, so two workspaces can test at the same time.
  **portless is required**; without it (`PORTLESS=0`, or no binary) the server runs on its own
  fallback, `http://127.0.0.1:4399`, and then only one run at a time fits. Playwright stops it with a SIGTERM
  when it ends (`gracefulShutdown`): portless runs the server in a session of its own, which a SIGKILL
  would leave behind.
  The tests assume no address: the install commands, which the page rewrites with its own origin,
  are masked in the captures (`[data-origin]`), and `links` reads `dist/` alone.
- **Screenshots**: Chromium on `dist/` served by `tests/serve.mjs`, reduced motion (every section
  shown, the demo's fallback on its first chapter), a small tolerance for anti-aliasing. The film
  is captured on its own, motion allowed, on desktop: the page's clock (`page.clock`) is paused
  before it loads, so the film stays on its first instant without a line of test in the site
  (`openFilm` in `settle.ts`). After a change on
  purpose, `bun run test:screenshots:update` replaces the baselines in
  `tests/e2e/baselines/`, and the new images go in the commit. They are made on Linux: fonts and
  rendering elsewhere may differ. The first run after a Playwright update needs
  `bunx playwright install chromium-headless-shell`.
- **Accessibility**: `tests/e2e/a11y.spec.ts`, failing on serious and critical violations only;
  the rules still broken in the site would be named at the top of the file (none today).

## Deployment

Cloudflare Workers Builds, connected to this repository with `site` as the root directory: `main` is deployed to production, any
other branch gets a preview URL, behind Cloudflare Access. The Worker has no code: it serves the
static assets of `dist/` (`wrangler.jsonc`), with `public/_redirects` and `public/_headers`, and
an unknown address gets the nearest `404.html` (`/fr/…` the French one). `workers_dev` is off:
production is on the custom domain only.

To set in the Cloudflare dashboard, once:

- **The Worker** `flottille-site` (the `name` of `wrangler.jsonc`), connected to this repository,
  production branch `main`, builds for the other branches on (Settings > Builds).
- **Build command**: `bun run build`.
- **Deploy command**: `npx wrangler deploy`; **non-production branch deploy command**:
  `npx wrangler preview` (Worker Previews, open beta in Wrangler 4.158).
- **Build variables**: `BUN_VERSION=1.3.14` (the version `devEngines` pins), and `SITE_URL` when
  the site is not at `https://flottille.kristenjestin.fr`: it moves the canonical, alternate and
  Open Graph links, and the install commands of the HTML read without JavaScript. Without it, a
  preview's links name the production addresses, which is what they should name anyway; its
  install commands name the preview itself once the page's script has run.
- **The domain**: `flottille.kristenjestin.fr` as a Custom Domain of the Worker (its Domains &
  Routes settings).
- **Access** on the preview URLs, as for the personal site. A preview behind Access does not
  answer `curl`: try the install addresses on production, or locally with `bun run preview`.

## Before publishing

- Check every claim against the release that is current then; the site shows both channels
  (stable and beta) and points to the GitHub releases and to `install.sh` on `dev`.
- The social-preview PNGs (`public/social-preview*.png`) must be regenerated when the brand
  changes: run `tools/brand.sh` in the brand folder, then `bun run brand:social <path-to-brand>`.
- The film's first act shows Specs as on Flottille's `feat/specs` branch: check it against the
  release that ships it. The screenshots of the fallback are older than the window: retake them.

<!-- Throwaway: shows the label alpha at work (#2195). Never merged. -->
