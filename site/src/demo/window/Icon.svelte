<script lang="ts">
  /**
   * One of the window's icons (flottille-ui icons.rs): Lucide's stroked drawing, 14 px unless a
   * size token is given, in the current ink. An svg does not inherit its size: give it one.
   */
  import { icons, type IconName } from './icons';

  interface Props {
    name: IconName;
    /** A size token, `var(--wd-glyph-12)`. */
    size?: string;
    /** Turned by this many degrees: a chevron folded points right (−90). */
    turn?: number;
    class?: string;
  }

  let { name, size = 'var(--wd-glyph)', turn = 0, class: extra = '' }: Props = $props();
</script>

<svg
  class={['icon', extra]}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="2"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  style:width={size}
  style:height={size}
  style:rotate={`${turn}deg`}
>
  {#each icons[name] as [tag, attrs], i (i)}
    {#if tag === 'path'}
      <path {...attrs} />
    {:else if tag === 'circle'}
      <circle {...attrs} />
    {:else if tag === 'rect'}
      <rect {...attrs} />
    {:else if tag === 'line'}
      <line {...attrs} />
    {/if}
  {/each}
</svg>

<style>
  /* A chevron that turns as its level folds or unfolds (session.rs `turning`): the panel's time. */
  .icon {
    flex: none;
    display: block;
    transition: rotate var(--w-motion-panel) var(--w-ease-out-cubic);
  }
</style>
