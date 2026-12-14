/**
 * The window's motion grammar (flottille-ui motion.rs, reveal.rs, listing.rs, state.rs,
 * segmented.rs, modal.rs), as Svelte transitions, and what the window takes from the film it is
 * shown in.
 *
 * The durations are the `--w-motion-*` tokens of window-tokens.css (generated from motion.rs),
 * read from the page once in the browser: nothing here writes a duration. A film hands the window
 * a `WindowFilm` by context (`setFilm`), whose `ms` is 0 during a seek or under reduced motion, so
 * a cut lands at once; without a film (the still preview pages, the server) every motion is 0 and
 * the window is a picture.
 *
 * What each motion is, as the Rust draws it:
 * - `enter`: a block, row or card that appears fades in while rising `--w-motion-rise` px, over
 *   ENTER, after `index` × STAGGER (MAX_STAGGER at most) when siblings arrive together.
 * - `rising`: a row of a `Listing` drawn `.rising()` (the tree): the same, over PANEL.
 * - `unfold`: a block that comes and goes (`presence`, an `Item`): its height and opacity, PANEL.
 * - `swap`: a state icon or a pill that changes grows from SWAP_FROM and fades in, PANEL.
 * - `changing`: a line whose text changes fades back in from SWAP_FROM, HOVER.
 * - `modal`: a modal rises and fades, its scrim fades, MODAL.
 * - `slide`: the run's drawer comes from a little to the right, fading in, PANEL.
 */
import { getContext, setContext } from 'svelte';
import { cubicOut } from 'svelte/easing';
import type { TransitionConfig } from 'svelte/transition';

/** The durations of motion.rs, by their name there. */
export type Duration = 'enter' | 'panel' | 'cover' | 'hover' | 'press' | 'modal';

export interface WindowFilm {
  /** A duration of the grammar, as it should play now: 0 during a seek or under reduced motion. */
  ms(name: Duration): number;
  /** What a typed field shows now: the keys typed so far while a run lasts, `fallback` otherwise. */
  text(field: string, fallback: string): string;
}

/** The grammar's numbers that are not durations. */
export interface Grammar {
  readonly durations: Readonly<Record<Duration, number>>;
  readonly stagger: number;
  readonly maxStagger: number;
  readonly rise: number;
  readonly swapFrom: number;
}

const zero: Grammar = {
  durations: { enter: 0, panel: 0, cover: 0, hover: 0, press: 0, modal: 0 },
  stagger: 0,
  maxStagger: 0,
  rise: 0,
  swapFrom: 1,
};

let read: Grammar | undefined;

/** The tokens, read from the page once (`:root` holds them); all at rest on the server. */
export function grammar(): Grammar {
  if (read) return read;
  if (typeof document === 'undefined') return zero;
  const style = getComputedStyle(document.documentElement);
  const number = (name: string) => Number.parseFloat(style.getPropertyValue(`--w-motion-${name}`));
  const durations = {
    enter: number('enter'),
    panel: number('panel'),
    cover: number('cover'),
    hover: number('hover'),
    press: number('press'),
    modal: number('modal'),
  };
  // Not loaded yet: say nothing moves, and read again next time.
  if (!Number.isFinite(durations.enter)) return zero;
  read = {
    durations,
    stagger: number('stagger'),
    maxStagger: number('max-stagger'),
    rise: number('rise'),
    swapFrom: number('swap-from'),
  };
  return read;
}

const still: WindowFilm = { ms: () => 0, text: (_, fallback) => fallback };

const key = Symbol('window-film');

export const setFilm = (film: WindowFilm): WindowFilm => setContext(key, film);

/** The film the window is shown in, or a still one. */
export const useFilm = (): WindowFilm => getContext<WindowFilm | undefined>(key) ?? still;

/* --------------------------------------------------------------- transitions */

export interface MotionParams {
  film: WindowFilm;
  /** Its place among siblings that arrive together. */
  index?: number;
  /** For a cross-fade: which duration of the grammar it takes. */
  over?: Duration;
}

const delayOf = (film: WindowFilm, index: number): number => {
  const g = grammar();
  // A stagger is part of the entrance: a seek or reduced motion has none either.
  return film.ms('enter') === 0 ? 0 : g.stagger * Math.min(index, g.maxStagger);
};

