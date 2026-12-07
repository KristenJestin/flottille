<script lang="ts">
  /**
   * A project's page (flottille-window project.rs, `ProjectPage::render`): in one column 880 px
   * wide at most, its header (name, folder, Settings and New workspace, the repositories as chips),
   * the composer, "Where the work happens" with a card per place and the dashed New workspace card,
   * then the runs of its tasks and its tasks (tasks.rs). The run drawer slides over it.
   *
   * Opened, its sections enter one after the other (`enter(key("header"), 0, …)`, the composer 1,
   * the places 2, each card 3 + its place, then the tasks), and a card that comes later enters
   * with the same index.
   */
  import type { Focus, ProjectPage } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import Composer from './Composer.svelte';
  import Icon from './Icon.svelte';
  import { enter, useFilm } from './motion';
  import NewWorkspace from './NewWorkspace.svelte';
  import PlaceCard from './PlaceCard.svelte';
  import RunDrawer from './RunDrawer.svelte';
  import RunMark from './RunMark.svelte';

  let { page, focus = null }: { page: ProjectPage; focus?: Focus } = $props();

  const film = useFilm();

  const running = $derived(page.runs.filter((run) => run.ending.kind === 'running').length);
</script>

<div class="frame">
  <div class="scroll" data-camera-region="project">
    <div class="column">
      <header class="header" in:enter|global={{ film, index: 0 }}>
        <div class="title-line">
          <div class="names">
            <h1 class="title">{page.name}</h1>
            <span class="path">{page.folder}</span>
          </div>
          <div class="actions">
            <Button kind="secondary" icon="settings" label={strings.projectSettings} />
            <Button kind="secondary" icon="plus" label={strings.newWorkspace} target="new-workspace" />
          </div>
        </div>
        <div class="chips">
          {#each page.repositories as repository (repository.label)}
            <span class="chip">
              <Icon name="repository" size="var(--wd-glyph-12)" class="faint" />
              {repository.label}
              {#if repository.branch}<span class="faint">· {repository.branch}</span>{/if}
            </span>
          {/each}
        </div>
      </header>

      <div in:enter|global={{ film, index: 1 }}>
        <Composer composer={page.composer} focused={focus === 'composer'} />
      </div>

      <section class="section" data-camera-region="places" in:enter|global={{ film, index: 2 }}>
        <div class="section-head">
          <h2 class="section-title">{strings.whereWorkHappens}</h2>
          <span class="count">{page.places.length}</span>
        </div>
        <div class="grid">
          {#each page.places as card, i (card.place ?? '')}
            <div class="cell" in:enter={{ film, index: 3 + i }}><PlaceCard {card} /></div>
          {/each}
          <div class="cell"><NewWorkspace /></div>
        </div>
      </section>

      {#if page.runs.length > 0}
        <section class="section" data-camera-region="runs">
          <div class="section-head">
            <h2 class="section-title">{strings.runs}</h2>
            <span class="count">{strings.runsCount(running, page.runs.length - running)}</span>
          </div>
          <div class="list">
            {#each page.runs as run (run.id)}
              <div class="list-row" data-cursor-target={`run-${run.id}`}>
                <span class="leading"><RunMark ending={run.ending} spinner /></span>
                <span class="body">
                  <span class="head-line">
                    <span class="row-title mono">{run.line}</span>
                    <span class="detail">{strings.runDetail(run.task, strings.byWho(run.by), run.time)}</span>
                  </span>
                  {#if run.last}<span class="row-line">{run.last}</span>{/if}
                </span>
                <span class="trailing">
                  {#if run.ending.kind === 'running'}
                    <Button kind="quiet" icon="stop" label={strings.stop} />
                  {/if}
                  <Icon name="chevron" size="var(--wd-glyph-13)" turn={-90} class="faint" />
                </span>
              </div>
            {/each}
          </div>
        </section>
      {/if}

      <section
        class="section"
        data-camera-region="tasks"
        in:enter|global={{ film, index: 5 + page.places.length }}
      >
        <div class="section-head">
          <h2 class="section-title">{strings.tasks}</h2>
          <span class="count">{page.tasks.length}</span>
          <span class="grow"></span>
          <Button kind="quiet" label={strings.editInSettings} />
        </div>
        <div class="list">
          {#each page.tasks as task (task.name)}
            <div class="list-row">
              <span class="leading"></span>
              <span class="body">
                <span class="head-line">
                  <span class="row-title mono">{task.name}</span>
                  {#each task.tags as tag (tag)}<span class="tag">{tag}</span>{/each}
                </span>
                <span class="row-line">{task.line}</span>
              </span>
              <span class="trailing">
                <Button kind="secondary" icon="play" label={strings.run} target={`run-task-${task.name}`} />
              </span>
            </div>
          {/each}
        </div>
      </section>
    </div>
  </div>
  {#if page.drawer}
    <RunDrawer drawer={page.drawer} />
  {/if}
</div>

<style>
  .frame {
    position: relative;
    width: 100%;
    height: 100%;
  }
  .scroll {
    width: 100%;
    height: 100%;
    overflow: hidden;
  }
  /* `ProjectPage::render`: max_w(COLUMN + 2 × XXL), px XXL, pt XXL, pb XXXL, gap XXL. */
  .column {
    max-width: calc(var(--w-width-column) + 2 * var(--w-space-xxl));
    width: 100%;
    margin: 0 auto;
    padding: var(--w-space-xxl) var(--w-space-xxl) var(--w-space-xxxl);
    display: flex;
    flex-direction: column;
    gap: var(--w-space-xxl);
  }
  .column :global(.faint) {
    color: var(--w-faint);
  }
  /* page.rs `PageHeader`. */
  .header {
    display: flex;
    flex-direction: column;
  }
  .title-line {
    display: flex;
    align-items: center;
    gap: var(--w-space-lg);
  }
  .names {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: var(--wd-gap-10);
  }
  .title {
    margin: 0;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--wd-text-22);
    line-height: var(--wd-leading-title);
    font-weight: var(--w-weight-semibold);
  }
  .path {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    line-height: var(--wd-mono-leading-12);
    color: var(--w-faint);
  }
  .actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .chips {
    margin-top: var(--wd-gap-10);
    display: flex;
    flex-wrap: wrap;
    gap: var(--wd-gap-6);
  }
  /* lines.rs `Chip`: 24 px, mono 11.5, a line round it. */
  .chip {
    flex: none;
    height: var(--wd-chip);
    padding: 0 var(--w-space-sm);
    border: 1px solid var(--w-line);
    border-radius: var(--wd-chip-radius);
    display: flex;
    align-items: center;
    gap: var(--wd-gap-6);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-mute);
  }
  /* page.rs `Section`: a 30 px title row, its content 12 px under. */
  .section {
    display: flex;
    flex-direction: column;
    gap: var(--w-space-md);
  }
  .section-head {
    min-height: var(--wd-section-head);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .section-title {
    margin: 0;
    font-size: var(--w-text-body);
    font-weight: var(--w-weight-semibold);
  }
  .count {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  .grow {
    flex: 1;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--w-space-md);
  }
  /* `enter`'s frame: the cell is the grid's, its card as tall as its row. */
  .cell {
    min-width: 0;
  }
  /* rows.rs `ListCard`: a card of rows, a line between two. */
  .list {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--w-line);
    border-radius: var(--w-radius-card);
    background: var(--w-card);
  }
  .list-row {
    min-height: var(--wd-list-row-min);
    padding: var(--wd-list-row-y) var(--w-space-sm) var(--wd-list-row-y) var(--wd-pad-14);
    display: flex;
    align-items: center;
    gap: var(--w-space-md);
  }
  .list-row + .list-row {
    border-top: 1px solid var(--w-line);
  }
  .leading {
    width: var(--wd-mark);
    flex: none;
    display: flex;
    justify-content: center;
  }
  .body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--wd-gap-1);
  }
  .head-line {
    display: flex;
    align-items: baseline;
    gap: var(--w-space-sm);
    overflow: hidden;
    white-space: nowrap;
  }
  .row-title {
    font-weight: var(--w-weight-medium);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .mono {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-13);
    line-height: var(--wd-mono-leading-13);
  }
  .detail {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-faint);
  }
  .tag {
    flex: none;
    padding: var(--wd-tag-y) var(--wd-gap-6);
    border: 1px solid var(--w-line);
    border-radius: var(--w-radius-pill);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
    white-space: nowrap;
  }
  .row-line {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--wd-text-12-5);
    color: var(--w-mute);
  }
  .trailing {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
</style>
