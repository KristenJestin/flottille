<script lang="ts">
  /**
   * A session's page (flottille-window session.rs, `SessionPage::render`): its header (the title,
   * the place, who leads it), the conversation of the agent shown, and under it the composer while
   * the root is shown, or, while a child is read, the bar that says it belongs to the conversation;
   * the rail on the right; the run drawer over the page.
   */
  import type { Focus, SessionPage } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import Conversation from './Conversation.svelte';
  import Icon from './Icon.svelte';
  import Rail from './Rail.svelte';
  import Reply from './Reply.svelte';
  import RunDrawer from './RunDrawer.svelte';

  let { page, focus = null }: { page: SessionPage; focus?: Focus } = $props();

  const root = $derived(page.rail.agents.find((a) => a.parent === null)?.id ?? page.shown);
  const shownName = $derived(page.rail.agents.find((a) => a.id === page.shown)?.name ?? page.shown);
</script>

<div class="page">
  <div class="column">
    <header class="header">
      <span class="title">{page.title}</span>
      <span class="place">
        <Icon name={page.place === null ? 'folder' : 'branch'} size="var(--wd-glyph-12)" />
        <span class="place-name">{page.place ?? strings.main}</span>
      </span>
      {#if page.by}
        <span class="by"
          >{page.by.kind === 'led' ? strings.ledBy(page.by.name) : strings.startedBy(page.by.name)}</span
        >
      {/if}
    </header>
    <div class="conversation">
      <Conversation conversation={page.conversation} agents={page.rail.agents} />
    </div>
    <div class="dock">
      {#if page.shown === root}
        <Reply reply={page.reply} focused={focus === 'reply'} />
      {:else}
        <div class="read-only" data-camera-region="read-only">
          <span class="read-only-said">{strings.readOnly(shownName)}</span>
          <Button kind="quiet" label={strings.backToConversation} target="back-to-root" />
        </div>
      {/if}
    </div>
  </div>
  <div class="rail">
    <Rail rail={page.rail} selected={page.shown} />
  </div>
  {#if page.drawer}
    <RunDrawer drawer={page.drawer} />
  {/if}
</div>

<style>
  .page {
    position: relative;
    width: 100%;
    height: 100%;
    display: flex;
  }
  .column {
    flex: 1;
    min-width: 0;
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  /* `session-header`: 44 px, XL on the left, MD on the right, a line under it. */
  .header {
    flex: none;
    height: var(--wd-session-header);
    padding: 0 var(--w-space-md) 0 var(--w-space-xl);
    display: flex;
    align-items: center;
    gap: var(--w-space-md);
    border-bottom: 1px solid var(--w-line);
  }
  .title {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--wd-text-14);
    font-weight: var(--w-weight-semibold);
  }
  .place {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    color: var(--w-faint);
  }
  .place-name {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    line-height: var(--wd-mono-leading-12);
  }
  .by {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--wd-text-12);
    color: var(--w-faint);
  }
  .conversation {
    flex: 1;
    min-height: 0;
  }
  /* The dock: 780 px at most, centred, XXL on the sides and XL under. */
  .dock {
    flex: none;
    width: 100%;
    max-width: var(--wd-dock-width);
    margin: 0 auto;
    padding: 0 var(--w-space-xxl) var(--w-space-xl);
  }
  /* `read_only`: a dashed line round it, rounded 12. */
  .read-only {
    display: flex;
    align-items: center;
    gap: var(--w-space-md);
    padding: var(--w-space-md) var(--w-space-md) var(--w-space-md) var(--w-space-lg);
    border: 1px dashed var(--w-line2);
    border-radius: var(--w-radius-card);
    font-size: var(--wd-text-13);
    color: var(--w-mute);
  }
  .read-only-said {
    flex: 1;
    min-width: 0;
  }
  .rail {
    flex: none;
    width: var(--wd-rail-width);
    height: 100%;
    background: var(--w-side);
    border-left: 1px solid var(--w-line);
  }
</style>
