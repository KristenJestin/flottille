<script lang="ts">
  /**
   * The new-workspace form, open (flottille-window project.rs, `NewWorkspace::render`; flottille-ui
   * modal.rs, field.rs): over the whole window, its scrim under it, Name, Ticket, the repositories
   * it takes, Branch, and Create, which says "Creating…" until the daemon answers.
   *
   * Drawn by the window itself rather than by the grid's dashed card, which carries it in the
   * Rust: absolute in the window's root, so that the film's pointer and camera measure it like any
   * other part (a fixed box breaks the `offsetParent` chain the locator follows).
   *
   * The modal and its scrim come and go over MODAL, the card rising as it fades (modal.rs); the
   * name is the film's while it is typed, the caret in it while it has the focus.
   */
  import type { NewWorkspace } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import Icon from './Icon.svelte';
  import { modal, scrim, useFilm } from './motion';

  let { form, focused = false }: { form: NewWorkspace; focused?: boolean } = $props();

  const film = useFilm();
  const name = $derived(film.text('workspace-name', form.name));
</script>

{#if form.open}
  <div class="scrim" transition:scrim={{ film }}></div>
  <div
    class="modal"
    role="dialog"
    aria-label={strings.newWorkspaceTitle}
    data-camera-region="new-workspace"
    transition:modal={{ film }}
  >
    <div class="modal-head">
      <div class="modal-title">{strings.newWorkspaceTitle}</div>
      <div class="modal-sentence">{strings.newWorkspaceSentence}</div>
    </div>
    <div class="modal-body">
      <div class="field">
        <span class="label">{strings.newWorkspaceName}</span>
        <span class={['input', { focused }]} data-cursor-target="new-workspace-name"
          >{name}{#if focused}<span class="caret"></span>{/if}</span
        >
      </div>
      <div class="field">
        <span class="label">{strings.newWorkspaceTicket}<span class="optional">{strings.optional}</span></span>
        <span class="input">{form.ticket}</span>
      </div>
      <div class="field">
        <span class="label">{strings.newWorkspaceTakes}</span>
        {#each form.repositories as repository (repository.label)}
          <span class={['take', { taken: repository.taken }]}>
            <Icon name={repository.taken ? 'check' : 'plus'} size="var(--wd-glyph-12)" />
            {repository.label}
          </span>
        {/each}
        <span class="hint">{strings.newWorkspaceTakesHint}</span>
      </div>
      <div class="field">
        <span class="label">{strings.newWorkspaceBranch}<span class="optional">{strings.optional}</span></span>
        <span class="input">{form.branch}</span>
        <span class="hint">{strings.newWorkspaceBranchHint}</span>
      </div>
    </div>
    <div class="modal-actions">
      <Button
        kind="primary"
        label={form.creating ? strings.creating : strings.create}
        disabled={!name.trim() || form.creating}
        target="create-workspace"
      />
    </div>
  </div>
{/if}

<style>
  .scrim {
    position: absolute;
    inset: 0;
    z-index: 3;
    background: var(--w-scrim);
  }
  /* modal.rs: the card's colour, rounded 14, a dialog's width, its shadow; centred in the window. */
  .modal {
    position: absolute;
    z-index: 4;
    top: 50%;
    left: 50%;
    translate: -50% -50%;
    width: var(--w-width-dialog);
    border: 1px solid var(--w-line);
    border-radius: var(--wd-modal-radius);
    background: var(--w-card);
    box-shadow: 0 var(--wd-modal-shadow-y) var(--wd-modal-shadow-blur)
      color-mix(in srgb, var(--w-shadow) var(--wd-shadow-modal), transparent);
  }
  .modal-head {
    padding: var(--w-space-lg) var(--w-space-xl) 0;
    display: flex;
    flex-direction: column;
    gap: var(--w-space-xs);
  }
  .modal-title {
    font-size: var(--wd-text-15);
    line-height: var(--wd-leading-modal-title);
    font-weight: var(--w-weight-semibold);
  }
  .modal-sentence {
    font-size: var(--wd-text-13);
    line-height: var(--wd-leading-modal-sentence);
    color: var(--w-mute);
  }
  .modal-body {
    padding: var(--w-space-lg) var(--w-space-xl) var(--w-space-xl);
    display: flex;
    flex-direction: column;
    gap: var(--w-space-lg);
  }
  /* field.rs `Field`: its label, the control, its hint, 6 px apart. */
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--wd-gap-6);
  }
  .label {
    display: flex;
    align-items: baseline;
    gap: var(--w-space-xs);
    font-size: var(--wd-text-12-5);
    line-height: var(--wd-leading-field-label);
    font-weight: var(--w-weight-medium);
  }
  .optional {
    font-weight: normal;
    color: var(--w-faint);
  }
  .input {
    height: var(--wd-field);
    padding: 0 var(--w-space-md);
    border: 1px solid var(--w-field-line);
    border-radius: var(--w-radius-button);
    background: var(--w-field);
    display: flex;
    align-items: center;
    font-size: var(--wd-text-13);
    white-space: pre;
    transition:
      border-color var(--w-motion-hover) var(--w-ease-out-cubic),
      box-shadow var(--w-motion-hover) var(--w-ease-out-cubic);
  }
  .input.focused {
    border-color: var(--w-focus-line);
    box-shadow: 0 0 0 var(--wd-focus-ring) var(--w-focus-ring);
  }
  .caret {
    width: 1px;
    height: var(--wd-leading-field-label);
    background: var(--w-text);
  }
  .take {
    width: var(--wd-take-chip);
    height: var(--wd-field);
    padding: 0 var(--w-space-sm);
    border: 1px solid var(--w-field-line);
    border-radius: var(--wd-command-radius);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    color: var(--w-faint);
  }
  .taken {
    background: var(--w-card2);
    border-color: var(--w-focus-line);
    color: var(--w-text);
  }
  .hint {
    font-size: var(--wd-text-12);
    line-height: var(--wd-leading-hint);
    color: var(--w-faint);
  }
  .modal-actions {
    padding: 0 var(--w-space-xl) var(--w-space-xl);
    display: flex;
    justify-content: flex-end;
    gap: var(--w-space-sm);
  }
</style>
