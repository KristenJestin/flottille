<script lang="ts">
  /**
   * A state's icon in a 16 px box (flottille-ui state.rs, `StateIcon`): the shape carries the
   * state as well as the colour. A ring open on a quarter turns while it runs, a dot pulses while
   * it waits for the user, a hollow ring at rest, a check in a round when completed, a cross when
   * failed. Only running and waiting for the user move. A new state grows from `SWAP_FROM` and
   * fades in over the panel's time (`StateShown::sync`).
   */
  import type { AgentState } from '../state';
  import { strings } from '../strings';
  import { swap, useFilm } from './motion';

  let { state }: { state: AgentState } = $props();

  const film = useFilm();

  const mark = $derived(
    state === 'running'
      ? 'spinner'
      : state === 'needs-you'
        ? 'pulse'
        : state === 'completed'
          ? 'check'
          : state === 'failed'
            ? 'cross'
            : 'hollow',
  );
</script>

<span class="state-icon" role="img" aria-label={strings.state[state].toLowerCase()}>
  {#key state}
    <span class="swap" in:swap={{ film }}>
      {#if mark === 'spinner'}
        <!-- `spinner`: a ring of stroke 1.6 open on one quarter (state.rs). -->
        <svg class="spinner" viewBox="0 0 12 12" aria-hidden="true">
          <path d="M 11.2 6 A 5.2 5.2 0 1 1 6 0.8" fill="none" stroke="currentColor" />
        </svg>
      {:else if mark === 'pulse'}
        <span class="pulse"><span class="halo"></span><span class="core"></span></span>
      {:else if mark === 'hollow'}
        <span class="hollow"></span>
      {:else if mark === 'check'}
        <!-- `check`: in a 12-unit box, a stroke of 2 units, 60 % of the round. -->
        <span class="round ok">
          <svg viewBox="0 0 12 12" aria-hidden="true">
            <path d="M2.5 6.3 4.8 8.5 9.5 3.5" fill="none" stroke="currentColor" stroke-width="2" />
          </svg>
        </span>
      {:else}
        <span class="round fail">
          <svg class="cross" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M2.5 2.5 9.5 9.5M9.5 2.5 2.5 9.5" fill="none" stroke="currentColor" stroke-width="2" />
          </svg>
        </span>
      {/if}
    </span>
  {/key}
</span>

<style>
  .state-icon {
    flex: none;
    width: var(--wd-mark);
    height: var(--wd-mark);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .swap {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .spinner {
    width: var(--wd-spinner);
    height: var(--wd-spinner);
    color: var(--w-run);
    stroke-width: var(--wd-spinner-stroke);
    animation: turn var(--wd-spin-turn) linear infinite;
  }
  .pulse {
    position: relative;
    width: var(--wd-dot);
    height: var(--wd-dot);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .core,
  .halo {
    position: absolute;
    border-radius: 50%;
    background: var(--w-wait);
  }
  .core {
    inset: 0;
  }
  .halo {
    width: var(--wd-dot);
    height: var(--wd-dot);
    animation: pulse var(--wd-pulse-period) var(--w-ease-out-cubic) infinite;
  }
  .hollow {
    width: var(--wd-dot);
    height: var(--wd-dot);
    border-radius: 50%;
    border: var(--wd-hollow-stroke) solid var(--w-faint);
  }
  .round {
    width: var(--wd-round);
    height: var(--wd-round);
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .round svg {
    width: 60%;
    height: 60%;
  }
  .round .cross {
    width: 50%;
    height: 50%;
  }
  .ok {
    background: var(--w-ok-bg);
    color: var(--w-ok);
  }
  .fail {
    background: var(--w-fail-bg);
    color: var(--w-fail);
  }
  /* `cx.reduce_motion()`: the spinner and the pulse hold still. */
  @media (prefers-reduced-motion: reduce) {
    .spinner,
    .halo {
      animation: none;
    }
  }
  @keyframes turn {
    to {
      rotate: 1turn;
    }
  }
  /* `Mark::Pulse`: the halo grows from 8 to 22 px as its ink fades from 55 % to nothing. */
  @keyframes pulse {
    from {
      width: var(--wd-dot);
      height: var(--wd-dot);
      opacity: var(--wd-halo-start);
    }
    to {
      width: var(--wd-pulse-halo);
      height: var(--wd-pulse-halo);
      opacity: 0;
    }
  }
</style>
