<script lang="ts">
  /**
   * The last cell of the places' grid (flottille-window project.rs, `NewWorkspace::render`): a
   * dashed card, "+ New workspace", "a branch of its own in every repository", which opens the
   * form (`NewWorkspaceModal`, drawn over the whole window). Under the pointer it takes the
   * hover's colour and a stronger line (`hoverable`).
   */
  import { strings } from '../strings';
  import Icon from './Icon.svelte';
</script>

<div class="card hoverable" data-cursor-target="new-workspace-card">
  <Icon name="plus" size="var(--wd-glyph-16)" class="faint" />
  <span class="name">{strings.newWorkspaceCard}</span>
  <span>{strings.newWorkspaceCardLine}</span>
</div>

<style>
  .card {
    min-height: var(--wd-new-workspace-min);
    height: 100%;
    padding: var(--w-space-xl);
    border: 1px dashed var(--w-line2);
    border-radius: var(--w-radius-card);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    font-size: var(--wd-text-13);
    color: var(--w-mute);
  }
  .card :global(.faint) {
    color: var(--w-faint);
  }
  .card:global([data-hover]) {
    border-color: var(--w-focus-line);
  }
  .name {
    margin-top: var(--wd-gap-6);
    color: var(--w-text);
    font-weight: var(--w-weight-medium);
  }
</style>
