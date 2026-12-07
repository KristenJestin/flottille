/**
 * The keyboard the film is heard on, and what in it each sound plays. Pure:
 * no audio here, so it is tested as it is (`sound.test.ts`); `sound.ts` plays it.
 *
 * The recording is [keyb](https://keyb.vercel.app/)'s Keychron K2, as re-cut by
 * the nyx site (`public/sounds/keys.ogg` there, copied as it is): the 45 keys a
 * demo types on a 160 ms grid, 129 KB, Vorbis, 32 kHz, mono. keyb publishes its
 * own offsets (`SOUND_DEFINES_DOWN` / `SOUND_DEFINES_UP`, in
 * https://keyb.vercel.app/r/keyboard.json) against its full 1.9 MB sprite;
 * these are nyx's, regenerated for the re-cut. The licence of keyb's sounds is
 * not established (README).
 *
 * A keyboard has no mouse: the pointer's click is its own file, `click.ogg`,
 * cut from Remotion's `mouse-click.wav` (https://www.remotion.dev/docs/sfx/mouse-click:
 * "Mouse Click Sound.mp3" by Pixeliota, https://freesound.org/s/678248/, CC0),
 * the copy nyx used: 0.11 s to 0.33 s of it, mono, 32 kHz, Vorbis, 5.5 KB. It
 * holds both halves of a click, as a key does.
 */
import type { SoundEvent, Timeline } from './types';

export const SPRITE_URL = '/sounds/keys.ogg';
export const CLICK_URL = '/sounds/click.ogg';

/** A key's press then release in the sprite, `[start, duration]` in ms each. */
export interface Key {
  readonly down: readonly [number, number];
  readonly up: readonly [number, number];
}

const key = (downStart: number, downLength: number, upStart: number, upLength: number): Key => ({
  down: [downStart, downLength],
  up: [upStart, upLength],
});

/** The click in `click.ogg`: its press and its release, measured with `silencedetect`. */
export const CLICK: Key = key(8, 78, 86, 120);

/** By `KeyboardEvent.code`: everything `keys.ogg` holds. */
export const KEYS: Readonly<Record<string, Key>> = {
  KeyA: key(0, 109, 160, 89),
  KeyB: key(320, 98, 480, 81),
  KeyC: key(640, 112, 800, 92),
  KeyD: key(960, 103, 1120, 84),
  KeyE: key(1280, 105, 1440, 85),
  KeyF: key(1600, 98, 1760, 81),
  KeyG: key(1920, 102, 2080, 83),
  KeyH: key(2240, 106, 2400, 86),
  KeyI: key(2560, 110, 2720, 90),
  KeyJ: key(2880, 103, 3040, 85),
  KeyK: key(3200, 102, 3360, 83),
  KeyL: key(3520, 101, 3680, 82),
  KeyM: key(3840, 101, 4000, 83),
  KeyN: key(4160, 112, 4320, 91),
  KeyO: key(4480, 98, 4640, 80),
  KeyP: key(4800, 108, 4960, 89),
  KeyQ: key(5120, 83, 5280, 67),
  KeyR: key(5440, 102, 5600, 83),
  KeyS: key(5760, 98, 5920, 80),
  KeyT: key(6080, 108, 6240, 88),
  KeyU: key(6400, 105, 6560, 85),
  KeyV: key(6720, 112, 6880, 92),
  KeyW: key(7040, 97, 7200, 79),
  KeyX: key(7360, 101, 7520, 83),
  KeyY: key(7680, 95, 7840, 78),
  KeyZ: key(8000, 92, 8160, 75),
  Digit0: key(8320, 108, 8480, 89),
  Digit1: key(8640, 109, 8800, 90),
  Digit2: key(8960, 102, 9120, 83),
  Digit3: key(9280, 103, 9440, 84),
  Digit4: key(9600, 107, 9760, 87),
  Digit5: key(9920, 108, 10080, 88),
  Digit6: key(10240, 107, 10400, 87),
  Digit7: key(10560, 99, 10720, 81),
  Digit8: key(10880, 103, 11040, 85),
  Digit9: key(11200, 110, 11360, 90),
  Space: key(11520, 100, 11680, 82),
  Enter: key(11840, 100, 12000, 81),
  Backspace: key(12160, 101, 12320, 83),
  Slash: key(12480, 96, 12640, 79),
  Period: key(12800, 97, 12960, 79),
  Comma: key(13120, 117, 13280, 95),
  Minus: key(13440, 107, 13600, 87),
  Quote: key(13760, 99, 13920, 81),
  Semicolon: key(14080, 100, 14240, 82),
};

/**
 * The wide keys were recorded quieter than the letters (nyx measured a letter
 * peaking near 0.30, Return 0.16, Backspace 0.12): each is brought back up to
 * the letters' level.
 */
const LOUDNESS: Readonly<Record<string, number>> = { Space: 1.7, Enter: 1.9, Backspace: 2.4 };

