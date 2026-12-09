<!--
  @component
  The film's transport: play or pause, start again, the chapters as one bar
  cut in proportion to their length (each segment fills as it plays, a click
  or the arrow keys go to a chapter), the current chapter's title, and the
  sound, off by default. Any of them marks the film as driven by the reader,
  which is what lets its caption be announced.
-->
<script lang="ts" generics="S">
  import { tick } from 'svelte';
  import type { FilmTexts, PlayerLabels } from '../labels';
  import type { Clock } from './clock.svelte';

  interface Props {
    clock: Clock<S>;
    texts: FilmTexts;
    labels: PlayerLabels;
  }

  let { clock, texts, labels }: Props = $props();

  const chapters = $derived(clock.timeline.chapters);
  const current = $derived(chapters[clock.chapter]);
  const buttons: HTMLButtonElement[] = $state([]);

  const drive = (action: () => void) => () => {
    clock.drive();
    action();
  };

  async function onkeydown(event: KeyboardEvent) {
    const moves: Record<string, number> = {
      ArrowLeft: clock.chapter - 1,
      ArrowRight: clock.chapter + 1,
      Home: 0,
      End: chapters.length - 1,
    };
    const target = moves[event.key];
    if (target === undefined) return;
    event.preventDefault();
    const index = Math.min(Math.max(target, 0), chapters.length - 1);
    clock.drive();
    clock.seekChapter(index);
    await tick();
    buttons[index]?.focus();
  }

  const button =
    'grid size-9 shrink-0 place-items-center rounded-full border border-border text-muted-foreground transition-colors hover:bg-surface-2 hover:text-foreground';
</script>

<!-- Lucide's shapes (play, pause, rotate-ccw, volume-x, volume-2), drawn inline. -->
{#snippet icon(name: 'play' | 'pause' | 'restart' | 'muted' | 'sound')}
  <svg
    viewBox="0 0 24 24"
    class="size-4"
    fill="none"
    stroke="currentColor"
    stroke-width="1.8"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    {#if name === 'play'}
      <polygon points="6 3 20 12 6 21 6 3" />
    {:else if name === 'pause'}
      <rect x="14" y="4" width="4" height="16" rx="1" />
      <rect x="6" y="4" width="4" height="16" rx="1" />
    {:else if name === 'restart'}
      <path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" />
      <path d="M3 3v5h5" />
    {:else}
      <path
        d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"
      />
      {#if name === 'muted'}
        <line x1="22" x2="16" y1="9" y2="15" />
        <line x1="16" x2="22" y1="9" y2="15" />
      {:else}
        <path d="M16 9a5 5 0 0 1 0 6" />
        <path d="M19.364 18.364a9 9 0 0 0 0-12.728" />
      {/if}
    {/if}
  </svg>
{/snippet}

<div class="flex w-full items-center gap-2">
  <button
    type="button"
    class={button}
    aria-label={clock.playing ? labels.pause : labels.play}
    onclick={drive(() => clock.toggle())}
  >
    {@render icon(clock.playing ? 'pause' : 'play')}
  </button>

  <button
    type="button"
    class={button}
    aria-label={labels.restart}
    onclick={drive(() => clock.restart())}
  >
    {@render icon('restart')}
  </button>

  <div class="flex min-w-0 flex-1 flex-col gap-0.5 px-1">
    <!-- The chapters, as long as they last: one stop of the tab key, the arrows move between them. -->
    <ol class="flex w-full gap-1" aria-label={labels.chapters}>
      {#each chapters as chapter, index (chapter.id)}
        <li class="min-w-0 basis-0" style:flex-grow={chapter.end - chapter.start}>
          <button
            bind:this={buttons[index]}
            type="button"
            class="group block w-full cursor-pointer py-2"
            aria-current={index === clock.chapter ? 'step' : undefined}
            aria-label="{texts.chapters[chapter.id] ?? chapter.id}, {labels.chapter(
              index + 1,
              chapters.length,
            )}"
            tabindex={index === clock.chapter ? 0 : -1}
            onclick={drive(() => clock.seekChapter(index))}
            {onkeydown}
          >
            <span
              class="block h-1 overflow-hidden rounded-full bg-border transition-colors group-hover:bg-border-strong"
            >
              <span
                class="block h-full origin-left bg-primary"
                style:transform="scaleX({clock.progress(index)})"
              ></span>
            </span>
          </button>
        </li>
      {/each}
    </ol>
    {#if current}
      <p class="truncate font-mono text-2xs text-faint" aria-hidden="true">
        <span class="tabular-nums">{clock.chapter + 1}/{chapters.length}</span>
        <span class="text-muted-foreground">{texts.chapters[current.id] ?? current.id}</span>
      </p>
    {/if}
  </div>

  <button
    type="button"
    class={[button, !clock.muted && 'border-border-strong text-foreground']}
    aria-label={labels.sound}
    aria-pressed={!clock.muted}
    onclick={drive(() => clock.setMuted(!clock.muted))}
  >
    {@render icon(clock.muted ? 'muted' : 'sound')}
  </button>
</div>
