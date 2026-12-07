/**
 * The film's own continuity: what a viewer of Flottille's window would see as a jump, beyond the
 * player's generic rules (`../player/continuity.ts`). Each rule reads the compiled timeline.
 */
import type { Issue, Rule } from '../player/continuity';
import { stateAt } from '../player/timeline';
import type { Timeline } from '../player/types';
import type { AgentState, SessionPage, SpecPage, WindowState } from '../state';
import { TOAST_STAYS } from './scene';

type Film = WindowState;

const each = (timeline: Timeline<Film>, visit: (before: Film, after: Film, t: number) => void) => {
  const { snapshots } = timeline;
  for (let index = 1; index < snapshots.length; index += 1)
    visit(snapshots[index - 1]!.state, snapshots[index]!.state, snapshots[index]!.t);
};

const sessionsOf = (state: Film): Set<string> =>
  new Set(
    state.sidebar.projects.flatMap((project) => project.sessions.map((session) => session.id)),
  );

/** A session of the tree never leaves it: none of the acts ends one. */
export const sessionsStay: Rule<Film> = (timeline) => {
  const issues: Issue[] = [];
  each(timeline, (before, after, t) => {
    const now = sessionsOf(after);
    for (const id of sessionsOf(before))
      if (!now.has(id))
        issues.push({ rule: 'sessions', t, message: `session ${id} left the tree` });
  });
  return issues;
};

const agentsOf = (state: Film) => (state.page.kind === 'session' ? state.page.rail.agents : []);

/**
 * An agent's share of its context only climbs, and a gauge once shown stays; an agent once in the
 * rail stays in its tree (it may end); a completed agent never runs again.
 */
export const agentsClimb: Rule<Film> = (timeline) => {
  const issues: Issue[] = [];
  const seen = new Map<string, { context: number | null; state: AgentState }>();
  each(timeline, (_, after, t) => {
    if (after.page.kind !== 'session') return;
    const now = new Map(agentsOf(after).map((agent) => [agent.id, agent]));
    for (const [id, was] of seen) {
      const agent = now.get(id);
      if (!agent) {
        issues.push({ rule: 'agents', t, message: `agent ${id} left the rail` });
        continue;
      }
      if (was.context !== null && (agent.context === null || agent.context < was.context))
        issues.push({
          rule: 'context',
          t,
          message: `${id}'s context went from ${was.context}% to ${agent.context ?? 'none'}`,
        });
      if (was.state === 'completed' && agent.state !== 'completed')
        issues.push({ rule: 'agents', t, message: `${id} completed, then ${agent.state}` });
    }
    for (const agent of now.values())
      seen.set(agent.id, { context: agent.context, state: agent.state });
  });
  return issues;
};

/** What the root does is said only while its turn runs (`Activity` goes with the turn). */
export const statusWithTurn: Rule<Film> = (timeline) => {
  const issues: Issue[] = [];
  for (const { t, state } of timeline.snapshots) {
    if (state.page.kind !== 'session') continue;
    const { reply } = state.page;
    if (reply.status !== null && !reply.running)
      issues.push({ rule: 'status', t, message: `“${reply.status}” said with no turn running` });
  }
  return issues;
};

/** The tree's selection is the session whose page is open, and nothing on a project's page. */
export const selectionFollowsPage: Rule<Film> = (timeline) =>
  timeline.snapshots.flatMap(({ t, state }) => {
    const want = state.page.kind === 'session' ? state.page.id : null;
    return state.sidebar.selected === want
      ? []
      : [
          {
            rule: 'selection',
            t,
            message: `the tree selects ${state.sidebar.selected}, the page is ${want}`,
          },
        ];
  });

