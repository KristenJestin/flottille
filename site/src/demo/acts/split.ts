/**
 * Act 2, Split: the lead reads the spec, says its plan, and hands each part to a worker; the
 * rail's tree grows and each agent's share of its context climbs; the mode goes from Ask to Auto;
 * the web worker reports and ends.
 *
 * It starts on `opening` (scene.ts): the session "Launch development" started for spec 7, its
 * page open and selected in the tree, Specs' first message alone in the conversation, the root
 * running in Ask with no usage yet, its workspace `spec-7` clean with its Spec line.
 *
 * What happens when, from Flottille's sources (crates/flottille-window/src):
 * - conversation.rs `Activity::line`: "Thinking…", "Writing…", "Running <tool>…" in the
 *   composer's bar while the turn runs, gone with it; session.rs `StatusLine` cross-fades them.
 * - conversation.rs `in_sight`, session.rs `place`: a thought and the calls are folded into one
 *   group line, `N steps · kinds · running <line>` while a call runs, its time once done
 *   (`Summary::of`, `group_line`); the agent's words and the sub-agents card are rows of their own.
 * - session.rs `SessionRail`: a child's row comes with its link; its gauge comes with its first
 *   usage; a child completed is `ended` and gathered under its parent's "N ended" row
 *   (`ended: matches!(…, Completed | Stopped)`, `rail_rows`). A root whose turn ended while its
 *   children work is idle; the tree's strongest state, running, is the session's mark.
 *
 * The lead's words, the workers' names and the report are the world's (`../world.ts`), as the
 * capture of the session shows them; the three lines it runs and the shares of context are the
 * film's.
 */
import type { Director } from '../player/director';
import type { ConversationItem, GroupItem, ReportItem, SubAgentsItem, TextItem } from '../state';
import { strings } from '../strings';
import { agents, sessionLead } from '../world';
import { agent, context, type Film, row, say, session, status, stream, worker } from './scene';

const world = (id: string) => {
  const item = sessionLead.conversation.items.find((each) => each.id === id);
  if (!item) throw new Error(`no ${id} in the world's conversation`);
  return item;
};

const plan = world('t1') as TextItem;
const launched = world('s1') as SubAgentsItem;
const report = world('r1') as ReportItem;

/** What the lead looks at before it splits the work (the film's): three lines, by `run`. */
const looks = ['ls api/src/invoices', 'ls api/src/pdf', 'ls web/src/invoices'] as const;

const group = (s: Film, id: string, update: (item: GroupItem) => GroupItem) =>
  row(s, id, 'group', update);

export function split(d: Director<Film>): void {
  d.chapter('split').caption('split.thinking');

  // The turn starts: thinking, a group of one step.
  d.set((s) => status(s, strings.activityThinking)).wait(500);
  d.set((s) =>
    say(s, {
      kind: 'group',
      id: 'g0',
      steps: 1,
      kinds: ['thought'],
      failed: 0,
      running: null,
      time: null,
    } satisfies ConversationItem),
  ).wait(700);
  d.set((s) => context(s, agents.root, 4)).wait(1000);
  d.set((s) => group(s, 'g0', (each) => ({ ...each, time: strings.seconds(2_100) })));

  // Its plan, written as it comes.
  d.set((s) => status(s, strings.activityWriting)).wait(300);
  d.caption('split.plan');
  stream(d, plan);
  d.set((s) => context(s, agents.root, 7)).wait(600);

  // It looks at the code: three calls of `run`, one group line saying the one running.
  d.set((s) => status(s, strings.activityRunning('run')));
  looks.forEach((line, i) => {
    d.set((s) =>
      i === 0
        ? say(s, {
            kind: 'group',
            id: 'g1',
            steps: 1,
            kinds: ['run'],
            failed: 0,
            running: `running ${line}`,
            time: null,
          })
        : group(s, 'g1', (each) => ({ ...each, steps: i + 1, running: `running ${line}` })),
    ).wait(650);
  });
  d.set((s) => ({
    ...group(s, 'g1', (each) => ({ ...each, running: null, time: strings.seconds(2_300) })),
  }));
  d.set((s) => context(s, agents.root, 9)).wait(300);

  // It launches the two workers: the card lists them, the rail's tree grows.
  d.caption('split.launch')
    .set((s) => status(s, strings.activityThinking))
    .wait(500);
  d.set((s) => {
    const card = { ...launched, agents: [agents.api] } satisfies SubAgentsItem;
    return session(say(s, card), (page) => ({
      ...page,
      rail: { ...page.rail, agents: [...page.rail.agents, worker(agents.api, 'sonnet')] },
    }));
  });
  d.camera('rail', { zoom: 1.7, duration: 900 }).wait(900);
  d.set((s) =>
    session(
      row(s, launched.id, 'sub-agents', (each) => ({ ...each, agents: launched.agents })),
      (page) => ({
        ...page,
        rail: { ...page.rail, agents: [...page.rail.agents, worker(agents.web, 'haiku')] },
      }),
    ),
  ).wait(700);
  d.set((s) => context(s, agents.root, 11)).wait(400);

  // The turn ends; the workers work, and their shares climb.
  d.caption('split.context');
  d.set((s) => agent(status(s, null), agents.root, (each) => ({ ...each, state: 'idle' })));
  const climb: readonly [string, number][] = [
    [agents.api, 2],
    [agents.web, 2],
    [agents.api, 4],
    [agents.web, 5],
    [agents.root, 13],
    [agents.api, 6],
    [agents.web, 7],
    [agents.api, 8],
    [agents.web, 9],
  ];
  for (const [id, share] of climb) d.wait(450).set((s) => context(s, id, share));
  d.wait(400).camera(null, { duration: 900 }).wait(400);

  // The mode: the pointer goes to it and picks Auto.
  d.caption('split.mode').camera('composer', { zoom: 1.6, duration: 900 });
  d.cursor('mode-ask', { duration: 800 }).wait(600);
  d.cursor('mode-auto', { click: true, duration: 500 });
  d.set((s) => session(s, (page) => ({ ...page, reply: { ...page.reply, mode: 'auto' } }))).wait(
    1500,
  );
  d.camera(null, { duration: 900 }).wait(500);

  // The web worker reports and ends: its mark turns to the check, the rail gathers it.
  d.caption('split.report');
  d.set((s) => {
    const ended = agent(s, agents.web, (each) => ({
      ...each,
      state: 'completed',
      ended: true,
      doing: 'ended: it reported',
    }));
    return say(ended, report);
  }).wait(700);
  d.set((s) =>
    agent(status(s, strings.activityThinking), agents.root, (each) => ({
      ...each,
      state: 'running',
    })),
  ).wait(400);
  d.set((s) => context(s, agents.root, 16)).wait(400);
  d.cursor(`report-${report.id}`, { click: true });
  d.set((s) => row(s, report.id, 'report', (each) => ({ ...each, open: true }))).wait(2200);
}
