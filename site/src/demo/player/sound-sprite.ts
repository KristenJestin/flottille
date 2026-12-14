/**
 * The pointer's click, and what in its file each strike plays. Pure: no audio
 * here, so it is tested as it is (`sound.test.ts`); `sound.ts` plays it.
 *
 * The film has no keyboard sound: the recording it once had has no licence the
 * repository can show, so typing is silent. The click is `click.ogg`, cut from
 * Remotion's `mouse-click.wav` (https://www.remotion.dev/docs/sfx/mouse-click:
 * "Mouse Click Sound.mp3" by Pixeliota, https://freesound.org/s/678248/, CC0):
 * 0.11 s to 0.33 s of it, mono, 32 kHz, Vorbis, 5.5 KB. It holds both halves of
 * a click, a press then a release.
 */
import type { SoundEvent } from './types';

export const CLICK_URL = '/sounds/click.ogg';

/** A click's press then release in the file, `[start, duration]` in ms each. */
export interface Key {
  readonly down: readonly [number, number];
  readonly up: readonly [number, number];
}

/** The click in `click.ogg`: its press and its release, measured with `silencedetect`. */
export const CLICK: Key = { down: [8, 78], up: [86, 120] };

/** What one sound plays: the click, how loud, how fast, its release how late. */
export interface Strike {
  readonly gain: number;
  readonly rate: number;
  /** When the press starts after the sound's moment, s. */
  readonly delay: number;
  /** When the release follows the press, s. */
  readonly release: number;
}

/** The click's level before the variation. */
const CLICK_GAIN = 0.3;

/** Numbers in [0, 1) drawn from an instant (mulberry32): the same sound varies the same way each time. */
function draws(t: number): [number, number, number, number] {
  let a = Math.round(t * 1000) >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let x = a;
    x = Math.imul(x ^ (x >>> 15), x | 1);
    x ^= x + Math.imul(x ^ (x >>> 7), x | 61);
    return ((x ^ (x >>> 14)) >>> 0) / 4294967296;
  };
  return [next(), next(), next(), next()];
}

/**
 * What a sound of the film plays, or `null` for one it has no sound for (a
 * key, a notification). A little variation, drawn from the instant: ±8 % of
 * level, ±1.5 % of pitch, up to 12 ms late, the release 70 to 90 ms after the
 * press (its recording has 78).
 */
export function strike(event: SoundEvent): Strike | null {
  if (event.id !== 'click') return null;
  const [a, b, c, d] = draws(event.t);
  return {
    gain: CLICK_GAIN * (0.92 + a * 0.16),
    rate: 0.985 + b * 0.03,
    delay: c * 0.012,
    release: 0.07 + d * 0.02,
  };
}

/** How many slices may sound at once; past it the oldest is cut. */
export const VOICES = 8;

/** The oldest of `live` to cut so that one more fits under `max`. */
export function overflow<T>(live: readonly T[], max = VOICES): T[] {
  return live.slice(0, Math.max(0, live.length - max + 1));
}