/** The user's choices change only under their pointer: the mode, at a click on its segment. */
export const modeByClick: Rule<Film> = (timeline) => {
  const issues: Issue[] = [];
  const { moves, clicks } = timeline.cursor;
  each(timeline, (before, after, t) => {
    if (before.page.kind !== 'session' || after.page.kind !== 'session') return;
    const mode = after.page.reply.mode;
    if (before.page.reply.mode === mode) return;
    const click = clicks.findLast((c) => c <= t);
    const move = click === undefined ? undefined : moves.findLast((m) => m.start <= click);
    if (click === undefined || t - click > 400 || move?.target !== `mode-${mode}`)
      issues.push({ rule: 'mode', t, message: `the mode became ${mode} without a click on it` });
  });
  return issues;
};

/** Where an act ends must be where the next starts: the state just before and at a chapter's start. */
export const chaptersJoin: Rule<Film> = (timeline) =>
  timeline.chapters.slice(1).flatMap((chapter) => {
    const before = stateAt(timeline, chapter.start - 1e-6);
    const at = stateAt(timeline, chapter.start);
    // A chapter may open on a change; only the page's kind jumping at the cut is flagged.
    return before.page.kind === at.page.kind
      ? []
      : [{ rule: 'join', t: chapter.start, message: `chapter ${chapter.id} cuts to another page` }];
  });

const sessionPage = (state: Film): SessionPage | null =>
  state.page.kind === 'session' ? state.page : null;

/** The bell counts what waits for the user: on a session's page, its requests in the rail. */
export const bellCountsWaiting: Rule<Film> = (timeline) =>
  timeline.snapshots.flatMap(({ t, state }) => {
    const page = sessionPage(state);
    if (!page || state.top.bell === page.rail.waiting.length) return [];
    return [
      {
        rule: 'bell',
        t,
        message: `the bell says ${state.top.bell}, ${page.rail.waiting.length} wait in the rail`,
      },
    ];
  });

/**
 * The root needs the user exactly while a request waits (session.rs `state_of`: only a root can),
 * and so does its session in the tree, the tree's strongest state.
 */
export const needsYouWhileWaiting: Rule<Film> = (timeline) =>
  timeline.snapshots.flatMap(({ t, state }) => {
    const page = sessionPage(state);
    if (!page) return [];
    const waits = page.rail.waiting.length > 0;
    const root = page.rail.agents.find((each) => each.parent === null);
    const row = state.sidebar.projects
      .flatMap((project) => project.sessions)
      .find((each) => each.id === page.id);
    const issues: Issue[] = [];
    if (root && (root.state === 'needs-you') !== waits)
      issues.push({
        rule: 'needs-you',
        t,
        message: `the root is ${root.state} while ${page.rail.waiting.length} request(s) wait`,
      });
    if (row && (row.mark === 'needs-you') !== waits)
      issues.push({
        rule: 'needs-you',
        t,
        message: `the session is marked ${row.mark} while ${page.rail.waiting.length} request(s) wait`,
      });
    return issues;
  });

/**
 * A request answered does not come back: once it left the rail, its card never returns, nor its
 * line undecided; a line decided stays decided.
 */
export const requestsOnce: Rule<Film> = (timeline) => {
  const issues: Issue[] = [];
  const answered = new Set<number>();
  each(timeline, (before, after, t) => {
    const was = sessionPage(before);
    const now = sessionPage(after);
    if (!was || !now) return;
    const waiting = new Set(now.rail.waiting.map((each) => each.number));
    for (const request of was.rail.waiting)
      if (!waiting.has(request.number)) answered.add(request.number);
    for (const item of was.conversation.items)
      if (item.kind === 'approval' && item.decision) answered.add(item.number);
    for (const number of waiting)
      if (answered.has(number))
        issues.push({ rule: 'request', t, message: `request #${number} waits again` });
    for (const item of now.conversation.items)
      if (item.kind === 'approval' && !item.decision && answered.has(item.number))
        issues.push({ rule: 'request', t, message: `request #${item.number} is undecided again` });
  });
  return issues;
};

/**
 * A run listed stays in the rail; once ended it never runs again; the output its drawer shows
 * only grows, and an ended run's never changes.
 */
