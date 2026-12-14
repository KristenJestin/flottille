/**
 * The state of the window the demo shows: what Flottille's window would show at one instant, as
 * plain data. Immutable, serialisable, no function, no class: the player keeps one per instant and
 * shares every region that did not change, so a region's object keeps its reference from one
 * snapshot to the next and its view does not draw again.
 *
 * One sub-object per region of the window: the top bar (`top`), the left tree (`sidebar`), the
 * main area (`page`: the project page, a spec's page or a session page), and on a session page the
 * conversation, the composer, the rail and its sections, the run drawer; over everything, the
 * toasts (`toasts`).
 *
 * A text being typed (the composer, the reply, a field of the new-workspace form) is a plain
 * `string` here: the player's typing runs (`player/types.ts`, `TypeRun`) override it while they
 * play and leave the final text in the state, so the view never needs the time.
 *
 * The words of the window are in `strings.ts`; the names of the invented world in `world.ts`.
 */

/**
 * An agent's or a session's state (crates/flottille-ui/src/state.rs, `AgentState`): the shape and
 * the colour of its mark, the words of its pill.
 */
export type AgentState =
  | 'running'
  | 'needs-you'
  | 'waiting'
  | 'completed'
  | 'idle'
  | 'denied'
  | 'stopped'
  | 'failed';

/** The session's mode (crates/flottille-window/src/mode.rs, `MODES`). */
export type Mode = 'ask' | 'auto' | 'full';

/** Both palettes of the window: light is `Palette::light`, dark `Palette::base`. */
export type Theme = 'dark' | 'light';

/**
 * How a command ended (crates/flottille-window/src/conversation.rs, `Ending`): running, an exit
 * code, a signal, stopped by someone, or interrupted with its agent.
 */
export type Ending =
  | { readonly kind: 'running' }
  | { readonly kind: 'exited'; readonly code: number }
  | { readonly kind: 'killed'; readonly signal: number }
  | { readonly kind: 'stopped' }
  | { readonly kind: 'interrupted' };

/** Where a session works: the project folder (`null`, said `main`) or a workspace by its name. */
export type Place = string | null;

// ---------------------------------------------------------------------------
// The whole window
// ---------------------------------------------------------------------------

export interface WindowState {
  readonly theme: Theme;
  readonly top: TopBar;
  readonly sidebar: Sidebar;
  /** The main area: the page the tree's selection opened. */
  readonly page: Page;
  /** The field that has the caret, its focus ring drawn (flottille-ui field.rs); none by default. */
  readonly focus?: Focus;
  /** The toasts at the window's bottom right, oldest first (flottille-ui toast.rs); none by default. */
  readonly toasts?: readonly Toast[];
}

/** A field of the window that can hold the caret. */
export type Focus = 'composer' | 'workspace-name' | 'reply' | 'spec-answer' | null;

export type Page = ProjectPage | SpecPage | SessionPage;

/** The top bar (shell.rs, `TopBar`): the mark, search, Services, Settings and the bell. */
export interface TopBar {
  /** What waits for the user: the bell's badge, none at 0. */
  readonly bell: number;
}

/**
 * A result of what the user did, at the window's bottom right (flottille-ui toast.rs, `Toast`): its
 * kind, its line and its second line. A success leaves after `STAYS`; a failure stays.
 */
export interface Toast {
  /** Its number in the window's stack, from 1 (`toast-<n>`). */
  readonly id: number;
  readonly kind: 'success' | 'failure';
  readonly title: string;
  readonly detail: string | null;
}

// ---------------------------------------------------------------------------
// The left tree (tree.rs)
// ---------------------------------------------------------------------------

export interface Sidebar {
  readonly projects: readonly TreeProject[];
  /** The id of the session whose row is selected (the open session), if any. */
  readonly selected: string | null;
}

export interface TreeProject {
  readonly name: string;
  readonly open: boolean;
  /** How many commands its agents run now: a small terminal icon on its row. */
  readonly commands: number;
  /** Its live sessions, the one that moved last first. */
  readonly sessions: readonly TreeSession[];
}

export interface TreeSession {
  readonly id: string;
  readonly title: string;
  readonly place: Place;
  /** Its state when it runs, needs the user or waits; `null` at rest. */
  readonly mark: AgentState | null;
  /** Something new was written in it since it was opened: a dot, when no state is shown. */
  readonly unread: boolean;
  /** How long ago it was active (`now`, `3m`), shown when neither a state nor the dot is. */
  readonly ago: string;
  /** How many commands its agents run now. */
  readonly commands: number;
}

// ---------------------------------------------------------------------------
// The project page (project.rs, composer.rs, tasks.rs)
// ---------------------------------------------------------------------------

