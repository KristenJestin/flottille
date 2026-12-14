/**
 * The clock of a film, and everything that hangs off its one number.
 *
 * `time` is the position in ms; the state, the chapter, the caption and the
 * typed text are lookups at that time, so a seek is an assignment. A frame
 * loop moves the time while the film plays, and only while someone can see it:
 * out of view or in a hidden tab it stops, and it goes on by itself once back
 * if the reader had not paused it. Under reduced motion it never starts by
 * itself: the reader sees the first frame, still, and can press play.
 *
 * At the end it loops (the default) or stops. A loop suits a film that sits in
 * a page's first screen: someone who arrives in the middle sees the start a
 * little later, and the film is never left frozen on its last frame.
 */
import { untrack } from 'svelte';
import { captionAt, chapterIndex, cursorShown, soundsBetween, stateAt, typedAt } from './timeline';
import type { Field, SoundEvent, Timeline } from './types';

export interface ClockOptions {
  /** Plays by itself once in view (never under reduced motion). Default true. */
  autoplay?: boolean;
  /** What happens at the end. Default `loop`. */
  end?: 'loop' | 'stop';
  /**
   * The hook sounds come out of: each sound the playing film crosses, while
   * the sound is on. Not called on a seek.
   */
  onsound?: (event: SoundEvent) => void;
  /**
   * Called within the click that turns the sound on or off (browsers want a
   * gesture before audio). A promise of `false` turns it back off.
   */
  onmute?: (muted: boolean) => void | Promise<boolean>;
}

/** The longest step one frame may take: a tab that wakes up does not leap. */
const MAX_STEP = 100;

export class Clock<S> {
  readonly timeline: Timeline<S>;
  #options: ClockOptions;

  #time = $state(0);
  #playing = $state(true);
  #rate = $state(1);
  #muted = $state(true);
  #instant = $state(false);
  #driven = $state(false);
  #reduced = $state(false);
  #inView = $state(false);
  #hidden = $state(false);

  #frame = 0;
  #last = 0;
  #seeks = 0;

  constructor(timeline: Timeline<S>, options: ClockOptions = {}) {
    this.timeline = timeline;
    this.#options = options;
    // The server renders what an autoplaying film shows: its first frame, playing.
    this.#playing = options.autoplay ?? true;
  }

  /* ------------------------------------------------------------ reading */

  /** The position, in ms. */
  get time(): number {
    return this.#time;
  }

  get duration(): number {
    return this.timeline.duration;
  }

  /** The reader's intent: the film plays whenever it can be seen. */
  get playing(): boolean {
    return this.#playing;
  }

  /** The time is actually moving: playing, in view, in a visible tab. */
  get running(): boolean {
    return this.#playing && this.#inView && !this.#hidden;
  }

  get rate(): number {
    return this.#rate;
  }

  /** Off by default. */
  get muted(): boolean {
    return this.#muted;
  }

  /** The reader drove the film: its captions are announced from then on. */
  get driven(): boolean {
    return this.#driven;
  }

  /** The reader asked for reduced motion. */
  get reduced(): boolean {
    return this.#reduced;
  }

  /**
   * True for the frames a seek takes to land: whatever the window animates
   * then should land at once (see `motion`).
   */
  get instant(): boolean {
    return this.#instant;
  }

