/**
 * The film of Flottille's window, act after act, compiled once: each act is a function that goes
 * on with the director where the one before left it, so the state at an act's end is the next
 * one's start. `launch` (act 1) opens on a spec's page, a Draft with a question open, and ends on
 * `opening`, where `split`
 * (act 2) starts; `request` (act 3) goes on from where `split` ends, `runAct` (act 4) from where
 * `request` does; the film loops from its end to its start by a seek.
 */
import { director } from '../player/director';
import type { Timeline } from '../player/types';
import { launch } from './launch';
import { requestAct } from './request';
import { runAct } from './run';
import { drafting, type Film } from './scene';
import { split } from './split';

/** The acts in their order, each a chapter (or several) of the film. */
export const acts = [launch, split, requestAct, runAct] as const;

/** The film's seed: every chance of it (a hand's rhythm, the pointer's curve) comes from it. */
export const SEED = 11;

export function filmTimeline(seed = SEED): Timeline<Film> {
  const d = director(drafting, { seed });
  for (const act of acts) act(d);
  return d.compile();
}
