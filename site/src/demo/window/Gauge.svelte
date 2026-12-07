<script lang="ts">
  /**
   * An agent's share of its context in the rail (flottille-window session.rs, the gauge of
   * `SessionRail::render`): the percentage, then a thin bar filled to it, on one line. The whole
   * gauge fades in when the first usage arrives, its bar unfolding sideways with its gap; then the
   * fill follows each change over the panel's time (`self.gauges`: `motion.animate(fill, PANEL)`),
   * while the words say the new share at once.
   */
  import { cubicOut } from 'svelte/easing';
  import { Tween } from 'svelte/motion';
  import { strings } from '../strings';
  import { crossfade, useFilm, widen } from './motion';

  let { context }: { context: number } = $props();

  const film = useFilm();
  const fill = Tween.of(() => Math.min(Math.max(context, 0), 100), {
    duration: () => film.ms('panel'),
    easing: cubicOut,
  });
</script>

<span
  class="gauge"
  aria-label={strings.contextLabel(Math.min(context, 100))}
  in:crossfade={{ film, over: 'panel' }}
>
  {strings.context(Math.min(context, 100))}
  <span class="bar" in:widen={{ film }}><span class="fill" style:width={`${fill.current}%`}></span></span>
</span>

<style>
  .gauge {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-10-5);
    line-height: var(--wd-mono-leading-10-5);
    color: var(--w-faint);
  }
  .bar {
    margin-left: var(--w-space-xs);
    width: var(--wd-rail-bar);
    height: var(--wd-rail-bar-height);
    flex: none;
    overflow: hidden;
    border-radius: var(--wd-rail-bar-radius);
    background: var(--w-line2);
  }
  .fill {
    display: block;
    height: 100%;
    border-radius: var(--wd-rail-bar-radius);
    background: var(--w-mute);
  }
</style>
