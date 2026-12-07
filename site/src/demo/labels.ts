/**
 * The player's own words, by id and locale. A film brings its own (chapter
 * titles, captions) as `FilmTexts`, keyed by the ids its script uses.
 */
import type { Locale } from '@/data/i18n';

export interface FilmTexts {
  /** What the film shows, for the page and for assistive technology. */
  title: string;
  chapters: Record<string, string>;
  captions: Record<string, string>;
}

export const playerLabels = {
  en: {
    play: 'Play',
    pause: 'Pause',
    restart: 'Start again',
    sound: 'Sound',
    chapters: 'Chapters',
    chapter: (index: number, count: number) => `Chapter ${index} of ${count}`,
    page: 'The demo of Flottille’s window, on a page of its own.',
  },
  fr: {
    play: 'Lire',
    pause: 'Pause',
    restart: 'Recommencer',
    sound: 'Son',
    chapters: 'Chapitres',
    chapter: (index: number, count: number) => `Chapitre ${index} sur ${count}`,
    page: 'La démo de la fenêtre de Flottille, sur une page à elle.',
  },
} satisfies Record<Locale, Record<string, unknown>>;

export type PlayerLabels = (typeof playerLabels)[Locale];

/** The words around the film where the home page shows it (`DemoSection.astro`). */
export const homeLabels = {
  en: {
    note: 'Flottille’s window, drawn in the page and played from a script. The projects, agents and conversations are invented.',
  },
  fr: {
    note: 'La fenêtre de Flottille, dessinée dans la page et jouée d’après un script. Les projets, les agents et les conversations sont inventés.',
  },
} satisfies Record<Locale, Record<string, string>>;
