/**
 * The film's pointer, heard through Web Audio: what `sound-sprite.ts` picks,
 * played from `click.ogg`.
 *
 * Nothing happens before the reader turns the sound on: no request, no
 * `AudioContext`, no table built. `enable()` is called from that click (a
 * gesture, which browsers want before any audio): it makes the context, then
 * fetches and decodes the file, once. `play()` is the clock's `onsound`,
 * which the clock only calls while the film plays and the sound is on: never
 * on a seek, never out of view or in a hidden tab, where it stands still.
 * `disable()` cuts what still rings and suspends the context.
 *
 * A failure (no Web Audio, the file missing, a codec the browser lacks) is
 * silent: `enable()` resolves `false` and the button goes back to off.
 */
import { CLICK, CLICK_URL, overflow, strike } from './sound-sprite';
import type { SoundEvent } from './types';

/** The level of everything, under the page's own. */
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

export function filmSound(): FilmSound {
  let context: AudioContext | null = null;
  let master: GainNode | null = null;
  let click: AudioBuffer | null = null;
  let loading: Promise<AudioBuffer | null> | null = null;
  let live: AudioBufferSourceNode[] = [];
  let on = false;

  const load = (ctx: AudioContext): Promise<AudioBuffer | null> =>
    fetch(CLICK_URL)
      .then((response) => {
        if (!response.ok) throw new Error(`${CLICK_URL}: ${response.status}`);
        return response.arrayBuffer();
      })
      .then((bytes) => ctx.decodeAudioData(bytes))
      .then(
        (buffer) => (click = buffer),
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
      if (!on || !click || !context || context.state !== 'running') return;
      const hit = strike(event);
      if (!hit) return;
      const at = context.currentTime + hit.delay;
      slice(click, at, CLICK.down, hit.gain, hit.rate);
      slice(click, at + hit.release, CLICK.up, hit.gain * RELEASE, hit.rate);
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
