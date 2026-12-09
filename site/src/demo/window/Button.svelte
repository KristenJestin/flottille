<script lang="ts">
  /**
   * The window's buttons (flottille-ui button.rs): every text button 30 px high, 13 px medium, 12
   * px on each side; a kind changes the fill, the border and the ink, never the size. An icon
   * button is a 28 px square, a round one a 30 px circle on the accent (the composer's send).
   */
  import type { IconName } from './icons';
  import Icon from './Icon.svelte';

  interface Props {
    kind: 'primary' | 'secondary' | 'quiet' | 'icon' | 'round';
    label?: string;
    icon?: IconName;
    /** What it does, for an icon button: its accessible name (the window's tooltip). */
    tooltip?: string;
    disabled?: boolean;
    /** The bell's count: an amber badge at its top right. */
    badge?: number;
    full?: boolean;
    /** The player's pointer aims at it. */
    target?: string;
  }

  let { kind, label, icon, tooltip, disabled = false, badge = 0, full = false, target }: Props =
    $props();

  /** icons.rs `Icon::scale`: the filled stop is drawn larger than the stroked glyphs. */
  const glyph = $derived.by(() => {
    const base = kind === 'icon' ? 'var(--wd-glyph-icon-button)' : 'var(--wd-glyph)';
    return icon === 'stop' ? `calc(${base} * var(--wd-stop-scale))` : base;
  });
</script>

<button
  type="button"
  class={['button', kind, { full, disabled }]}
  aria-label={label ?? tooltip}
  title={tooltip}
  {disabled}
  data-cursor-target={target}
>
  {#if icon}<Icon name={icon} size={glyph} />{/if}
  {#if label}<span>{label}</span>{/if}
  {#if badge > 0}<span class="badge">{badge}</span>{/if}
</button>

<style>
  .button {
    position: relative;
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--wd-gap-6);
    height: var(--wd-button);
    padding: 0 var(--wd-button-pad);
    border: 1px solid transparent;
    border-radius: var(--w-radius-button);
    background: transparent;
    color: var(--w-mute);
    font: inherit;
    font-size: var(--wd-text-13);
    font-weight: var(--w-weight-medium);
    line-height: var(--wd-leading);
    white-space: nowrap;
    cursor: default;
    /* interact.rs: the hover fades over HOVER, a press shrinks it over PRESS. The film says where
       its pointer rests (`data-hover`) and when its button is down (`data-pressed`). Enabled or
       not is a state too: it fades over HOVER (button.rs `fade(…, "enabled", …)`). */
    transition:
      background-color var(--w-motion-hover) var(--w-ease-out-cubic),
      color var(--w-motion-hover) var(--w-ease-out-cubic),
      opacity var(--w-motion-hover) var(--w-ease-out-cubic),
      scale var(--w-motion-press) var(--w-ease-out-cubic);
  }
  .button:global([data-pressed]) {
    scale: var(--w-motion-pressed);
  }
  .secondary:global([data-hover]),
  .quiet:global([data-hover]),
  .icon:global([data-hover]) {
    background: var(--w-hover);
    color: var(--w-text);
  }
  .primary,
  .round {
    background: var(--w-acc);
    color: var(--w-on-acc);
  }
  .secondary {
    border-color: var(--w-line2);
    color: var(--w-text);
  }
  .icon {
    width: var(--wd-button-icon);
    height: var(--wd-button-icon);
    padding: 0;
  }
  .round {
    width: var(--wd-button);
    padding: 0;
    border-radius: 50%;
  }
  .full {
    width: 100%;
  }
  .disabled {
    opacity: var(--wd-disabled-opacity);
  }
  .badge {
    position: absolute;
    top: var(--wd-badge-top);
    right: 0;
    min-width: var(--wd-badge);
    height: var(--wd-badge);
    padding: 0 var(--wd-badge-pad);
    border-radius: calc(var(--wd-badge) / 2);
    background: var(--w-wait);
    color: var(--w-on-wait);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-9-5);
    line-height: var(--wd-badge);
    font-weight: var(--w-weight-semibold);
    text-align: center;
  }
</style>
