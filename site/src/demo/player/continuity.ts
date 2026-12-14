/**
 * Jumps a viewer would see: checked on the compiled timeline, not by eye.
 *
 * A rule reads the whole timeline and returns what it found wrong, with the
 * instant. The generic ones are here; an act adds its own (its fields, which
 * targets its window draws in which state) and runs them in a test:
 *
 *     expect(check(timeline, [...generic(), typedFields([composer]), cursorTargets(has)])).toEqual([]);
 */
import { stateAt } from './timeline';
import type { Field, Timeline } from './types';

export interface Issue {
  rule: string;
  t: number;
  message: string;
}

export type Rule<S> = (timeline: Timeline<S>) => Issue[];

export function check<S>(timeline: Timeline<S>, rules: readonly Rule<S>[]): Issue[] {
  return rules.flatMap((rule) => rule(timeline)).sort((a, b) => a.t - b.t);
}

/* --------------------------------------------------------------- the frame */

/** Every time is a number inside the film, and every track is in time order. */
export const ordered =
  <S>(): Rule<S> =>
  (timeline) => {
    const issues: Issue[] = [];
    const track = (name: string, times: readonly number[]) => {
      times.forEach((t, index) => {
        if (!Number.isFinite(t) || t < 0 || t > timeline.duration)
          issues.push({
            rule: 'ordered',
            t,
            message: `${name}[${index}] at ${t}, outside the film`,
          });
        const before = times[index - 1];
        if (before !== undefined && t < before)
          issues.push({
            rule: 'ordered',
            t,
            message: `${name}[${index}] before the one ahead of it`,
          });
      });
    };
    track(
      'snapshots',
      timeline.snapshots.map((each) => each.t),
    );
    track(
      'captions',
      timeline.captions.map((each) => each.t),
    );
    track(
      'sounds',
      timeline.sounds.map((each) => each.t),
    );
    track(
      'camera',
      timeline.camera.map((each) => each.t),
    );
    track(
      'cursor',
      timeline.cursor.moves.map((each) => each.start),
    );
    track('clicks', timeline.cursor.clicks);
    for (const [field, runs] of Object.entries(timeline.typing)) {
      track(
        `typing.${field}`,
        runs.map((each) => each.start),
      );
      runs.forEach((run, index) => {
        const next = runs[index + 1];
        if (next && next.start < run.end)
          issues.push({
            rule: 'ordered',
            t: next.start,
            message: `typing.${field}: two runs at once`,
          });
      });
    }
    if (timeline.snapshots[0]?.t !== 0)
      issues.push({ rule: 'ordered', t: 0, message: 'no state at 0' });
    return issues;
  };

/** The chapters tile the film: from 0 to the end, none empty, none twice. */
export const chaptersTile =
  <S>(): Rule<S> =>
  (timeline) => {
    const { chapters, duration } = timeline;
    const issues: Issue[] = [];
    const issue = (t: number, message: string) => issues.push({ rule: 'chapters', t, message });
    if (chapters.length === 0) return issues;
    if (chapters[0]!.start !== 0) issue(0, 'the first chapter does not start at 0');
    if (chapters.at(-1)!.end !== duration)
      issue(duration, 'the last chapter does not end with the film');
    const seen = new Set<string>();
    chapters.forEach((chapter, index) => {
      if (seen.has(chapter.id)) issue(chapter.start, `chapter ${chapter.id} twice`);
      seen.add(chapter.id);
      if (chapter.end <= chapter.start) issue(chapter.start, `chapter ${chapter.id} is empty`);
      const next = chapters[index + 1];
      if (next && next.start !== chapter.end)
        issue(chapter.end, `a gap or an overlap between ${chapter.id} and ${next.id}`);
    });
    return issues;
  };

/* -------------------------------------------------------------- the state */

const absent = (value: unknown) => value === undefined || value === null || value === false;

