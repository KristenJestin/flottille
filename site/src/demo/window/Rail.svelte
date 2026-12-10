<script lang="ts">
  /**
   * The session's rail (flottille-window session.rs, `SessionRail::render`), 290 px on the right:
   * the tree of agents with their share of the context, the ended children folded under one row;
   * the workspace, a line per repository and its facts; the runs of the agent shown (runs.rs,
   * `CommandList`); and, pinned at its bottom, what waits for the user (waiting.rs).
   *
   * A child's link from its parent enters with it (`enter("elbow-…")`), its gauge fades in with
   * the first usage and its fill eases to each new share (`Gauge`), its mark swaps as its state
   * changes; the runs section folds away when no task run is left (`presence`).
   */
  import type { Rail, RailAgent } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import Gauge from './Gauge.svelte';
  import Icon from './Icon.svelte';
  import { enter, unfold, useFilm } from './motion';
  import { railRows } from './rail';
  import RunMark from './RunMark.svelte';
  import StateIcon from './StateIcon.svelte';
  import Waiting from './Waiting.svelte';

  let { rail, selected }: { rail: Rail; selected: string } = $props();

  const film = useFilm();

  /** `rail_rows`: the agents in tree order, the ended children under "N ended". */
  const rows = $derived(railRows(rail));

  const said = (agent: RailAgent) =>
    agent.doing ? `${agent.model} · ${agent.doing}` : agent.model;
</script>

