/**
 * Watches the demo player on a running site, headless: it plays, it stops out of
 * sight and in a hidden tab, the chapters seek, reduced motion keeps it still,
 * and the static HTML is already scaled. Prints what it measured, takes shots.
 * Usage: node scripts/player-check.mjs [base url] [output folder] [path]
 * Without a base url: the dev server's address, as portless gives it (`portless get flottille`).
 */
import { execFileSync } from 'node:child_process';
import { chromium } from 'playwright';

function devURL() {
  try {
    return execFileSync('portless', ['get', 'flottille'], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
  } catch {
    return 'http://127.0.0.1:4321'; // Astro's own default, without portless.
  }
}

const [base = devURL(), out = 'shots', path = '/demo'] = process.argv.slice(2);
const browser = await chromium.launch();
const failures = [];
const expect = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};

/** The film's time, read back from the chapter bars (each fills as its chapter plays). */
const progress = (tab) =>
  tab.$$eval('ol[aria-label] button > span > span', (bars) =>
    bars.map((bar) => Number(/scaleX\(([\d.e-]+)\)/.exec(bar.style.transform)?.[1] ?? 0)),
  );
const sum = (values) => values.reduce((a, b) => a + b, 0);

async function open(options = {}) {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 1,
    ignoreHTTPSErrors: true, // portless signs its https addresses with its own CA
    ...options,
  });
  const tab = await context.newPage();
  tab.on('pageerror', (e) => failures.push(`page error: ${e.message}`));
  tab.on('console', (m) => m.type() === 'error' && failures.push(`console: ${m.text()}`));
  await tab.goto(base + path, { waitUntil: 'networkidle' });
  return { context, tab };
}

