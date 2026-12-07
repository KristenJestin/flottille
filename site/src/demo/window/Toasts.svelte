<script lang="ts">
  /**
   * The window's toasts (flottille-ui toast.rs, `ToastStack`): at its bottom right, 20 px from its
   * edges, 360 px wide, the newest on top, 8 px between two. Each is a card: a round mark (a check
   * on the success wash, a cross on the failure's), its line and its second, and Dismiss. One that
   * comes rises at its full size and fades in, PANEL (`Item::rising`); one that leaves folds away
   * with its gap (listing.rs `Item`).
   */
  import type { Toast } from '../state';
  import { strings } from '../strings';
  import Icon from './Icon.svelte';
  import { rising, unfold, useFilm } from './motion';

  let { toasts }: { toasts: readonly Toast[] } = $props();

  const film = useFilm();

  const newestFirst = $derived(toasts.toReversed());
</script>

<div class="stack" data-camera-region="toasts">
  {#each newestFirst as toast (toast.id)}
    <div class="item" in:rising={{ film }} out:unfold={{ film }}>
      <div class={['toast', toast.kind]} data-camera-region={`toast-${toast.id}`}>
        <span class="mark">
          <Icon name={toast.kind === 'failure' ? 'close' : 'check'} size="var(--wd-toast-glyph)" />
        </span>
        <span class="text">
          <span class="title">{toast.title}</span>
          {#if toast.detail}<span class="detail">{toast.detail}</span>{/if}
        </span>
        <span class="dismiss" aria-label={strings.dismiss}>
          <Icon name="close" size="var(--wd-glyph-12)" />
        </span>
      </div>
    </div>
  {/each}
</div>

<style>
  .stack {
    position: absolute;
    right: var(--wd-toast-edge);
    bottom: var(--wd-toast-edge);
    width: var(--wd-toast-width);
    display: flex;
    flex-direction: column;
    pointer-events: none;
  }
  /* The gap is the item's, so that it folds away with it. */
  .item + .item {
    padding-top: var(--wd-toast-gap);
  }
  /* `card`: items at the top, 10 px between, pt/pb 12, pl 14, pr 10, rounded 12, a line2 round it
     (fail_line for a failure), on mix(card, card2, 0.6), its shadow 14 down, 36 blurred. */
  .toast {
    display: flex;
    align-items: flex-start;
    gap: var(--wd-gap-10);
    padding: var(--w-space-md) var(--wd-gap-10) var(--w-space-md) var(--wd-pad-14);
    border: 1px solid var(--w-line2);
    border-radius: var(--w-radius-card);
    background: color-mix(in srgb, var(--w-card2) var(--wd-toast-card2), var(--w-card));
    box-shadow: 0 var(--wd-toast-shadow-y) var(--wd-toast-shadow-blur)
      color-mix(in srgb, var(--w-shadow) var(--wd-shadow-toast), transparent);
    color: var(--w-text);
  }
  .toast.failure {
    border-color: var(--w-fail-line);
  }
  .mark {
    flex: none;
    margin-top: var(--wd-gap-2);
    width: var(--wd-round);
    height: var(--wd-round);
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--w-ok-bg);
    color: var(--w-ok);
  }
  .failure .mark {
    background: var(--w-fail-bg);
    color: var(--w-fail);
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .title {
    font-size: var(--wd-text-13);
    line-height: var(--wd-leading-toast-title);
    font-weight: var(--w-weight-medium);
  }
  .detail {
    font-size: var(--wd-text-12-5);
    line-height: var(--wd-leading-toast-detail);
    color: var(--w-mute);
  }
  /* Dismiss: 22 px, rounded 7, its cross 12 px mute. */
  .dismiss {
    flex: none;
    width: var(--wd-toast-dismiss);
    height: var(--wd-toast-dismiss);
    border-radius: var(--w-radius-button);
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--w-mute);
  }
</style>
