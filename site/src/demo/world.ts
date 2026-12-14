/**
 * The invented world of the demo, as the screenshots in `public/shots/` show it: two projects,
 * `ledgerline` (three repositories, two workspaces) and `tidepool`, and the session that adds a
 * PDF export to ledgerline's invoices with two sub-agents, and the Ready spec of that work, whose
 * development the film launches. Then one example state per capture, which the preview page
 * draws and the comparison measures against the capture, and the spec's page, which has none.
 *
 * Every name and sentence here is the world's; the window's own words are in `strings.ts`.
 */

import type {
  ConversationItem,
  OutputLine,
  ProjectPage,
  ProjectRun,
  Rail,
  RunDrawer,
  SessionPage,
  SpecPage,
  Sidebar,
  TreeSession,
  WindowState,
} from './state';
import { strings } from './strings';

// ---------------------------------------------------------------------------
// Projects and sessions
// ---------------------------------------------------------------------------

export const ledgerline = {
  name: 'ledgerline',
  folder: '~/code/ledgerline',
  repositories: ['api', 'shared', 'web'],
} as const;

export const tidepool = { name: 'tidepool', folder: '~/code/tidepool' } as const;

/** The session the demo follows: its title is its first message. */
export const invoiceSession = {
  id: 'invoice-pdf',
  title:
    'Add a PDF export to invoices: an endpoint in the api and an Export button on the invoice page. Split it between two workers, one per repository.',
  place: 'invoice-pdf',
} as const;

const nightly: TreeSession = {
  id: 'nightly',
  title: 'Why does the nightly test run take twice as long as last month?',
  place: null,
  mark: null,
  unread: false,
  ago: 'now',
  commands: 0,
};

const invoice: TreeSession = {
  id: invoiceSession.id,
  title: invoiceSession.title,
  place: invoiceSession.place,
  mark: 'needs-you',
  unread: false,
  ago: 'now',
  commands: 0,
};

const vat: TreeSession = {
  id: 'vat-rates',
  title: 'Update the VAT rates table for 2027 and add the reduced rate for books',
  place: 'tax-rates',
  mark: null,
  unread: false,
  ago: 'now',
  commands: 0,
};

const tide: TreeSession = {
  id: 'tide-chart',
  title: 'Make the tide chart fetch retry when the station times out',
  place: null,
  mark: 'running',
  unread: false,
  ago: 'now',
  commands: 0,
};

const sidebar = (selected: string | null): Sidebar => ({
  selected,
  projects: [
    { name: ledgerline.name, open: true, commands: 0, sessions: [nightly, invoice, vat] },
    { name: tidepool.name, open: true, commands: 0, sessions: [tide] },
  ],
});

// ---------------------------------------------------------------------------
// The agents of the session
// ---------------------------------------------------------------------------

/** The root and its two workers, as the rail lists them. */
export const agents = {
  root: 'root',
  api: 'api-pdf',
  web: 'web-export',
} as const;

const names: Record<string, string> = {
  [agents.api]: 'api: PDF endpoint',
  [agents.web]: 'web: Export button',
};

// ---------------------------------------------------------------------------
// Runs
// ---------------------------------------------------------------------------

/** `pnpm test` in api, the task `test`, run by the api worker in the session. */
const apiTests: ProjectRun = {
  id: 'run-api-test',
  line: 'pnpm test',
  task: 'test',
  by: names[agents.api] ?? '',
  ending: { kind: 'exited', code: 0 },
  time: '1.5s',
  last: 'Duration  2.31s',
};

/** The same task, run by the user from the project page. */
const projectTests: ProjectRun = { ...apiTests, id: 'run-project-test', by: 'you' };

const ok = (text: string): OutputLine => [{ text: ' ✓ ', ink: 'ok' }, { text }];

/** What vitest printed, as the drawer shows it. */
const testOutput: readonly OutputLine[] = [
  [
    { text: ' RUN ', ink: 'run' },
    { text: ' v2.1.4 ~/code/ledgerline/api', ink: 'faint' },
  ],
  [{ text: '' }],
  ok('src/invoices/routes.test.ts (14) 201ms'),
  ok('src/invoices/service.test.ts (22) 55ms'),
  ok('src/pdf/render.test.ts (9) 309ms'),
  ok('src/money.test.ts (31) 82ms'),
  ok('src/tax/rates.test.ts (18) 43ms'),
  [{ text: '' }],
  [{ text: ' Test Files  ' }, { text: '5 passed', ink: 'ok' }, { text: ' (5)' }],
  [{ text: '      Tests  ' }, { text: '94 passed', ink: 'ok' }, { text: ' (94)' }],
  [{ text: '   Start at  13:07:29' }],
  [{ text: '   Duration  2.31s' }],
];

