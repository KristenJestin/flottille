/**
 * Reading a compiled timeline at an instant. Every lookup is a binary search:
 * they run on every frame.
 */
import type { Chapter, SoundEvent, Timeline } from './types';

/** The index of the last item whose time is at or before `t`, or -1. */
export function lastIndex(length: number, timeOf: (index: number) => number, t: number): number {
  let low = 0;
  let high = length - 1;
  let found = -1;
  while (low <= high) {
    const mid = (low + high) >> 1;
    if (timeOf(mid) <= t) {
      found = mid;
      low = mid + 1;
    } else high = mid - 1;
  }
  return found;
}

export const clampTime = (timeline: Timeline<unknown>, t: number): number =>
  Math.min(Math.max(t, 0), timeline.duration);

/** Which snapshot is in force at `t`: the same index gives the same state object. */
export function snapshotIndex(timeline: Timeline<unknown>, t: number): number {
  const { snapshots } = timeline;
  return Math.max(
    0,
    lastIndex(snapshots.length, (index) => snapshots[index]!.t, t),
  );
}

export function stateAt<S>(timeline: Timeline<S>, t: number): S {
  return timeline.snapshots[snapshotIndex(timeline, t)]!.state;
}

/** The chapter in force at `t` (the first before it, the last after the end), or -1 without chapters. */
export function chapterIndex(timeline: Timeline<unknown>, t: number): number {
  const { chapters } = timeline;
  if (chapters.length === 0) return -1;
  return Math.max(
    0,
    lastIndex(chapters.length, (index) => chapters[index]!.start, t),
  );
}

export function chapterAt(timeline: Timeline<unknown>, t: number): Chapter | undefined {
  return timeline.chapters[chapterIndex(timeline, t)];
}

export function captionAt(timeline: Timeline<unknown>, t: number): string | null {
  const { captions } = timeline;
  return captions[lastIndex(captions.length, (index) => captions[index]!.t, t)]?.value ?? null;
}

/** Whether the pointer is shown at `t`. */
export function cursorShown(timeline: Timeline<unknown>, t: number): boolean {
  const { shown } = timeline.cursor;
  return shown[lastIndex(shown.length, (index) => shown[index]!.t, t)]?.value ?? false;
}

/**
 * What a field shows at `t` while it is being typed into or erased, or
 * `undefined` outside a run: the state's own value holds then.
 */
export function typedAt(timeline: Timeline<unknown>, field: string, t: number): string | undefined {
  const runs = timeline.typing[field];
  if (!runs) return undefined;
  const run = runs[lastIndex(runs.length, (index) => runs[index]!.start, t)];
  if (!run || t >= run.end) return undefined;
  const { strokes } = run;
  const stroke = strokes[lastIndex(strokes.length, (index) => strokes[index]!.t, t)];
  if (!stroke) return run.full.slice(0, run.from);
  return run.full.slice(0, stroke.n) + (stroke.typo ?? '');
}

/**
 * The sounds in `[from, to)`: what a clock crossed between two frames. Frames
 * that follow each other share their bound, so each sound is handed over once.
 */
export function soundsBetween(timeline: Timeline<unknown>, from: number, to: number): SoundEvent[] {
  const { sounds } = timeline;
  const before = (t: number) => {
    let low = 0;
    let high = sounds.length;
    while (low < high) {
      const mid = (low + high) >> 1;
      if (sounds[mid]!.t < t) low = mid + 1;
      else high = mid;
    }
    return low;
  };
  return sounds.slice(before(from), before(to));
}
