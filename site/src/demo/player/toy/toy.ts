/**
 * A toy film, kept for the player's own tests (`../continuity.test.ts`): three
 * boxes, a field typed into, a message sent, a push in on it. The page shows
 * the real film (`src/demo/acts/`); nothing else depends on this one.
 */
import { director } from '../director';
import { field, type Timeline } from '../types';

export type Tone = 'run' | 'wait' | 'ok' | 'fail';

export interface ToyBox {
  readonly id: string;
  readonly label: string;
  readonly tone: Tone;
}

export interface ToyState {
  readonly boxes: readonly ToyBox[];
  readonly selected: string | null;
  readonly draft: string;
  readonly sent: readonly string[];
}

export const initial: ToyState = {
  boxes: [{ id: 'a', label: 'lead', tone: 'run' }],
  selected: null,
  draft: '',
  sent: [],
};

export const draft = field<ToyState>(
  'draft',
  (state) => state.draft,
  (state, value) => ({ ...state, draft: value }),
);

/** The `data-cursor-target` names the toy window draws, for a state. */
export function hasTarget(state: ToyState, target: string): boolean {
  if (target === 'field' || target === 'send') return true;
  return state.boxes.some((box) => `box-${box.id}` === target);
}

/** The `data-camera-region` names it draws. */
export function hasRegion(state: ToyState, region: string): boolean {
  return region === 'boxes' || (region === 'sent' && state.sent.length > 0);
}

export function toyTimeline(seed = 7): Timeline<ToyState> {
  const d = director(initial, { seed });

  d.chapter('boxes').caption('boxes.intro').wait(900);
  d.set((s) => ({ ...s, boxes: [...s.boxes, { id: 'b', label: 'worker', tone: 'wait' }] })).wait(
    450,
  );
  d.set((s) => ({ ...s, boxes: [...s.boxes, { id: 'c', label: 'worker', tone: 'ok' }] })).wait(700);
  d.caption('boxes.pick').cursor('box-b', { click: true });
  d.set((s) => ({ ...s, selected: 'b' })).wait(900);

  d.chapter('typing').caption('typing.field').cursor('field', { click: true }).wait(250);
  d.type(draft, 'Ship the toy player, then hand it over.').wait(500);
  d.cursor('send', { click: true, duration: 700 });
  d.set((s) => ({ ...s, sent: [...s.sent, s.draft], draft: '' }))
    .sound('sent')
    .wait(700);

  d.chapter('zoom').caption('zoom.sent').camera('sent', { wait: true }).wait(1800);
  d.caption('zoom.back').camera(null, { wait: true }).hideCursor().wait(1400);

  return d.compile();
}