const projectDrawer: RunDrawer = {
  run: projectTests,
  where: 'main',
  ago: '0.8s',
  output: testOutput,
};

// ---------------------------------------------------------------------------
// The project page
// ---------------------------------------------------------------------------

export const projectPage: ProjectPage = {
  kind: 'project',
  name: ledgerline.name,
  folder: ledgerline.folder,
  repositories: ledgerline.repositories.map((label) => ({ label, branch: 'main' })),
  composer: {
    text: '',
    place: null,
    provider: 'Claude',
    model: 'sonnet',
    effort: 'default effort',
    starting: false,
  },
  places: [
    {
      place: null,
      from: null,
      preparation: 'ready',
      changes: null,
      repositories: [],
      steps: [],
      sessions: [{ id: nightly.id, title: nightly.title, mark: null, agents: 1, ago: 'now' }],
    },
    {
      place: 'invoice-pdf',
      from: 'from main',
      preparation: 'ready',
      changes: { added: 20, removed: 0 },
      repositories: [
        { label: 'api', ahead: 0, uncommitted: 1 },
        { label: 'web', ahead: 0, uncommitted: 1 },
      ],
      steps: [],
      sessions: [
        { id: invoice.id, title: invoice.title, mark: 'needs-you', agents: 3, ago: 'now' },
      ],
    },
    {
      place: 'tax-rates',
      from: 'from main',
      preparation: 'ready',
      changes: { added: 0, removed: 0 },
      repositories: [],
      steps: [],
      sessions: [{ id: vat.id, title: vat.title, mark: null, agents: 1, ago: 'now' }],
    },
  ],
  newWorkspace: {
    open: false,
    name: '',
    ticket: '',
    branch: '',
    repositories: ledgerline.repositories.map((label) => ({ label, taken: true })),
    creating: false,
  },
  runs: [],
  tasks: [
    { name: 'api:dev', line: 'pnpm dev', tags: ['server', 'in api'] },
    { name: 'test', line: 'pnpm test', tags: ['check', 'in api'] },
    { name: 'web:dev', line: 'pnpm dev', tags: ['server', 'in web'] },
  ],
  drawer: null,
};

// ---------------------------------------------------------------------------
// The session page of the lead
// ---------------------------------------------------------------------------

const leadConversation: readonly ConversationItem[] = [
  { kind: 'message', id: 'm1', from: null, text: invoiceSession.title },
  {
    kind: 'text',
    id: 't1',
    author: null,
    text: [
      'Two parts, one per repository that changes:',
      '',
      '1. **api** — `GET /invoices/:id/pdf`, rendered by `src/pdf/render.ts`, streamed with `Content-Disposition: attachment`.',
      '2. **web** — an Export PDF button on the invoice page, disabled while the invoice is a draft.',
      '',
      '`shared` does not change: the `Invoice` type already holds everything the PDF needs. I am handing each part to a worker.',
    ].join('\n'),
  },
  {
    kind: 'group',
    id: 'g1',
    steps: 3,
    kinds: ['run'],
    failed: 0,
    running: null,
    time: null,
  },
  {
    kind: 'sub-agents',
    id: 's1',
    by: 'the conversation',
    open: true,
    agents: [agents.api, agents.web],
  },
  {
    kind: 'approval',
    id: 'a1',
    number: 1,
    asked: 'Run docker compose up -d db',
    base: false,
    decision: null,
    asker: null,
  },
  {
    kind: 'text',
    id: 't2',
    author: null,
    text: 'Both workers are running. I asked to start the database for the api tests (request above); I will wait for their reports.',
  },
  {
    kind: 'report',
    id: 'r1',
    from: names[agents.web] ?? '',
    text: 'The Export PDF button is in `InvoiceActions`, disabled for drafts, with its test. It calls the endpoint once it exists.',
    open: false,
  },
  {
    kind: 'thought',
    id: 'th1',
    running: false,
    time: null,
    text: 'The web worker is done; the api worker waits for the database.',
    open: false,
  },
  {
    kind: 'text',
    id: 't3',
    author: null,
    text: 'The web part is done: the button exists in its own component, disabled for drafts. I will wire it into the page once the endpoint is merged. The api worker is still running its tests.',
  },
];

