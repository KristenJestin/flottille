<script lang="ts">
  /**
   * A place's card on the project page (flottille-window project.rs, `PlaceCard::render`, built of
   * flottille-ui lines.rs parts): its head (icon, name, `from main`, the lines changed, its "⋯"),
   * where each repository stands, the setup's steps while it is prepared, its sessions, and "New
   * session in …" at its bottom. A line between two blocks that are there.
   *
   * The setup's block and the sessions' come and go folding (`Block::present`); a step or a
   * session row that arrives unfolds and one that leaves folds away (listing.rs `Item`: a checkout
   * done leaves the list, model.rs), each step's mark swapping as its state changes.
   */
  import type { PlaceCard } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import Icon from './Icon.svelte';
  import { unfold, useFilm } from './motion';
  import StateIcon from './StateIcon.svelte';

  let { card }: { card: PlaceCard } = $props();

  const film = useFilm();

  const name = $derived(card.place ?? strings.main);
  /** `PlaceCard::setup`: the first step not done, else the last; counted from 1. */
  const stepAt = $derived.by(() => {
    const at = card.steps.findIndex((s) => s.state !== 'done' && s.state !== 'skipped');
    return (at === -1 ? Math.max(card.steps.length - 1, 0) : at) + 1;
  });
  const stepState = (state: string) =>
    state === 'done' || state === 'skipped'
      ? 'completed'
      : state === 'running'
        ? 'running'
        : state === 'failed'
          ? 'failed'
          : 'idle';
</script>

