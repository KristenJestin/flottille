<script lang="ts">
  /**
   * Flottille's window, drawn from one state (`../state.ts`): 1440 × 900, the top bar over the
   * left tree and the main area (flottille-window shell.rs, `Shell::render`): a project's page, a
   * spec's page or a session's; the toasts over everything. Nothing here reads
   * the browser: it renders on the server as it does in the page, and a new state draws again only
   * the regions whose objects changed.
   *
   * The theme: `dark` puts the `.dark` palette on the window; `light` leaves the page's (`:root`),
   * which is the light one unless the page itself is dark.
   */
  import './window.css';
  import type { WindowState } from '../state';
  import NewWorkspaceModal from './NewWorkspaceModal.svelte';
  import ProjectPage from './ProjectPage.svelte';
  import SessionPage from './SessionPage.svelte';
  import SpecPage from './SpecPage.svelte';
  import Toasts from './Toasts.svelte';
  import TopBar from './TopBar.svelte';
  import Tree from './Tree.svelte';

  let { state }: { state: WindowState } = $props();
</script>

<div class={['flottille-window', { dark: state.theme === 'dark' }]} data-theme={state.theme}>
  <TopBar top={state.top} />
  <div class="body">
    <div class="side">
      <Tree sidebar={state.sidebar} />
    </div>
    <main class="main" data-camera-region="main">
      {#if state.page.kind === 'project'}
        <ProjectPage page={state.page} focus={state.focus ?? null} />
      {:else if state.page.kind === 'spec'}
        <SpecPage page={state.page} focus={state.focus ?? null} />
      {:else}
        <SessionPage page={state.page} focus={state.focus ?? null} />
      {/if}
    </main>
  </div>
  {#if state.page.kind === 'project'}
    <NewWorkspaceModal form={state.page.newWorkspace} focused={state.focus === 'workspace-name'} />
  {/if}
  <!-- The shell draws its toasts last, above everything else (toast.rs, `layer::TOAST`). -->
  <Toasts toasts={state.toasts ?? []} />
</div>

<style>
  .flottille-window {
    position: relative;
    contain: layout paint;
    width: var(--wd-window-width);
    height: var(--wd-window-height);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--w-bg);
    color: var(--w-text);
    font-family: var(--wd-font-ui);
    font-size: var(--w-text-body);
    line-height: var(--wd-leading);
    font-variant-numeric: tabular-nums;
    text-align: left;
    -webkit-font-smoothing: antialiased;
  }
  .flottille-window :global(*) {
    box-sizing: border-box;
  }
  .body {
    flex: 1;
    min-height: 0;
    width: 100%;
    position: relative;
    display: flex;
  }
  /* `Shell::render`: the tree in a column of `SIDEBAR`, a line on its right. */
  .side {
    flex: none;
    width: var(--wd-sidebar-width);
    height: 100%;
    border-right: 1px solid var(--w-line);
  }
  .main {
    flex: 1;
    min-width: 0;
    height: 100%;
    position: relative;
  }
</style>