const rail = (selected: string, runs: boolean, details: boolean): Rail => ({
  agents: [
    {
      id: agents.root,
      name: 'the conversation',
      provider: 'claude',
      model: 'sonnet',
      parent: null,
      state: 'needs-you',
      ended: false,
      context: 20,
      doing: '',
    },
    {
      id: agents.api,
      name: names[agents.api] ?? '',
      provider: 'claude',
      model: 'sonnet',
      parent: agents.root,
      state: 'running',
      ended: false,
      context: 11,
      doing: 'in a turn',
    },
    {
      id: agents.web,
      name: names[agents.web] ?? '',
      provider: 'claude',
      model: 'haiku',
      parent: agents.root,
      state: 'completed',
      ended: true,
      context: 9,
      doing: 'ended: it reported',
    },
  ],
  openEnded: [],
  workspace: {
    repositories: [
      {
        label: 'shared',
        added: 0,
        removed: 0,
        status: 'ledgerline/invoice-pdf · 0 ahead of main · clean',
      },
      {
        label: 'api',
        added: 10,
        removed: 0,
        status: 'ledgerline/invoice-pdf · 0 ahead of main · 1 uncommitted',
      },
      {
        label: 'web',
        added: 10,
        removed: 0,
        status: 'ledgerline/invoice-pdf · 0 ahead of main · 1 uncommitted',
      },
    ],
    noForge: ['shared', 'api', 'web'],
    from: 'main',
  },
  runs: runs
    ? [
        {
          id: apiTests.id,
          line: apiTests.line,
          task: apiTests.task,
          by: selected === agents.api ? null : apiTests.by,
          ending: apiTests.ending,
          time: apiTests.time,
          last: apiTests.last,
        },
      ]
    : [],
  waiting: [
    {
      number: 1,
      asked: 'Run docker compose up -d db',
      call: 'docker compose up -d db',
      base: false,
      judgement:
        "The judge (claude haiku) asks you: Starting containers was asked for the workers' tests, but it binds a port on this machine and keeps running: the user should see it.",
      why: 'Docker compose up is not a command the rules know to only read.',
      source: 'asked by the conversation · #1',
      open: details,
      busy: false,
    },
  ],
});

const reply = {
  text: '',
  provider: 'claude',
  model: 'sonnet',
  mode: 'auto',
  status: null,
  running: false,
} as const;

export const sessionLead: SessionPage = {
  kind: 'session',
  id: invoiceSession.id,
  title: invoiceSession.title,
  place: invoiceSession.place,
  by: null,
  shown: agents.root,
  conversation: { items: leadConversation },
  reply,
  rail: rail(agents.root, true, false),
  drawer: null,
};

// ---------------------------------------------------------------------------
// A child read only: the api worker
// ---------------------------------------------------------------------------

const childConversation: readonly ConversationItem[] = [
  {
    kind: 'message',
    id: 'cm1',
    from: `the conversation → ${names[agents.api]}`,
    text: [
      '# api-pdf: GET /invoices/:id/pdf',
      '',
      'You do the endpoint, and only it. Render with src/pdf/render.ts, 404 for an unknown invoice, 409 for a draft. Tests beside the route. Run the task test. End with report.',
    ].join('\n'),
  },
  {
    kind: 'thought',
    id: 'cth1',
    running: false,
    time: null,
    text: 'The route goes beside the others in src/invoices/routes.ts.',
    open: false,
  },
  { kind: 'group', id: 'cg1', steps: 4, kinds: ['run'], failed: 0, running: null, time: null },
  {
    kind: 'command',
    id: 'cc1',
    run: apiTests.id,
    line: apiTests.line,
    ending: { kind: 'exited', code: 0 },
    time: '1.5s',
    allowedBy: null,
  },
  {
    kind: 'text',
    id: 'ct1',
    author: names[agents.api] ?? '',
    text: 'The route and its tests are written; waiting for the',
  },
];

export const childReadOnly: SessionPage = {
  ...sessionLead,
  shown: agents.api,
  conversation: { items: childConversation },
  rail: rail(agents.api, true, false),
};

// ---------------------------------------------------------------------------
// The spec the film's session develops
// ---------------------------------------------------------------------------

/**
 * The question the session writing the spec asked last (`spec` `ask`: two options, one
 * recommended with its reason), which the user answers in their own words in act 1.
 */
