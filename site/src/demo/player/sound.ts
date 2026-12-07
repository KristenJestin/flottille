/**
 * The film's keyboard and pointer, heard through Web Audio: what
 * `sound-sprite.ts` picks, played from `keys.ogg` and `click.ogg`.
 *
 * Nothing happens before the reader turns the sound on: no request, no
 * `AudioContext`, no table built. `enable()` is called from that click (a
 * gesture, which browsers want before any audio): it makes the context, then
 * fetches and decodes both files, once. `play()` is the clock's `onsound`,
 * which the clock only calls while the film plays and the sound is on: never
 * on a seek, never out of view or in a hidden tab, where it stands still.
 * `disable()` cuts what still rings and suspends the context.
 *
 * A failure (no Web Audio, the file missing, a codec the browser lacks) is
 * silent: `enable()` resolves `false` and the button goes back to off.
 */
import { CLICK_URL, overflow, sliceOf, SPRITE_URL, strike, typedKeys } from './sound-sprite';
import type { SoundEvent, Timeline } from './types';

/** The level of everything, under the page's own: a keyboard in the next room. */
const MASTER = 0.5;
/** A release, under its press. */
const RELEASE = 0.7;

export interface FilmSound {
  /** From the click that turns the sound on. Resolves `false` when it cannot be. */
  enable(): Promise<boolean>;
  /** Silence at once, the context suspended. */
  disable(): void;
  /** One sound of the film; nothing while off or still loading. */
  play(event: SoundEvent): void;
  /** The island is gone: the context is closed. */
  close(): void;
}

/** The two files, decoded: the keyboard's sprite and the pointer's click. */
interface Banks {
  readonly keys: AudioBuffer;
  readonly click: AudioBuffer;
}

export function filmSound(timeline: Timeline<unknown>): FilmSound {
  let context: AudioContext | null = null;
  let master: GainNode | null = null;
  let banks: Banks | null = null;
  let loading: Promise<Banks | null> | null = null;
  let keys: Map<number, string> | null = null;
  let live: AudioBufferSourceNode[] = [];
  let on = false;

  const decode = (ctx: AudioContext, url: string): Promise<AudioBuffer> =>
    fetch(url)
      .then((response) => {
        if (!response.ok) throw new Error(`${url}: ${response.status}`);
        return response.arrayBuffer();
      })
      .then((bytes) => ctx.decodeAudioData(bytes));

  const load = (ctx: AudioContext): Promise<Banks | null> =>
    Promise.all([decode(ctx, SPRITE_URL), decode(ctx, CLICK_URL)]).then(
      ([keys, click]) => (banks = { keys, click }),
      () => {
        // Tried again on the next click.
        loading = null;
        return null;
      },
    );

  function silence(): void {
    for (const source of live) {
      try {
        source.stop();
      } catch {
        // Not started or already over.
      }
    }
    live = [];
  }

  function slice(
    buffer: AudioBuffer,
    at: number,
    [start, length]: readonly [number, number],
    gain: number,
    rate: number,
  ) {
    if (!context || !master) return;
    const cut = overflow(live);
    for (const old of cut) {
      try {
        old.stop();
      } catch {
        // Already over.
      }
    }
    live = live.slice(cut.length);
    const source = context.createBufferSource();
    source.buffer = buffer;
    source.playbackRate.value = rate;
    const level = context.createGain();
    level.gain.value = gain;
    source.connect(level).connect(master);
    source.onended = () => {
      live = live.filter((each) => each !== source);
      level.disconnect();
    };
    live.push(source);
    source.start(at, start / 1000, length / 1000);
  }

  return {
    enable() {
      on = true;
      try {
        context ??= new AudioContext();
      } catch {
        on = false;
        return Promise.resolve(false);
      }
      const ctx = context;
      if (!master) {
        master = ctx.createGain();
        master.gain.value = MASTER;
        master.connect(ctx.destination);
      }
      // Asked within the click, before anything is awaited.
      const resumed = ctx.resume();
      loading ??= load(ctx);
      return Promise.all([resumed, loading]).then(
        ([, buffer]) => {
          if (buffer || !on) return true;
          on = false;
          void ctx.suspend();
          return false;
        },
        () => {
          on = false;
          return false;
        },
      );
    },

    disable() {
      on = false;
      silence();
      if (context?.state === 'running') void context.suspend();
    },

    play(event) {
      if (!on || !banks || !context || context.state !== 'running') return;
      keys ??= typedKeys(timeline);
      const hit = strike(event, keys.get(event.t));
      const part = hit && sliceOf(hit.code);
      if (!hit || !part) return;
      const buffer = banks[part.bank];
      const at = context.currentTime + hit.delay;
      slice(buffer, at, part.key.down, hit.gain, hit.rate);
      slice(buffer, at + hit.release, part.key.up, hit.gain * RELEASE, hit.rate);
    },

    close() {
      on = false;
      silence();
      void context?.close();
      context = null;
      master = null;
    },
  };
}
