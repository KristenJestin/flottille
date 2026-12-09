import { describe, expect, it } from 'vitest';
import {
  cameraRegions,
  chaptersTile,
  check,
  cursorTargets,
  differences,
  generic,
  noFlicker,
  textsKnown,
  typedFields,
} from './continuity';
import { director } from './director';
import { field, type Timeline } from './types';
import { draft, hasRegion, hasTarget, toyTimeline, type ToyState } from './toy/toy';
import { toyTexts } from './toy/texts';

interface State {
  readonly dialog: { readonly title: string } | null;
  readonly items: readonly { readonly id: string }[];
  readonly text: string;
}
const initial: State = { dialog: null, items: [{ id: 'a' }], text: '' };
const text = field<State>(
  'text',
  (s) => s.text,
  (s, value) => ({ ...s, text: value }),
);

describe('the toy', () => {
  it('runs without a jump', () => {
    const timeline = toyTimeline();
    const rules = [
      ...generic<ToyState>(),
      typedFields([draft]),
      cursorTargets(hasTarget),
      cameraRegions(hasRegion),
      ...(['en', 'fr'] as const).map((locale) =>
        textsKnown<ToyState>({
          captions: Object.keys(toyTexts[locale].captions),
          chapters: Object.keys(toyTexts[locale].chapters),
        }),
      ),
    ];
    expect(check(timeline, rules)).toEqual([]);
  });
});

describe('flicker', () => {
  it('flags what leaves and comes back at once', () => {
    const d = director(initial);
    d.wait(100)
      .set((s) => ({ ...s, dialog: { title: 'x' } }))
      .wait(1000);
    d.set((s) => ({ ...s, dialog: null })).wait(100);
    d.set((s) => ({ ...s, dialog: { title: 'y' } })).wait(100);
    d.set((s) => ({ ...s, items: [] })).wait(50);
    d.set((s) => ({ ...s, items: [{ id: 'a' }] })).wait(1000);
    const issues = check(d.compile(), [noFlicker()]);
    expect(issues.map((each) => [each.t, each.message.split(' ')[0]])).toEqual([
      [1200, 'dialog'],
      [1350, 'items[#a]'],
    ]);
  });

  it('lets a thing come back once it was gone long enough', () => {
    const d = director(initial);
    d.set((s) => ({ ...s, dialog: { title: 'x' } })).wait(100);
    d.set((s) => ({ ...s, dialog: null })).wait(2000);
    d.set((s) => ({ ...s, dialog: { title: 'x' } })).wait(100);
    expect(check(d.compile(), [noFlicker()])).toEqual([]);
  });
});

describe('typed text', () => {
  it('flags a text that shrinks without being erased', () => {
    const d = director(initial);
    d.type(text, 'hello').wait(100);
    d.set((s) => ({ ...s, text: 'hel' })).wait(100);
    d.set((s) => ({ ...s, text: '' })).wait(100);
    const issues = check(d.compile(), [typedFields([text])]);
    expect(issues).toHaveLength(1);
    expect(issues[0]!.message).toContain('“hello” becomes “hel”');
  });

  it('allows erasing, and clearing unless told not to', () => {
    const d = director(initial);
    d.type(text, 'hello world').wait(100).erase(text, { keep: 5 }).wait(100);
    d.set((s) => ({ ...s, text: '' })).wait(100);
    const timeline = d.compile();
    expect(check(timeline, [typedFields([text])])).toEqual([]);
    expect(check(timeline, [typedFields([text], { clear: false })])).toHaveLength(1);
  });

  it('flags a run whose strokes go backwards', () => {
    const d = director(initial);
    d.type(text, 'hello').wait(10);
    const timeline = d.compile();
    const run = timeline.typing.text![0]!;
    const broken: Timeline<State> = {
      ...timeline,
      typing: { text: [{ ...run, strokes: [...run.strokes, { t: run.end - 1, n: 2 }] }] },
    };
    expect(check(broken, [typedFields([text])]).map((each) => each.message)).toContain(
      'text: typed text shrinks',
    );
  });
});

describe('pointer and camera', () => {
  const has = (state: State, name: string) =>
    name === 'save' ? state.dialog !== null : state.items.some((item) => item.id === name);

  it('flags a target missing on arrival, and a click on what is gone', () => {
    const d = director(initial);
    d.cursor('save', { click: true });
    d.set((s) => ({ ...s, dialog: { title: 'x' } }))
      .cursor('save', { wait: false })
      .wait(400);
    d.set((s) => ({ ...s, dialog: null }))
      .wait(1000)
      .click();
    const issues = check(d.compile(), [cursorTargets(has)]);
    expect(issues.map((each) => each.message)).toEqual([
      'no target save on arrival',
      'a click on save, gone',
      'no target save on arrival',
      'a click on save, gone',
    ]);
  });

  it('flags a region that leaves while it is framed', () => {
    const d = director(initial);
    d.camera('a')
      .wait(500)
      .set((s) => ({ ...s, items: [] }))
      .wait(500)
      .camera(null)
      .wait(100);
    expect(check(d.compile(), [cameraRegions(has)]).map((each) => each.t)).toEqual([500]);
  });
});

describe('frame', () => {
  it('flags chapters that do not tile the film', () => {
    const d = director(initial);
    d.chapter('a').wait(100).chapter('b').wait(100);
    const timeline = d.compile();
    const broken = {
      ...timeline,
      chapters: [
        { id: 'a', start: 0, end: 90 },
        { id: 'b', start: 100, end: 150 },
      ],
    };
    expect(check(timeline, [chaptersTile()])).toEqual([]);
    expect(check(broken, [chaptersTile()]).map((each) => each.message)).toEqual([
      'a gap or an overlap between a and b',
      'the last chapter does not end with the film',
    ]);
  });

  it('flags captions and chapters without words', () => {
    const d = director(initial);
    d.chapter('a').caption('hello').wait(100);
    expect(check(d.compile(), [textsKnown({ captions: [], chapters: ['a'] })])).toHaveLength(1);
  });
});

describe('joins', () => {
  it('names where two states differ', () => {
    expect(
      differences(
        { dialog: null, items: [{ id: 'a' }, { id: 'b' }], text: 'x' },
        { dialog: null, items: [{ id: 'a' }], text: 'y' },
      ),
    ).toEqual(['items[#b]: {"id":"b"} → undefined', 'text: "x" → "y"']);
  });
});
