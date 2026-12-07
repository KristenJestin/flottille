<script lang="ts">
  /**
   * The top bar (flottille-window shell.rs, `TopBar::render`): the mark and the name in mono
   * capitals, then on the right search, Services, Settings and the bell with the count of what
   * waits for the user.
   */
  import type { TopBar } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import Icon from './Icon.svelte';
  import Logo from './Logo.svelte';

  let { top }: { top: TopBar } = $props();
</script>

<header class="top" data-camera-region="top">
  <div class="brand">
    <Logo />
    <span class="name">{strings.brand}</span>
  </div>
  <div class="grow"></div>
  <button type="button" class="search" aria-label={strings.search} data-cursor-target="search">
    <Icon name="search" size="var(--wd-glyph-13)" />
    <span>{strings.search}</span>
    <span class="keys">{strings.searchKeys}</span>
  </button>
  <Button kind="icon" icon="service" tooltip={strings.services} />
  <Button kind="icon" icon="settings" tooltip={strings.settings} />
  <Button kind="icon" icon="bell" tooltip={strings.bell} badge={top.bell} target="bell" />
</header>

<style>
  .top {
    flex: none;
    height: var(--wd-top-height);
    width: 100%;
    padding: 0 var(--w-space-md);
    display: flex;
    align-items: center;
    gap: var(--w-space-md);
    background: var(--w-rail);
    border-bottom: 1px solid var(--w-line);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    padding: 0 var(--w-space-sm);
  }
  .name {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    line-height: var(--wd-mono-leading-12);
    font-weight: var(--w-weight-medium);
  }
  .grow {
    flex: 1;
  }
  .search {
    height: var(--wd-search-height);
    padding: 0 var(--w-space-md);
    border: 0;
    border-radius: var(--w-radius-button);
    background: transparent;
    color: var(--w-faint);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    font: inherit;
    font-size: var(--wd-text-12-5);
    line-height: var(--wd-leading);
  }
  .keys {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
  }
</style>
