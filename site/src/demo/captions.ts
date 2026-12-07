/**
 * The film's words, by locale: its title, its chapters' and its captions, by the ids the acts
 * use (`acts/*.ts`), never by the English sentence. The window itself speaks English only, as
 * Flottille does; only what the film says around it is translated.
 */
import type { Locale } from '@/data/i18n';
import type { FilmTexts } from './labels';

export const filmTexts: Record<Locale, FilmTexts> = {
  en: {
    title: 'Flottille’s window, in motion',
    chapters: {
      launch: 'A spec goes into development',
      split: 'The lead splits the work',
      request: 'A request waits for you',
      run: 'A command runs',
      child: 'Reading a worker',
    },
    captions: {
      'launch.question':
        'A spec says what an agent needs to build, without guessing. The one writing it asks what only you can decide.',
      'launch.answer':
        'You answer in a click, or in your own words: the answer becomes a decision of the spec.',
      'launch.ready': 'No question left open: you make it Ready, and no agent writes it any more.',
      'launch.click': 'Launch development: you alone start it, never Flottille on its own.',
      'launch.workspace':
        'A workspace of its own, spec-7, and a session in it: the spec is In progress.',
      'launch.session': 'The session opens on its first message: the spec, as you made it Ready.',
      'split.thinking': 'The lead reads the spec, and thinks.',
      'split.plan': 'It writes its plan: one part for each repository that changes.',
      'split.launch': 'It hands each part to a worker, a sub-agent of its own.',
      'split.context':
        'The rail holds the tree of agents, each with the share of its context it used.',
      'split.mode':
        'The mode is the session’s: Ask brings you every call to judge, Auto has a judge allow it or ask you.',
      'split.report': 'The web worker reports to the lead and ends, gathered under “1 ended”.',
      'request.check': 'Before it goes on, the lead runs the web part’s tests.',
      'request.held':
        'The judge does not allow this call alone: it waits for you, in the rail and on the bell.',
      'request.details': 'Details say why: the judge’s words, why it was held, who asked.',
      'request.allow': 'Allow lets it run, once: the card leaves, and the bell’s count with it.',
      'request.allowed': 'Its result comes back to the lead, in a card that says you allowed it.',
      'run.task': 'The api worker runs the project’s task “test”: the rail lists it while it runs.',
      'run.drawer': 'Its drawer follows the output as it is written.',
      'run.done': 'It ends: exit 0, and how long it took.',
      'child.open': 'Every agent of the tree can be read: here, the api worker’s conversation.',
      'child.read-only': 'Read only: the conversation is the one that takes your messages.',
      'child.back': 'Back to the conversation.',
    },
  },
  fr: {
    title: 'La fenêtre de Flottille, en mouvement',
    chapters: {
      launch: 'Une spec part en développement',
      split: 'Le lead découpe le travail',
      request: 'Une demande vous attend',
      run: 'Une commande tourne',
      child: 'Lire un worker',
    },
    captions: {
      'launch.question':
        'Une spec dit ce qu’un agent doit construire, sans rien deviner. Celui qui l’écrit demande ce que vous seul pouvez décider.',
      'launch.answer':
        'Vous répondez d’un clic, ou avec vos mots : la réponse devient une décision de la spec.',
      'launch.ready':
        'Plus aucune question ouverte : vous la rendez Ready, et plus aucun agent ne l’écrit.',
      'launch.click':
        'Launch development : c’est vous qui la lancez, jamais Flottille de lui-même.',
      'launch.workspace':
        'Un workspace à elle, spec-7, et une session dedans : la spec passe In progress.',
      'launch.session':
        'La session s’ouvre sur son premier message : la spec, telle que vous l’avez rendue Ready.',
      'split.thinking': 'Le lead lit la spec, et réfléchit.',
      'split.plan': 'Il écrit son plan : une part pour chaque dépôt qui change.',
      'split.launch': 'Il confie chaque part à un worker, un sous-agent à lui.',
      'split.context':
        'Le rail porte l’arbre des agents, chacun avec la part de son contexte qu’il a utilisée.',
      'split.mode':
        'Le mode est celui de la session : Ask vous soumet chaque appel à juger, Auto le fait juger, et vous demande au besoin.',
      'split.report': 'Le worker web rend son rapport au lead et termine, rangé sous « 1 ended ».',
      'request.check': 'Avant d’aller plus loin, le lead lance les tests de la partie web.',
      'request.held':
        'Le juge n’autorise pas cet appel seul : il vous attend, dans le rail et sur la cloche.',
      'request.details':
        'Details dit pourquoi : les mots du juge, la raison de l’attente, qui a demandé.',
      'request.allow':
        'Allow le laisse passer, une fois : la carte s’en va, et le compte de la cloche avec elle.',
      'request.allowed':
        'Son résultat revient au lead, dans une carte qui dit que vous avez autorisé l’appel.',
      'run.task':
        'Le worker api lance la tâche « test » du projet : le rail la montre tant qu’elle tourne.',
      'run.drawer': 'Son tiroir suit la sortie à mesure qu’elle s’écrit.',
      'run.done': 'Elle se termine : exit 0, et le temps qu’elle a pris.',
      'child.open': 'Chaque agent de l’arbre se lit : ici, la conversation du worker api.',
      'child.read-only': 'En lecture seule : c’est la conversation qui prend vos messages.',
      'child.back': 'Retour à la conversation.',
    },
  },
};
