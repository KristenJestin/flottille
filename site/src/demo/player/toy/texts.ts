/** The toy's words, by id and locale. */
import type { Locale } from '@/data/i18n';
import type { FilmTexts } from '../../labels';

export const toyTexts: Record<Locale, FilmTexts> = {
  en: {
    title: 'The demo player',
    chapters: {
      boxes: 'Boxes',
      typing: 'Typing',
      zoom: 'Zoom',
    },
    captions: {
      'boxes.intro': 'Two workers join the lead, one after the other.',
      'boxes.pick': 'The pointer goes for a target the window names, wherever it is drawn.',
      'typing.field':
        'A seeded hand types: uneven keys, a pause after each word, a slip taken back.',
      'zoom.sent': 'The camera pushes in on a region, and never shows past the window’s edge.',
      'zoom.back': 'Then back to the whole window.',
    },
  },
  fr: {
    title: 'Le lecteur de la démo',
    chapters: {
      boxes: 'Boîtes',
      typing: 'Frappe',
      zoom: 'Zoom',
    },
    captions: {
      'boxes.intro': 'Deux workers rejoignent le lead, l’un après l’autre.',
      'boxes.pick': 'Le pointeur va vers une cible que la fenêtre nomme, où qu’elle soit dessinée.',
      'typing.field':
        'Une main seedée tape : des touches inégales, une pause après chaque mot, une faute reprise.',
      'zoom.sent':
        'La caméra s’approche d’une région, sans jamais montrer au-delà du bord de la fenêtre.',
      'zoom.back': 'Puis revient à la fenêtre entière.',
    },
  },
};
