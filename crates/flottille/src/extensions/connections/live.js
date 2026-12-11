// Flottille's live view of an agent's browser (#1734, `docs/extensions.md`, "The live view"):
// connects to the socket Playwright MCP binds for its browser, sends the page's frames to the
// daemon, and plays the user's input in the same page.
//
//   node live.js <socket> <the @playwright/mcp entry it runs from>
//
// The daemon writes one JSON line per verb on stdin (`{"id", "verb", "before", ...}`: a verb
// still waiting at `before`, in milliseconds since the epoch, is dropped unplayed); the helper
// writes one JSON line per message on stdout: `ready`, a `frame` (a JPEG in base64, the page's
// size in CSS pixels, `sharp` for the still picture at the device's scale), a `dialog` opened (or
// `null` once gone, whoever answered it), a `filechooser` opened, a verb `done`, an `error`, and
// `unsupported` when the user's Playwright has no screencast. Its verbs carry coordinates, keys
// and text, never code: there is no verb that runs a script, and nothing read from stdin is ever
// evaluated. `ready` says the page's size as the helper found it; `restore` sets the size the
// daemon gives, the page's own from before the first view (which the daemon keeps), to each page
// the view resized. `watch` streams the page at `index` among the browser's pages (a tab, #1801),
// and a verb's `index` plays it in that page: neither selects a tab of Playwright MCP's, whose
// current tab stays the agent's.
'use strict';

const { createRequire } = require('module');
const readline = require('readline');

const [socket, entry] = process.argv.slice(2);

function say(message) {
  process.stdout.write(JSON.stringify(message) + '\n');
}

function playwright() {
  // The user's own playwright-core, the one their Playwright MCP runs on.
  const from = createRequire(entry);
  for (const name of ['playwright-core', 'playwright']) {
    try {
      return from(name);
    } catch {}
  }
  throw new Error(`no playwright-core beside ${entry}`);
}

// Only numbers the page can take.
function number(value) {
  return typeof value === 'number' && Number.isFinite(value) ? value : 0;
}

function button(value) {
  return ['left', 'right', 'middle'].includes(value) ? value : 'left';
}

