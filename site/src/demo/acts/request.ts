/**
 * Act 3, Request: the lead runs the web part's tests before it goes on; the judge holds the call
 * for the user; the request waits in the rail and on the bell, the root and the session need the
 * user; the pointer goes to it from the conversation, opens its details and allows it; the card
 * leaves, the call runs, and its result comes back to the lead as the card of a command allowed
 * by you.
 *
 * It starts where `split` ends: the root in a turn after the web worker's report ("Thinking…"),
 * the api worker running, the web worker ended under "1 ended", the report open under the
 * pointer, nothing waiting, the mode Auto.
 *
 * What happens when, from Flottille's sources (crates/flottille-window/src):
 * - session_link.rs `Request::asked`, `call_line`: a `run` of a line is asked as `Run <line>`, its
 *   call the line itself. The rail's Runs lists task runs only (runs.rs `arrange_of`: "a one-off
 *   line is left out"), so the lead's line is seen by its card in the conversation.
 * - conversation.rs: `approval.requested` held by the user adds the request's line where it was
 *   asked; session.rs `SessionPage::card` gives its card the judge's words (`The judge (…) asks
 *   you: …`), the reasons as sentences (waiting.rs `sentences`) and `asked by … · #n`.
 * - session.rs `state_of`: only a root can need the user, and it does while a request of its waits;
 *   the tree's session takes its tree's strongest state. shell.rs: the bell counts what waits.
 * - waiting.rs: a click on the line lights its card a moment (`point_at`, `POINTED` 1600 ms);
 *   Details unfolds the rest; Allow (`Answer::Once`) makes it busy until the daemon answers, then
 *   the card folds away and the section with it. session.rs `render_card`: the line folds away and
 *   its record (`ApprovalCard::record`, `Allowed · <asked> · <asker>`) unfolds in its place.
 * - conversation.rs, the `approval` delivery: once the call was performed, its result comes to the
 *   agent; the line becomes `Block::Answered` (drawn as nothing) and the command's card follows,
 *   `allowed by you`. The delivery starts a turn.
 *
 * Why the lead asks, and not a worker: a worker's request goes to its parent first, which denies
 * or forwards it (design.md §7), a delivery of its own the demo does not draw; the root's own
 * request is the one the capture `request-details` shows (`asked by the conversation`).
 */
import type { Director } from '../player/director';
import type { CommandItem, GroupItem, TextItem, WaitingRequest } from '../state';
import { strings } from '../strings';
import { agents, leadSays, specSession, testRequest, webTests } from '../world';
import {
  agent,
  context,
  type Film,
  row,
  say,
  session,
  status,
  stream,
  treeRow,
  waiting,
} from './scene';

const { number } = testRequest;
const asked = strings.runAsked(testRequest.line);

/** The request's card, as session.rs `SessionPage::card` fills it. */
export const card: WaitingRequest = {
  number,
  asked,
  call: testRequest.line,
  base: testRequest.base,
  judgement: strings.judgeAsks(testRequest.judge, testRequest.judgement),
  why: strings.sentences(testRequest.reasons),
  source: strings.askedBy(strings.theConversation, number),
  open: false,
  busy: false,
};

const text = (id: string, said: string): TextItem => ({
  kind: 'text',
  id,
  author: null,
  text: said,
});

const group = (s: Film, update: (item: GroupItem) => GroupItem) => row(s, 'g2', 'group', update);

const request = (s: Film, update: (request: WaitingRequest) => WaitingRequest) =>
  waiting(s, (requests) => requests.map((each) => (each.number === number ? update(each) : each)));

/** The session's row in the tree: its tree's strongest state, and how many commands it runs. */
const tree = (s: Film, mark: 'needs-you' | 'running', commands: number) =>
  treeRow(s, specSession.id, (each) => ({ ...each, mark, commands }));