  /** The state at the current time: the same object while no snapshot is crossed. */
  // Lazy: read once the constructor has set the timeline.
  readonly state: S = $derived.by(() => stateAt(this.timeline, this.#time));
  /** The index of the current chapter, -1 without chapters. */
  readonly chapter: number = $derived.by(() => chapterIndex(this.timeline, this.#time));
  /** The current caption's id, or `null`. */
  readonly caption: string | null = $derived.by(() => captionAt(this.timeline, this.#time));
  readonly pointerShown: boolean = $derived.by(() => cursorShown(this.timeline, this.#time));

  /** What a field shows now: the keys typed so far while a run lasts, the state's text otherwise. */
  text(field: Field<S>): string {
    return typedAt(this.timeline, field.id, this.#time) ?? field.read(this.state);
  }

  /** How far into chapter `index` the film is, 0 to 1. */
  progress(index: number): number {
    const chapter = this.timeline.chapters[index];
    if (!chapter) return 0;
    return Math.min(1, Math.max(0, (this.#time - chapter.start) / (chapter.end - chapter.start)));
  }

  /**
   * The duration a window's transition should take now: none during a seek
   * or under reduced motion, `ms` otherwise. `transition:fade={{ duration:
   * clock.motion(240) }}`.
   */
  motion(ms: number): number {
    return this.#instant || this.#reduced ? 0 : ms;
  }

  /* ------------------------------------------------------------ driving */

  play(): void {
    if (this.#time >= this.duration) this.#jump(0);
    this.#playing = true;
    this.#sync();
  }

  pause(): void {
    this.#playing = false;
    this.#sync();
  }

  toggle(): void {
    if (this.#playing) this.pause();
    else this.play();
  }

  seek(t: number): void {
    this.#jump(Math.min(Math.max(t, 0), this.duration));
  }

  seekChapter(index: number): void {
    const chapter = this.timeline.chapters[index];
    if (chapter) this.seek(chapter.start);
  }

  restart(): void {
    this.seek(0);
    this.play();
  }

  setRate(rate: number): void {
    if (rate > 0) this.#rate = rate;
  }

  setMuted(muted: boolean): void {
    this.#muted = muted;
    const answer = this.#options.onmute?.(muted);
    if (answer instanceof Promise) {
      void answer.then((ok) => {
        if (!ok && !this.#muted) this.#muted = true;
      });
    }
  }

  /** The reader took a control: from now on its captions are announced. */
  drive(): void {
    this.#driven = true;
  }

  /**
   * Watches the film's root, as an attachment (`{@attach clock.observe}`):
   * plays it only while it is in view and its tab is shown, and honours
   * reduced motion. Undone, it stops the loop.
   */
  observe = (node: HTMLElement): (() => void) => {
    const media = matchMedia('(prefers-reduced-motion: reduce)');
    const onMotion = () => {
      this.#reduced = media.matches;
      if (media.matches && !this.#driven) this.#playing = false;
      this.#sync();
    };
    const onVisibility = () => {
      this.#hidden = document.hidden;
      this.#sync();
    };
    const observer = new IntersectionObserver(
      ([entry]) => {
        this.#inView = entry?.isIntersecting ?? false;
        this.#sync();
      },
      { threshold: 0.25 },
    );
    // Read untracked: an attachment re-runs when what it reads changes, and
    // this one would then undo and redo itself at each change it causes.
    untrack(() => {
      onMotion();
      onVisibility();
    });
    media.addEventListener('change', onMotion);
    document.addEventListener('visibilitychange', onVisibility);
    observer.observe(node);
    return () => {
      media.removeEventListener('change', onMotion);
      document.removeEventListener('visibilitychange', onVisibility);
      observer.disconnect();
      untrack(() => {
        this.#inView = false;
        this.#sync();
      });
    };
  };

  /* ------------------------------------------------------------ the loop */

  /** Starts or stops the frame loop to match `running`. */
  #sync(): void {
    if (typeof requestAnimationFrame === 'undefined') return;
    if (this.running && !this.#frame) {
      this.#last = performance.now();
      this.#frame = requestAnimationFrame(this.#tick);
    } else if (!this.running && this.#frame) {
      cancelAnimationFrame(this.#frame);
      this.#frame = 0;
    }
  }

  #tick = (now: number): void => {
    this.#frame = 0;
    const step = Math.min(MAX_STEP, Math.max(0, now - this.#last)) * this.#rate;
    this.#last = now;
    const from = this.#time;
    const to = from + step;
    if (to >= this.duration) {
      this.#sound(from, this.duration + 1);
      if ((this.#options.end ?? 'loop') === 'loop') this.#jump(0);
      else {
        this.#time = this.duration;
        this.#playing = false;
      }
    } else {
      this.#time = to;
      this.#sound(from, to);
    }
    if (this.running) this.#frame = requestAnimationFrame(this.#tick);
  };

  #sound(from: number, to: number): void {
    const { onsound } = this.#options;
    if (!onsound || this.#muted) return;
    for (const event of soundsBetween(this.timeline, from, to)) onsound(event);
  }

  /** A cut: the time lands at once, and so does whatever it changes. */
  #jump(t: number): void {
    this.#time = t;
    this.#instant = true;
    const seek = ++this.#seeks;
    if (typeof requestAnimationFrame === 'undefined') return;
    // Two frames: the update the seek causes, then the paint after it.
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        if (seek === this.#seeks) this.#instant = false;
      }),
    );
  }
}