export interface ProjectPage {
  readonly kind: 'project';
  readonly name: string;
  /** Its folder, as the header says it (`~/code/ledgerline`). */
  readonly folder: string;
  /** Its repositories and their branch, the chips under the title. */
  readonly repositories: readonly RepositoryChip[];
  readonly composer: Composer;
  /** "Where the work happens": the project folder and each workspace. */
  readonly places: readonly PlaceCard[];
  readonly newWorkspace: NewWorkspace;
  /** The runs of the project's tasks: running first, then the last finished. */
  readonly runs: readonly ProjectRun[];
  readonly tasks: readonly ProjectTask[];
  /** The run whose detail slides in from the right, if any. */
  readonly drawer: RunDrawer | null;
}

export interface RepositoryChip {
  readonly label: string;
  readonly branch: string | null;
}

/** The composer of a project page: a first message, where it goes, on what it runs. */
export interface Composer {
  readonly text: string;
  readonly place: Place;
  readonly provider: string;
  readonly model: string;
  readonly effort: string;
  /** The first message was sent: "Starting…" under the composer. */
  readonly starting: boolean;
}

export type Preparation = 'ready' | 'preparing' | 'failed';

export interface PlaceCard {
  readonly place: Place;
  /** The mono word beside its name: `from main`, or none for the project folder. */
  readonly from: string | null;
  readonly preparation: Preparation;
  /** Lines added and removed, once ready. */
  readonly changes: { readonly added: number; readonly removed: number } | null;
  /** Where each repository stands. */
  readonly repositories: readonly PlaceRepository[];
  /** The setup's steps while it is prepared. */
  readonly steps: readonly SetupStep[];
  readonly sessions: readonly PlaceSession[];
}

export interface PlaceRepository {
  readonly label: string;
  readonly ahead: number | null;
  readonly uncommitted: number | null;
}

export type StepState = 'done' | 'skipped' | 'running' | 'pending' | 'failed';

export interface SetupStep {
  /** Its place among the workspace's steps (model.rs `SetupLine::position`), kept as others leave. */
  readonly position?: number;
  /** `Check out`, `Run`, `Run task`, `Copy`, `Link` (model.rs `SetupLine::of`). */
  readonly verb: string;
  readonly object: string | null;
  readonly state: StepState;
  readonly time: string | null;
}

export interface PlaceSession {
  readonly id: string;
  readonly title: string;
  readonly mark: AgentState | null;
  /** How many agents its tree has: two or more say it instead of the time. */
  readonly agents: number;
  readonly ago: string;
}

/** The new-workspace form: a modal opened from the header or the dashed card. */
export interface NewWorkspace {
  readonly open: boolean;
  readonly name: string;
  readonly ticket: string;
  readonly branch: string;
  readonly repositories: readonly { readonly label: string; readonly taken: boolean }[];
  readonly creating: boolean;
}

export interface ProjectTask {
  readonly name: string;
  readonly line: string;
  /** `server`, `check`, `changes nothing`, `in api`. */
  readonly tags: readonly string[];
}

/** A run of a task, as the project's Runs section and the rail's list it. */
export interface ProjectRun {
  readonly id: string;
  readonly line: string;
  readonly task: string | null;
  /** Who started it: `you`, or an agent's name. */
  readonly by: string;
  readonly ending: Ending;
  /** How long it ran, or has run (`1.5s`). */
  readonly time: string;
  /** The last line of its output. */
  readonly last: string;
}

/** The detail of a run in the drawer (runs.rs, `CommandPanel`). */
export interface RunDrawer {
  readonly run: ProjectRun;
  /** `main` or the workspace. */
  readonly where: string;
  /** How long ago it ended (`0.8s`), or since when it runs. */
  readonly ago: string;
  /** Its output, line by line, as the program wrote it (no colour codes here). */
  readonly output: readonly OutputLine[];
}

/** A line of output, its pieces each in the ink of a state (`ok`, `fail`…) or the base. */
export type OutputLine = readonly OutputPiece[];

export interface OutputPiece {
  readonly text: string;
  readonly ink?: 'ok' | 'fail' | 'wait' | 'run' | 'faint' | 'text';
}

// ---------------------------------------------------------------------------
// A spec's page, on Flottille's feat/specs branch (flottille-window/src/extensions/specs.rs)
// ---------------------------------------------------------------------------

/** A spec's status (specs.rs `status_said`; docs/extensions.md, "Statuses"). */
export type SpecStatus = 'draft' | 'ready' | 'in_progress' | 'review' | 'done';

/**
 * A spec's page (specs.rs `SpecPage`): the spec as `spec.show` gives it (`Spec::of`), and what the
 * page itself holds while the daemon has not answered (`launching`).
 */
