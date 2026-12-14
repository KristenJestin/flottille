<script lang="ts">
  /**
   * "Waiting for you" (flottille-window waiting.rs), pinned at the rail's bottom: each request that
   * reached the user is a compact card with what the call does and its number, the call on its
   * line, its class and the reason in one line, then Details, Deny and Allow. Details unfolds the
   * judge's words, why it was held and who asked. The section is not there when nothing waits.
   *
   * The section unfolds and folds away with its first and last request (`presence`); a card rises
   * into place as it comes and folds away once answered (listing.rs `Item::rising`); its details
   * unfold (`presence("approval-more-block")`); the card the user was sent to from the
   * conversation glows a moment (`fade("approval-lit")`, PANEL).
   */
  import type { WaitingRequest } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import Icon from './Icon.svelte';
  import { crossfade, rising, unfold, useFilm } from './motion';
  import StateIcon from './StateIcon.svelte';

  let { requests }: { requests: readonly WaitingRequest[] } = $props();

  const film = useFilm();

  /** The reason in one line: the judge's when one was asked, else the first reason held. */
  const reason = (request: WaitingRequest) =>
    request.judgement ?? request.why?.split(/(?<=\. )/)[0]?.trim() ?? '';
</script>

{#if requests.length > 0}
  <section
    class="waiting"
    aria-label={strings.waitingForYou}
    data-camera-region="waiting"
    transition:unfold={{ film }}
  >
    <div class="label-row">
      <span class="section-label">{strings.waitingForYou}</span>
      <span class="count">{requests.length}</span>
    </div>
    <div class="cards">
      {#each requests as request (request.number)}
        <div class="glow" in:rising|global={{ film }} out:unfold={{ film }}>
          {#if request.lit}<span class="lit" transition:crossfade={{ film, over: 'panel' }}></span>{/if}
          <div class={['card', { base: request.base }]} data-camera-region={`request-${request.number}`}>
            <div class="head">
              <span class="mark">
                {#if request.base}<span class="alarm-dot"></span>{:else}<StateIcon state="needs-you" />{/if}
              </span>
              <span class="title">{request.asked}</span>
              <span class="number">#{request.number}</span>
            </div>
            <div class="call">{request.call}</div>
            <div class="class-line">
              <span class={['class', { alarm: request.base }]}
                >{(request.base ? strings.alwaysAsks : strings.toJudge).toUpperCase()}</span
              >
              <span class="reason">{reason(request)}</span>
            </div>
            {#if request.open}
              <div class="details" transition:unfold={{ film }}>
                {#if request.judgement}<div>{request.judgement}</div>{/if}
                {#if request.why}<div>{request.why}</div>{/if}
                {#if request.source}<div class="source">{request.source}</div>{/if}
              </div>
            {/if}
            <div class="actions">
              <span class="toggle-cell">
                <button
                  type="button"
                  class="toggle"
                  aria-expanded={request.open}
                  data-cursor-target={`request-details-${request.number}`}
                >
                  {strings.details}
                  <Icon name="chevron" size="var(--wd-glyph-11)" turn={request.open ? 180 : 0} />
                </button>
              </span>
              <Button
                kind="quiet"
                label={strings.deny}
                disabled={request.busy}
                target={`request-deny-${request.number}`}
              />
              <Button
                kind="primary"
                label={strings.allow}
                disabled={request.busy}
                target={`request-allow-${request.number}`}
              />
            </div>
          </div>
        </div>
      {/each}
    </div>
  </section>
{/if}

<style>
  .waiting {
    display: flex;
    flex-direction: column;
    padding-top: var(--w-space-sm);
    border-top: 1px solid var(--w-line);
  }
  /* runs.rs `rail_label`: 32 px, its label in small capitals, what goes on its right. */
  .label-row {
    height: var(--wd-rail-label);
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .section-label {
    padding: var(--wd-section-label-top) var(--w-space-sm) var(--wd-section-label-bottom);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    font-weight: var(--w-weight-medium);
    color: var(--w-faint);
    text-transform: uppercase;
  }
  .count {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    font-weight: var(--w-weight-medium);
    color: var(--w-wait);
  }
  .cards {
    max-height: var(--wd-waiting-height);
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }
  .glow {
    position: relative;
    padding: var(--w-space-xs);
    border-radius: var(--wd-waiting-glow);
  }
  .lit {
    position: absolute;
    inset: 0;
    border-radius: inherit;
    background: color-mix(in srgb, var(--w-wait) var(--wd-waiting-lit), transparent);
  }
  .card {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: var(--w-space-xs);
    padding: var(--w-space-sm) var(--w-space-md);
    border: 1px solid color-mix(in srgb, var(--w-wait) var(--wd-waiting-border), var(--w-card));
    border-radius: var(--w-radius-card);
    background: var(--w-card);
  }
  .card.base {
    border-color: color-mix(in srgb, var(--w-fail) var(--wd-waiting-base-border), var(--w-card));
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .mark {
    flex: none;
    width: var(--wd-mark);
    display: flex;
    justify-content: center;
  }
  .alarm-dot {
    width: var(--wd-dot);
    height: var(--wd-dot);
    border-radius: 50%;
    background: var(--w-fail);
  }
  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--wd-text-13);
    font-weight: var(--w-weight-semibold);
  }
  .number {
    flex: none;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  .call {
    min-width: 0;
    white-space: normal;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-mute);
  }
  .class-line {
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .class {
    flex: none;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-10);
    line-height: var(--wd-mono-leading-10);
    font-weight: var(--w-weight-medium);
    color: var(--w-wait);
  }
  .class.alarm {
    color: var(--w-fail);
  }
  .reason {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--wd-text-12);
    color: var(--w-faint);
  }
  .details {
    padding-top: var(--w-space-xs);
    display: flex;
    flex-direction: column;
    gap: var(--w-space-sm);
    font-size: var(--wd-text-12);
    color: var(--w-mute);
  }
  .source {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  .actions {
    padding-top: var(--w-space-xs);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .toggle-cell {
    flex: 1;
  }
  .toggle {
    padding: 0;
    border: 0;
    background: transparent;
    display: flex;
    align-items: center;
    gap: var(--w-space-xs);
    font: inherit;
    font-size: var(--wd-text-12);
    color: var(--w-faint);
  }
  .toggle :global(.icon) {
    color: var(--w-faint);
  }
</style>