<article class="card" data-camera-region={`place-${name}`}>
  <div class="head">
    <Icon name={card.place === null ? 'folder' : 'branch'} class="faint" />
    <span class="title">{name}</span>
    <span class="from">{card.from ?? strings.theProjectFolder}</span>
    <span class="grow"></span>
    {#if card.preparation === 'preparing'}
      <span class="word">{strings.preparing}</span>
    {:else if card.preparation === 'failed'}
      <span class="word failed">{strings.preparationFailed}</span>
    {:else if card.changes}
      <span class="changes">
        <span class="added">+{card.changes.added}</span>
        <span class="removed">−{card.changes.removed}</span>
      </span>
    {/if}
    {#if card.place === null}
      <span class="edge"></span>
    {:else}
      <Button kind="icon" icon="more" tooltip={name} />
    {/if}
  </div>

  {#if card.repositories.length > 0}
    <div class="block lines">
      {#each card.repositories as repository (repository.label)}
        <div class="labelled">
          <span class="key"><Icon name="repository" size="var(--wd-glyph-13)" />{strings.repository}</span>
          <span class="value">
            <span class="label">{repository.label}</span>
            <span class="rest"
              >{[
                ...(repository.ahead === null ? [] : [strings.ahead(repository.ahead)]),
                ...(repository.uncommitted === null ? [] : [strings.uncommitted(repository.uncommitted)]),
              ].join(' · ')}</span
            >
          </span>
        </div>
      {/each}
    </div>
  {/if}

  {#if card.preparation !== 'ready' && card.steps.length > 0}
    <div class="block setup" data-camera-region={`setup-${name}`} transition:unfold={{ film }}>
      <div class="caption">
        {strings.setup}
        <span class="count"
          >{strings.setupCount(stepAt, card.steps.length, card.preparation === 'failed')}</span
        >
      </div>
      {#each card.steps as step, i (step.position ?? i)}
        <div class={['step', step.state]} transition:unfold={{ film }}>
          <span class="step-mark"><StateIcon state={stepState(step.state)} /></span>
          <span class="step-said">
            {step.verb}
            {#if step.object}<span class="object">{step.object}</span>{/if}
          </span>
          {#if step.time}<span class="time">{step.time}</span>{/if}
        </div>
      {/each}
    </div>
  {/if}

  {#if card.sessions.length > 0}
    <div class="block sessions" transition:unfold={{ film }}>
      <div class="caption">{strings.sessions}<span class="count">{card.sessions.length}</span></div>
      {#each card.sessions as session (session.id)}
        <div class="flat hoverable" data-cursor-target={`card-session-${session.id}`} transition:unfold={{ film }}>
          <span class="flat-mark"><StateIcon state={session.mark ?? 'idle'} /></span>
          <span class="flat-title">{session.title}</span>
          <span class="flat-meta">
            {#if session.agents > 1}
              <Icon name="agents" size="var(--wd-glyph-12)" />{strings.agents(session.agents)}
            {:else if !session.mark}
              {session.ago}
            {/if}
          </span>
        </div>
      {/each}
    </div>
  {/if}

  <div class="block footer">
    <div
      class={['footer-action', { dim: card.preparation !== 'ready' }]}
      data-cursor-target={`new-session-in-${name}`}
    >
      <Icon name="plus" size="var(--wd-glyph-12)" class="faint" />
      {strings.newSessionIn(name)}
    </div>
  </div>
</article>

<style>
  /* card.rs `Card`: the card's colour, a line, rounded 12, as tall as its row of the grid. */
  .card {
    height: 100%;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--w-line);
    border-radius: var(--w-radius-card);
    background: var(--w-card);
    color: var(--w-text);
  }
  .block {
    border-top: 1px solid var(--w-line);
  }
  .footer {
    margin-top: auto;
  }
  .card :global(.faint) {
    color: var(--w-faint);
  }
  /* lines.rs `CardHead`: 46 px, 14 px on the left, 6 on the right. */
  .head {
    flex: none;
    height: var(--wd-place-head);
    padding: 0 var(--wd-place-head-right) 0 var(--wd-pad-14);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .title {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-weight: var(--w-weight-semibold);
  }
  .from {
    flex: none;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-faint);
    white-space: nowrap;
  }
  .grow {
    flex: 1;
  }
  .word,
  .changes {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    line-height: var(--wd-mono-leading-12);
    color: var(--w-faint);
  }
  .word.failed {
    color: var(--w-fail);
  }
  .changes {
    flex: none;
    display: flex;
    gap: var(--w-space-xs);
  }
  .added {
    color: var(--w-ok);
  }
  .removed {
    color: var(--w-fail);
  }
  .edge {
    width: var(--w-space-sm);
  }
  /* lines.rs `lines_block`, `LabelledLine`. */
  .lines {
    padding: var(--w-space-sm) var(--wd-pad-14);
    display: flex;
    flex-direction: column;
    gap: var(--wd-gap-2);
  }
  .labelled {
    min-height: var(--wd-labelled-line);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    font-size: var(--wd-text-12-5);
    color: var(--w-mute);
  }
  .key {
    width: var(--wd-labelled-column);
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--wd-gap-6);
    color: var(--w-faint);
  }
  .value {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--wd-gap-6);
    overflow: hidden;
    white-space: nowrap;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    line-height: var(--wd-mono-leading-12);
  }
  .label {
    color: var(--w-text);
    font-weight: var(--w-weight-medium);
  }
  .rest {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--w-mute);
  }
  /* lines.rs `caption`: mono 10.5, medium, faint, upper-case, its count fainter. */
  .caption {
    padding: var(--wd-card-head-y) var(--wd-pad-14) var(--wd-gap-2);
    display: flex;
    gap: var(--wd-gap-6);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-10-5);
    line-height: var(--wd-mono-leading-10-5);
    font-weight: var(--w-weight-medium);
    color: var(--w-faint);
    text-transform: uppercase;
  }
  .count {
    color: color-mix(in srgb, var(--w-faint) var(--wd-caption-count), transparent);
  }
  .setup {
    padding: var(--w-space-xs) 0 var(--w-space-sm);
  }
  .sessions {
    padding-bottom: var(--w-space-xs);
  }
  /* lines.rs `StepRow`. */
  .step {
    min-height: var(--wd-step-row);
    padding: 0 var(--wd-pad-14);
    display: flex;
    align-items: center;
    gap: var(--wd-gap-10);
    font-size: var(--wd-text-12-5);
    color: var(--w-faint);
  }
  .step.done,
  .step.skipped {
    color: var(--w-mute);
  }
  .step.running {
    color: var(--w-text);
  }
  .step.failed {
    color: var(--w-fail);
  }
  .step-mark {
    width: var(--wd-mark);
    height: var(--wd-mark);
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .step-said {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: var(--wd-gap-5);
    overflow: hidden;
    white-space: nowrap;
  }
  .object {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
  }
  .time {
    flex: none;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  /* lines.rs `FlatRow`. */
  .flat {
    height: var(--wd-flat-row);
    flex: none;
    padding: 0 var(--wd-pad-14);
    display: flex;
    align-items: center;
    gap: var(--wd-gap-10);
  }
  .flat-mark {
    width: var(--wd-mark);
    flex: none;
    display: flex;
    justify-content: center;
  }
  .flat-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-weight: var(--w-weight-medium);
  }
  .flat-meta {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--wd-gap-5);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  /* lines.rs `FooterAction`: "+ New session in main", faint until hovered. */
  .footer-action {
    height: var(--wd-flat-row);
    padding: 0 var(--wd-pad-14);
    display: flex;
    align-items: center;
    gap: var(--wd-gap-6);
    font-size: var(--wd-text-13);
    color: var(--w-faint);
    transition:
      opacity var(--w-motion-panel) var(--w-ease-out-cubic),
      color var(--w-motion-hover) var(--w-ease-out-cubic);
  }
  /* "faint until hovered". */
  .footer-action:global([data-hover]) {
    color: var(--w-text);
  }
  .footer-action:global([data-hover]) :global(.faint) {
    color: var(--w-text);
  }
  .dim {
    opacity: var(--wd-dim);
  }
</style>