export interface SpecPage {
  readonly kind: 'spec';
  /** The project, which its crumb leads back to. */
  readonly project: string;
  readonly number: number;
  readonly title: string;
  readonly status: SpecStatus;
  /** The tickets it covers, as the tracker writes them (`#5`); none for a spec alone. */
  readonly tickets: readonly string[];
  /** The questions its writing session asked that are not answered yet (`asked`, open). */
  readonly questions: readonly SpecQuestion[];
  readonly problem: string;
  /** `C1`, `C2`…: each one sentence that can be checked. */
  readonly behaviour: readonly SpecLine[];
  /** `D1`, `D2`…: each with the question it answered and the options set aside. */
  readonly decisions: readonly SpecDecision[];
  /** What it leaves out, with its reason or the ticket that takes it. */
  readonly outOfScope: readonly { readonly text: string; readonly why: string }[];
  /** What the agent found: its technical notes, and how each C is verified. */
  readonly notes: string;
  readonly verification: readonly SpecLine[];
  /** The session that writes it, as the window's snapshot titles it (`writer`). */
  readonly sessions: readonly { readonly id: string; readonly title: string }[];
  /** Ready (or Back to draft) was asked and the daemon has not answered (`moving`). */
  readonly moving: boolean;
  /** "Launch development" was asked and the daemon has not answered (`launching`). */
  readonly launching: boolean;
}

/** A question the writing session asked (specs.rs `Question`), as its card shows it. */
export interface SpecQuestion {
  readonly id: number;
  readonly text: string;
  readonly options: readonly string[];
  /** The option recommended, its border in the running ink. */
  readonly recommended: string;
  readonly reason: string;
  /** "Or in your own words": the text answer typed so far. */
  readonly answer: string;
  /** An answer was sent and the daemon has not taken it (`answering`). */
  readonly answering: boolean;
}

export interface SpecLine {
  readonly id: string;
  readonly text: string;
}

export interface SpecDecision {
  readonly id: string;
  readonly question: string;
  readonly decision: string;
  readonly setAside: readonly string[];
}

// ---------------------------------------------------------------------------
// The session page (session.rs, conversation.rs, waiting.rs, runs.rs)
// ---------------------------------------------------------------------------

export interface SessionPage {
  readonly kind: 'session';
  readonly id: string;
  readonly title: string;
  readonly place: Place;
  /** Who leads it (`led by …`) or started it (`started by …`), beside the place. */
  readonly by: { readonly kind: 'led' | 'started'; readonly name: string } | null;
  /** The agent whose conversation is shown: the root, or a child read only. */
  readonly shown: string;
  readonly conversation: Conversation;
  /** The reply's composer, shown while the root is. */
  readonly reply: Reply;
  readonly rail: Rail;
  readonly drawer: RunDrawer | null;
}

export interface Conversation {
  readonly items: readonly ConversationItem[];
}

/**
 * One row of a conversation (conversation.rs, `Block`, and the group lines of session.rs). A
 * group's rows that are folded are not here: only its line, which says what it holds.
 */
export type ConversationItem =
  | MessageItem
  | TextItem
  | ThoughtItem
  | GroupItem
  | StepsItem
  | SubAgentsItem
  | ReportItem
  | ApprovalItem
  | CommandItem;

/** A message the agent was sent: the user's (`from: null`), or its parent's brief. */
export interface MessageItem {
  readonly kind: 'message';
  readonly id: string;
  /** Who sent it when it is not the user (`the conversation → api: PDF endpoint`). */
  readonly from: string | null;
  /** Markdown: paragraphs, `#` headings, lists, `code`. */
  readonly text: string;
}

/** What the agent said; a child's reply carries its name. */
export interface TextItem {
  readonly kind: 'text';
  readonly id: string;
  readonly author: string | null;
  readonly text: string;
}

export interface ThoughtItem {
  readonly kind: 'thought';
  readonly id: string;
  /** Running: `Thinking` pulses and its time runs. */
  readonly running: boolean;
  /** How long it took (`2.4s`), when it says it. */
  readonly time: string | null;
  readonly text: string;
  readonly open: boolean;
}

/** A group's folded line: `3 steps · run`, `4 steps · read, run · 12s`. */
export interface GroupItem {
  readonly kind: 'group';
  readonly id: string;
  readonly steps: number;
  readonly kinds: readonly string[];
  readonly failed: number;
  /** The step running now (`running pnpm test`), while one does. */
  readonly running: string | null;
  /** How long it took, once nothing runs. */
  readonly time: string | null;
}

/** A block of tool calls, folded to its line or open as a card. */
export interface StepsItem {
  readonly kind: 'steps';
  readonly id: string;
  readonly open: boolean;
  readonly calls: readonly Call[];
}