/** reveal.rs `enter`: fades in while rising, over ENTER, after its stagger. */
export function enter(_: Element, { film, index = 0 }: MotionParams): TransitionConfig {
  const { rise } = grammar();
  return {
    delay: delayOf(film, index),
    duration: film.ms('enter'),
    easing: cubicOut,
    css: (t) => `opacity: ${t}; translate: 0 ${(1 - t) * rise}px;`,
  };
}

/** listing.rs `Item::rising`: a tree row arrives at its full size, rising and fading over PANEL. */
export function rising(_: Element, { film, index = 0 }: MotionParams): TransitionConfig {
  const { rise } = grammar();
  return {
    delay: delayOf(film, index),
    duration: film.ms('panel'),
    easing: cubicOut,
    css: (t) => `opacity: ${t}; translate: 0 ${(1 - t) * rise}px;`,
  };
}

/** reveal.rs `presence`, listing.rs `Item`: unfolds from no height and fades in, PANEL; folds away the same. */
export function unfold(node: Element, { film }: MotionParams): TransitionConfig {
  const height = (node as HTMLElement).offsetHeight;
  return {
    duration: film.ms('panel'),
    easing: cubicOut,
    css: (t) => `height: ${t * height}px; opacity: ${t}; overflow: hidden;`,
  };
}

/**
 * session.rs, the rail's gauge: its bar unfolds sideways, its gap with it, and fades in, PANEL
 * (`fade("rail-context-bar-…")`: `ml(XS * bar)`, `w(32 * bar)`, `opacity(bar)`).
 */
export function widen(node: Element, { film }: MotionParams): TransitionConfig {
  const element = node as HTMLElement;
  const width = element.offsetWidth;
  const margin = Number.parseFloat(getComputedStyle(element).marginLeft) || 0;
  return {
    duration: film.ms('panel'),
    easing: cubicOut,
    css: (t) => `width: ${t * width}px; margin-left: ${t * margin}px; opacity: ${t};`,
  };
}

/** state.rs `StateIcon`, `Pill`: a new state grows from SWAP_FROM and fades in, PANEL. */
export function swap(_: Element, { film }: MotionParams): TransitionConfig {
  const { swapFrom } = grammar();
  return {
    duration: film.ms('panel'),
    easing: cubicOut,
    css: (t) => {
      const scale = swapFrom + (1 - swapFrom) * t;
      return `scale: ${scale}; opacity: ${t};`;
    },
  };
}

/** reveal.rs `changing`: a line whose text changed fades back in from SWAP_FROM, HOVER. */
export function changing(_: Element, { film }: MotionParams): TransitionConfig {
  const { swapFrom } = grammar();
  return {
    duration: film.ms('hover'),
    easing: cubicOut,
    css: (t) => `opacity: ${swapFrom + (1 - swapFrom) * t};`,
  };
}

/**
 * drawer.rs `Drawer::detail`: the run's panel comes from `DETAIL_SLIDE` px to the right of its
 * place while it fades in, PANEL; it leaves the same way. The distance is the panel's
 * `--wd-drawer-slide`.
 */
export function slide(node: Element, { film }: MotionParams): TransitionConfig {
  const by = Number.parseFloat(getComputedStyle(node).getPropertyValue('--wd-drawer-slide')) || 0;
  return {
    duration: film.ms('panel'),
    easing: cubicOut,
    css: (t) => `opacity: ${t}; translate: ${(1 - t) * by}px 0;`,
  };
}

/** modal.rs: the card rises and fades, MODAL. */
export function modal(_: Element, { film }: MotionParams): TransitionConfig {
  const { rise } = grammar();
  return {
    duration: film.ms('modal'),
    easing: cubicOut,
    css: (t) => `opacity: ${t}; translate: -50% calc(-50% + ${(1 - t) * rise}px);`,
  };
}

/** modal.rs: the scrim fades, MODAL. */
export function scrim(_: Element, { film }: MotionParams): TransitionConfig {
  return {
    duration: film.ms('modal'),
    easing: cubicOut,
    css: (t) => `opacity: ${t};`,
  };
}

/**
 * session.rs `Reply`: Send and Stop cross-fade in one slot over HOVER; `StatusLine`'s words
 * cross-fade over PANEL (`over: 'panel'`).
 */
export function crossfade(_: Element, { film, over = 'hover' }: MotionParams): TransitionConfig {
  return {
    duration: film.ms(over),
    easing: cubicOut,
    css: (t) => `opacity: ${t};`,
  };
}
