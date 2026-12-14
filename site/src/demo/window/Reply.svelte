<script lang="ts">
  /**
   * The session's composer (flottille-window session.rs, `Reply::render`): its field, then its bar
   * with what the root runs on (session_options.rs), the mode (mode.rs), Attach, what the root is
   * doing while its turn runs (`StatusLine`), and Send, or Stop while there is nothing to send.
   *
   * The status's words cross-fade over PANEL as they change (`StatusLine::set`); Send and Stop
   * cross-fade in one slot over HOVER (`fade("reply-stop-swap")`); the focus fades in over HOVER.
   */
  import type { Reply } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import ModeSwitch from './ModeSwitch.svelte';
  import { crossfade, useFilm } from './motion';
  import Picker from './Picker.svelte';

  let { reply, focused = false }: { reply: Reply; focused?: boolean } = $props();

  const film = useFilm();
  const text = $derived(film.text('reply', reply.text));
  const canSend = $derived(text.trim().length > 0);
  const stop = $derived(reply.running && !canSend);
</script>

<div class="reply" data-camera-region="composer">
  <div class={['field', { focused }]} data-cursor-target="reply-field">
    {#if text}
      <span>{text}</span>{#if focused}<span class="caret"></span>{/if}
    {:else}
      {#if focused}<span class="caret"></span>{/if}<span class="placeholder">{strings.replyPlaceholder}</span>
    {/if}
  </div>
  <div class="bar">
    <div class="options">
      <span class="provider">{reply.provider}</span>
      <Picker label={reply.model} mono />
    </div>
    <ModeSwitch mode={reply.mode} />
    <Button kind="quiet" label={strings.attach} />
    <div class="status" data-camera-region="status">
      {#key reply.status}
        {#if reply.status}
          <span class="status-line" aria-live="polite" transition:crossfade|global={{ film, over: 'panel' }}
            >{reply.status}</span
          >
        {/if}
      {/key}
    </div>
    <div class="send">
      {#key stop}
        <span class="slot" transition:crossfade={{ film }}>
          {#if stop}
            <Button kind="round" icon="stop" tooltip={strings.stopTurn} target="stop" />
          {:else}
            <Button kind="round" icon="send" tooltip={strings.send} disabled={!canSend} target="send" />
          {/if}
        </span>
      {/key}
    </div>
  </div>
</div>

<style>
  .reply {
    position: relative;
    width: 100%;
    padding: var(--w-space-sm);
    border: 1px solid var(--w-line);
    border-radius: var(--w-radius-composer);
    background: var(--w-shell);
    box-shadow: var(--wd-shadow-lg);
  }
  .field {
    min-height: var(--wd-reply-min);
    padding: var(--w-space-md) var(--w-space-lg);
    border: 1px solid var(--w-field-line);
    border-radius: var(--w-radius-field);
    background: var(--w-field);
    font-size: var(--wd-text-14);
    line-height: var(--wd-leading-field);
    white-space: pre-wrap;
    transition:
      border-color var(--w-motion-hover) var(--w-ease-out-cubic),
      box-shadow var(--w-motion-hover) var(--w-ease-out-cubic);
  }
  .focused {
    border-color: var(--w-focus-line);
    box-shadow: 0 0 0 var(--wd-focus-ring) var(--w-focus-ring);
  }
  .caret {
    display: inline-block;
    width: 1px;
    height: var(--wd-leading-field);
    margin-right: -1px;
    vertical-align: top;
    background: var(--w-text);
  }
  .placeholder {
    color: var(--w-faint);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--w-space-xs);
    padding: var(--w-space-sm) var(--w-space-xs) 0;
  }
  .options {
    height: var(--wd-picker);
    display: flex;
    align-items: center;
    font-size: var(--wd-text-12-5);
    color: var(--w-mute);
  }
  .provider {
    padding: 0 var(--w-space-sm);
  }
  /* The old words fade out where the new ones fade in: both in one cell. */
  .status {
    flex: 1;
    min-width: 0;
    display: grid;
    justify-items: end;
    padding-right: var(--w-space-md);
  }
  .status-line {
    grid-area: 1 / 1;
    max-width: 100%;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--wd-text-12-5);
    color: var(--w-faint);
  }
  .send {
    position: relative;
    flex: none;
    width: var(--wd-button);
    height: var(--wd-button);
  }
  .slot {
    position: absolute;
    inset: 0;
    display: flex;
  }
</style>