export interface Call {
  readonly id: string;
  readonly name: string;
  readonly args: string;
  readonly state: 'running' | 'done' | 'failed' | 'interrupted';
  readonly time: string | null;
  /** `the judge`, `Full mode`, `you`. */
  readonly allowedBy: string | null;
}

export interface SubAgentsItem {
  readonly kind: 'sub-agents';
  readonly id: string;
  /** Who launched them, as the page names it (`the conversation`). */
  readonly by: string;
  readonly open: boolean;
  /** The ids of the rail's agents it lists. */
  readonly agents: readonly string[];
}

export interface ReportItem {
  readonly kind: 'report';
  readonly id: string;
  readonly from: string;
  readonly text: string;
  readonly open: boolean;
}

/** A request that reached the user: a line that leads to its card in the rail, then its record. */
export interface ApprovalItem {
  readonly kind: 'approval';
  readonly id: string;
  readonly number: number;
  /** What the call does, in words (`Run docker compose up -d db`). */
  readonly asked: string;
  readonly base: boolean;
  /** Once decided: `Allowed`, `Denied`, `Cancelled`. */
  readonly decision: 'Allowed' | 'Denied' | 'Cancelled' | null;
  readonly asker: string | null;
}

/** A command's result in the conversation: one compact line. */
export interface CommandItem {
  readonly kind: 'command';
  readonly id: string;
  /** The rail's run it is, which a click opens in the drawer. */
  readonly run: string;
  readonly line: string;
  readonly ending: Ending;
  readonly time: string | null;
  readonly allowedBy: string | null;
}

/** The composer of a session (session.rs, `Reply`). */
export interface Reply {
  readonly text: string;
  readonly provider: string;
  readonly model: string;
  readonly mode: Mode;
  /** What the root does while its turn runs (`Thinking…`, `Running run…`); `null` at rest. */
  readonly status: string | null;
  /** A turn runs: Stop takes Send's place while there is nothing to send. */
  readonly running: boolean;
}

/** The rail (session.rs, `SessionRail`). */
export interface Rail {
  readonly agents: readonly RailAgent[];
  /** The parents whose "N ended" row is open. */
  readonly openEnded: readonly string[];
  readonly workspace: RailWorkspace;
  /** The task runs of the agent shown, running first then the last finished. */
  readonly runs: readonly RailRun[];
  readonly waiting: readonly WaitingRequest[];
}

export interface RailAgent {
  readonly id: string;
  /** Its task's title; the root has none on screen (what it runs on says it). */
  readonly name: string;
  readonly provider: string;
  readonly model: string;
  readonly parent: string | null;
  readonly state: AgentState;
  /** A child that completed or was stopped: gathered under the parent's "N ended" row. */
  readonly ended: boolean;
  /** How much of its context it used, in percent. */
  readonly context: number | null;
  /** What it does, in a few words (`in a turn`). */
  readonly doing: string;
}

export interface RailWorkspace {
  readonly repositories: readonly RailRepository[];
  /** The repositories with no forge, said once. */
  readonly noForge: readonly string[];
  /** The bases it was made from (`main`); `null` for the project folder. */
  readonly from: string | null;
  /** The spec the session develops (feat/specs, the Spec line): its number and title. */
  readonly spec?: { readonly number: number; readonly title: string } | null;
}

export interface RailRepository {
  readonly label: string;
  readonly added: number;
  readonly removed: number;
  /** `ledgerline/invoice-pdf · 0 ahead of main · clean`. */
  readonly status: string;
}

export interface RailRun {
  readonly id: string;
  readonly line: string;
  readonly task: string | null;
  /** The agent that started it as the tree names it, `you`, or `null` for the root. */
  readonly by: string | null;
  readonly ending: Ending;
  readonly time: string;
  readonly last: string;
}

/** A request waiting for the user, its card in "Waiting for you" (waiting.rs). */
export interface WaitingRequest {
  readonly number: number;
  /** The title: what it does in words. */
  readonly asked: string;
  /** The call, on its line. */
  readonly call: string;
  /** In the base: always asks, in the alarm colour. */
  readonly base: boolean;
  /** The judge's words, when Auto asked one. */
  readonly judgement: string | null;
  /** Why it was held. */
  readonly why: string | null;
  /** Who asked, mono under the details (`asked by the conversation · #1`). */
  readonly source: string | null;
  readonly open: boolean;
  /** Allow or Deny was clicked and the daemon has not answered. */
  readonly busy: boolean;
  /**
   * The user was sent to it from its line in the conversation: its glow lit a moment
   * (waiting.rs `point_at`, `POINTED`).
   */
  readonly lit?: boolean;
}
