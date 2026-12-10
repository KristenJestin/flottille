<!--
  Flottille's mark in the top bar (flottille-window shell.rs, `TopBar::render`): a 20 px tile of
  the primary, rounded 5, holding the mark in the ink on the primary at 12 px.

  The drawing is the brand's (assets/brand/mark.svg): two filled sails over one curved hull, in its
  58-unit box. The window's own `logo` (shell.rs) draws the same two sails and hull as strokes in a
  16-unit box (stroke 1.7); the brand's README says the SVGs are the one source of the drawing.
-->
<span class="tile" aria-hidden="true">
  <svg viewBox="3 1.5 58 58" class="mark">
    <path d="M19 8L19 38L37 38Z" fill="currentColor" stroke="currentColor" stroke-width="4" stroke-linejoin="round" />
    <path d="M44 19L44 38L57 38Z" fill="currentColor" stroke="currentColor" stroke-width="4" stroke-linejoin="round" />
    <path d="M7 46C20 53.5 44 53.5 57 46" fill="none" stroke="currentColor" stroke-width="6.4" stroke-linecap="round" />
  </svg>
</span>

<style>
  .tile {
    flex: none;
    width: var(--wd-logo-tile);
    height: var(--wd-logo-tile);
    border-radius: var(--w-radius-pill);
    background: var(--w-acc);
    color: var(--w-on-acc);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .mark {
    width: var(--wd-logo-mark);
    height: var(--wd-logo-mark);
  }
</style>