export const specQuestion = {
  id: 1,
  text: 'What is the PDF file named when it is downloaded?',
  options: ['invoice-2041.pdf: its number alone', 'acme-2041.pdf: the customer, then its number'],
  recommended: 'invoice-2041.pdf: its number alone',
  reason: 'The number is unique and always safe in a file name; a customer’s name may not be.',
} as const;

/** The user's answer, typed: a text answer sets aside every option (specs/mod.rs `answer`). */
export const specAnswer = 'Number and month: invoice-2041-2026-11.pdf';

/**
 * A spec of ledgerline written in Flottille (no ticket), the same work as the captures' session,
 * as the user makes it Ready: `D2` is the answer to `specQuestion`. Specs' "Launch development"
 * then makes its workspace `spec-7` and starts the session whose first message is the spec.
 */
export const invoiceSpec = {
  id: 7,
  title: 'PDF export of invoices',
  problem:
    'Accountants copy each invoice into a spreadsheet to send it: an invoice cannot be had as a PDF.',
  behaviour: [
    ['C1', '`GET /invoices/:id/pdf` answers the invoice as a PDF, as an attachment.'],
    ['C2', 'An unknown invoice is a 404, a draft a 409.'],
    ['C3', 'The invoice page has an Export PDF button, disabled while the invoice is a draft.'],
  ],
  decisions: [
    ['D1', 'Where is the PDF made?', 'In the api, by `src/pdf/render.ts`.', []],
    ['D2', specQuestion.text, specAnswer, specQuestion.options],
  ],
} as const;

/** The session of its development, in the workspace Specs makes for it (`spec-<n>`). */
export const specSession = {
  id: 'spec-7-development',
  place: `spec-${invoiceSpec.id}`,
} as const;

/** The session "New spec" started to write it, in ledgerline's folder: the spec's `writer`. */
export const specWriter = {
  id: 'spec-7-writing',
  title: strings.writeTitle(invoiceSpec.id, invoiceSpec.title),
} as const;

const decisions = invoiceSpec.decisions.map(([id, question, decision, setAside]) => ({
  id,
  question,
  decision,
  setAside,
}));

/**
 * Its page as `spec.show` gives it while a Draft, its last question open: no ticket, nothing out
 * of scope, no technical note nor verification written (the development's first message has none
 * either), and the session that writes it. The film opens on it.
 */
export const specDraft: SpecPage = {
  kind: 'spec',
  project: ledgerline.name,
  number: invoiceSpec.id,
  title: invoiceSpec.title,
  status: 'draft',
  tickets: [],
  questions: [{ ...specQuestion, answer: '', answering: false }],
  problem: invoiceSpec.problem,
  behaviour: invoiceSpec.behaviour.map(([id, text]) => ({ id, text })),
  decisions: decisions.slice(0, 1),
  outOfScope: [],
  notes: '',
  verification: [],
  sessions: [specWriter],
  moving: false,
  launching: false,
};

/** The same once answered and made Ready: its decisions D1 and D2, no question left. */
export const specReadyPage: SpecPage = {
  ...specDraft,
  status: 'ready',
  questions: [],
  decisions,
};

/** The tree beside a spec's page: no development yet, nothing selected. */
const specSidebar: Sidebar = {
  selected: null,
  projects: [
    { name: ledgerline.name, open: true, commands: 0, sessions: [nightly, vat] },
    { name: tidepool.name, open: true, commands: 0, sessions: [tide] },
  ],
};

// ---------------------------------------------------------------------------
// The example states, one per capture
// ---------------------------------------------------------------------------

export const shots = {
  'project-page': {
    theme: 'dark',
    top: { bell: 1 },
    sidebar: sidebar(null),
    page: projectPage,
  },
  'session-lead': {
    theme: 'dark',
    top: { bell: 1 },
    sidebar: sidebar(invoice.id),
    page: sessionLead,
  },
  'request-details': {
    theme: 'dark',
    top: { bell: 1 },
    sidebar: sidebar(invoice.id),
    page: { ...sessionLead, rail: rail(agents.root, false, true) },
  },
  'run-output': {
    theme: 'dark',
    top: { bell: 1 },
    sidebar: sidebar(null),
    page: { ...projectPage, runs: [projectTests], drawer: projectDrawer },
  },
  'child-read-only': {
    theme: 'dark',
    top: { bell: 1 },
    sidebar: sidebar(invoice.id),
    page: childReadOnly,
  },
  // No capture: a spec's page (feat/specs, specs.rs `SpecPage`), as the film opens on it, then
  // as it is once Ready.
  'spec-draft': {
    theme: 'dark',
    top: { bell: 0 },
    sidebar: specSidebar,
    page: specDraft,
  },
  'spec-ready': {
    theme: 'dark',
    top: { bell: 0 },
    sidebar: specSidebar,
    page: specReadyPage,
  },
} satisfies Record<string, WindowState>;

