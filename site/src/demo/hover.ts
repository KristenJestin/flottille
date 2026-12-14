/**
 * What the film's pointer rests on, for the window to draw its hover and its press: the target of
 * the last move once the pointer has arrived, until the next move leaves; pressed while a click
 * holds the button down. Read from the cursor track at an instant, so a seek lands on the right
 * hover at once.
 */
import { PACE } from './player/director';
import { cursorShown, lastIndex } from './player/timeline';
import type { Timeline } from './player/types';

export interface Rest {
  readonly target: string;
  readonly pressed: boolean;
}

export function restAt(timeline: Timeline<unknown>, t: number): Rest | null {
  const { moves, clicks } = timeline.cursor;
  if (!cursorShown(timeline, t)) return null;
  const move = moves[lastIndex(moves.length, (index) => moves[index]!.start, t)];
  if (!move || t < move.end) return null;
  const click = clicks[lastIndex(clicks.length, (index) => clicks[index]!, t)];
  return {
    target: move.target,
    pressed: click !== undefined && click >= move.end && t - click < PACE.clickHold,
  };
}
