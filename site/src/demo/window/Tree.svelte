<script lang="ts">
  /**
   * The left tree (flottille-window tree.rs, `Sidebar::render`): "New session", the `PROJECTS`
   * label and its "+", then each project and its live sessions in one flat list on a guide line,
   * the one that moved last on top, each on two lines: its title with one mark on the right (its
   * state when it runs, needs the user or waits, else a dot when something new waits, else how
   * long ago it was active), then the place it works in.
   *
   * A session that comes rises into place at its full size and fades in (listing.rs,
   * `Item::rising`: it can be clicked as it comes), one that leaves folds away; the open one's
   * highlight fades in over the panel's time (interact.rs, `selectable`).
   */
  import type { Sidebar } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import Icon from './Icon.svelte';
  import { rising, unfold, useFilm } from './motion';
  import StateIcon from './StateIcon.svelte';

  let { sidebar }: { sidebar: Sidebar } = $props();

  const film = useFilm();
</script>

<nav class="sidebar" data-camera-region="sidebar">
  <div class="new">
    <Button kind="primary" label={strings.newSession} icon="plus" full target="new-session" />
  </div>
  <div class="tree" data-camera-region="tree">
    <div class="label-row">
      <span class="section-label">{strings.projects}</span>
      <Button kind="icon" icon="plus" tooltip={strings.addProject} />
    </div>
    {#each sidebar.projects as project (project.name)}
      <div class="project">
        <div class="row project-row" data-cursor-target={`project-${project.name}`}>
          <Icon name="chevron" size="var(--wd-glyph-12)" turn={project.open ? 0 : -90} class="faint" />
          <span class="title">{project.name}</span>
          {#if project.commands > 0}
            <span class="run-icon" aria-label={strings.commandsRunning(project.commands)}>
              <Icon name="terminal" size="var(--wd-glyph-12)" />
            </span>
          {/if}
        </div>
        {#if project.open && project.sessions.length > 0}
          <div class="level">
            {#each project.sessions as session (session.id)}
              <div
                class={['row', 'session-row', { selected: sidebar.selected === session.id }]}
                data-cursor-target={`session-${session.id}`}
                in:rising={{ film }}
                out:unfold={{ film }}
              >
                <div class="lines">
                  <div class="title-line">
                    <span class="title">{session.title}</span>
                    <span class="trailing">
                      {#if session.commands > 0}
                        <span class="run-icon" aria-label={strings.commandsRunning(session.commands)}>
                          <Icon name="terminal" size="var(--wd-glyph-12)" />
                        </span>
                      {/if}
                      {#if session.mark}
                        <span class="mark"><StateIcon state={session.mark} /></span>
                      {:else if session.unread}
                        <span class="mark unread"><span class="dot"></span></span>
                      {:else}
                        <span class="meta">{session.ago}</span>
                      {/if}
                    </span>
                  </div>
                  <div class="second">
                    <span
                      class="place-icon"
                      aria-label={session.place === null ? strings.projectFolderIcon : strings.workspaceIcon}
                    >
                      <Icon name={session.place === null ? 'folder' : 'branch'} size="var(--wd-glyph-11)" />
                    </span>
                    <span class="place">{session.place ?? strings.main}</span>
                  </div>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {/each}
  </div>
</nav>

<style>
  .sidebar {
    width: 100%;
    height: 100%;
    background: var(--w-side);
    display: flex;
    flex-direction: column;
  }
  .new {
    flex: none;
    padding: var(--w-space-md) var(--w-space-md) var(--w-space-xs);
  }
  .tree {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    padding: var(--w-space-sm) var(--w-space-sm) var(--w-space-lg);
    display: flex;
    flex-direction: column;
  }
  .label-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-right: var(--w-space-xs);
  }
  /* rows.rs `section_label`: mono 11, medium, faint, upper-case. */
  .section-label {
    padding: var(--wd-section-label-top) var(--w-space-sm) var(--wd-section-label-bottom);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    font-weight: var(--w-weight-medium);
    color: var(--w-faint);
    text-transform: uppercase;
  }
  .project {
    flex: none;
    display: flex;
    flex-direction: column;
  }
  .row {
    width: 100%;
    display: flex;
    align-items: center;
    padding: 0 var(--w-space-sm);
    border-radius: var(--w-radius-row);
  }
  .project-row {
    height: var(--wd-row-project);
    gap: var(--wd-tree-gap-project);
    color: var(--w-text);
    font-size: var(--w-text-body);
    font-weight: var(--w-weight-medium);
  }
  .project-row :global(.faint) {
    color: var(--w-faint);
  }
  /* rows.rs `tree_children`: the level below, indented on a 1 px guide line. */
  .level {
    margin: var(--wd-gap-2) 0 var(--wd-gap-2) var(--wd-tree-indent);
    padding-left: var(--wd-tree-pad);
    border-left: 1px solid var(--w-line);
    display: flex;
    flex-direction: column;
  }
  .session-row {
    height: var(--wd-row-two-lines);
    gap: var(--wd-tree-gap);
    color: var(--w-mute);
    font-size: var(--wd-text-13);
    transition:
      background-color var(--w-motion-panel) var(--w-ease-out-cubic),
      color var(--w-motion-panel) var(--w-ease-out-cubic);
  }
  .session-row.selected {
    background: var(--w-sel);
    color: var(--w-text);
  }
  .lines {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .title-line {
    height: var(--wd-row-title-line);
    display: flex;
    align-items: center;
    gap: var(--wd-tree-gap);
  }
  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .trailing {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .run-icon {
    color: var(--w-run);
    display: flex;
  }
  .mark {
    height: var(--wd-mark);
    display: flex;
    align-items: center;
  }
  .unread {
    width: var(--wd-glyph);
    justify-content: center;
  }
  .dot {
    width: var(--wd-unread);
    height: var(--wd-unread);
    border-radius: 50%;
    background: var(--w-acc);
  }
  /* rows.rs `meta`: mono 11, faint. */
  .meta {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
    white-space: nowrap;
  }
  .second {
    height: var(--wd-row-second-line);
    display: flex;
    align-items: center;
    gap: var(--w-space-xs);
    min-width: 0;
    overflow: hidden;
    font-size: var(--wd-text-11-5);
    color: var(--w-faint);
  }
  .place-icon {
    flex: none;
    display: flex;
  }
  .place {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
</style>
