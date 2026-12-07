<script lang="ts">
  /**
   * The detail of a run (flottille-window runs.rs, `CommandPanel`, in flottille-ui drawer.rs
   * `Drawer::detail`): 520 px from the right edge over the page, without a scrim, on the card's
   * colour. Its head says the line and how it ended, with Restart, Stop while it runs, Expand and
   * Close; then its facts; then its output, following the end.
   *
   * It comes from a little to the right while it fades in, and leaves the same way (drawer.rs
   * `detail_panel`, PANEL); the lines of a run's output come as the program writes them.
   */
  import type { RunDrawer } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import { slide, useFilm } from './motion';
  import RunMark from './RunMark.svelte';

  let { drawer }: { drawer: RunDrawer } = $props();

  const film = useFilm();

  const run = $derived(drawer.run);
  const running = $derived(run.ending.kind === 'running');
  const tone = $derived(
    running
      ? 'faint'
      : run.ending.kind === 'exited' && run.ending.code === 0
        ? 'ok'
        : run.ending.kind === 'exited' || run.ending.kind === 'killed'
          ? 'fail'
          : 'faint',
  );
  const facts = $derived([
    { key: strings.factCommand, value: run.line },
    ...(run.task ? [{ key: strings.factTask, value: run.task }] : []),
    { key: strings.factWhere, value: drawer.where },
    { key: strings.factStartedBy, value: run.by },
    {
      key: running ? strings.factStarted : strings.factEnded,
      value: strings.factWhen(run.ending, drawer.ago),
    },
    { key: strings.factMachine, value: strings.thisPc },
  ]);
</script>

<aside class="drawer" data-camera-region="drawer" transition:slide={{ film }}>
  <div class="head">
    <RunMark ending={run.ending} />
    <div class="said">
      <div class="line">{run.line}</div>
      <div class={['sub', tone]}>{strings.drawerSub(run.task, run.ending, run.time)}</div>
    </div>
    <Button kind="secondary" icon="restart" label={strings.restart} target="run-restart" />
    {#if running}<Button kind="secondary" icon="stop" label={strings.stop} target="run-stop" />{/if}
    <Button kind="icon" icon="expand" tooltip={strings.expand} />
    <Button kind="icon" icon="close" tooltip={strings.close} target="run-close" />
  </div>
  <div class="facts">
    {#each facts as fact (fact.key)}
      <div class="fact">
        <span class="key">{fact.key}</span>
        <span class="value">{fact.value}</span>
      </div>
    {/each}
  </div>
  <div class="output">
    <div class="output-head">
      <span class="output-title">{strings.output}</span>
      <span class="follows">{strings.followsTheEnd}</span>
      <Button kind="quiet" label={strings.copy} />
    </div>
    <div class="box" data-camera-region="drawer-output">
      {#each drawer.output as line, i (i)}
        <div class="out-line">
          {#each line as piece, n (n)}<span class={piece.ink ?? ''}>{piece.text}</span>{/each}
        </div>
      {/each}
    </div>
  </div>
</aside>

<style>
  .drawer {
    position: absolute;
    top: 0;
    bottom: 0;
    right: 0;
    z-index: 2;
    width: var(--wd-drawer-width);
    max-width: 100%;
    display: flex;
    flex-direction: column;
    background: var(--w-card);
    border-left: 1px solid var(--w-line2);
    box-shadow: var(--wd-drawer-shadow-x) 0 var(--wd-drawer-shadow-blur)
      color-mix(in srgb, var(--w-shadow) var(--wd-shadow-drawer), transparent);
  }
  .head {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--w-space-md);
    padding: var(--w-space-md) var(--w-space-md) var(--w-space-md) var(--w-space-xl);
    border-bottom: 1px solid var(--w-line);
  }
  .said {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .line {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-14);
    line-height: var(--wd-mono-leading-14);
    font-weight: var(--w-weight-medium);
  }
  .sub {
    font-size: var(--wd-text-12);
  }
  .faint {
    color: var(--w-faint);
  }
  .ok {
    color: var(--w-ok);
  }
  .fail {
    color: var(--w-fail);
  }
  .run {
    color: var(--w-run);
  }
  .wait {
    color: var(--w-wait);
  }
  .text {
    color: var(--w-text);
  }
  .facts {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: var(--w-space-sm);
    padding: var(--w-space-md) var(--w-space-xl);
    border-bottom: 1px solid var(--w-line);
  }
  .fact {
    display: flex;
    align-items: flex-start;
    gap: var(--w-space-lg);
    font-size: var(--wd-text-12-5);
  }
  .key {
    width: var(--wd-fact-key);
    flex: none;
    color: var(--w-faint);
  }
  .value {
    flex: 1;
    min-width: 0;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
  }
  .output {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--w-space-sm);
    padding: var(--w-space-sm) var(--w-space-md) var(--w-space-lg) var(--w-space-xl);
  }
  .output-head {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .output-title {
    font-size: var(--wd-text-12-5);
    font-weight: var(--w-weight-medium);
  }
  .follows {
    flex: 1;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  .box {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    padding: var(--w-space-sm) var(--w-space-md);
    border: 1px solid var(--w-line);
    border-radius: var(--wd-command-radius);
    background: var(--w-field);
    display: flex;
    flex-direction: column;
  }
  /* runs.rs `coloured_line`: mono 11.5 in the muted ink, each colour the palette's. */
  .out-line {
    flex: none;
    white-space: pre;
    overflow: hidden;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-mute);
  }
</style>
