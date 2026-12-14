import { describe, expect, it } from 'vitest';
import { director } from './director';
import {
  captionAt,
  chapterAt,
  cursorShown,
  snapshotIndex,
  soundsBetween,
  stateAt,
  typedAt,
} from './timeline';
import { field } from './types';
import { toyTimeline, type ToyState } from './toy/toy';

interface State {
  readonly panel: { readonly open: boolean; readonly title: string };
  readonly list: readonly { readonly id: string }[];
  readonly text: string;
}

const initial: State = { panel: { open: false, title: 'a' }, list: [{ id: 'x' }], text: '' };
const text = field<State>(
  'text',
  (s) => s.text,
  (s, value) => ({ ...s, text: value }),
);

describe('compile', () => {
  it('starts with the initial state at 0 and ends at the last instant', () => {
    const d = director(initial);
    d.wait(100)
      .set((s) => ({ ...s, text: 'b' }))
      .wait(50);
    const timeline = d.compile();
    expect(timeline.duration).toBe(150);
    expect(timeline.snapshots.map((each) => each.t)).toEqual([0, 100]);
    expect(timeline.snapshots[0]!.state).toBe(initial);
  });

  it('keeps one state per instant, the last one set', () => {
    const d = director(initial);
    d.wait(10)
      .set((s) => ({ ...s, text: 'b' }))
      .set((s) => ({ ...s, text: 'c' }))
      .wait(10);
    const timeline = d.compile();
    expect(timeline.snapshots).toHaveLength(2);
    expect(stateAt(timeline, 10).text).toBe('c');
  });

  it('records nothing when a state is returned unchanged', () => {
    const d = director(initial);
    d.wait(10)
      .set((s) => s)
      .wait(10);
    expect(d.compile().snapshots).toHaveLength(1);
  });

  it('is spent once compiled, and refuses an empty film', () => {
    const d = director(initial);
    d.wait(10);
    d.compile();
    expect(() => d.wait(10)).toThrow();
    expect(() => director(initial).compile()).toThrow();
  });
});

describe('stateAt', () => {
  const d = director(initial);
  d.wait(100)
    .set((s) => ({ ...s, text: 'one' }))
    .wait(100)
    .set((s) => ({ ...s, text: 'two' }))
    .wait(100);
  const timeline = d.compile();

  it('holds a state from its instant until the next', () => {
    expect(stateAt(timeline, 0).text).toBe('');
    expect(stateAt(timeline, 99.9).text).toBe('');
    expect(stateAt(timeline, 100).text).toBe('one');
    expect(stateAt(timeline, 199).text).toBe('one');
    expect(stateAt(timeline, 200).text).toBe('two');
  });

  it('clamps before the start and after the end', () => {
    expect(stateAt(timeline, -50).text).toBe('');
    expect(stateAt(timeline, 10_000).text).toBe('two');
    expect(snapshotIndex(timeline, -1)).toBe(0);
  });
});

describe('structural sharing', () => {
  it('copies only the branch that changes, and freezes every state', () => {
    const d = director(initial);
    d.wait(10)
      .set((s) => ({ ...s, panel: { ...s.panel, open: true } }))
      .wait(10);
    const timeline = d.compile();
    const [before, after] = timeline.snapshots.map((each) => each.state);
    expect(after!.panel).not.toBe(before!.panel);
    expect(after!.list).toBe(before!.list);
    expect(Object.isFrozen(after)).toBe(true);
    expect(Object.isFrozen(after!.panel)).toBe(true);
    expect(() => {
      (after!.panel as { open: boolean }).open = false;
    }).toThrow();
  });

  it('shares the state between the toy’s snapshots where it did not change', () => {
    const { snapshots } = toyTimeline();
    for (let index = 1; index < snapshots.length; index += 1) {
      const a = snapshots[index - 1]!.state;
      const b = snapshots[index]!.state;
      for (const key of Object.keys(a) as (keyof ToyState)[]) {
        if (JSON.stringify(a[key]) === JSON.stringify(b[key])) expect(b[key]).toBe(a[key]);
      }
    }
  });
});

describe('determinism', () => {
  it('gives the same timeline for the same seed', () => {
    expect(toyTimeline(7)).toEqual(toyTimeline(7));
  });

  it('gives another rhythm for another seed', () => {
    const a = toyTimeline(7).typing.draft![0]!.strokes.map((each) => each.t);
    const b = toyTimeline(8).typing.draft![0]!.strokes.map((each) => each.t);
    expect(a).not.toEqual(b);
  });
});

