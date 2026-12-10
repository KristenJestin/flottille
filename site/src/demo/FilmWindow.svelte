<!--
  @component
  Flottille's window as the film shows it: the state at the clock's time, the clock handed to the
  window's parts by context (their durations go through `clock.motion`, so a seek lands at once;
  their typed fields read the keys typed so far), and the hover and the press of whatever the
  pointer rests on, as `data-hover` and `data-pressed` on its `data-cursor-target`.
-->
<script lang="ts">
  import type { Attachment } from 'svelte/attachments';
  import type { Film } from './acts/scene';
  import { restAt } from './hover';
  import type { Clock } from './player/clock.svelte';
  import { typedAt } from './player/timeline';
  import { grammar, setFilm } from './window/motion';
  import Window from './window/Window.svelte';

  let { clock }: { clock: Clock<Film> } = $props();

  setFilm({
    ms: (name) => clock.motion(grammar().durations[name]),
    text: (field, fallback) => typedAt(clock.timeline, field, clock.time) ?? fallback,
  });

  const rest = $derived(restAt(clock.timeline, clock.time));

  /** Marks the element the pointer rests on; a part drawn again is marked again. */
  const marks: Attachment<HTMLElement> = (root) => {
    let marked: Element | null = null;
    $effect(() => {
      // Read on every new state too: the element may have been drawn again.
      void clock.state;
      const target = rest?.target;
      const pressed = rest?.pressed ?? false;
      const element = target
        ? root.querySelector(`[data-cursor-target="${CSS.escape(target)}"]`)
        : null;
      if (marked && marked !== element) {
        marked.removeAttribute('data-hover');
        marked.removeAttribute('data-pressed');
      }
      marked = element;
      if (!element) return;
      element.setAttribute('data-hover', '');
      if (pressed) element.setAttribute('data-pressed', '');
      else element.removeAttribute('data-pressed');
    });
  };
</script>

<div class="frame" {@attach marks}>
  <Window state={clock.state} />
</div>

<style>
  .frame {
    display: contents;
  }
</style>
