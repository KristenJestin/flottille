/**
 * The script's side: a director that reads as if it shot in real time.
 *
 *     const d = director(initial, { seed: 7 });
 *     d.chapter('open');
 *     d.caption('open.hello');
 *     d.cursor('new-task', { click: true });
 *     d.set((s) => ({ ...s, dialog: { title: '' } }));
 *     d.type(title, 'Fix the login page');
 *     d.camera('dialog', { zoom: 'fit' });
 *     const timeline = d.compile();
 *
 * Nothing is awaited: each call reads or moves `now`, and `compile()` returns
 * the immutable `Timeline` once. Every chance (the rhythm of a hand on the keys,
 * the curve of the pointer) comes from the seed, so the same seed gives the
 * same timeline, to the millisecond.
 *
 * States are never mutated: `set` takes a function returning the next state,
 * which copies only the branch that changes (`{ ...s, panel: { ...s.panel, open
 * true } }`). Each new state is frozen, so a stray mutation throws at once
 * instead of rewriting the past.
 */
import { seeded } from './random';
import type {
  Chapter,
  Cue,
  CursorMove,
  Field,
  Shot,
  SoundEvent,
  Snapshot,
  Stroke,
  Timeline,
  TypeRun,
} from './types';

export interface DirectorOptions {
  /** Every chance of the script comes from it. */
  seed?: number;
}

export interface TypeOptions {
  /** The mean time between two keystrokes, in ms. */
  speed?: number;
  /** Now and then a neighbouring key, noticed and taken back. */
  typos?: boolean;
}

export interface EraseOptions {
  /** How many characters stay. */
  keep?: number;
  /** The mean time between two backspaces, in ms. */
  speed?: number;
}

export interface CursorOptions {
  /** Press the button on arrival. */
  click?: boolean;
  /** The time the gesture takes, travel and aim; the travel itself depends on the distance. */
  duration?: number;
  /** Move `now` past the gesture (the default), or let the script go on meanwhile. */
  wait?: boolean;
}

export interface CameraOptions {
  /** A factor, or `fit` to fill the frame with the region. */
  zoom?: number | 'fit';
  duration?: number;
  /** Move `now` past the camera's move; by default the script goes on meanwhile. */
  wait?: boolean;
}

/** Pacing defaults: staging choices, not truths. */
export const PACE = {
  typeSpeed: 72,
  eraseSpeed: 42,
  cursorDuration: 900,
  /** How long a button stays down. */
  clickHold: 160,
  cameraDuration: 900,
} as const;

/** Neighbours on a keyboard, for the odd mistyped character. */
const NEIGHBOURS: Record<string, string> = {
  a: 's',
  b: 'v',
  c: 'x',
  d: 'f',
  e: 'r',
  f: 'g',
  g: 'h',
  h: 'j',
  i: 'o',
  j: 'k',
  k: 'l',
  l: 'k',
  m: 'n',
  n: 'm',
  o: 'p',
  p: 'o',
  q: 'w',
  r: 't',
  s: 'd',
  t: 'y',
  u: 'i',
  v: 'b',
  w: 'e',
  x: 'c',
  y: 'u',
  z: 'x',
};

const segmenter = new Intl.Segmenter();

/** The characters of a text as a reader counts them. */
const graphemes = (text: string): string[] =>
  Array.from(segmenter.segment(text), (each) => each.segment);

/** Freezes what is new in a state; a frozen branch is shared, so it stops there. */
function freeze<T>(value: T): T {
  if (typeof value !== 'object' || value === null || Object.isFrozen(value)) return value;
  Object.freeze(value);
  for (const child of Object.values(value)) freeze(child);
  return value;
}

export class Director<S> {
  #now = 0;
  #state: S;
  #random: () => number;
  #seed: number;
  #done = false;
  #snapshots: Snapshot<S>[] = [];
  #chapters: { id: string; start: number }[] = [];
  #captions: Cue<string | null>[] = [];
  #sounds: SoundEvent[] = [];
  #moves: CursorMove[] = [];
  #clicks: number[] = [];
  #shown: Cue<boolean>[] = [];
  #camera: Shot[] = [];
  #typing: TypeRun[] = [];

  constructor(initial: S, options: DirectorOptions = {}) {
    this.#seed = options.seed ?? 1;
    this.#random = seeded(this.#seed);
    this.#state = freeze(initial);
    this.#snapshots.push({ t: 0, state: this.#state });
  }

