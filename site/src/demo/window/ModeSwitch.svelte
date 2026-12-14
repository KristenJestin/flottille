<script lang="ts">
  /**
   * The session's mode in the composer's bar (flottille-window mode.rs, `ModeSwitch`, drawn by
   * flottille-ui segmented.rs, `Segmented`): Ask | Auto | Full, each segment as wide as its words
   * and 9 px on each side, the chosen one filled with the accent, Full with the alarm colour.
   *
   * The highlight is one fill that slides from one segment's place and width to the next over the
   * panel's time, its colour fading to the alarm's as it goes onto Full and the inks fading along
   * (`Segmented::render`). Its place is measured once the page is drawn; until then (the server's
   * picture) the chosen segment is filled itself, in the same place.
   */
  import type { Attachment } from 'svelte/attachments';
  import type { Mode } from '../state';
  import { strings } from '../strings';

  let { mode }: { mode: Mode } = $props();

  const modes: readonly Mode[] = ['ask', 'auto', 'full'];

  let boxes = $state<Partial<Record<Mode, { left: number; width: number }>>>({});
  const measured = $derived(modes.every((each) => boxes[each]));
  const box = $derived(boxes[mode]);

  const measure =
    (each: Mode): Attachment<HTMLElement> =>
    (node) => {
      const read = () => {
        boxes[each] = { left: node.offsetLeft, width: node.offsetWidth };
      };
      read();
      void document.fonts?.ready.then(read);
    };
</script>

<div class="bar" data-camera-region="mode">
  <div class="control" role="radiogroup" aria-label={strings.modeLabel}>
    {#if measured && box}
      <span
        class={['highlight', { alarm: mode === 'full' }]}
        style:left={`${box.left}px`}
        style:width={`${box.width}px`}
      ></span>
    {/if}
    {#each modes as each (each)}
      <button
        type="button"
        role="radio"
        aria-checked={each === mode}
        class={['segment', { chosen: each === mode, alarm: each === 'full', filled: !measured }]}
        data-cursor-target={`mode-${each}`}
        {@attach measure(each)}
      >
        {strings.mode[each]}
      </button>
    {/each}
  </div>
</div>

<style>
  .bar {
    height: var(--wd-picker);
    padding: 0 var(--w-space-sm);
    display: flex;
    align-items: center;
    font-size: var(--wd-text-12-5);
  }
  .control {
    position: relative;
    flex: none;
    height: var(--wd-segmented);
    padding: 0 var(--wd-segmented-inset);
    display: flex;
    align-items: center;
    border: 1px solid var(--w-field-line);
    border-radius: var(--wd-segmented-radius);
    background: var(--w-field);
  }
  .highlight {
    position: absolute;
    top: var(--wd-segmented-inset);
    bottom: var(--wd-segmented-inset);
    border-radius: var(--wd-segmented-highlight-radius);
    background: var(--w-acc);
    transition:
      left var(--w-motion-panel) var(--w-ease-out-cubic),
      width var(--w-motion-panel) var(--w-ease-out-cubic),
      background-color var(--w-motion-panel) var(--w-ease-out-cubic);
  }
  .highlight.alarm {
    background: var(--w-fail);
  }
  .segment {
    position: relative;
    flex: none;
    height: calc(var(--wd-segmented) - 2 * var(--wd-segmented-inset) - 2px);
    padding: 0 var(--wd-segmented-pad);
    border: 0;
    border-radius: var(--wd-segmented-highlight-radius);
    background: transparent;
    color: var(--w-mute);
    font: inherit;
    font-size: var(--wd-text-12);
    line-height: var(--wd-leading);
    white-space: nowrap;
    transition:
      background-color var(--w-motion-hover) var(--w-ease-out-cubic),
      color var(--w-motion-panel) var(--w-ease-out-cubic);
  }
  .segment:global([data-hover]):not(.chosen) {
    background: var(--w-hover);
  }
  .chosen {
    color: var(--w-on-acc);
  }
  .chosen.alarm {
    color: var(--w-on-fail);
  }
  .chosen.filled {
    background: var(--w-acc);
  }
  .chosen.filled.alarm {
    background: var(--w-fail);
  }
</style>