// Plays, pauses out of sight and in a hidden tab, seeks by chapter.
{
  const { context, tab } = await open();
  await tab.waitForTimeout(1500);
  const a = sum(await progress(tab));
  await tab.waitForTimeout(500);
  const b = sum(await progress(tab));
  expect(b > a, `plays by itself (${a.toFixed(3)} → ${b.toFixed(3)})`);
  await tab.screenshot({ path: `${out}/playing.png` });

  // Room enough below to scroll the film out of sight, whatever the page holds.
  await tab.evaluate(() => {
    const room = document.createElement('div');
    room.style.height = '200vh';
    document.body.append(room);
    window.scrollTo(0, document.body.scrollHeight);
  });
  await tab.waitForTimeout(300);
  const c = sum(await progress(tab));
  await tab.waitForTimeout(800);
  const d = sum(await progress(tab));
  expect(c === d, `stops out of sight (${c.toFixed(3)} = ${d.toFixed(3)})`);
  await tab.evaluate(() => window.scrollTo(0, 0));
  await tab.waitForTimeout(500);
  const e = sum(await progress(tab));
  expect(e > d, `goes on once back in sight (${d.toFixed(3)} → ${e.toFixed(3)})`);

  await tab.evaluate(() => {
    Object.defineProperty(document, 'hidden', { value: true, configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  const f = sum(await progress(tab));
  await tab.waitForTimeout(600);
  const g = sum(await progress(tab));
  expect(f === g, `stops in a hidden tab (${f.toFixed(3)} = ${g.toFixed(3)})`);
  await tab.evaluate(() => {
    Object.defineProperty(document, 'hidden', { value: false, configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  await tab.waitForTimeout(400);
  expect(sum(await progress(tab)) > g, 'goes on once the tab is shown');

  const chapters = await tab.$$('ol[aria-label] button');
  const caption = tab.locator('figcaption');
  expect((await caption.getAttribute('aria-live')) === 'off', 'caption silent while not driven');
  await chapters[1].click();
  await tab.waitForTimeout(1800);
  expect((await caption.getAttribute('aria-live')) === 'polite', 'caption announced once driven');
  const bars = await progress(tab);
  expect(
    bars[0] === 1 && bars[1] > 0 && bars[1] < 1 && (bars[2] ?? 0) === 0,
    `seeks to chapter 2 (${bars.map((x) => x.toFixed(2))})`,
  );
  await tab.screenshot({ path: `${out}/chapter-2.png` });
  // The film marks what its pointer rests on (`data-hover`): wait for the first rest.
  await tab.waitForSelector('[data-hover]', { timeout: 30_000 });
  const aim = await tab.evaluate(() => {
    const tip = document.querySelector('svg[viewBox="3 1 18 22"]').getBoundingClientRect();
    const field = document.querySelector('[data-hover]').getBoundingClientRect();
    return { tip: [tip.left, tip.top], field: [field.left, field.top, field.right, field.bottom] };
  });
  const [x, y] = aim.tip;
  const [left, top, right, bottom] = aim.field;
  expect(
    x > left && x < right && y > top && y < bottom,
    `the pointer rests on its target (${JSON.stringify(aim)})`,
  );

  await chapters.at(-1).focus();
  await tab.keyboard.press('ArrowLeft');
  const back = await progress(tab);
  expect(back.at(-2) < 0.05 && back.at(-1) === 0, 'the arrow keys move between chapters');
  expect(
    await tab.evaluate(() => document.activeElement?.getAttribute('aria-current') === 'step'),
    'focus follows the chapter',
  );

  await chapters.at(-1).click();
  // The camera pushes in some time into the chapter.
  await tab
    .waitForFunction(
      () => /scale\((?!1\))/.test(document.querySelector('[role="img"]').style.transform),
      undefined,
      { timeout: 30_000 },
    )
    .catch(() => {});
  await tab.screenshot({ path: `${out}/zoom.png` });
  const transform = await tab.$eval('[role="img"]', (film) => film.style.transform);
  expect(/scale\((?!1\))/.test(transform), `the camera pushes in (${transform})`);

  await tab.getByRole('button', { name: /^Pause$/ }).click();
  const h = sum(await progress(tab));
  await tab.waitForTimeout(600);
  expect(sum(await progress(tab)) === h, 'pause holds the time');
  await context.close();
}

/**
 * Where the film's parts are drawn, to compare the static HTML with the island awake: its first
 * frame, a spec's page (the tree's first session, Ready, the field of its open question).
 */
const layout = (tab) =>
  tab.evaluate(() =>
    [
      '.scene',
      '.session-row',
      '[data-cursor-target="spec-ready"]',
      '[data-cursor-target="spec-question-1-text"]',
      'figcaption',
      'ol[aria-label]',
    ].map((selector) => {
      const box = document.querySelector(selector).getBoundingClientRect();
      return [
        selector,
        Math.round(box.left),
        Math.round(box.top),
        Math.round(box.width),
        Math.round(box.height),
      ].join(' ');
    }),
  );
let still;

// Reduced motion: never starts by itself.
{
  const { context, tab } = await open({ reducedMotion: 'reduce' });
  await tab.waitForTimeout(1200);
  still = await layout(tab);
  expect(sum(await progress(tab)) === 0, 'reduced motion: still on the first frame');
  expect(
    (await tab.getByRole('button', { name: /^Play$/ }).count()) === 1,
    'reduced motion: offers play',
  );
  await tab.screenshot({ path: `${out}/reduced.png` });
  await context.close();
}

// No script at all: the static HTML is the first frame, already at its size.
{
  const { context, tab } = await open({ javaScriptEnabled: false });
  const fit = await tab.$eval('.scene', (scene) => {
    const box = scene.getBoundingClientRect();
    const stage = scene.parentElement.getBoundingClientRect();
    return {
      scene: box.width,
      stage: stage.width,
      sceneHeight: box.height,
      stageHeight: stage.height,
    };
  });
  expect(
    Math.abs(fit.scene - fit.stage) < 1 && Math.abs(fit.sceneHeight - fit.stageHeight) < 1,
    `static HTML scaled by CSS (${JSON.stringify(fit)})`,
  );
  await tab.screenshot({ path: `${out}/static.png` });
  const drawn = await layout(tab);
  const moved = drawn.filter((line, index) => line !== still[index]);
  expect(
    moved.length === 0,
    `nothing moves when the island wakes${moved.length ? ` (${moved.join('; ')} / ${still.join('; ')})` : ''}`,
  );
  await context.close();
}

// Small screen.
{
  const { context, tab } = await open({ viewport: { width: 390, height: 844 } });
  await tab.waitForTimeout(1500);
  await tab.screenshot({ path: `${out}/mobile.png` });
  await context.close();
}

await browser.close();
if (failures.length) {
  console.log(`\n${failures.length} failure(s):\n${failures.join('\n')}`);
  process.exit(1);
}