/** The letters a character with no key of its own (an accent, a symbol) is played on. */
const LETTERS = Object.keys(KEYS).filter((code) => code.startsWith('Key'));

const PUNCTUATION: Readonly<Record<string, string>> = {
  ' ': 'Space',
  '\n': 'Enter',
  '/': 'Slash',
  '.': 'Period',
  ',': 'Comma',
  '-': 'Minus',
  "'": 'Quote',
  ';': 'Semicolon',
};

/** The key a character sits on in the sprite, or `undefined` when it has none. */
export function codeFor(char: string): string | undefined {
  const plain = char.normalize('NFD').charAt(0);
  if (/^[a-z]$/i.test(plain)) return `Key${plain.toUpperCase()}`;
  if (/^[0-9]$/.test(plain)) return `Digit${plain}`;
  return PUNCTUATION[char];
}

/**
 * The character each `key` sound of a timeline types, by its time: read from
 * the typing runs (the stroke's typo, or the last character it adds), so the
 * script needs to say nothing more than `key`.
 */
export function typedKeys(timeline: Timeline<unknown>): Map<number, string> {
  const keys = new Map<number, string>();
  for (const runs of Object.values(timeline.typing)) {
    for (const run of runs) {
      if (run.erase) continue;
      let n = run.from;
      for (const stroke of run.strokes) {
        if (stroke.typo) keys.set(stroke.t, stroke.typo);
        else if (stroke.n > n) keys.set(stroke.t, run.full.slice(n, stroke.n));
        n = stroke.n;
      }
    }
  }
  return keys;
}

/** The file and the slices a strike's code plays: `Click` is the pointer's, every other a key's. */
export function sliceOf(code: string): { bank: 'keys' | 'click'; key: Key } | undefined {
  if (code === 'Click') return { bank: 'click', key: CLICK };
  const each = KEYS[code];
  return each && { bank: 'keys', key: each };
}

/** What one sound plays: a key of the sprite or the click, how loud, how fast, its release how late. */
export interface Strike {
  readonly code: string;
  readonly gain: number;
  readonly rate: number;
  /** When the press starts after the sound's moment, s. */
  readonly delay: number;
  /** When the release follows the press, s. */
  readonly release: number;
}

/** Each role's level and pitch before the variation; a letter sits well under the wide keys. */
const ROLES = {
  key: { gain: 0.45, rate: 1 },
  space: { gain: 0.5, rate: 1 },
  enter: { gain: 0.8, rate: 0.8 },
  backspace: { gain: 0.55, rate: 0.9 },
  // The click was normalised louder than the keyboard (its peak at -3 dB): brought
  // down to sit a little over a key.
  click: { gain: 0.3, rate: 1 },
} as const;

/** Numbers in [0, 1) drawn from an instant (mulberry32): the same sound varies the same way each time. */
function draws(t: number): [number, number, number, number, number] {
  let a = Math.round(t * 1000) >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let x = a;
    x = Math.imul(x ^ (x >>> 15), x | 1);
    x ^= x + Math.imul(x ^ (x >>> 7), x | 61);
    return ((x ^ (x >>> 14)) >>> 0) / 4294967296;
  };
  return [next(), next(), next(), next(), next()];
}

/**
 * What a sound of the film plays, or `null` for one it has no sound for (a
 * notification). `char` is the character a `key` types, when known: its own
 * switch then, a letter drawn from the instant otherwise. A `click` is the
 * pointer's. A little variation, drawn from the instant too: ±8 % of level,
 * ±1.5 % of pitch, up to 12 ms late, a key's release 40 to 70 ms after its
 * press, a click's 70 to 90 ms (its recording has 78).
 */
export function strike(event: SoundEvent, char?: string): Strike | null {
  const [a, b, c, d, e] = draws(event.t);
  let code: string | undefined;
  let role: keyof typeof ROLES;
  if (event.id === 'backspace') {
    code = 'Backspace';
    role = 'backspace';
  } else if (event.id === 'enter') {
    code = 'Enter';
    role = 'enter';
  } else if (event.id === 'key') {
    code = (char && codeFor(char)) || LETTERS[Math.floor(a * LETTERS.length)];
    role = code === 'Space' ? 'space' : code === 'Enter' ? 'enter' : 'key';
  } else if (event.id === 'click') {
    code = 'Click';
    role = 'click';
  } else return null;
  if (!code || !sliceOf(code)) return null;
  const base = ROLES[role];
  return {
    code,
    gain: base.gain * (LOUDNESS[code] ?? 1) * (0.92 + b * 0.16),
    rate: base.rate * (0.985 + c * 0.03),
    delay: d * 0.012,
    release: role === 'click' ? 0.07 + e * 0.02 : 0.04 + e * 0.03,
  };
}

/** How many slices may sound at once; past it the oldest is cut. */
export const VOICES = 8;

/** The oldest of `live` to cut so that one more fits under `max`. */
export function overflow<T>(live: readonly T[], max = VOICES): T[] {
  return live.slice(0, Math.max(0, live.length - max + 1));
}