export const runsEnd: Rule<Film> = (timeline) => {
  const issues: Issue[] = [];
  const seen = new Map<string, boolean>();
  const output = new Map<string, { lines: number; ended: boolean }>();
  each(timeline, (_, after, t) => {
    const page = sessionPage(after);
    if (!page) return;
    const now = new Map(page.rail.runs.map((run) => [run.id, run]));
    for (const [id, ended] of seen) {
      const run = now.get(id);
      if (!run) issues.push({ rule: 'runs', t, message: `run ${id} left the rail` });
      else if (ended && run.ending.kind === 'running')
        issues.push({ rule: 'runs', t, message: `run ${id} ended, then ran again` });
    }
    for (const run of now.values()) seen.set(run.id, run.ending.kind !== 'running');
    const drawer = page.drawer;
    if (!drawer) return;
    const id = drawer.run.id;
    const was = output.get(id);
    const lines = drawer.output.length;
    if (was && lines < was.lines)
      issues.push({
        rule: 'output',
        t,
        message: `run ${id}'s output went from ${was.lines} lines to ${lines}`,
      });
    if (was?.ended && lines !== was.lines)
      issues.push({ rule: 'output', t, message: `run ${id} ended, and its output changed` });
    output.set(id, { lines, ended: drawer.run.ending.kind !== 'running' });
  });
  return issues;
};

/** The last click before `t`, within `within` ms, and what the pointer went for then. */
function clicked(timeline: Timeline<Film>, t: number, within = 400): string | null {
  const { moves, clicks } = timeline.cursor;
  const click = clicks.findLast((c) => c <= t);
  if (click === undefined || t - click > within) return null;
  return moves.findLast((m) => m.start <= click)?.target ?? null;
}

/**
 * What only the user does, under their pointer: a request's line lights its card, Details unfold,
 * Allow or Deny sends an answer (a card leaves only once one was sent); a run's drawer opens from
 * its row or its card and closes from Close; another agent is shown from the rail or the
 * sub-agents card, the root again from “Back to the conversation”; a report unfolds or folds.
 */
export const userActsByClick: Rule<Film> = (timeline) => {
  const issues: Issue[] = [];
  const by = (t: number, what: string, ok: (target: string) => boolean) => {
    const target = clicked(timeline, t);
    if (target === null || !ok(target))
      issues.push({ rule: 'click', t, message: `${what} without a click on it` });
  };
  each(timeline, (before, after, t) => {
    const was = sessionPage(before);
    const now = sessionPage(after);
    if (!was || !now) return;
    const cards = new Map(now.rail.waiting.map((each) => [each.number, each]));
    for (const card of was.rail.waiting) {
      const next = cards.get(card.number);
      const n = card.number;
      if (!next) {
        if (!card.busy)
          issues.push({ rule: 'click', t, message: `request #${n} left with no answer sent` });
        continue;
      }
      if (!card.lit && next.lit) by(t, `request #${n} lit`, (x) => x === `request-line-${n}`);
      if (card.open !== next.open)
        by(t, `request #${n}'s details`, (x) => x === `request-details-${n}`);
      if (!card.busy && next.busy)
        by(t, `an answer to #${n}`, (x) => x === `request-allow-${n}` || x === `request-deny-${n}`);
    }
    const drawer = was.drawer?.run.id ?? null;
    const next = now.drawer?.run.id ?? null;
    if (drawer !== next && now.shown === was.shown) {
      if (next)
        by(t, `the drawer of ${next}`, (x) => x === `run-${next}` || x === `command-${next}`);
      else by(t, 'the drawer closed', (x) => x === 'run-close');
    }
    if (was.shown !== now.shown)
      by(
        t,
        `${now.shown} shown`,
        (x) =>
          x === `rail-agent-${now.shown}` ||
          x === `sub-agent-${now.shown}` ||
          (x === 'back-to-root' &&
            now.rail.agents.some((a) => a.id === now.shown && a.parent === null)),
      );
    if (was.shown !== now.shown) return;
    const reports = new Map(
      was.conversation.items.flatMap((item) =>
        item.kind === 'report' ? [[item.id, item.open]] : [],
      ),
    );
    for (const item of now.conversation.items)
      if (item.kind === 'report' && reports.has(item.id) && reports.get(item.id) !== item.open)
        by(
          t,
          `report ${item.id} ${item.open ? 'opened' : 'folded'}`,
          (x) => x === `report-${item.id}`,
        );
  });
  return issues;
};

