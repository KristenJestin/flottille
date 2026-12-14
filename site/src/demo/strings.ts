/**
 * Every text the window shows, by id, each where Flottille's sources say it (paths under
 * crates/ of the Flottille checkout). The window is in English only. Texts built from data are
 * functions of it, as the Rust builds them. The invented world (projects, agents, messages) is in
 * `world.ts`.
 */

import type { AgentState, Ending, Mode, SpecStatus } from './state';

export const strings = {
  // --- The top bar: flottille-window/src/shell.rs, `TopBar::render` -------------------------
  /** `div().mono(12.).medium().child("FLOTTILLE")` */
  brand: 'FLOTTILLE',
  /** `.aria_label("Search")`, `.child("Search")` */
  search: 'Search',
  /** `.child(div().mono(11.).child("Ctrl K"))` */
  searchKeys: 'Ctrl K',
  /** `Button::icon("services", Icon::Service, "Services")` */
  services: 'Services',
  /** `Button::icon("settings", Icon::Settings, "Settings")` */
  settings: 'Settings',
  /** `Button::icon("bell", Icon::Bell, "Waiting for you")` */
  bell: 'Waiting for you',

  // --- The left tree: flottille-window/src/tree.rs, `Sidebar::render` ------------------------
  /** `Button::primary("new-session", "New session")` */
  newSession: 'New session',
  /** `section_label("Projects", cx)`, drawn upper-case by `section_label` (flottille-ui rows.rs) */
  projects: 'Projects',
  /** `Button::icon("add-project", Icon::Plus, "Add a project")` */
  addProject: 'Add a project',
  /** `SessionRow::second_line`: `None => ("main".to_owned(), Icon::Folder, "Project folder")` */
  main: 'main',
  /** `SessionRow::second_line`, the icon's label of the project folder */
  projectFolderIcon: 'Project folder',
  /** `SessionRow::second_line`, the icon's label of a workspace */
  workspaceIcon: 'Workspace',
  /** `trailing`: `1 => "A command is running"`, `n => "{n} commands are running"` */
  commandsRunning: (n: number) => (n === 1 ? 'A command is running' : `${n} commands are running`),

  // --- The state vocabulary: flottille-ui/src/state.rs, `AgentState::label` -----------------
  state: {
    running: 'RUNNING',
    'needs-you': 'NEEDS YOU',
    waiting: 'WAITING',
    completed: 'COMPLETED',
    idle: 'IDLE',
    denied: 'DENIED',
    stopped: 'STOPPED',
    failed: 'FAILED',
  } satisfies Record<AgentState, string>,

  // --- The project page: flottille-window/src/project.rs, `ProjectPage::render` -------------
  /** `.action("project-settings", "Settings", Some(Icon::Settings), …)` */
  projectSettings: 'Settings',
  /** `.action("new-workspace", "New workspace", Some(Icon::Plus), …)` */
  newWorkspace: 'New workspace',
  /** `Section::new("project-places", "Where the work happens")` */
  whereWorkHappens: 'Where the work happens',
  /** `PlaceCard::render`: `None => SharedString::from("the project folder")` */
  theProjectFolder: 'the project folder',
  /** `PlaceCard::render`: `.child("preparing")` */
  preparing: 'preparing',
  /** `PlaceCard::render`: `.child("failed")` */
  preparationFailed: 'failed',
  /** `PlaceCard::render`: `caption(…, "Sessions", …)`, upper-case in `caption` (flottille-ui lines.rs) */
  sessions: 'Sessions',
  /** `PlaceCard::render`: `FooterAction::new(…, format!("New session in {name}"))` */
  newSessionIn: (place: string) => `New session in ${place}`,
  /** `PlaceCard::line`: `LabelledLine::new(…, Icon::Repository, "Repository", …)` */
  repository: 'Repository',
  /** `PlaceCard::line`: `format!("{ahead} ahead")` */
  ahead: (n: number) => `${n} ahead`,
  /** `PlaceCard::line`: `Some(0) => "clean"`, `Some(files) => "{files} uncommitted"` */
  uncommitted: (n: number) => (n === 0 ? 'clean' : `${n} uncommitted`),
  /** `PlaceCard::setup`: `caption(…, "Setup", …)` */
  setup: 'Setup',
  /** `PlaceCard::setup`: `format!("step {} of {total}")`, `format!("failed at step {} of {total}")` */
  setupCount: (at: number, total: number, failed: boolean) =>
    failed ? `failed at step ${at} of ${total}` : `step ${at} of ${total}`,
  /** `step_time`: `(StepState::Skipped, ..) => Some("skipped".into())` */
  skipped: 'skipped',
  /** session.rs `seconds`: `0..10_000 => "{:.1}s"`, `10_000..120_000 => "{}s"`, else `"{}m"` */
  seconds: (ms: number) =>
    ms < 10_000
      ? `${(ms / 1000).toFixed(1)}s`
      : ms < 120_000
        ? `${Math.floor(ms / 1000)}s`
        : `${Math.floor(ms / 60_000)}m`,
  /** composer.rs, `agents_label` */
  agents: (n: number) => (n === 1 ? '1 agent' : `${n} agents`),
  /** `NewWorkspace::render`, the dashed card: `.child("New workspace")` */
  newWorkspaceCard: 'New workspace',
  /** `NewWorkspace::render`, the dashed card's second line */
  newWorkspaceCardLine: 'a branch of its own in every repository',
  /** `NewWorkspace::render`: `Modal::new("new-workspace-modal", "New workspace")` */
  newWorkspaceTitle: 'New workspace',
  /** `NewWorkspace::render`: `.sentence("A branch of its own in each repository it takes.")` */
  newWorkspaceSentence: 'A branch of its own in each repository it takes.',
  /** `NewWorkspace::render`: `Field::new("new-workspace-name", "Name", …)` */
  newWorkspaceName: 'Name',
  /** `NewWorkspace::render`: `Field::new("new-workspace-ticket", "Ticket", …).optional()` */
  newWorkspaceTicket: 'Ticket',
  /** `NewWorkspace::render`: `Field::new("new-workspace-takes", "Repositories and their bases", …)` */
  newWorkspaceTakes: 'Repositories and their bases',
  /** `NewWorkspace::render`: `.hint("The base is the project's rule when left empty.")` */
  newWorkspaceTakesHint: "The base is the project's rule when left empty.",
  /** `NewWorkspace::render`: `Field::new("new-workspace-branch", "Branch", …).optional()` */
  newWorkspaceBranch: 'Branch',
  /** `NewWorkspace::render`: `.hint("To resume a branch, name it.")` */
  newWorkspaceBranchHint: 'To resume a branch, name it.',
  /** `NewWorkspace::render`: `if creating { "Creating…" } else { "Create" }` */
  create: 'Create',
  creating: 'Creating…',
  /** flottille-ui/src/field.rs, `Field::render`: `.child("optional")` after the label */
  optional: 'optional',

  // --- The composer: flottille-window/src/composer.rs ------------------------------------------
  /** `Composer::new`: `.placeholder("Describe a task, a bug to fix, an idea to try…")` */
  composerPlaceholder: 'Describe a task, a bug to fix, an idea to try…',
  /** `render_pickers`: `Button::round("send", Icon::Send, "Start")` */
  start: 'Start',
  /** `Composer::render`: `.child("Starting…")` */
  starting: 'Starting…',
  /** attachments.rs, `Attachments::button`: `Button::quiet("attach", "Attach")` */
  attach: 'Attach',

  // --- The project's tasks and runs: flottille-window/src/tasks.rs, `ProjectTasks` ------------
  /** `Section::new("project-tasks", "Tasks")` */
  tasks: 'Tasks',
  /** `Button::quiet("edit-tasks-in-settings", "Edit in Settings")` */
  editInSettings: 'Edit in Settings',
  /** `Button::secondary(…, if starting { "Starting…" } else { "Run" })` */
  run: 'Run',
  /** `Section::new("project-runs", "Runs")` (and the rail's, runs.rs `rail_label("Runs", …)`) */
  runs: 'Runs',
  /** `runs_section`: `0 => "{} finished"`, `n => "{n} running"` */
  runsCount: (running: number, finished: number) =>
    running === 0 ? `${finished} finished` : `${running} running`,
  /** `runs_section`: `"" => "by you"`, `agent => "by agent {agent}"` */
  byWho: (by: string) => (by === 'you' ? 'by you' : `by agent ${by}`),
  /** `runs_section`: `format!("task {task} · {who} · {time}")` */
  runDetail: (task: string | null, who: string, time: string) =>
    task ? `task ${task} · ${who} · ${time}` : `${who} · ${time}`,
  /** `runs_section`: `Button::quiet(…, "Stop")` */
  stop: 'Stop',

  // --- The session page: flottille-window/src/session.rs --------------------------------------
  /** `THE_CONVERSATION`: how the page names the root agent */
  theConversation: 'the conversation',
  /** `REPLY_PLACEHOLDER` */
  replyPlaceholder: 'Reply…',
  /** `SEND`: the reply's send button */
  send: 'Send',
  /** `STOP`: the reply's button that interrupts the turn */
  stopTurn: 'Stop the turn',
  /** `SENDING` */
  sending: 'Sending…',
  /** `SessionPage::by_line`: `format!("led by {by}")`, `format!("started by {by}")` */
  ledBy: (by: string) => `led by ${by}`,
  startedBy: (by: string) => `started by ${by}`,
  /** `SessionPage::read_only_text` */
  readOnly: (name: string) =>
    `Reading ${name}. It belongs to the conversation: only the conversation takes your messages.`,
  /** `SessionPage::read_only_text`: `format!("Back to {THE_CONVERSATION}")` */
  backToConversation: 'Back to the conversation',
  /** `Button::icon("open-rail", Icon::Agents, "Agents")` (narrow windows only) */
  openRail: 'Agents',

  // --- The conversation's rows: session.rs, `Row::render` and its helpers --------------------
  /** `Row::set_block`: `if until.is_none() { "Thinking" } else { ended }`, `"Thought for"`, `"Thought"` */
  thinking: 'Thinking',
  thoughtFor: 'Thought for',
  thought: 'Thought',
  /** `group_line`: `"{} {}{}"`, step or steps, then the kinds, failed, running, time */
  groupLine: (
    steps: number,
    kinds: readonly string[],
    failed: number,
    running: string | null,
    time: string | null,
  ) =>
    [
      `${steps} ${steps === 1 ? 'step' : 'steps'}`,
      ...(kinds.length ? [kinds.join(', ')] : []),
      ...(failed > 0 ? [`${failed} failed`] : []),
      ...(running ? [running] : []),
      ...(time ? [time] : []),
    ].join(' · '),
  /** `Block::Steps`, folded: `"{count} {step(s)} · {last.name}{allowed_said(calls)}"` */
  stepsLine: (count: number, last: string, allowedBy: readonly (string | null)[]) => {
    const bys: [string, number][] = [];
    for (const by of allowedBy) {
      if (!by) continue;
      const seen = bys.find(([b]) => b === by);
      if (seen) seen[1] += 1;
      else bys.push([by, 1]);
    }
    const allowed = bys
      .map(([by, n]) => (n === count ? ` · allowed by ${by}` : ` · ${n} allowed by ${by}`))
      .join('');
    return `${count} ${count === 1 ? 'step' : 'steps'} · ${last}${allowed}`;
  },
  /** `Block::Steps`: the open card's title, `.child("Agent steps")` */
  agentSteps: 'Agent steps',
  /** `Block::Steps`: `0 => "{done} of {counted}"`, `_ => "running"` */
  stepsMeta: (done: number, counted: number, running: number) =>
    running === 0 ? `${done} of ${counted}` : 'running',
  /** `Block::Steps`, a call's line: `format!("allowed by {by}")` (and runs.rs `card`) */
  allowedBy: (by: string) => `allowed by ${by}`,
  /** `Block::Steps`: `.child("INTERRUPTED")` */
  interrupted: 'INTERRUPTED',
  /** `Block::SubAgents`, open: `true => "Sub-agents".to_owned()` */
  subAgents: 'Sub-agents',
  /** `sub_agents_said`: `"{} sub-agent(s)"`, then ` · {n} {state}` for each state */
  subAgentsLine: (counts: readonly [AgentState, number][], total: number) =>
    [
      `${total} ${total === 1 ? 'sub-agent' : 'sub-agents'}`,
      ...counts.filter(([, n]) => n > 0).map(([s, n]) => `${n} ${s.replace('-', ' ')}`),
    ].join(' · '),
  /** `Block::SubAgents`: `1 => "· 1 needs you"`, `n => "· {n} need you"` */
  needYou: (n: number) => (n === 1 ? '· 1 needs you' : `· ${n} need you`),
  /** `Row::label`: `Block::SubAgents => Some(format!("launched by {}", self.me))` */
  launchedBy: (by: string) => `launched by ${by}`,
  /** `Row::label`: `Block::Report { from, .. } => Some(format!("Report from {from}"))` */
  reportFrom: (from: string) => `Report from ${from}`,
  /** `render_card`: `format!("Request #{number} · {asked}")` */
  requestLine: (n: number, asked: string) => `Request #${n} · ${asked}`,
  /** `render_card`: `.child("in the rail →")` */
  inTheRail: 'in the rail →',
  /** `ApprovalCard::record`: the decision, what was asked, who asked, joined by ` · ` */
  record: (decision: string, asked: string | null, asker: string | null, n: number) => {
    const parts = [decision, ...(asked ? [asked] : []), ...(asker ? [asker] : [])];
    return (parts.length === 1 ? [...parts, `#${n}`] : parts).join(' · ');
  },

  // --- The status line in the composer's bar: conversation.rs, `Activity::line` --------------
  activityThinking: 'Thinking…',
  activityWriting: 'Writing…',
  activityRunning: (tool: string) => `Running ${tool}…`,

  // --- The mode: flottille-window/src/mode.rs ------------------------------------------------
  /** `MODES` */
  mode: { ask: 'Ask', auto: 'Auto', full: 'Full' } satisfies Record<Mode, string>,
  /** `Segmented::new("reply-mode", "Mode", …)`: its accessible name */
  modeLabel: 'Mode',
  /** `NO_JUDGE` */
  noJudge:
    'Auto has no judge, so every call to judge comes to you, as in Ask. Choose one in Settings.',

  // --- The rail: session.rs, `SessionRail::render`, runs.rs, waiting.rs -----------------------
  /** `rail_label("Agents", None, cx)` */
  railAgents: 'Agents',
  /** `rail_label("Workspace", …)` */
  railWorkspace: 'Workspace',
  /** `ended_row`: `format!("{count} ended")` (session.rs and runs.rs) */
  ended: (n: number) => `${n} ended`,
  /** the gauge: `format!("{}%", used)`, labelled `"{}% of the context used"` */
  context: (n: number) => `${n}%`,
  contextLabel: (n: number) => `${n}% of the context used`,
  /** `RepositoryFacts::Changes`: `"clean"` when nothing changed */
  clean: 'clean',
  /** `"No forge set for {}: choose it in the project's Settings"` */
  noForge: (repositories: readonly string[]) =>
    `No forge set for ${repositories.join(', ')}: choose it in the project's Settings`,
  /** the facts: `("From", …)`, `("Place", "the project folder")`, `("Machine", "this PC")` */
  factFrom: 'From',
  factPlace: 'Place',
  factMachine: 'Machine',
  thisPc: 'this PC',
  /**
   * The workspace's Spec line, on Flottille's feat/specs branch: session.rs `fact_line("rail-line-
   * spec", Some(Icon::File), "Spec", …)`, its value the spec's number then its title (specs.rs
   * `session_value`).
   */
  factSpec: 'Spec',
  /** waiting.rs: `rail_label("Waiting for you", …)` */
  waitingForYou: 'Waiting for you',
  /** waiting.rs: `true => ("Always asks", p.fail)`, `false => ("To judge", p.wait)`, upper-case */
  toJudge: 'To judge',
  alwaysAsks: 'Always asks',
  /** waiting.rs: the toggle `.child("Details")`, the buttons "Deny" and "Allow" */
  details: 'Details',
  deny: 'Deny',
  allow: 'Allow',
  /** session_link.rs `Request::asked`: `("run", Some(line), _) => format!("Run {line}")` */
  runAsked: (line: string) => `Run ${line}`,
  /** session.rs `SessionPage::card`: `format!("The judge ({by}) asks you: {reason}")` */
  judgeAsks: (by: string, reason: string) => `The judge (${by}) asks you: ${reason}`,
  /** session.rs `SessionPage::card`: `format!("asked by {}", …)`, then `format!("{source} · #{number}")` */
  askedBy: (who: string, n: number) => `asked by ${who} · #${n}`,
  /**
   * waiting.rs `sentences`: the reasons a call was held, each a sentence of its own, its first
   * letter in capital, a full stop at its end, a space between.
   */
  sentences: (parts: readonly string[]) =>
    parts
      .map((part) => part.trim())
      .filter((part) => part !== '')
      .map((part) => {
        const sentence = part.charAt(0).toUpperCase() + part.slice(1);
        return /[.!?]$/.test(sentence) ? sentence : `${sentence}.`;
      })
      .join(' '),

  // --- The runs: flottille-window/src/runs.rs ------------------------------------------------
  /** `Ending::said` (conversation.rs) */
  ending: (ending: Ending) => {
    switch (ending.kind) {
      case 'running':
        return 'running';
      case 'exited':
        return `exit ${ending.code}`;
      case 'killed':
        return `signal ${ending.signal}`;
      case 'stopped':
        return 'stopped';
      case 'interrupted':
        return 'interrupted';
    }
  },
  /** `who`: `task {name} · {agent}`, `task {name}`, or the agent alone */
  who: (task: string | null, by: string | null) =>
    task ? (by ? `task ${task} · ${by}` : `task ${task}`) : by,
  /** `CommandPanel::render`: `let kind = if row.service { "Service" } else { "Task" }` */
  drawerSub: (task: string | null, ending: Ending, time: string) => {
    const said = strings.ending(ending);
    if (ending.kind === 'running')
      return task ? `Task ${task} · running for ${time}` : `Running for ${time}`;
    return task
      ? `Task ${task} · ${said} after ${time}`
      : `${said.charAt(0).toUpperCase()}${said.slice(1)} after ${time}`;
  },
  /** `CommandPanel::render`, the facts' keys */
  factCommand: 'Command',
  factTask: 'Task',
  factWhere: 'Where',
  factStartedBy: 'Started by',
  factStarted: 'Started',
  factEnded: 'Ended',
  /** `when`: `"{time} ago"` running, `"{said} · {} ago"` ended */
  factWhen: (ending: Ending, ago: string) =>
    ending.kind === 'running' ? `${ago} ago` : `${strings.ending(ending)} · ${ago} ago`,
  /** `output_box`: `.child("Output")`, `.child("follows the end")`, `Button::quiet(id, "Copy")` */
  output: 'Output',
  followsTheEnd: 'follows the end',
  copy: 'Copy',
  /** `Button::secondary(…, "Restart")`, `Button::secondary(…, "Stop")` */
  restart: 'Restart',
  /** `Button::icon("run-drawer-expand", Icon::Expand, "Expand")` */
  expand: 'Expand',
  /** `Button::icon("run-drawer-close", Icon::Close, "Close (Esc)")` */
  close: 'Close (Esc)',

  // --- A spec's development, on Flottille's feat/specs branch: flottille/src/…/specs/mod.rs ----
  /** `develop`: `format!("Develop spec {id}: {}", title_of(&masked))`, the session's title */
  developTitle: (id: number, title: string) => `Develop spec ${id}: ${title}`,
  /**
   * `development_message`: the development session's first message, Flottille's, the spec in it as
   * `markdown` writes it (`## Problem`, `## Expected behaviour`: `- **C1** …`, `## Decisions`:
   * `- **D1** {question} {decision}`, then ` (set aside: {a}; {b})` when options were set aside),
   * then what Flottille asks of the work. `link`: `spec_link`, `spec {id}, "{title}"` for a spec
   * with no ticket.
   */
  developmentMessage: (spec: {
    readonly id: number;
    readonly title: string;
    readonly project: string;
    readonly workspace: string;
    readonly problem: string;
    readonly behaviour: readonly (readonly [string, string])[];
    readonly decisions: readonly (readonly [string, string, string, readonly string[]])[];
  }) =>
    [
      `This first message is Flottille's, not the user's: Specs started this session to build spec ${spec.id} of project ${spec.project}, in the workspace ${spec.workspace} made for it. The user follows this session and may write to you here at any time.`,
      '',
      `The spec ${spec.id}, as the user made it Ready:`,
      '',
      '## Problem',
      '',
      spec.problem,
      '',
      '## Expected behaviour',
      '',
      ...spec.behaviour.map(([id, text]) => `- **${id}** ${text}`),
      '',
      '## Decisions',
      '',
      ...spec.decisions.map(
        ([id, question, decision, aside]) =>
          `- **${id}** ${question} ${decision}${aside.length ? ` (set aside: ${aside.join('; ')})` : ''}`,
      ),
      '',
      'What Flottille asks of the work:',
      '- Build what the spec says: each expected behaviour (C) met as its verification says, each decision (D) applied, nothing that is out of scope.',
      "- The spec is the user's and no agent writes it: when something cannot be built as it says, ask the user.",
      `- Once the work is done, open its pull request. Its description holds the Problem, the list of the C with how each is verified, and a link to the spec: spec ${spec.id}, "${spec.title}".`,
    ].join('\n'),
  /** `start_writing`: `format!("Spec {}: {}", spec.id, title_of(&masked))`, the writing session's title */
  writeTitle: (id: number, title: string) => `Spec ${id}: ${title}`,

  // --- A spec's page, on Flottille's feat/specs branch: flottille-window/src/extensions/specs.rs,
  //     `SpecPage::render` unless said ---------------------------------------------------------
  /** `status_said` */
  specStatus: {
    draft: 'Draft',
    ready: 'Ready',
    in_progress: 'In progress',
    review: 'Review',
    done: 'Done',
  } satisfies Record<SpecStatus, string>,
  /** the crumb: `format!("{} / Specs /", self.project)` */
  specCrumb: (project: string) => `${project} / Specs /`,
  /** `format!("Tickets {}", spec.tickets.join(", "))` */
  specTickets: (tickets: readonly string[]) => `Tickets ${tickets.join(', ')}`,
  /** `Button::primary("spec-ready", "Ready")` */
  specReady: 'Ready',
  /** `Button::primary("spec-develop", "Launch development")` */
  specDevelop: 'Launch development',
  /** `Button::secondary("spec-draft", "Back to draft")` */
  specDraft: 'Back to draft',
  /** `Spec::not_ready`: why Ready cannot be clicked while a Draft, under the gestures */
  notReady: (open: number, behaviour: number) =>
    open === 0
      ? behaviour === 0
        ? 'No expected behaviour yet: the session writes it first.'
        : null
      : open === 1
        ? '1 question is open: answer it first.'
        : `${open} questions are open: answer them first.`,
  /** `Section::new("spec-questions", "Questions")`, its sentence */
  specQuestions: 'Questions',
  specQuestionsSentence: 'What only you can decide. Each answer becomes a decision of the spec.',
  /** `question_card`: the recommended option's tag, `.child("Recommended")` */
  recommended: 'Recommended',
  /** `question_card`: `format!("Recommended because: {}", question.reason)` */
  recommendedBecause: (reason: string) => `Recommended because: ${reason}`,
  /** `question_card`: `Field::new(…, "Or in your own words", …)`, `styled_input("Another answer", …)` */
  ownWords: 'Or in your own words',
  anotherAnswer: 'Another answer',
  /** `question_card`: `Button::secondary(…, "Answer")` */
  answer: 'Answer',
  /** `SpecPage::answered`, `Then::Answer`: `Toast::success("Answer sent").detail(format!(…))` */
  answerSent: 'Answer sent',
  answerSentDetail: (decision: string) =>
    `It is now ${decision}; the session writing the spec is told.`,
  /** `SpecPage::answered`, `Then::Ready` with no ticket written: `Toast::success("Spec ready")` */
  specReadyToast: 'Spec ready',
  specReadyDetail: 'No agent writes it any more.',
  /** `Section::new("spec-problem", "Problem").sentence("Why, in a few lines.")` */
  specProblem: 'Problem',
  specProblemSentence: 'Why, in a few lines.',
  /** `Section::new("spec-behaviour", "Expected behaviour")`, its sentence */
  specBehaviour: 'Expected behaviour',
  specBehaviourSentence: 'Each one sentence that can be checked.',
  /** `Section::new("spec-decisions", "Decisions")`, its sentence */
  specDecisions: 'Decisions',
  specDecisionsSentence: 'Each with the question it answered and the options set aside.',
  /** a decision's line under it: its question, then `format!("{below} Set aside: {}.", …join("; "))` */
  specDecisionBelow: (question: string, setAside: readonly string[]) =>
    setAside.length ? `${question} Set aside: ${setAside.join('; ')}.` : question,
  /** `Section::new("spec-out-of-scope", "Out of scope")`, its sentence */
  specOutOfScope: 'Out of scope',
  specOutOfScopeSentence: 'What the spec leaves out, with its reason or the ticket that takes it.',
  /** `Section::new("spec-found", "What the agent found")`, its sentence */
  specFound: 'What the agent found',
  specFoundSentence: 'Read by you, not validated: its technical notes and how each C is verified.',
  /** `paragraph`: `"" => ("Not written yet.", p.faint)` */
  notWrittenYet: 'Not written yet.',
  /** `Section::new("spec-sessions", "Sessions")`, its sentence, and its row's line */
  specSessions: 'Sessions',
  specSessionsSentence: 'The sessions that worked on the spec; each opens its conversation.',
  writesTheSpec: 'Writes the spec',
  /** `developed`: `Toast::success("Development launched").detail(format!(…))` */
  developmentLaunched: 'Development launched',
  developmentLaunchedDetail: (workspace: string) =>
    `A session builds the spec in the workspace ${workspace} made for it; its first message is the spec.`,

  // --- A toast: flottille-ui/src/toast.rs, `ToastStack::card` ---------------------------------
  /** the dismiss button: `.aria_label("Dismiss")` */
  dismiss: 'Dismiss',
};

/** A pill's words, mono 10 px upper-case (state.rs, `Pill`). */
export const pillOf = (state: AgentState): string => strings.state[state];