/** An array's item is followed by its `id` when it has one, by its place otherwise. */
function entries(value: object): [string, unknown][] {
  if (!Array.isArray(value)) return Object.entries(value);
  return value.map((item: unknown, index): [string, unknown] => {
    const id = (item as { id?: unknown } | null)?.id;
    return [typeof id === 'string' || typeof id === 'number' ? `[#${id}]` : `[${index}]`, item];
  });
}

/**
 * Something that leaves the screen and comes back within `within` ms: a key,
 * an item with an `id`, any value but `null`, `undefined` or `false`, gone then
 * back. Only the branches that changed are walked.
 */
export const noFlicker =
  <S>(within = 600): Rule<S> =>
  (timeline) => {
    const issues: Issue[] = [];
    const gone = new Map<string, number>();

    const walk = (before: unknown, after: unknown, path: string, t: number) => {
      if (before === after) return;
      if (absent(before) !== absent(after)) {
        if (absent(after)) gone.set(path, t);
        else {
          const left = gone.get(path);
          if (left !== undefined && t - left < within)
            issues.push({
              rule: 'flicker',
              t,
              message: `${path || '(state)'} left at ${Math.round(left)} ms and came back ${Math.round(t - left)} ms later`,
            });
          gone.delete(path);
        }
        // What came or went with it is the same event.
        return;
      }
      const a =
        typeof before === 'object' && before !== null ? new Map(entries(before)) : new Map();
      const b = typeof after === 'object' && after !== null ? new Map(entries(after)) : new Map();
      for (const key of new Set([...a.keys(), ...b.keys()])) {
        const child = key.startsWith('[') ? `${path}${key}` : path ? `${path}.${key}` : key;
        walk(a.get(key), b.get(key), child, t);
      }
    };

    const { snapshots } = timeline;
    for (let index = 1; index < snapshots.length; index += 1)
      walk(snapshots[index - 1]!.state, snapshots[index]!.state, '', snapshots[index]!.t);
    return issues;
  };

/**
 * Typed text only grows while typed and only shrinks while erased, starts from
 * what the field held and leaves it holding what was typed. Outside a run, a
 * field's text never shrinks but to empty (a message sent, a form reset),
 * unless `clear` is off.
 */
export const typedFields =
  <S>(fields: readonly Field<S>[], options: { clear?: boolean } = {}): Rule<S> =>
  (timeline) => {
    const { clear = true } = options;
    const issues: Issue[] = [];
    for (const field of fields) {
      const issue = (t: number, message: string) =>
        issues.push({ rule: 'typing', t, message: `${field.id}: ${message}` });
      const runs = timeline.typing[field.id] ?? [];

      for (const run of runs) {
        const shown = (n: number, typo = '') => run.full.slice(0, n) + typo;
        const before = field.read(stateAt(timeline, run.start - 1e-6));
        if (run.start > 0 && before !== shown(run.from))
          issue(run.start, `the run starts from “${shown(run.from)}”, the field held “${before}”`);
        let previous = { n: run.from, typo: '' };
        for (const stroke of run.strokes) {
          const typo = stroke.typo ?? '';
          const length = stroke.n + typo.length;
          const was = previous.n + previous.typo.length;
          // A wrong key taken back is the one shrink typing allows.
          const corrected = previous.typo !== '' && typo === '' && stroke.n === previous.n;
          if (!run.erase && length < was && !corrected) issue(stroke.t, 'typed text shrinks');
          if (run.erase && length > was) issue(stroke.t, 'erased text grows');
          previous = { n: stroke.n, typo };
        }
        const last = run.strokes.at(-1);
        const after = field.read(stateAt(timeline, run.end));
        if (last && after !== shown(last.n, last.typo))
          issue(
            run.end,
            `the run ends on “${shown(last.n, last.typo)}”, the field holds “${after}”`,
          );
      }

      const { snapshots } = timeline;
      for (let index = 1; index < snapshots.length; index += 1) {
        const { t, state } = snapshots[index]!;
        const was = field.read(snapshots[index - 1]!.state);
        const is = field.read(state);
        const erased = runs.some((run) => run.erase && run.end === t);
        if (is.length < was.length && !erased && !(clear && is === ''))
          issue(t, `“${was}” becomes “${is}” without being erased`);
      }
    }
    return issues;
  };