describe('typing', () => {
  const typed = (
    seed: number,
    words = 'Hello there, typed by hand. Again and again, until a slip.',
  ) => {
    const d = director(initial, { seed });
    d.wait(100).type(text, words).wait(100);
    return { timeline: d.compile(), words };
  };

  it('ends on the whole text, in the state', () => {
    const { timeline, words } = typed(3);
    const run = timeline.typing.text![0]!;
    expect(stateAt(timeline, run.end).text).toBe(words);
    expect(stateAt(timeline, run.end - 1).text).toBe('');
    expect(typedAt(timeline, 'text', run.end - 0.001)).toBe(words);
    expect(typedAt(timeline, 'text', run.end)).toBeUndefined();
  });

  it('strikes in increasing time, a key sound each', () => {
    const { timeline, words } = typed(3);
    const run = timeline.typing.text![0]!;
    const times = run.strokes.map((each) => each.t);
    for (let index = 1; index < times.length; index += 1)
      expect(times[index]).toBeGreaterThan(times[index - 1]!);
    expect(run.start).toBe(100);
    expect(times[0]).toBe(100);
    const keys = timeline.sounds.filter((each) => each.id === 'key');
    expect(keys.length).toBe(words.length + run.strokes.filter((each) => each.typo).length);
  });

  it('shows the text growing a key at a time, without a snapshot per key', () => {
    const { timeline } = typed(3);
    const run = timeline.typing.text![0]!;
    expect(typedAt(timeline, 'text', 99)).toBeUndefined();
    expect(typedAt(timeline, 'text', 100)).toBe('H');
    expect(timeline.snapshots).toHaveLength(2);
    let previous = '';
    for (const stroke of run.strokes) {
      const shown = typedAt(timeline, 'text', stroke.t)!;
      if (stroke.typo) expect(shown.length).toBe(previous.length + 1);
      previous = shown;
    }
  });

  it('slips on a neighbouring key now and then, and takes it back', () => {
    const slips = [1, 2, 3, 4, 5, 6, 7, 8].flatMap((seed) =>
      typed(seed).timeline.typing.text![0]!.strokes.filter((each) => each.typo),
    );
    expect(slips.length).toBeGreaterThan(0);
    const d = director(initial, { seed: 3 });
    d.type(text, 'Hello there, typed by hand. Again and again, until a slip.', { typos: false });
    expect(d.compile().typing.text![0]!.strokes.some((each) => each.typo)).toBe(false);
  });

  it('pauses longer after a sentence than inside a word, on average', () => {
    const gaps = { word: [] as number[], stop: [] as number[] };
    for (let seed = 1; seed < 30; seed += 1) {
      const d = director(initial, { seed });
      d.type(text, 'abcd. efgh. ijkl.', { typos: false });
      const { strokes, full } = d.compile().typing.text![0]!;
      strokes.forEach((stroke, index) => {
        const next = strokes[index + 1];
        if (!next) return;
        (full[stroke.n - 1] === '.' ? gaps.stop : gaps.word).push(next.t - stroke.t);
      });
    }
    const mean = (values: number[]) => values.reduce((a, b) => a + b, 0) / values.length;
    expect(mean(gaps.stop)).toBeGreaterThan(mean(gaps.word) * 2);
  });

  it('erases down to what it keeps', () => {
    const d = director({ ...initial, text: 'hello world' });
    d.wait(10).erase(text, { keep: 5 }).wait(10);
    const timeline = d.compile();
    const run = timeline.typing.text![0]!;
    expect(run.erase).toBe(true);
    expect(run.strokes.map((each) => each.n)).toEqual([10, 9, 8, 7, 6, 5]);
    expect(typedAt(timeline, 'text', 10)).toBe('hello worl');
    expect(stateAt(timeline, run.end).text).toBe('hello');
  });
});

describe('chapters', () => {
  it('tile the film from 0 to its end', () => {
    const timeline = toyTimeline();
    const { chapters, duration } = timeline;
    expect(chapters.map((each) => each.id)).toEqual(['boxes', 'typing', 'zoom']);
    expect(chapters[0]!.start).toBe(0);
    expect(chapters.at(-1)!.end).toBe(duration);
    chapters.forEach((chapter, index) => {
      expect(chapter.end).toBeGreaterThan(chapter.start);
      if (index > 0) expect(chapter.start).toBe(chapters[index - 1]!.end);
    });
    expect(chapterAt(timeline, chapters[1]!.start)?.id).toBe('typing');
    expect(chapterAt(timeline, chapters[1]!.start - 1)?.id).toBe('boxes');
    expect(chapterAt(timeline, duration + 1)?.id).toBe('zoom');
  });

  it('start the first one with the film', () => {
    const d = director(initial);
    d.wait(50).chapter('late').wait(50);
    expect(d.compile().chapters).toEqual([{ id: 'late', start: 0, end: 100 }]);
  });

  it('refuse an empty or a repeated chapter', () => {
    expect(() => director(initial).chapter('a').chapter('b')).toThrow();
    expect(() => director(initial).chapter('a').wait(1).chapter('a')).toThrow();
    const d = director(initial);
    d.chapter('a').wait(10).chapter('end');
    expect(() => d.compile()).toThrow();
  });
});

describe('tracks', () => {
  it('cues captions and shows the pointer from its first move', () => {
    const timeline = toyTimeline();
    expect(captionAt(timeline, 0)).toBe('boxes.intro');
    expect(cursorShown(timeline, 0)).toBe(false);
    const first = timeline.cursor.moves[0]!;
    expect(cursorShown(timeline, first.start)).toBe(true);
    expect(cursorShown(timeline, timeline.duration)).toBe(false);
  });

  it('files a click sound at each click, in time order', () => {
    const timeline = toyTimeline();
    const clicks = timeline.sounds.filter((each) => each.id === 'click').map((each) => each.t);
    expect(clicks).toEqual(timeline.cursor.clicks);
    const times = timeline.sounds.map((each) => each.t);
    expect(times).toEqual(times.toSorted((a, b) => a - b));
  });

  it('hands over the sounds crossed between two frames', () => {
    const d = director(initial);
    d.sound('a').wait(10).sound('b').wait(10).sound('c').wait(10);
    const timeline = d.compile();
    expect(soundsBetween(timeline, 0, 5).map((each) => each.id)).toEqual(['a']);
    expect(soundsBetween(timeline, 5, 10)).toEqual([]);
    expect(soundsBetween(timeline, 10, 25).map((each) => each.id)).toEqual(['b', 'c']);
    expect(soundsBetween(timeline, 20, 21).map((each) => each.id)).toEqual(['c']);
    expect(soundsBetween(timeline, 21, 30)).toEqual([]);
  });

  it('puts the wide shot back with null', () => {
    const d = director(initial);
    d.camera('panel', { zoom: 2 }).wait(10).camera(null).wait(10);
    expect(d.compile().camera.map((each) => [each.region, each.zoom])).toEqual([
      ['panel', 2],
      [null, 1],
    ]);
  });
});
