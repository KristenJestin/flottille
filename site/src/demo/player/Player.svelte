<!--
  @component
  A film of a window: the scene at its design size in the dark bezel, the
  camera and the pointer over it, the caption under it, then the transport.

  The window itself is the caller's, a snippet given the clock: it reads
  `clock.state` (one immutable snapshot, the same object until the next one,
  so a `$derived` per region only wakes when that region changed),
  `clock.text(field)` for typed text and `clock.motion(ms)` for its
  transitions. It names what the pointer goes for with `data-cursor-target`
  and what the camera frames with `data-camera-region`.

  The window is a picture to assistive technology (`role="img"`, named by the
  film's title) and cannot take the focus: the caption says what it shows,
  announced once the reader drives the film.
-->
<script lang="ts" generics="S">
  import type { Snippet } from 'svelte';
  import type { FilmTexts, PlayerLabels } from '../labels';
  import { Clock, type ClockOptions } from './clock.svelte';
  import Controls from './Controls.svelte';
  import { Locator } from './locator';
  import { cameraTransform, framingAt, type Point } from './motion';
  import Pointer from './Pointer.svelte';
  import Stage from './Stage.svelte';
  import type { Timeline } from './types';

  interface Props extends ClockOptions {
    timeline: Timeline<S>;
    texts: FilmTexts;
    labels: PlayerLabels;
    /** The window, drawn from the clock. */
    scene: Snippet<[Clock<S>]>;
    /** The scene's design size. */
    width?: number;
    height?: number;
    /** Where the pointer waits before its first move; low on the right by default. */
    rest?: Point;
    class?: string;
  }

  let {
    timeline,
    texts,
    labels,
    scene,
    width = 1440,
    height = 900,
    rest,
    class: className,
    ...options
  }: Props = $props();

  // The film is compiled before it gets here; the clock lives as long as the island.
  // svelte-ignore state_referenced_locally
  const clock = new Clock(timeline, options);
  const locator = new Locator();
  const size = $derived({ width, height });
  const caption = $derived(clock.caption && texts.captions[clock.caption]);

  let camera: HTMLElement;

  $effect(() => {
    const t = clock.time;
    locator.sync(clock.state);
    camera.style.transform = cameraTransform(
      framingAt(clock.timeline.camera, t, locator.locate, size),
      size,
    );
  });
</script>

<div class={['flex flex-col gap-4', className]} {@attach clock.observe}>
  <figure class="flex flex-col gap-4">
  <div
    class="overflow-hidden rounded-2xl border border-border-strong bg-bezel p-1.5 shadow-window"
  >
    <Stage {width} {height} class="rounded-xl">
      <div
        bind:this={camera}
        class="film relative size-full origin-top-left"
        role="img"
        aria-label={texts.title}
        data-instant={clock.instant ? '' : undefined}
        inert
        {@attach locator.attach}
      >
        {@render scene(clock)}
        <Pointer {clock} {locator} rest={rest ?? { x: width * 0.64, y: height * 0.8 }} />
      </div>
    </Stage>
  </div>

  <figcaption
    class="min-h-12 text-center text-body leading-relaxed text-pretty text-muted-foreground"
    aria-live={clock.driven ? 'polite' : 'off'}
  >
    {#key clock.caption}
      <span
        class="inline-block transition-[opacity,translate] duration-(--motion-enter) ease-out-cubic starting:translate-y-(--motion-rise) starting:opacity-0"
      >
        {caption ?? ''}
      </span>
    {/key}
  </figcaption>
  </figure>

  <Controls {clock} {texts} {labels} />
</div>

<style>
  /* A seek lands at once: nothing in the window eases into it. */
  .film[data-instant] :global(*) {
    transition-duration: 0s !important;
    animation-duration: 0s !important;
  }
</style>
