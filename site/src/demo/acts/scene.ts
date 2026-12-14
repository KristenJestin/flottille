/**
 * What the film's acts share: the state it opens on and small updaters that copy only the branch
 * they change (the director freezes every state, and a region whose object did not change is not
 * drawn again).
 *
 * Every name comes from the world (`../world.ts`), every word of the window from `../strings.ts`.
 * The film's window follows the page's theme: `light` leaves the page's palette to it, which is
 * the dark one on a dark page (`Window.svelte`).
 */
import type { Director } from '../player/director';
import { field } from '../player/types';
import type {
  ConversationItem,
  RailAgent,
  SessionPage,
  SpecPage,
  SpecQuestion,
  TextItem,
  Toast,
  TreeSession,
  WindowState,
} from '../state';
import { strings } from '../strings';
import {
  agentNames,
  agents,
  invoiceSpec,
  ledgerline,
  sessionLead,
  specDraft,
  specSession,
  tidepool,
  treeSessions,
} from '../world';

export type Film = WindowState;

/* ---------------------------------------------------------------- updaters */

/** A spec's page's next state, when it is the page shown. */
export function spec(s: Film, update: (page: SpecPage) => SpecPage): Film {
  return s.page.kind === 'spec' ? { ...s, page: update(s.page) } : s;
}

/**
 * How long a success stays on screen, the pointer not on it (flottille-ui toast.rs `STAYS`, four
 * seconds); a failure stays until it is dismissed.
 */
export const TOAST_STAYS = 4_000;

/** Says a result at the window's bottom right, the newest last (toast.rs `ToastStack::push`). */
export const toast = (s: Film, said: Toast): Film => ({
  ...s,
  toasts: [...(s.toasts ?? []), said],
});

/** A toast leaves (the stack stays, empty, until a state of its own drops it). */
export const dismiss = (s: Film, id: number): Film => ({
  ...s,
  toasts: (s.toasts ?? []).filter((each) => each.id !== id),
});

/** A question of the spec's page, by its number. */
export const question = (
  s: Film,
  id: number,
  update: (question: SpecQuestion) => SpecQuestion,
): Film =>
  spec(s, (page) => ({
    ...page,
    questions: page.questions.map((each) => (each.id === id ? update(each) : each)),
  }));

/** "Or in your own words" of the spec's first open question: the answer the user types. */
export const answerField = field<Film>(
  'spec-answer',
  (s) => (s.page.kind === 'spec' ? (s.page.questions[0]?.answer ?? '') : ''),
  (s, value) =>
    spec(s, (page) => ({
      ...page,
      questions: page.questions.map((each, i) => (i === 0 ? { ...each, answer: value } : each)),
    })),
);

/** The session page's next state, when it is the page shown. */
export function session(s: Film, update: (page: SessionPage) => SessionPage): Film {
  return s.page.kind === 'session' ? { ...s, page: update(s.page) } : s;
}

/** An agent of the rail, by id. */
export function agent(s: Film, id: string, update: (agent: RailAgent) => RailAgent): Film {
  return session(s, (page) => ({
    ...page,
    rail: {
      ...page.rail,
      agents: page.rail.agents.map((each) => (each.id === id ? update(each) : each)),
    },
  }));
}

/** Its share of the context, at least what it was: a context never empties itself here. */
export const context = (s: Film, id: string, share: number): Film =>
  agent(s, id, (each) => ({ ...each, context: Math.max(each.context ?? 0, share) }));

/** Appends a row to the conversation shown. */
export const say = (s: Film, item: ConversationItem): Film =>
  session(s, (page) => ({
    ...page,
    conversation: { items: [...page.conversation.items, item] },
  }));

/** A row of the conversation, by id. */
export function row<K extends ConversationItem['kind']>(
  s: Film,
  id: string,
  kind: K,
  update: (item: Extract<ConversationItem, { kind: K }>) => Extract<ConversationItem, { kind: K }>,
): Film {
  return session(s, (page) => ({
    ...page,
    conversation: {
      items: page.conversation.items.map((each) =>
        each.id === id && each.kind === kind
          ? update(each as Extract<ConversationItem, { kind: K }>)
          : each,
      ),
    },
  }));
}

/** The words of a reply as they stream: a few words at a time. */
export function stream(d: Director<Film>, item: TextItem, every = 110, words = 3): void {
  const pieces = item.text.split(/(?<=\s)/);
  d.set((s) => say(s, { ...item, text: pieces.slice(0, words).join('') }));
  for (let at = words * 2; at < pieces.length + words; at += words) {
    const text = pieces.slice(0, Math.min(at, pieces.length)).join('');
    d.wait(every).set((s) => row(s, item.id, 'text', (each) => ({ ...each, text })));
  }
}

/** The rail's runs. */
export const runs = (
  s: Film,
  update: (runs: SessionPage['rail']['runs']) => SessionPage['rail']['runs'],
) => session(s, (page) => ({ ...page, rail: { ...page.rail, runs: update(page.rail.runs) } }));

