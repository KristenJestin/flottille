<!--
  @component
  The film of Flottille's window, as one island: its acts compiled once when the module loads (on
  the server for the static HTML, again in the browser), the player around the window, its words
  in the page's locale. Its first instant is ledgerline's page, still: what the static HTML and
  reduced motion show. Its keyboard is heard once the reader turns the sound on, not before.
-->
<script module lang="ts">
  import { filmTimeline } from './acts';

  const timeline = filmTimeline();
</script>

<script lang="ts">
  import type { Locale } from '@/data/i18n';
  import { filmTexts } from './captions';
  import FilmWindow from './FilmWindow.svelte';
  import { playerLabels } from './labels';
  import Player from './player/Player.svelte';
  import { filmSound } from './player/sound';

  let { locale }: { locale: Locale } = $props();

  // Makes nothing yet: the context and the sprite wait for the sound button.
  const sound = filmSound(timeline);
  $effect(() => () => sound.close());
</script>

<Player
  {timeline}
  texts={filmTexts[locale]}
  labels={playerLabels[locale]}
  onsound={sound.play}
  onmute={(muted) => (muted ? sound.disable() : sound.enable())}
>
  {#snippet scene(clock)}
    <FilmWindow {clock} />
  {/snippet}
</Player>
