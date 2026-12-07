/**
 * Act 4, Run and Child: the lead's turn ends on the web tests passed; the api worker runs the
 * project's task `test`, which the rail's Runs lists while it runs; the pointer opens its drawer,
 * whose output follows the end as vitest writes it; it ends, exit 0, and the drawer closes. Then
 * the pointer opens the api worker from the rail: its conversation, read only, the bar that says
 * it belongs to the conversation; and back to the conversation, where the film loops from.
 *
 * It starts where `request` ends: the root in the turn its request's result started
 * ("Thinking…"), the command's card `allowed by you` last in its conversation, nothing waiting.
 *
 * What happens when, from Flottille's sources (crates/flottille-window/src):
 * - runs.rs: the rail's Runs holds every task run of the session's tree, running ones first, the
 *   last ended ones in sight (`arrange_of`); a row says the line, then `task <name> · <agent>` and
 *   its time (`who`, the conversation left unnamed), and its output's last line; the section
 *   unfolds with its first run (`presence`). A row opens its drawer (`CommandPanel`): the line and
 *   `Task <name> · running for …`, then `… · exit 0 after …`; its facts; its output.
 * - flottille-ui drawer.rs `Drawer::detail`: 520 px over the page, sliding in from a little to the
 *   right as it fades, PANEL; Close (Esc) closes it the same way.
 * - tree.rs: a session and its project carry a terminal icon while a command of theirs runs.
 * - session.rs `SessionPage::show`: a rail row shows that agent's conversation and closes the
 *   drawer; a child's is read only (`read_only_text`), with "Back to the conversation"
 *   (`back-to-root`); the rail's selection follows.
 *
 * The run's output, its times and the worker's words are the world's (`../world.ts`).
 */
import type { Director } from '../player/director';
import type { CommandItem, Conversation, OutputLine, RailRun, SessionPage } from '../state';
import { strings } from '../strings';
import {
  agents,
  apiTaskOutput,
  apiTaskOutputAt,
  apiTaskRun,
  apiWorker,
  leadSays,
  specSession,
} from '../world';
import { agent, context, type Film, runs, session, status, stream, treeRow } from './scene';

/** How often the run's time and output are read again, in ms. */
const TICK = 200;

const said = (line: OutputLine) => line.map((piece) => piece.text).join('');

/** The output written `ms` after the run started. */
const outputAt = (ms: number) => apiTaskOutput.filter((_, i) => (apiTaskOutputAt[i] ?? 0) <= ms);

/** The last line it wrote, as the rail's row says it. */
const lastOf = (lines: readonly OutputLine[]) =>
  lines
    .map(said)
    .filter((each) => each.trim() !== '')
    .at(-1)
    ?.trim() ?? '';

const ended = { kind: 'exited', code: 0 } as const;

/** The run as the rail lists it, `ms` after it started. */
function railRun(ms: number, by: string | null): RailRun {
  const done = ms >= apiTaskRun.ms;
  return {
    id: apiTaskRun.id,
    line: apiTaskRun.line,
    task: apiTaskRun.task,
    by,
    ending: done ? ended : { kind: 'running' },
    time: strings.seconds(Math.min(ms, apiTaskRun.ms)),
    last: lastOf(outputAt(ms)),
  };
}

/** The run's row now, its drawer too when open: `ms` after it started, `ago` since its end. */
function runAt(s: Film, ms: number, open: boolean, ago = 0): Film {
  const shown = railRun(ms, apiTaskRun.by);
  const listed = runs(s, (list) =>
    list.some((each) => each.id === shown.id)
      ? list.map((each) => (each.id === shown.id ? shown : each))
      : [shown, ...list],
  );
  if (!open) return listed;
  const done = shown.ending.kind !== 'running';
  return session(listed, (page) => ({
    ...page,
    drawer: {
      run: { ...shown, by: apiTaskRun.by },
      where: specSession.place,
      ago: strings.seconds(done ? ago : ms),
      output: outputAt(ms),
    },
  }));
}

const commands = (s: Film, n: number) =>
  treeRow(s, specSession.id, (each) => ({ ...each, commands: n }));

export function runAct(d: Director<Film>): void {
  d.chapter('run');

  // The lead's turn ends on the tests passed.
  d.set((s) => status(s, strings.activityWriting)).wait(200);
  stream(d, { kind: 'text', id: 't4', author: null, text: leadSays.passed });
  d.set((s) =>
    agent(context(status(s, null), agents.root, 22), agents.root, (each) => ({
      ...each,
      state: 'idle',
    })),
  ).wait(700);

  // The api worker runs the task `test`: the rail's Runs unfolds with it.
  d.caption('run.task');
  d.set((s) => commands(context(runAt(s, 0, false), agents.api, 10), 1));
  d.camera('runs', { zoom: 1.8, duration: 900 });
  let open = false;
  for (let ms = TICK; ms <= apiTaskRun.ms; ms += TICK) {
    d.wait(TICK);
    if (ms === 1_400) d.cursor(`run-${apiTaskRun.id}`, { click: true, duration: 800, wait: false });
    if (ms === 2_400) {
      open = true;
      d.caption('run.drawer').camera('drawer-output', { zoom: 1.6, duration: 900 });
    }
    if (ms === 4_000) d.set((s) => context(s, agents.api, 12));
    const opened = open;
    d.set((s) => runAt(s, ms, opened));
  }

  // It ends: exit 0 and its time, in the row and the drawer; the terminal icon goes.
  d.caption('run.done').set((s) => commands(s, 0));
  for (let ago = 500; ago <= 1_500; ago += 500)
    d.wait(500).set((s) => runAt(s, apiTaskRun.ms, true, ago));
  d.cursor('run-close', { click: true, duration: 800 });
  d.set((s) => session(s, (page) => ({ ...page, drawer: null })));
  d.camera(null, { duration: 900 }).wait(700);

  // The worker, read: its conversation, what it says now, and back to the conversation.
  d.chapter('child').caption('child.open');
  d.cursor(`rail-agent-${agents.api}`, { click: true, duration: 900 });
  const kept: Conversation = (d.state.page as SessionPage).conversation;
  const card: CommandItem = {
    kind: 'command',
    id: 'cc1',
    run: apiTaskRun.id,
    line: apiTaskRun.line,
    ending: ended,
    time: strings.seconds(apiTaskRun.ms),
    allowedBy: null,
  };
  d.set((s) =>
    session(s, (page) => ({
      ...page,
      shown: agents.api,
      conversation: { items: [...apiWorker.before, card] },
      drawer: null,
      // The runs of the agent shown say no one's name (world.ts, the capture `child-read-only`).
      rail: {
        ...page.rail,
        runs: page.rail.runs.map((each) =>
          each.id === apiTaskRun.id ? { ...each, by: null } : each,
        ),
      },
    })),
  ).wait(400);
  d.camera('read-only', { zoom: 1.5, duration: 1000 }).wait(900);
  stream(d, apiWorker.after, 120);
  d.set((s) => context(s, agents.api, 14)).wait(400);
  d.caption('child.read-only').wait(2600);

  d.caption('child.back');
  d.cursor('back-to-root', { click: true, duration: 800 });
  d.set((s) =>
    session(s, (page) => ({
      ...page,
      shown: agents.root,
      conversation: kept,
      rail: {
        ...page.rail,
        runs: page.rail.runs.map((each) =>
          each.id === apiTaskRun.id ? { ...each, by: apiTaskRun.by } : each,
        ),
      },
    })),
  );
  d.camera(null, { duration: 900 }).wait(1000);
  d.hideCursor().wait(800);
}