const specPage = (state: Film): SpecPage | null => (state.page.kind === 'spec' ? state.page : null);

/**
 * A spec moves under the user's pointer only (docs/extensions.md, "Specs": Draft and Ready are
 * the user's gestures, the development never starts on its own): an answer is sent at a click on
 * Answer, and its question closes only once sent; Ready and Launch development go busy at a click
 * on them; the spec goes Ready, or In progress, only as the daemon answers that gesture; Ready is
 * asked with no question open; a session opens from a spec's page at a click on its row in the
 * tree.
 */
export const developByClick: Rule<Film> = (timeline) => {
  const issues: Issue[] = [];
  const by = (t: number, target: string, what: string) => {
    if (clicked(timeline, t) !== target)
      issues.push({ rule: 'develop', t, message: `${what} without a click on it` });
  };
  each(timeline, (before, after, t) => {
    const was = specPage(before);
    const now = specPage(after);
    if (was && now) {
      const asked = new Map(now.questions.map((each) => [each.id, each]));
      for (const open of was.questions) {
        const next = asked.get(open.id);
        if (next && !open.answering && next.answering)
          by(t, `spec-question-${open.id}-answer`, `an answer to question ${open.id}`);
        if (!next && !open.answering)
          issues.push({ rule: 'develop', t, message: `question ${open.id} closed, unanswered` });
      }
      if (!was.moving && now.moving) {
        by(t, 'spec-ready', 'Ready');
        if (was.questions.length > 0)
          issues.push({ rule: 'develop', t, message: 'Ready asked with a question open' });
      }
      if (was.status === 'draft' && now.status === 'ready' && !was.moving)
        issues.push({ rule: 'develop', t, message: 'Ready with no Ready asked' });
      if (!was.launching && now.launching) by(t, 'spec-develop', 'a launch');
      if (was.status === 'ready' && now.status === 'in_progress' && !was.launching)
        issues.push({ rule: 'develop', t, message: 'In progress with no launch asked' });
    }
    if (was && after.page.kind === 'session') {
      const row = `session-${after.page.id}`;
      if (clicked(timeline, t) !== row)
        issues.push({ rule: 'develop', t, message: `${after.page.id} opened without a click` });
    }
  });
  return issues;
};

/** A success stays its time before it leaves (toast.rs `STAYS`): none goes sooner, none comes back. */
export const toastsStay: Rule<Film> = (timeline) => {
  const issues: Issue[] = [];
  const came = new Map<number, number>();
  const left = new Set<number>();
  for (const { t, state } of timeline.snapshots) {
    const now = new Map((state.toasts ?? []).map((toast) => [toast.id, toast]));
    for (const [id, at] of came) {
      if (now.has(id)) continue;
      // Half a millisecond of slack: the director sums float durations (a typing run's
      // keys), and 3999.99999 ms is four seconds on any screen.
      if (t - at < TOAST_STAYS - 0.5)
        issues.push({ rule: 'toast', t, message: `toast ${id} left after ${t - at} ms` });
      came.delete(id);
      left.add(id);
    }
    for (const [id] of now) {
      if (left.has(id)) issues.push({ rule: 'toast', t, message: `toast ${id} came back` });
      else if (!came.has(id)) came.set(id, t);
    }
  }
  return issues;
};

export const filmRules: readonly Rule<Film>[] = [
  sessionsStay,
  agentsClimb,
  statusWithTurn,
  selectionFollowsPage,
  modeByClick,
  chaptersJoin,
  bellCountsWaiting,
  needsYouWhileWaiting,
  requestsOnce,
  runsEnd,
  userActsByClick,
  developByClick,
  toastsStay,
];
