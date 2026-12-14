/**
 * What the window draws for a state, as the film's checks need it: the `data-cursor-target` and
 * `data-camera-region` names its parts carry (src/demo/window/*.svelte), computed from the state
 * alone. A name added to a part is added here too; the test fails on a name the pointer or the
 * camera goes for while it is not drawn.
 */
import type { ProjectPage, SessionPage, SpecPage, WindowState } from '../state';
import { strings } from '../strings';
import { railRows } from '../window/rail';

const modes = ['ask', 'auto', 'full'] as const;

function sidebarTargets(state: WindowState): string[] {
  return [
    // The top bar's (TopBar.svelte).
    'search',
    'bell',
    'new-session',
    ...state.sidebar.projects.flatMap((project) => [
      `project-${project.name}`,
      ...(project.open ? project.sessions.map((session) => `session-${session.id}`) : []),
    ]),
  ];
}

function projectTargets(page: ProjectPage): string[] {
  return [
    'new-workspace',
    'composer-field',
    'composer-place',
    'send',
    'new-workspace-card',
    ...page.tasks.map((task) => `run-task-${task.name}`),
    ...page.runs.map((run) => `run-${run.id}`),
    ...page.places.flatMap((card) => {
      const name = card.place ?? strings.main;
      return [
        `new-session-in-${name}`,
        ...card.sessions.map((session) => `card-session-${session.id}`),
      ];
    }),
    ...(page.newWorkspace.open ? ['new-workspace-name', 'create-workspace'] : []),
  ];
}

/** SpecPage.svelte: the crumb, the gestures the spec's status offers, each open question's card. */
function specTargets(page: SpecPage): string[] {
  const out = ['spec-crumb'];
  for (const question of page.questions) {
    const id = `spec-question-${question.id}`;
    out.push(...question.options.map((_, at) => `${id}-option-${at + 1}`));
    out.push(`${id}-text`, `${id}-answer`);
  }
  if (page.status === 'draft') out.push('spec-ready');
  if (page.status === 'ready') out.push('spec-develop');
  if (['ready', 'in_progress', 'review'].includes(page.status)) out.push('spec-draft');
  return out;
}

function sessionTargets(page: SessionPage): string[] {
  const root = page.rail.agents.find((a) => a.parent === null)?.id ?? page.shown;
  const out: string[] = [];
  if (page.shown === root) {
    out.push('reply-field', ...modes.map((mode) => `mode-${mode}`));
    out.push(page.reply.running && !page.reply.text.trim() ? 'stop' : 'send');
  } else out.push('back-to-root');
  for (const item of page.conversation.items) {
    switch (item.kind) {
      case 'thought':
        out.push(`thought-${item.id}`);
        break;
      case 'group':
        out.push(`group-${item.id}`);
        break;
      case 'sub-agents':
        out.push('sub-agents');
        if (item.open) out.push(...item.agents.map((id) => `sub-agent-${id}`));
        break;
      case 'report':
        out.push(`report-${item.id}`);
        break;
      case 'approval':
        if (!item.decision) out.push(`request-line-${item.number}`);
        break;
      case 'command':
        out.push(`command-${item.run}`);
        break;
    }
  }
  for (const row of railRows(page.rail))
    out.push(row.kind === 'agent' ? `rail-agent-${row.agent.id}` : `rail-ended-${row.parent}`);
  out.push(...page.rail.runs.map((run) => `run-${run.id}`));
  if (page.rail.workspace.spec) out.push('rail-spec');
  for (const request of page.rail.waiting)
    out.push(
      `request-details-${request.number}`,
      `request-deny-${request.number}`,
      `request-allow-${request.number}`,
    );
  // RunDrawer.svelte: Restart and Close, Stop while it runs.
  if (page.drawer) {
    out.push('run-restart', 'run-close');
    if (page.drawer.run.ending.kind === 'running') out.push('run-stop');
  }
  return out;
}

export function targets(state: WindowState): Set<string> {
  const page =
    state.page.kind === 'project'
      ? projectTargets(state.page)
      : state.page.kind === 'spec'
        ? specTargets(state.page)
        : sessionTargets(state.page);
  return new Set([...sidebarTargets(state), ...page]);
}

export function regions(state: WindowState): Set<string> {
  const out = ['top', 'sidebar', 'tree', 'main'];
  const { page } = state;
  if (page.kind === 'project') {
    out.push('project', 'composer', 'places', 'tasks');
    for (const card of page.places) {
      const name = card.place ?? strings.main;
      out.push(`place-${name}`);
      if (card.preparation !== 'ready' && card.steps.length > 0) out.push(`setup-${name}`);
    }
    if (page.runs.length > 0) out.push('runs');
    if (page.newWorkspace.open) out.push('new-workspace');
  } else if (page.kind === 'spec') {
    out.push('spec', 'spec-header', 'spec-behaviour');
    if (page.questions.length > 0)
      out.push('spec-questions', ...page.questions.map((each) => `spec-question-${each.id}`));
  } else {
    const root = page.rail.agents.find((a) => a.parent === null)?.id ?? page.shown;
    out.push('conversation', 'rail', 'agents', 'workspace');
    out.push(...(page.shown === root ? ['composer', 'mode', 'status'] : ['read-only']));
    if (page.conversation.items.some((item) => item.kind === 'sub-agents')) out.push('sub-agents');
    if (page.rail.runs.length > 0) out.push('runs');
    if (page.rail.waiting.length > 0) {
      out.push('waiting', ...page.rail.waiting.map((request) => `request-${request.number}`));
    }
    if (page.drawer) out.push('drawer', 'drawer-output');
  }
  // Toasts.svelte: the stack, always there, and each toast.
  out.push('toasts', ...(state.toasts ?? []).map((toast) => `toast-${toast.id}`));
  return new Set(out);
}

/** Memoised by state: the snapshots share their objects, and a check reads each many times. */
const cache = new WeakMap<WindowState, { targets: Set<string>; regions: Set<string> }>();

function drawn(state: WindowState) {
  let found = cache.get(state);
  if (!found) {
    found = { targets: targets(state), regions: regions(state) };
    cache.set(state, found);
  }
  return found;
}

export const hasTarget = (state: WindowState, name: string): boolean =>
  drawn(state).targets.has(name);

export const hasRegion = (state: WindowState, name: string): boolean =>
  drawn(state).regions.has(name);
