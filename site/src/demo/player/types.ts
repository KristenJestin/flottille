/**
 * A demo, as data: a function from time to a state, compiled once.
 *
 * A script (`director`) is written as if it ran in real time, but nothing is
 * awaited: the clock is a number that moves forward, and `compile()` turns the
 * script into the `Timeline` below. Seeking is a lookup, a chapter is a pair of
 * times, and the picture at any instant depends on that instant alone.
 *
 * Nothing here knows what is being shown: the state `S` is the scenario's. The
 * film's own layers (where the pointer is, where the camera looks, what the
 * caption says, which text is being typed) live beside it on tracks, because
 * the thing being shown does not know it is filmed.
 *
 * Everything is plain, immutable, serialisable data: no function, no class.
 */

/** A state in force from `t` until the next snapshot. Frozen, shared where unchanged. */
export interface Snapshot<S> {
  readonly t: number;
  readonly state: S;
}

/** A value of a track in force from `t` until the next cue. */
export interface Cue<V> {
  readonly t: number;
  readonly value: V;
}

/** A named stretch of the timeline. Chapters tile it: each ends where the next starts. */
export interface Chapter {
  readonly id: string;
  readonly start: number;
  readonly end: number;
}

/**
 * Something to be heard at `t`: `key`, `backspace`, `click`, or any id a script
 * names. The player only hands them to a hook; what they sound like is not its
 * business.
 */
export interface SoundEvent {
  readonly t: number;
  readonly id: string;
}

/**
 * One keystroke of a typing run: from `t`, the field shows the first `n`
 * characters of the run's `full` text, then `typo` if a wrong key was hit.
 */
export interface Stroke {
  readonly t: number;
  readonly n: number;
  readonly typo?: string;
}

/**
 * A field being typed into (or erased), one keystroke at a time, without a
 * snapshot per character: the view derives the visible text from the time.
 * While `start <= t < end` the run overrides the field; at `end` the state
 * holds the final text.
 */
export interface TypeRun {
  readonly field: string;
  readonly start: number;
  readonly end: number;
  /** The text the strokes cut: the final text when typing, the initial one when erasing. */
  readonly full: string;
  /** How much of `full` the field held before the run. */
  readonly from: number;
  readonly erase: boolean;
  readonly strokes: readonly Stroke[];
}

/**
 * The pointer travelling to a target, a `data-cursor-target` measured at
 * render time. It leaves from wherever it is at `start` and arrives by `end`,
 * on a curve bent by `bend` (a share of the distance, signed), aiming at `aim`
 * inside the target's box (0..1 on each axis).
 */
export interface CursorMove {
  readonly start: number;
  readonly end: number;
  readonly target: string;
  readonly bend: number;
  readonly aim: { readonly x: number; readonly y: number };
}

export interface CursorTrack {
  readonly moves: readonly CursorMove[];
  /** When the button goes down. */
  readonly clicks: readonly number[];
  /** Whether the pointer is shown, from each cue on. Hidden until the first. */
  readonly shown: readonly Cue<boolean>[];
}

/**
 * The camera pushing in on a `data-camera-region` (or pulling back to the
 * wide shot, `region: null`) from `t`, over `duration` ms. `zoom` is a
 * factor, or `fit` to fill the frame with the region.
 */
export interface Shot {
  readonly t: number;
  readonly region: string | null;
  readonly zoom: number | 'fit';
  readonly duration: number;
}

export interface Timeline<S> {
  readonly seed: number;
  readonly duration: number;
  /** Sorted by `t`, the first at 0, one per instant. */
  readonly snapshots: readonly Snapshot<S>[];
  readonly chapters: readonly Chapter[];
  /** A caption id, or `null` for none. */
  readonly captions: readonly Cue<string | null>[];
  readonly sounds: readonly SoundEvent[];
  readonly cursor: CursorTrack;
  readonly camera: readonly Shot[];
  /** By field id, sorted, never overlapping. */
  readonly typing: Readonly<Record<string, readonly TypeRun[]>>;
}

/**
 * A text of the state that can be typed into: how to read it and how to write
 * it back. Declared once by a scenario and shared by its script and its view.
 */
export interface Field<S> {
  readonly id: string;
  read(state: S): string;
  write(state: S, value: string): S;
}

export const field = <S>(
  id: string,
  read: (state: S) => string,
  write: (state: S, value: string) => S,
): Field<S> => ({ id, read, write });
