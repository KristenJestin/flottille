<script lang="ts">
  /**
   * A state's pill (flottille-ui state.rs, `Pill`): mono 10 px, medium, upper-case, 4 × 6 px of
   * padding, the pill's radius, in the state's ink on its background. `quietRunning` and
   * `quietNeedsYou` draw nothing in those states: the icon beside it, or a view, already says it.
   */
  import type { AgentState } from '../state';
  import { strings } from '../strings';
  import { swap, useFilm } from './motion';

  interface Props {
    state: AgentState;
    quietRunning?: boolean;
    quietNeedsYou?: boolean;
  }

  let { state, quietRunning = false, quietNeedsYou = false }: Props = $props();

  const film = useFilm();

  const tone = $derived(
    state === 'running'
      ? 'run'
      : state === 'needs-you'
        ? 'wait'
        : state === 'completed'
          ? 'ok'
          : state === 'failed'
            ? 'fail'
            : 'quiet',
  );
  const quiet = $derived(
    (quietRunning && state === 'running') || (quietNeedsYou && state === 'needs-you'),
  );
</script>

<!-- state.rs `Pill`: a new state grows from SWAP_FROM and fades in, as the icon does. -->
{#key state}
  <span class="slot" in:swap={{ film }}>
    {#if !quiet}
      <span class={['pill', tone]} aria-label={strings.state[state].toLowerCase()}>
        {strings.state[state]}
      </span>
    {/if}
  </span>
{/key}

<style>
  .slot {
    flex: none;
    display: flex;
  }
  .pill {
    flex: none;
    padding: var(--wd-pill-pad-y) var(--wd-pill-pad-x);
    border-radius: var(--w-radius-pill);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-10);
    line-height: var(--wd-text-10);
    font-weight: var(--w-weight-medium);
    white-space: nowrap;
  }
  .run {
    color: var(--w-run);
    background: var(--w-run-bg);
  }
  .wait {
    color: var(--w-wait);
    background: var(--w-wait-bg);
  }
  .ok {
    color: var(--w-ok);
    background: var(--w-ok-bg);
  }
  .fail {
    color: var(--w-fail);
    background: var(--w-fail-bg);
  }
  .quiet {
    color: var(--w-faint);
    background: var(--w-card2);
  }
</style>
