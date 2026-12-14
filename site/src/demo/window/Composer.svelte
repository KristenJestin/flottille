<script lang="ts">
  /**
   * The project page's composer (flottille-window composer.rs, `Composer::render`): the shell,
   * rounded 16 on the composer's colour, its field rounded 11 holding the first message, then the
   * pickers: where it goes, Attach, the provider, model and effort, and Start.
   *
   * With the caret, the field's line and its ring fade in over HOVER (`fade("composer-focus")`);
   * "Starting…" enters under the pickers while the session is asked for (`enter("composer-
   * starting")`). The text is the film's while it is being typed (`useFilm().text`).
   */
  import type { Composer } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import { enter, useFilm } from './motion';
  import Picker from './Picker.svelte';

  let { composer, focused = false }: { composer: Composer; focused?: boolean } = $props();

  const film = useFilm();
  const text = $derived(film.text('composer', composer.text));
</script>

<div class="shell" data-camera-region="composer">
  <div class={['field', { focused }]} data-cursor-target="composer-field">
    {#if text}
      <span class="text">{text}</span>{#if focused}<span class="caret"></span>{/if}
    {:else}
      {#if focused}<span class="caret"></span>{/if}<span class="placeholder">{strings.composerPlaceholder}</span>
    {/if}
  </div>
  <div class="pickers">
    <Picker
      label={composer.place ?? strings.main}
      leading={composer.place === null ? 'folder' : 'branch'}
      target="composer-place"
    />
    <Button kind="quiet" label={strings.attach} />
    <div class="grow"></div>
    <Picker label={composer.provider} strong />
    <Picker label={composer.model} mono />
    <Picker label={composer.effort} mono />
    <Button kind="round" icon="send" tooltip={strings.start} disabled={!text.trim() || composer.starting} target="send" />
  </div>
  {#if composer.starting}
    <div class="starting" in:enter={{ film }}>{strings.starting}</div>
  {/if}
</div>

<style>
  .shell {
    width: 100%;
    padding: var(--w-space-sm);
    border: 1px solid var(--w-line);
    border-radius: var(--w-radius-composer);
    background: var(--w-shell);
    box-shadow: var(--wd-shadow-lg);
  }
  .field {
    padding: var(--w-space-md) var(--w-space-lg);
    border: 1px solid var(--w-field-line);
    border-radius: var(--w-radius-field);
    background: var(--w-field);
    overflow: hidden;
    /* `MIN_ROWS`: three lines high at least, then its padding and its line. */
    min-height: calc(
      var(--wd-composer-rows) * var(--wd-leading-field) + 2 * var(--w-space-md) + 2px
    );
    font-size: var(--wd-text-14);
    line-height: var(--wd-leading-field);
    white-space: pre-wrap;
    transition:
      border-color var(--w-motion-hover) var(--w-ease-out-cubic),
      box-shadow var(--w-motion-hover) var(--w-ease-out-cubic);
  }
  /* The focus: `mix(p.field_line, p.focus_line, focus)` and a ring of `p.focus_ring`, 3 px. */
  .focused {
    border-color: var(--w-focus-line);
    box-shadow: 0 0 0 var(--wd-focus-ring) var(--w-focus-ring);
  }
  .placeholder {
    color: var(--w-faint);
  }
  .caret {
    display: inline-block;
    width: 1px;
    height: var(--wd-leading-field);
    margin-right: -1px;
    vertical-align: top;
    background: var(--w-text);
  }
  .pickers {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--w-space-xs);
    padding: var(--w-space-sm) var(--w-space-xs) 0;
  }
  .grow {
    flex: 1;
  }
  .starting {
    padding: var(--w-space-sm) var(--w-space-md) var(--w-space-xs);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-faint);
  }
</style>