async function main() {
  const { chromium } = playwright();
  const browser = await chromium.connect(socket);
  const context = browser.contexts()[0];
  if (!context) throw new Error('the browser has no context');
  let page = null;
  // The page a `watch` asked, while it is open; else the view follows the last one opened.
  let watched = null;
  // The pages the view resized, which `restore` gives back their size.
  const resized = new Set();
  let dialog = null;
  let streaming = null;
  // The verb being played, whose `done` a dialog it opens says at once.
  let playing = null;

  // The page's dialog gone: answered here, by the agent, or its page left.
  function closed(opened) {
    if (dialog !== opened) return;
    dialog = null;
    say({ dialog: null });
  }

  async function stream(next) {
    if (streaming === next) return;
    if (streaming) await streaming.screencast.stop().catch(() => {});
    streaming = next;
    if (dialog) closed(dialog);
    if (!next) return;
    // A Playwright older than the screencast cannot stream: said, never a cryptic failure.
    if (!next.screencast || typeof next.screencast.start !== 'function') {
      say({ unsupported: true });
      process.exit(2);
    }
    next.on('dialog', (opened) => {
      dialog = opened;
      say({ dialog: { type: opened.type(), message: opened.message(), default: opened.defaultValue() } });
      // The verb that opened it is played: the page now waits for the dialog alone.
      if (playing !== null) {
        say({ done: playing });
        playing = null;
      }
      // The page runs nothing while a dialog is open: this constant of the helper's own returns
      // once the dialog is gone, whoever answered it (the agent's `browser_handle_dialog` too).
      next.evaluate('0').catch(() => {}).finally(() => closed(opened));
    });
    next.on('filechooser', () => say({ filechooser: true }));
    next.on('close', () => {
      if (watched === next) watched = null;
      if (streaming === next) {
        streaming = null;
        current();
      }
    });
    await next.screencast.start({
      quality: 70,
      onFrame: ({ data, viewportWidth, viewportHeight }) => {
        if (streaming !== next) return;
        const size = next.viewportSize() || { width: viewportWidth, height: viewportHeight };
        say({ frame: Buffer.from(data).toString('base64'), width: size.width, height: size.height });
      },
    });
  }

  // The page the view shows: the one watched, else the last one opened that is still open.
  function current() {
    const pages = context.pages().filter((p) => !p.isClosed());
    page = watched && !watched.isClosed() ? watched : pages[pages.length - 1] || null;
    stream(page).catch((error) => say({ error: String(error && error.message) }));
  }
  context.on('page', () => current());
  browser.on('disconnected', () => process.exit(0));
  current();
  say({ ready: true, size: page ? page.viewportSize() : null });

  const lines = readline.createInterface({ input: process.stdin });
  lines.on('close', async () => {
    await stream(null).catch(() => {});
    // Disconnects only: the browser stays the agent's.
    await browser.close().catch(() => {});
    process.exit(0);
  });
  // One verb at a time, in the order they came; but the answer to a dialog at once: the mouse's
  // release that opened it waits until it is answered. A verb whose time passed is never played:
  // the daemon no longer holds the browser's turn for it.
  let queue = Promise.resolve();
  const failed = (error) => say({ error: String(error && error.message) });
  lines.on('line', (line) => {
    let asked;
    try {
      asked = JSON.parse(line);
    } catch {
      return failed(new Error('not a verb'));
    }
    // Each verb is said done once played, so that the daemon holds the connection's turn until
    // then: a login never meets the user's input.
    const done = () => {
      if (playing === asked.id) playing = null;
      say({ done: asked.id });
    };
    if (asked.verb === 'dialog') {
      answer(asked).catch(failed).finally(done);
      return;
    }
    queue = queue
      .then(() => {
        if (typeof asked.before === 'number' && Date.now() > asked.before) return;
        playing = asked.id;
        return verb(asked);
      })
      .catch(failed)
      .finally(done);
  });

  async function answer(asked) {
    const open = dialog;
    if (!open) return;
    if (asked.accept) await open.accept(typeof asked.text === 'string' ? asked.text : undefined);
    else await open.dismiss();
    closed(open);
  }

  // The page at `index` among the browser's pages, else the one the view shows.
  function target(asked) {
    if (typeof asked.index !== 'number') return page;
    return context.pages()[asked.index] || null;
  }

  async function verb(asked) {
    if (asked.verb === 'watch') {
      watched = target(asked);
      current();
      return;
    }
    if (asked.verb === 'restore') {
      // No view watches any more: each page it resized gets back its own size, which the daemon
      // gives (under the browser's turn).
      const size = asked.size;
      const pages = [...resized].filter((p) => !p.isClosed());
      resized.clear();
      if (!size || typeof size !== 'object') return;
      const shown = target({});
      for (const each of pages.length ? pages : shown ? [shown] : []) {
        await each.setViewportSize({
          width: Math.round(number(size.width)),
          height: Math.round(number(size.height)),
        });
      }
      return;
    }
    const page = target(asked);
    if (!page || page.isClosed()) return;
    const x = number(asked.x);
    const y = number(asked.y);
    switch (asked.verb) {
      case 'move':
        return page.mouse.move(x, y);
      case 'down':
        await page.mouse.move(x, y);
        return page.mouse.down({ button: button(asked.button), clickCount: Math.max(1, number(asked.count)) });
      case 'up':
        await page.mouse.move(x, y);
        return page.mouse.up({ button: button(asked.button), clickCount: Math.max(1, number(asked.count)) });
      case 'wheel':
        await page.mouse.move(x, y);
        return page.mouse.wheel(number(asked.dx), number(asked.dy));
      case 'press':
        return page.keyboard.press(String(asked.key));
      case 'type':
        return page.keyboard.type(String(asked.text));
      case 'insert':
        return page.keyboard.insertText(String(asked.text));
      case 'resize':
        resized.add(page);
        return page.setViewportSize({ width: Math.round(number(asked.width)), height: Math.round(number(asked.height)) });
      case 'still': {
        // The page settled: one picture at the device's scale, sharp.
        const size = page.viewportSize();
        const shot = await page.screenshot({ type: 'jpeg', quality: 80, scale: 'device' });
        say({ frame: shot.toString('base64'), width: size && size.width, height: size && size.height, sharp: true });
        return;
      }
      default:
        say({ error: `no verb ${String(asked.verb).slice(0, 32)}` });
    }
  }
}

main().catch((error) => {
  say({ error: String(error && error.message) });
  process.exit(1);
});
