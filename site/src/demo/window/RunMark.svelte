<script lang="ts">
  /**
   * A command's mark (flottille-window runs.rs, `run_mark` and `mark_of`): a spinner while it runs
   * where one turns, else the icon of how it ended, in a 16 × 18 px box: a check for exit 0, a
   * cross for another exit or a signal, a square when stopped, a dash when interrupted.
   */
  import type { Ending } from '../state';
  import { strings } from '../strings';
  import Icon from './Icon.svelte';
  import StateIcon from './StateIcon.svelte';

  let { ending, spinner = false }: { ending: Ending; spinner?: boolean } = $props();

  const mark = $derived(
    ending.kind === 'running'
      ? { icon: 'running' as const, tone: 'run' }
      : ending.kind === 'exited' && ending.code === 0
        ? { icon: 'check' as const, tone: 'ok' }
        : ending.kind === 'exited' || ending.kind === 'killed'
          ? { icon: 'close' as const, tone: 'fail' }
          : ending.kind === 'stopped'
            ? { icon: 'stopped' as const, tone: 'faint' }
            : { icon: 'interrupted' as const, tone: 'faint' },
  );
</script>

<span class={['run-mark', mark.tone]} role="img" aria-label={strings.ending(ending)}>
  {#if spinner && ending.kind === 'running'}
    <StateIcon state="running" />
  {:else}
    <Icon name={mark.icon} size="var(--wd-glyph-12)" />
  {/if}
</span>

<style>
  .run-mark {
    flex: none;
    width: var(--wd-mark);
    height: var(--wd-run-mark);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .run {
    color: var(--w-run);
  }
  .ok {
    color: var(--w-ok);
  }
  .fail {
    color: var(--w-fail);
  }
  .faint {
    color: var(--w-faint);
  }
</style>