<aside class="rail" data-camera-region="rail">
  <div class="scroll">
    <section class="agents" data-camera-region="agents">
      <div class="label-row"><span class="section-label">{strings.railAgents}</span></div>
      {#each rows as row (row.kind === 'agent' ? row.agent.id : `ended-${row.parent}`)}
        {#if row.kind === 'agent'}
          {@const kid = row.depth > 0}
          <div class="agent" style:--depth={row.depth}>
            {#if kid}
              <svg
                class="elbow"
                viewBox="0 0 9 28"
                preserveAspectRatio="none"
                aria-hidden="true"
                in:enter={{ film }}
              >
                <path d="M0.5 0V22Q0.5 27.5 6.5 27.5H9" fill="none" stroke="currentColor" />
              </svg>
            {/if}
            <div
              class={['agent-row', { selected: row.agent.id === selected }]}
              data-cursor-target={`rail-agent-${row.agent.id}`}
            >
              <span class="mark"><StateIcon state={row.agent.state} /></span>
              <span class="names">
                <span class="name">{kid ? row.agent.name : `${row.agent.provider} · ${row.agent.model}`}</span>
                {#if kid}<span class="said">{said(row.agent)}</span>{/if}
              </span>
              <span class="gauge-cell">
                {#if row.agent.context !== null}
                  <Gauge context={row.agent.context} />
                {/if}
              </span>
              {#if kid}
                <span class="menu-room"></span>
              {:else}
                <Button kind="icon" icon="more" tooltip={strings.theConversation} />
              {/if}
            </div>
          </div>
        {:else}
          <div class="agent" style:--depth={row.depth}>
            <div class="ended" data-cursor-target={`rail-ended-${row.parent}`}>
              <Icon name="chevron" size="var(--wd-glyph-11)" turn={row.open ? -90 : 0} />
              {strings.ended(row.count)}
            </div>
          </div>
        {/if}
      {/each}
    </section>

    <section class="workspace" data-camera-region="workspace">
      <div class="label-row">
        <span class="section-label">{strings.railWorkspace}</span>
        <Button kind="icon" icon="more" tooltip={strings.railWorkspace} />
      </div>
      {#if rail.workspace.spec}
        <!-- feat/specs: the Spec line, before the repositories' (`presence("rail-spec-block")`). -->
        <div class="fact spec" data-cursor-target="rail-spec" transition:unfold={{ film }}>
          <span class="fact-icon"><Icon name="file" size="var(--wd-fact-icon)" /></span>
          <span class="fact-key">{strings.factSpec}</span>
          <span class="spec-value">
            <span class="spec-number">{rail.workspace.spec.number}</span>
            <span class="spec-title">{rail.workspace.spec.title}</span>
          </span>
        </div>
      {/if}
      {#each rail.workspace.repositories as repository (repository.label)}
        <div class="repository">
          <div class="repository-head">
            <span class="fact-icon"><Icon name="repository" size="var(--wd-fact-icon)" /></span>
            <span class="repository-label">{repository.label}</span>
            <span class="changes">
              {#if repository.added === 0 && repository.removed === 0}
                <span class="faint">{strings.clean}</span>
              {:else}
                <span class="ok">+{repository.added}</span><span class="fail">−{repository.removed}</span>
              {/if}
            </span>
          </div>
          <div class="status">{repository.status}</div>
        </div>
      {/each}
      {#if rail.workspace.noForge.length > 0}
        <div class="note">{strings.noForge(rail.workspace.noForge)}</div>
      {/if}
      <div class="facts">
        {#if rail.workspace.from}
          <div class="fact">
            <span class="fact-icon"></span><span class="fact-key">{strings.factFrom}</span>
            <span class="fact-value">{rail.workspace.from}</span>
          </div>
        {:else}
          <div class="fact">
            <span class="fact-icon"></span><span class="fact-key">{strings.factPlace}</span>
            <span class="fact-value">{strings.theProjectFolder}</span>
          </div>
        {/if}
        <div class="fact">
          <span class="fact-icon"></span><span class="fact-key">{strings.factMachine}</span>
          <span class="fact-value">{strings.thisPc}</span>
        </div>
      </div>
    </section>

    {#if rail.runs.length > 0}
      <section class="runs" data-camera-region="runs" transition:unfold={{ film }}>
        <div class="label-row"><span class="section-label">{strings.runs}</span></div>
        {#each rail.runs as run (run.id)}
          {@const ended = run.ending.kind !== 'running'}
          {@const who = strings.who(run.task, run.by)}
          <div class={['run', { ended }]} data-cursor-target={`run-${run.id}`} transition:unfold={{ film }}>
            <RunMark ending={run.ending} spinner />
            <span class="run-body">
              <span class="run-line">{run.line}</span>
              <span class="run-meta">
                {#if ended}
                  <span
                    class={run.ending.kind === 'exited' && run.ending.code === 0
                      ? 'ok'
                      : run.ending.kind === 'exited' || run.ending.kind === 'killed'
                        ? 'fail'
                        : 'faint'}>{strings.ending(run.ending)}</span
                  >
                  <span>·</span>
                {/if}
                {#if who}<span class="who">{who}</span><span>·</span>{/if}
                <span class="time">{run.time}</span>
              </span>
              {#if run.last}<span class="run-last">{run.last}</span>{/if}
            </span>
            {#if !ended}<Button kind="icon" icon="stop" tooltip={strings.stop} />{/if}
          </div>
        {/each}
      </section>
    {/if}
  </div>
  <div class="pinned">
    <Waiting requests={rail.waiting} />
  </div>
</aside>

<style>
  .rail {
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    padding: var(--w-space-sm) var(--w-space-md) var(--w-space-lg);
    display: flex;
    flex-direction: column;
  }
  .pinned {
    flex: none;
    padding: 0 var(--w-space-md) var(--w-space-md);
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
  .agents {
    display: flex;
    flex-direction: column;
    padding-bottom: var(--w-space-md);
  }
  /* A row indented by LG for each level, the drawn link from its parent before it. */
  .agent {
    position: relative;
    display: flex;
    align-items: center;
    padding-left: calc(var(--w-space-lg) * var(--depth));
  }
  .elbow {
    position: absolute;
    left: calc(var(--w-space-lg) * var(--depth) - var(--wd-rail-elbow-left));
    top: calc(-1 * var(--wd-rail-elbow-top));
    width: var(--wd-rail-elbow);
    height: var(--wd-rail-elbow-height);
    color: var(--w-line2);
  }
  .agent-row {
    flex: 1;
    min-width: 0;
    height: var(--wd-rail-row);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    padding: 0 var(--w-space-xs) 0 var(--w-space-sm);
    border-radius: var(--w-radius-list-row);
  }
  .agent-row.selected {
    background: var(--w-card2);
  }
  .mark {
    width: var(--wd-mark);
    flex: none;
    display: flex;
    justify-content: center;
  }
  .names {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    white-space: nowrap;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: var(--wd-text-13);
    font-weight: var(--w-weight-medium);
  }
  .said {
    overflow: hidden;
    text-overflow: ellipsis;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  .gauge-cell {
    width: var(--wd-rail-gauge);
    flex: none;
    display: flex;
    justify-content: flex-end;
  }
  .menu-room {
    width: var(--wd-button-icon);
    flex: none;
  }
  /* runs.rs `ended_row`. */
  .ended {
    flex: 1;
    height: var(--wd-ended-row);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    padding: 0 var(--w-space-sm);
    border-radius: var(--w-radius-row);
    font-size: var(--wd-text-12);
    color: var(--w-faint);
  }
  .workspace,
  .runs {
    display: flex;
    flex-direction: column;
    padding: var(--w-space-sm) 0 var(--w-space-md);
    border-top: 1px solid var(--w-line);
  }
  .repository {
    display: flex;
    flex-direction: column;
    gap: var(--w-space-xs);
    padding: var(--w-space-xs);
  }
  .repository-head {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    font-size: var(--wd-text-13);
    font-weight: var(--w-weight-medium);
  }
  .fact-icon {
    width: var(--wd-fact-icon);
    flex: none;
    display: flex;
    color: var(--w-faint);
  }
  .repository-label {
    flex: 1;
    min-width: 0;
  }
  .changes {
    flex: none;
    display: flex;
    gap: var(--w-space-xs);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    font-weight: normal;
  }
  .status {
    padding-left: var(--w-space-xl);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-faint);
  }
  .note {
    padding: var(--w-space-xs);
    font-size: var(--wd-text-11-5);
    color: var(--w-faint);
  }
  .facts {
    padding-top: var(--w-space-sm);
    display: flex;
    flex-direction: column;
  }
  /* `fact_line`: the icon column, the label, the value at the right edge. */
  .fact {
    min-height: var(--wd-fact-line);
    padding: 0 var(--w-space-xs);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    font-size: var(--wd-text-12-5);
  }
  .fact-key {
    flex: none;
    color: var(--w-faint);
  }
  /* specs.rs `session_value`: the number, then the title cut with an ellipsis, in the mute ink. */
  .spec-value {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--w-space-xs);
    overflow: hidden;
    white-space: nowrap;
    color: var(--w-mute);
  }
  .spec-number {
    flex: none;
  }
  .spec-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .fact-value {
    flex: 1;
    min-width: 0;
    display: flex;
    justify-content: flex-end;
    overflow: hidden;
    white-space: nowrap;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
  }
  /* runs.rs `run_row`. */
  .run {
    display: flex;
    align-items: flex-start;
    gap: var(--w-space-sm);
    padding: var(--w-space-sm);
    border-radius: var(--w-radius-list-row);
  }
  .run.ended {
    opacity: var(--wd-ended-opacity);
  }
  .run-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .run-line {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12-5);
    line-height: var(--wd-mono-leading-12-5);
    font-weight: var(--w-weight-medium);
  }
  .run-meta {
    display: flex;
    align-items: center;
    gap: var(--w-space-xs);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
    white-space: nowrap;
  }
  .who {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .time {
    flex: none;
  }
  .run-last {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
</style>