export type ShotName = keyof typeof shots;
export const shotNames = Object.keys(shots) as ShotName[];

/** How the page names an agent of the session, by id (the rail and the sub-agents card). */
export const agentNames = names;

/** The tree's sessions as the captures show them, for the film to start from. */
export const treeSessions = { nightly, invoice, vat, tide } as const;

// ---------------------------------------------------------------------------
// The film's acts 3 and 4: a request, a task run, a worker read
// ---------------------------------------------------------------------------

/** What the lead says around its request: it checks the web part before it goes on. */
export const leadSays = {
  check:
    'The web worker reports the button done, with its test. Before I wire it into the invoice page, I run the web tests.',
  asked: 'I asked to run them (request #1, above); I go on once you answer.',
  passed: 'The web tests pass. The api worker is running its own; I wait for its report.',
} as const;

/**
 * The lead's request: `pnpm test` in web, a line of its own (the task `test` is the api's), which
 * the rules do not know to only read; in Auto the judge holds it for the user. What the daemon
 * gives of it: the line, the judge and its reason, the reasons it was held.
 */
export const testRequest = {
  number: 1,
  line: 'pnpm test',
  repository: 'web',
  base: false,
  judge: 'claude haiku',
  judgement:
    "The tests run code a worker has just written, with the user's rights on this machine: the user should see it run.",
  reasons: ['pnpm test is not a command the rules know to only read'],
} as const;

/** The run the request became once allowed: how long `pnpm test` took in web. */
export const webTests = { id: 'run-web-test', line: testRequest.line, ms: 2_600 } as const;

/** The api worker's run of the task `test`, in the spec's workspace: how long it takes. */
export const apiTaskRun = {
  id: apiTests.id,
  line: apiTests.line,
  task: 'test',
  by: names[agents.api] ?? '',
  ms: 7_200,
} as const;

/** The spec's workspace on disk (docs/workspaces.md: `<data>/workspaces/<project>/<name>`). */
const specFolder = `~/.local/share/flottille/workspaces/${ledgerline.name}/${specSession.place}`;

/** What vitest prints for the api in the spec's workspace, the PDF route's test with the rest. */
export const apiTaskOutput: readonly OutputLine[] = [
  [
    { text: ' RUN ', ink: 'run' },
    { text: ` v2.1.4 ${specFolder}/api`, ink: 'faint' },
  ],
  [{ text: '' }],
  ok('src/invoices/routes.test.ts (14) 198ms'),
  ok('src/invoices/pdf.test.ts (6) 412ms'),
  ok('src/invoices/service.test.ts (22) 57ms'),
  ok('src/pdf/render.test.ts (9) 316ms'),
  ok('src/money.test.ts (31) 80ms'),
  ok('src/tax/rates.test.ts (18) 41ms'),
  [{ text: '' }],
  [{ text: ' Test Files  ' }, { text: '6 passed', ink: 'ok' }, { text: ' (6)' }],
  [{ text: '      Tests  ' }, { text: '100 passed', ink: 'ok' }, { text: ' (100)' }],
  [{ text: '   Start at  14:22:08' }],
  [{ text: '   Duration  6.31s' }],
];

/** When each line of it is written, in ms after the run started (pnpm, then vitest's files). */
export const apiTaskOutputAt: readonly number[] = [
  700, 700, 2_300, 3_000, 3_700, 4_500, 5_200, 5_800, 6_900, 6_900, 6_950, 7_000, 7_000,
];

/**
 * The api worker's conversation as the film opens it: its brief, a thought, its work folded in
 * one group, then (the act adds it) the card of its task run, and what it says after.
 */
export const apiWorker = {
  before: [
    childConversation[0]!,
    childConversation[1]!,
    {
      kind: 'group',
      id: 'cg1',
      steps: 7,
      kinds: ['fs_read', 'fs_edit', 'run'],
      failed: 0,
      running: null,
      time: '52s',
    },
  ] satisfies readonly ConversationItem[],
  after: {
    kind: 'text',
    id: 'ct1',
    author: names[agents.api] ?? '',
    text: 'The endpoint answers the PDF as an attachment, a 404 for an unknown invoice and a 409 for a draft. The task test passes, 100 tests. I report to the conversation.',
  } satisfies ConversationItem,
} as const;
