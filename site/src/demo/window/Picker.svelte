<script lang="ts">
  /**
   * A picker's button (flottille-ui dropdown.rs, `Dropdown`): 28 px, 9 px on each side, rounded 7,
   * 12.5 px; its label in the text ink and medium when it is the one that matters (`strong`), mono
   * 12 for a model or an effort, an optional icon before it and the up-down chevrons after it.
   */
  import type { IconName } from './icons';
  import Icon from './Icon.svelte';

  interface Props {
    label: string;
    leading?: IconName;
    strong?: boolean;
    mono?: boolean;
    target?: string;
  }

  let { label, leading, strong = false, mono = false, target }: Props = $props();
</script>

<button type="button" class={['picker', { strong, mono }]} data-cursor-target={target}>
  {#if leading}<Icon name={leading} class="faint" />{/if}
  <span>{label}</span>
  <Icon name="choose" size="var(--wd-glyph-10)" class="faint" />
</button>

<style>
  .picker {
    flex: none;
    height: var(--wd-picker);
    padding: 0 var(--wd-picker-pad);
    border: 0;
    border-radius: var(--w-radius-button);
    background: transparent;
    color: var(--w-mute);
    display: flex;
    align-items: center;
    gap: var(--wd-gap-6);
    font: inherit;
    font-size: var(--wd-text-12-5);
    line-height: var(--wd-leading);
    white-space: nowrap;
  }
  .strong {
    color: var(--w-text);
    font-weight: var(--w-weight-medium);
  }
  .mono {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    line-height: var(--wd-mono-leading-12);
  }
  .picker :global(.faint) {
    color: var(--w-faint);
  }
</style>