/* -------------------------------------------------- the film's own layers */

/**
 * The pointer only goes for what the window draws: `has` says whether a
 * `data-cursor-target` is in the window for a state. Checked on arrival, and
 * for every click, where the pointer is then.
 */
export const cursorTargets =
  <S>(has: (state: S, target: string) => boolean): Rule<S> =>
  (timeline) => {
    const issues: Issue[] = [];
    for (const move of timeline.cursor.moves) {
      if (!has(stateAt(timeline, move.end), move.target))
        issues.push({
          rule: 'cursor',
          t: move.end,
          message: `no target ${move.target} on arrival`,
        });
    }
    const { moves } = timeline.cursor;
    for (const click of timeline.cursor.clicks) {
      const move = moves.findLast((each) => each.start <= click);
      if (!move)
        issues.push({ rule: 'cursor', t: click, message: 'a click before the pointer moved' });
      else if (!has(stateAt(timeline, click), move.target))
        issues.push({ rule: 'cursor', t: click, message: `a click on ${move.target}, gone` });
    }
    return issues;
  };

/** The camera only frames what the window draws, from its push to its end. */
export const cameraRegions =
  <S>(has: (state: S, region: string) => boolean): Rule<S> =>
  (timeline) => {
    const issues: Issue[] = [];
    const { camera, snapshots } = timeline;
    camera.forEach((shot, index) => {
      const region = shot.region;
      if (!region) return;
      const until = camera[index + 1]?.t ?? timeline.duration;
      // The state in force when the camera moves, then each one while it stays.
      const states = [
        { t: shot.t, state: stateAt(timeline, shot.t) },
        ...snapshots.filter((each) => each.t > shot.t && each.t < until),
      ];
      const missing = states.find((each) => !has(each.state, region));
      if (missing)
        issues.push({ rule: 'camera', t: missing.t, message: `no region ${region} while framed` });
    });
    return issues;
  };

/** Every caption and chapter has words: `known` lists the ids a locale has. */
export const textsKnown =
  <S>(known: { captions: Iterable<string>; chapters: Iterable<string> }): Rule<S> =>
  (timeline) => {
    const captions = new Set(known.captions);
    const chapters = new Set(known.chapters);
    const issues: Issue[] = [];
    for (const cue of timeline.captions)
      if (cue.value !== null && !captions.has(cue.value))
        issues.push({ rule: 'texts', t: cue.t, message: `no words for caption ${cue.value}` });
    for (const chapter of timeline.chapters)
      if (!chapters.has(chapter.id))
        issues.push({
          rule: 'texts',
          t: chapter.start,
          message: `no title for chapter ${chapter.id}`,
        });
    return issues;
  };

/** The rules that hold for any film. */
export const generic = <S>(): Rule<S>[] => [ordered(), chaptersTile(), noFlicker()];

/* ---------------------------------------------------------------- joins */

/** Paths where two states differ, deep-compared: where one act's end must meet the next one's start. */
export function differences(a: unknown, b: unknown, path = ''): string[] {
  if (a === b) return [];
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null)
    return [`${path || '(state)'}: ${JSON.stringify(a)} → ${JSON.stringify(b)}`];
  if (Array.isArray(a) !== Array.isArray(b)) return [path || '(state)'];
  const left = new Map(entries(a));
  const right = new Map(entries(b));
  return [...new Set([...left.keys(), ...right.keys()])].flatMap((key) =>
    differences(
      left.get(key),
      right.get(key),
      key.startsWith('[') ? `${path}${key}` : path ? `${path}.${key}` : key,
    ),
  );
}
