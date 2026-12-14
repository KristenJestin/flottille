<!--
  @component
  The film's mouse pointer: where `pointerAt` puts it at the clock's time,
  pressed while a click lasts, a ring spreading from each click. It is drawn
  in the scene's coordinates, under the camera, so it zooms with the window.
  Its styles are written straight on the element from one effect per frame.
-->
<script lang="ts" generics="S">
  import type { Clock } from './clock.svelte';
  import type { Locator } from './locator';
  import { pointerAt, type Point } from './motion';

  interface Props {
    clock: Clock<S>;
    locator: Locator;
    /** Where it waits before its first move. */
    rest: Point;
  }

  let { clock, locator, rest }: Props = $props();

  let arrow: HTMLElement;
  let ring: HTMLElement;

  $effect(() => {
    const t = clock.time;
    locator.sync(clock.state);
    const shown = clock.pointerShown;
    arrow.style.opacity = shown ? '1' : '0';
    if (!shown) {
      ring.style.opacity = '0';
      return;
    }
    const { point, pressed, ripple } = pointerAt(clock.timeline.cursor, t, locator.locate, rest);
    const at = `translate(${point.x.toFixed(1)}px, ${point.y.toFixed(1)}px)`;
    arrow.style.transform = `${at} scale(${pressed ? 0.86 : 1})`;
    ring.style.opacity = ripple === null ? '0' : String(1 - ripple);
    ring.style.transform = `${at} scale(${ripple === null ? 0 : 0.3 + ripple * 0.9})`;
  });
</script>

<span
  bind:this={ring}
  class="pointer-events-none absolute -top-5 -left-5 size-10 rounded-full border-2 border-primary/70 opacity-0"
  aria-hidden="true"
></span>
<span
  bind:this={arrow}
  class="pointer-events-none absolute top-0 left-0 origin-top-left opacity-0"
  aria-hidden="true"
>
  <!-- The tip is the svg's top left corner, so it lands on the point. -->
  <svg
    width="21.6"
    height="26.4"
    viewBox="3 1 18 22"
    class="fill-foreground stroke-background drop-shadow-md"
    stroke-width="1.4"
    stroke-linejoin="round"
  >
    <path d="M4 2v18l5-5 3.5 7 2.6-1.1-3.5-6.9H18z" />
  </svg>
</span>
