<!--
  @component
  The scene at its design size (1440 × 900 by default, the size of the
  window's captures), scaled down to the width it is given. The box keeps the
  scene's aspect ratio from the static HTML on, and the scale is worked out in
  CSS from the container's width (`tan(atan2(100cqw, 1440px))` is the ratio of
  two lengths as a number), so nothing moves when the island wakes. A
  ResizeObserver takes over then, for browsers without that arithmetic.
-->
<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    width?: number;
    height?: number;
    class?: string;
    children: Snippet;
  }

  let { width = 1440, height = 900, class: className, children }: Props = $props();

  let scale = $state<number | null>(null);

  const fit = (node: HTMLElement) => {
    const observer = new ResizeObserver(([entry]) => {
      if (entry) scale = entry.contentRect.width / width;
    });
    observer.observe(node);
    return () => observer.disconnect();
  };
</script>

<div
  class={['stage relative w-full overflow-hidden', className]}
  style:aspect-ratio="{width} / {height}"
  {@attach fit}
>
  <div
    class="scene absolute top-0 left-0 origin-top-left"
    style:width="{width}px"
    style:height="{height}px"
    style:--stage-width="{width}px"
    style:transform={scale === null ? undefined : `scale(${scale})`}
  >
    {@render children()}
  </div>
</div>

<style>
  .stage {
    container-type: inline-size;
  }
  .scene {
    transform: scale(tan(atan2(100cqw, var(--stage-width))));
  }
</style>