export function requestAct(d: Director<Film>): void {
  d.chapter('request').caption('request.check');

  // The report read, the pointer folds it.
  d.wait(300).cursor('report-r1', { click: true, duration: 400 });
  d.set((s) => row(s, 'r1', 'report', (each) => ({ ...each, open: false }))).wait(500);

  // The lead says what it does next, then runs the web tests: a line of its own.
  d.set((s) => status(s, strings.activityWriting)).wait(200);
  stream(d, text('t2', leadSays.check));
  d.set((s) => context(s, agents.root, 18)).wait(500);
  d.set((s) =>
    say(status(s, strings.activityRunning('run')), {
      kind: 'group',
      id: 'g2',
      steps: 1,
      kinds: ['run'],
      failed: 0,
      running: `running ${testRequest.line}`,
      time: null,
    }),
  ).wait(500);

  // The judge holds it for the user: the call returns at once, its line and its card come, the
  // bell counts it, the root and its session need the user.
  d.caption('request.held').sound('request');
  d.set((s) => {
    const held = say(
      group(s, (each) => ({ ...each, running: null, time: strings.seconds(500) })),
      {
        kind: 'approval',
        id: 'a1',
        number,
        asked,
        base: card.base,
        decision: null,
        asker: strings.theConversation,
      },
    );
    const carded = waiting(held, (requests) => [...requests, card]);
    return tree(
      agent(carded, agents.root, (each) => ({ ...each, state: 'needs-you' })),
      'needs-you',
      0,
    );
  }).wait(500);

  // It says so, and its turn ends: what needs the user stays.
  d.set((s) => status(s, strings.activityWriting)).wait(200);
  stream(d, text('t3', leadSays.asked));
  d.set((s) => context(status(s, null), agents.root, 19)).wait(600);

  // From the line to its card: the rail lights it a moment.
  d.cursor(`request-line-${number}`, { click: true, duration: 800 });
  d.set((s) => request(s, (each) => ({ ...each, lit: true })));
  d.camera(`request-${number}`, { zoom: 1.9, duration: 900 }).wait(1600);
  d.set((s) => request(s, (each) => ({ ...each, lit: false }))).wait(200);

  // Details: the judge's words, why it was held, who asked.
  d.caption('request.details');
  d.cursor(`request-details-${number}`, { click: true, duration: 700 });
  d.set((s) => request(s, (each) => ({ ...each, open: true }))).wait(2800);

  // Allow, once: busy until the daemon answers, then the card leaves and the line says it.
  d.caption('request.allow');
  d.cursor(`request-allow-${number}`, { click: true, duration: 700 });
  d.set((s) => request(s, (each) => ({ ...each, busy: true })));
  d.camera(null, { duration: 900 }).wait(300);
  d.set((s) => {
    const answered = waiting(s, (requests) => requests.filter((each) => each.number !== number));
    const recorded = row(answered, 'a1', 'approval', (each) => ({
      ...each,
      decision: 'Allowed',
    }));
    // Nothing needs the user now; the turn ended, the api worker runs: the session runs. The
    // allowed call runs: a command in the tree.
    return tree(
      agent(recorded, agents.root, (each) => ({ ...each, state: 'idle' })),
      'running',
      1,
    );
  }).wait(webTests.ms - 300);

  // Its result comes back to the lead: the line gives way to the command's card, a new turn.
  d.caption('request.allowed');
  d.set((s) => {
    const result: CommandItem = {
      kind: 'command',
      id: 'c1',
      run: webTests.id,
      line: webTests.line,
      ending: { kind: 'exited', code: 0 },
      time: strings.seconds(webTests.ms),
      allowedBy: 'you',
    };
    const answered = session(s, (page) => ({
      ...page,
      conversation: { items: page.conversation.items.filter((each) => each.id !== 'a1') },
    }));
    return tree(
      agent(status(say(answered, result), strings.activityThinking), agents.root, (each) => ({
        ...each,
        state: 'running',
      })),
      'running',
      0,
    );
  });
  d.cursor(`command-${webTests.id}`, { duration: 900 });
  d.set((s) => context(s, agents.root, 21)).wait(1200);
}