  /** The script's clock, in ms. */
  get now(): number {
    return this.#now;
  }

  /** The state as it stands. */
  get state(): S {
    return this.#state;
  }

  /** The script's own chance, from the seed. */
  random(): number {
    return this.#random();
  }

  /** Opens a chapter here; it runs until the next one, the last one to the end. */
  chapter(id: string): this {
    this.#open();
    if (this.#chapters.some((each) => each.id === id)) throw new Error(`chapter ${id} twice`);
    const last = this.#chapters.at(-1);
    if (last && last.start === this.#now) throw new Error(`chapter ${last.id} is empty`);
    this.#chapters.push({ id, start: this.#now });
    return this;
  }

  wait(ms: number): this {
    this.#open();
    if (!(ms >= 0)) throw new Error(`wait(${ms})`);
    this.#now += ms;
    return this;
  }

  /** The next state, from this one. Returning the same state records nothing. */
  set(update: (state: S) => S): this {
    this.#open();
    const next = update(this.#state);
    if (next === this.#state) return this;
    this.#state = freeze(next);
    const last = this.#snapshots.at(-1);
    // One state per instant: a later `set` at the same time replaces it.
    if (last && last.t === this.#now)
      this.#snapshots[this.#snapshots.length - 1] = { t: this.#now, state: next };
    else this.#snapshots.push({ t: this.#now, state: next });
    return this;
  }

  /**
   * Types `text` at the end of the field, a key at a time, in a seeded human
   * rhythm: uneven keys, a pause after a space, a longer one after
   * punctuation, a rare hesitation, and now and then a neighbouring key taken
   * back. One sound `key` per key, `backspace` per correction. The state holds
   * the whole text once the last key has landed.
   */
  type(target: Field<S>, text: string, options: TypeOptions = {}): this {
    this.#open();
    const { speed = PACE.typeSpeed, typos = true } = options;
    const before = target.read(this.#state);
    const full = before + text;
    const start = this.#now;
    const strokes: Stroke[] = [];
    let t = start;
    let n = before.length;
    let index = 0;
    let sinceTypo = 0;
    const chars = graphemes(text);

    for (const char of chars) {
      const neighbour = NEIGHBOURS[char.toLowerCase()];
      // Drawn every time, so a script with or without typos keeps its rhythm.
      const roll = this.#random();
      if (typos && neighbour && index >= 3 && sinceTypo > 8 && roll < 0.045) {
        const wrong = char === char.toLowerCase() ? neighbour : neighbour.toUpperCase();
        strokes.push({ t, n, typo: wrong });
        this.#sounds.push({ t, id: 'key' });
        // Long enough to notice the wrong letter before it goes.
        t += speed * (3.2 + this.#random() * 1.6);
        strokes.push({ t, n });
        this.#sounds.push({ t, id: 'backspace' });
        t += speed * (1.3 + this.#random() * 0.7);
        sinceTypo = 0;
      }
      n += char.length;
      strokes.push({ t, n });
      this.#sounds.push({ t, id: 'key' });
      t += this.#keyDelay(char, speed);
      sinceTypo += 1;
      index += 1;
    }

    if (strokes.length === 0) return this;
    this.#typing.push({
      field: target.id,
      start,
      end: t,
      full,
      from: before.length,
      erase: false,
      strokes,
    });
    this.#now = t;
    return this.set((state) => target.write(state, full));
  }

  /** Backspaces the field down to `keep` characters, one sound `backspace` each. */
  erase(target: Field<S>, options: EraseOptions = {}): this {
    this.#open();
    const { keep = 0, speed = PACE.eraseSpeed } = options;
    const full = target.read(this.#state);
    if (full.length <= keep) return this;
    const start = this.#now;
    const strokes: Stroke[] = [];
    let t = start;
    // A backspace takes a whole character, an emoji as much as a letter.
    let n = full.length;
    for (const char of graphemes(full).toReversed()) {
      n -= char.length;
      if (n < keep) break;
      strokes.push({ t, n });
      this.#sounds.push({ t, id: 'backspace' });
      t += speed * (0.8 + this.#random() * 0.4);
    }
    const last = strokes.at(-1);
    if (!last) return this;
    this.#typing.push({
      field: target.id,
      start,
      end: t,
      full,
      from: full.length,
      erase: true,
      strokes,
    });
    this.#now = t;
    return this.set((state) => target.write(state, full.slice(0, last.n)));
  }

  /**
   * The pointer travels to a `data-cursor-target` (shown on its first move).
   * With `click`, the button goes down on arrival (a sound `click`).
   */
  cursor(target: string, options: CursorOptions = {}): this {
    this.#open();
    const { click = false, duration = PACE.cursorDuration, wait = true } = options;
    // Always four draws, whatever the options, so they never shift the rest.
    const side = this.#random() < 0.5 ? -1 : 1;
    const bend = side * (0.06 + this.#random() * 0.16);
    const aim = { x: 0.5 + (this.#random() - 0.5) * 0.3, y: 0.5 + (this.#random() - 0.5) * 0.3 };
    const start = this.#now;
    const end = start + duration;
    if (!this.#isShown()) this.#cue(this.#shown, true);
    this.#moves.push({ start, end, target, bend, aim });
    if (click) {
      this.#clicks.push(end);
      this.#sounds.push({ t: end, id: 'click' });
    }
    if (wait) this.#now = end + (click ? PACE.clickHold : 0);
    return this;
  }

  /** A click where the pointer is. */
  click(): this {
    this.#open();
    this.#clicks.push(this.#now);
    this.#sounds.push({ t: this.#now, id: 'click' });
    this.#now += PACE.clickHold;
    return this;
  }

  hideCursor(): this {
    this.#open();
    if (this.#isShown()) this.#cue(this.#shown, false);
    return this;
  }

  /** Pushes in on a `data-camera-region`, or back to the wide shot with `null`. */
  camera(region: string | null, options: CameraOptions = {}): this {
    this.#open();
    const { zoom = 'fit', duration = PACE.cameraDuration, wait = false } = options;
    this.#camera.push({ t: this.#now, region, zoom: region ? zoom : 1, duration });
    if (wait) this.#now += duration;
    return this;
  }

  /** The narration under the window, by id; `null` for none. */
  caption(id: string | null): this {
    this.#open();
    this.#cue(this.#captions, id);
    return this;
  }

  sound(id: string): this {
    this.#open();
    this.#sounds.push({ t: this.#now, id });
    return this;
  }

  /** The timeline, once: the director is spent after it. */
  compile(): Timeline<S> {
    this.#open();
    this.#done = true;
    const duration = this.#now;
    if (duration <= 0) throw new Error('an empty timeline');

    const chapters: Chapter[] = this.#chapters.map((each, index) => ({
      id: each.id,
      // The first chapter starts with the film, whatever came before it.
      start: index === 0 ? 0 : each.start,
      end: this.#chapters[index + 1]?.start ?? duration,
    }));
    const last = chapters.at(-1);
    if (last && last.start >= duration) throw new Error(`chapter ${last.id} is empty`);

    const typing: Record<string, TypeRun[]> = {};
    for (const run of this.#typing) (typing[run.field] ??= []).push(run);

    // A click lands after its move was filed: sort once, stably.
    const sounds = this.#sounds.toSorted((a, b) => a.t - b.t);

    return freeze({
      seed: this.#seed,
      duration,
      snapshots: this.#snapshots,
      chapters,
      captions: this.#captions,
      sounds,
      cursor: {
        moves: this.#moves,
        clicks: this.#clicks.toSorted((a, b) => a - b),
        shown: this.#shown,
      },
      camera: this.#camera,
      typing,
    });
  }

  /** The time a key takes, from the seed: uneven, slower after a word or a sentence. */
  #keyDelay(char: string, speed: number): number {
    let delay = speed * (0.55 + this.#random() * 0.9);
    const pause = this.#random();
    if (char === ' ') delay += speed * (0.3 + pause * 0.9);
    else if (/[,;:]/.test(char)) delay += speed * (1.5 + pause * 1.5);
    else if (/[.!?…]/.test(char)) delay += speed * (2.5 + pause * 2);
    if (this.#random() < 0.04) delay += speed * (2 + pause * 3);
    return delay;
  }

  #isShown(): boolean {
    return this.#shown.at(-1)?.value ?? false;
  }

  /** One value per instant on a track: a later cue at the same time replaces it. */
  #cue<V>(track: Cue<V>[], value: V): void {
    const last = track.at(-1);
    if (last && last.t === this.#now) track[track.length - 1] = { t: this.#now, value };
    else track.push({ t: this.#now, value });
  }

  #open(): void {
    if (this.#done) throw new Error('this director already compiled its timeline');
  }
}

export const director = <S>(initial: S, options?: DirectorOptions): Director<S> =>
  new Director(initial, options);