/** The requests waiting in the rail; the bell counts them (shell.rs `TopBar`, `Badge::count`). */
export const waiting = (
  s: Film,
  update: (requests: SessionPage['rail']['waiting']) => SessionPage['rail']['waiting'],
): Film => {
  const next = session(s, (page) => ({
    ...page,
    rail: { ...page.rail, waiting: update(page.rail.waiting) },
  }));
  const count = next.page.kind === 'session' ? next.page.rail.waiting.length : 0;
  return next.top.bell === count ? next : { ...next, top: { ...next.top, bell: count } };
};

/** A session's row in the left tree, by id, and its project's count of commands running. */
export function treeRow(s: Film, id: string, update: (row: TreeSession) => TreeSession): Film {
  return {
    ...s,
    sidebar: {
      ...s.sidebar,
      projects: s.sidebar.projects.map((project) => {
        if (!project.sessions.some((each) => each.id === id)) return project;
        const sessions = project.sessions.map((each) => (each.id === id ? update(each) : each));
        return {
          ...project,
          sessions,
          commands: sessions.reduce((sum, each) => sum + each.commands, 0),
        };
      }),
    },
  };
}

/** What the root does while its turn runs, in the composer's bar; `null` once it ended. */
export const status = (s: Film, line: string | null): Film =>
  session(s, (page) => ({
    ...page,
    reply: { ...page.reply, status: line, running: line !== null },
  }));

/* ------------------------------------------------------------ the opening */

const { nightly, invoice, vat, tide } = treeSessions;

/**
 * The film's first picture (act 1, `launch.ts`): spec 7's page, a Draft with its last question
 * open; the tree without its development, nothing selected (a spec's page is no session's).
 */
export const drafting: Film = {
  theme: 'light',
  top: { bell: 0 },
  sidebar: {
    selected: null,
    projects: [
      { name: ledgerline.name, open: true, commands: 0, sessions: [nightly, vat] },
      { name: tidepool.name, open: true, commands: 0, sessions: [tide] },
    ],
  },
  page: specDraft,
  focus: null,
};

/** The session Specs started, as the tree lists it: the latest active, running. */
export const developmentRow: TreeSession = {
  ...invoice,
  id: specSession.id,
  title: strings.developTitle(invoiceSpec.id, invoiceSpec.title),
  place: specSession.place,
  mark: 'running',
};

/** The root as the rail first lists it: what it runs on, no usage yet. */
export const root: RailAgent = {
  id: agents.root,
  name: strings.theConversation,
  provider: 'claude',
  model: 'sonnet',
  parent: null,
  state: 'running',
  ended: false,
  context: null,
  doing: '',
};

/** A worker as the rail first lists it, just launched. */
export const worker = (id: string, model: string): RailAgent => ({
  id,
  name: agentNames[id] ?? id,
  provider: 'claude',
  model,
  parent: agents.root,
  state: 'running',
  ended: false,
  context: null,
  doing: 'in a turn',
});

/**
 * The development's page as it opens: Specs' first message, the root alone and running, its
 * workspace just made, clean, with its Spec line.
 */
export const opened: SessionPage = {
  kind: 'session',
  id: specSession.id,
  title: developmentRow.title,
  place: specSession.place,
  by: null,
  shown: agents.root,
  conversation: {
    items: [
      {
        kind: 'message',
        id: 'm1',
        from: null,
        text: strings.developmentMessage({
          ...invoiceSpec,
          project: ledgerline.name,
          workspace: specSession.place,
        }),
      },
    ],
  },
  reply: {
    text: '',
    provider: 'claude',
    model: 'sonnet',
    mode: 'ask',
    status: null,
    running: true,
  },
  rail: {
    agents: [root],
    openEnded: [],
    workspace: {
      // The capture's lines, before anything changed: every repository clean.
      repositories: sessionLead.rail.workspace.repositories.map(({ label }) => ({
        label,
        added: 0,
        removed: 0,
        status: `${ledgerline.name}/${specSession.place} · 0 ahead of main · clean`,
      })),
      noForge: sessionLead.rail.workspace.noForge,
      from: sessionLead.rail.workspace.from,
      spec: { number: invoiceSpec.id, title: invoiceSpec.title },
    },
    runs: [],
    waiting: [],
  },
  drawer: null,
};

/**
 * Where act 1 ends and act 2 starts: the development session just opened on ledgerline, the
 * latest active in the tree and selected; tidepool's session runs too; the toast of the launch
 * gone.
 */
export const opening: Film = {
  theme: 'light',
  top: { bell: 0 },
  sidebar: {
    selected: developmentRow.id,
    projects: [
      { name: ledgerline.name, open: true, commands: 0, sessions: [developmentRow, nightly, vat] },
      { name: tidepool.name, open: true, commands: 0, sessions: [tide] },
    ],
  },
  page: opened,
  focus: null,
};
