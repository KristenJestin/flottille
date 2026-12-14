<script lang="ts">
  /**
   * A reply, a thought or a message as Markdown (session.rs, `markdown_style`): the text's ink (the
   * muted ink for a thought), inline code on the user's bubble colour, a list's numbers.
   */
  import { blocks } from './markdown';

  let { text, muted = false }: { text: string; muted?: boolean } = $props();

  const parsed = $derived(blocks(text));
</script>

{#snippet line(runs: readonly import('./markdown').Run[])}
  {#each runs as run, i (i)}{#if run.code}<code>{run.text}</code>{:else if run.strong}<strong
        >{run.text}</strong
      >{:else}{run.text}{/if}{/each}
{/snippet}

<div class={['markdown', { muted }]}>
  {#each parsed as block, i (i)}
    {#if block.kind === 'heading'}
      <p class="heading">{@render line(block.runs)}</p>
    {:else if block.kind === 'list'}
      {#if block.ordered}
        <ol>
          {#each block.items as item, n (n)}<li>{@render line(item)}</li>{/each}
        </ol>
      {:else}
        <ul>
          {#each block.items as item, n (n)}<li>{@render line(item)}</li>{/each}
        </ul>
      {/if}
    {:else}
      <p>{@render line(block.runs)}</p>
    {/if}
  {/each}
</div>

<style>
  .markdown {
    color: var(--w-text);
    display: flex;
    flex-direction: column;
    gap: var(--wd-md-gap);
  }
  .muted {
    color: var(--w-mute);
  }
  p,
  ol,
  ul {
    margin: 0;
  }
  ol,
  ul {
    padding-left: calc(var(--w-space-lg) + var(--w-space-xs));
    display: flex;
    flex-direction: column;
    gap: var(--wd-md-item-gap);
  }
  ol {
    list-style: decimal;
  }
  ul {
    list-style: disc;
  }
  .heading {
    font-weight: var(--w-weight-semibold);
  }
  strong {
    font-weight: var(--w-weight-semibold);
  }
  /* `with_inline_code`: the text's ink on the bubble's colour; the face and size are the text's
     (measured on the captures: gpui-kit's TextView keeps them). */
  code {
    background: var(--w-card2);
    color: var(--w-text);
    font: inherit;
  }
</style>
