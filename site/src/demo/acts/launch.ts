/**
 * Act 1, Launch: a spec is made Ready and goes into development. The film opens on spec 7's page
 * (`drafting`, scene.ts), a Draft whose last question is open; the user answers it in their own
 * words, makes the spec Ready, and clicks "Launch development"; the workspace `spec-7` and its
 * session are made, the session rises into the tree, the page says In progress; the user opens
 * the session from the tree, and the act ends on `opening`, where act 2 starts.
 *
 * What happens when, from Flottille's sources, on its feat/specs branch (flottille-window
 * extensions/specs.rs unless said):
 * - `question_card`: an open question offers its options, the recommended one marked, its reason,
 *   and "Or in your own words" with Answer. `answer_text` takes the field's text, empties the
 *   field and asks `spec.answer`; the card's Answer is disabled while `answering`.
 * - flottille extensions/specs/mod.rs `answer`: the question closes and its answer becomes the
 *   next D, every option set aside for an answer in words. `SpecPage::answered` (`Then::Answer`):
 *   the toast "Answer sent", the question folds away, the decision unfolds; with no question open
 *   Ready is enabled and the line saying why folds away (`Spec::not_ready`, `can_ready`).
 * - `SpecPage::ready`: `moving` until the daemon answers; `Then::Ready`: the toast "Spec ready",
 *   the status Ready; Ready folds away, Launch development and Back to draft unfold.
 * - `SpecPage::develop`: the click sets `launching`, which disables the button "until the daemon
 *   answers", and asks `spec.develop`. specs/mod.rs `develop`: the daemon makes the workspace
 *   `spec-<n>`, starts the session for the user there (its first message the spec), puts the spec
 *   In progress, and only then answers; the tree hears of the session before the answer.
 *   `Then::Develop`: the toast "Development launched", the page In progress, Launch development
 *   folded away. The window does not open the session by itself: the user does, from the tree
 *   (crates/flottille/tests/window_specs.rs).
 * - flottille-ui toast.rs: a success leaves after `STAYS`; several stack, the newest on top.
 *
 * How long the daemon takes to answer is the film's.
 */
import { type Director, PACE } from '../player/director';
import type { Toast } from '../state';
import { strings } from '../strings';
import { invoiceSpec, specQuestion, specSession } from '../world';
import {
  answerField,
  developmentRow,
  dismiss,
  type Film,
  opened,
  opening,
  question,
  spec,
  TOAST_STAYS,
  toast,
} from './scene';

const d2 = invoiceSpec.decisions[1];

/** The toasts of the act, numbered in the window's stack. */
const said = {
  answer: {
    id: 1,
    kind: 'success',
    title: strings.answerSent,
    detail: strings.answerSentDetail(d2[0]),
  },
  ready: { id: 2, kind: 'success', title: strings.specReadyToast, detail: strings.specReadyDetail },
  launched: {
    id: 3,
    kind: 'success',
    title: strings.developmentLaunched,
    detail: strings.developmentLaunchedDetail(specSession.place),
  },
} as const satisfies Record<string, Toast>;

/**
 * The act's own clock over the director's: a toast said leaves `TOAST_STAYS` later, whatever the
 * script does meanwhile, so every wait (a pointer's travel included) goes through `go`.
 */
function staging(d: Director<Film>) {
  const leaving: { id: number; at: number }[] = [];
  const go = (ms: number) => {
    const end = d.now + ms;
    for (;;) {
      const next = leaving.filter((each) => each.at <= end).sort((a, b) => a.at - b.at)[0];
      if (!next) break;
      d.wait(next.at - d.now).set((s) => dismiss(s, next.id));
      leaving.splice(leaving.indexOf(next), 1);
    }
    d.wait(end - d.now);
  };
  /** The pointer goes for a target, and clicks it on arrival when asked. */
  const point = (target: string, options: { click?: boolean; duration?: number } = {}) => {
    const { click = false, duration = PACE.cursorDuration } = options;
    d.cursor(target, { click, duration, wait: false });
    go(duration + (click ? PACE.clickHold : 0));
  };
  const say = (toastSaid: Toast) => {
    d.set((s) => toast(s, toastSaid));
    leaving.push({ id: toastSaid.id, at: d.now + TOAST_STAYS });
  };
  /** Until every toast said has left. */
  const settle = () => go(Math.max(d.now, ...leaving.map((each) => each.at)) - d.now);
  return { go, point, say, settle };
}

export function launch(d: Director<Film>): void {
  const { go, point, say, settle } = staging(d);
  const id = specQuestion.id;

  // A Draft: one question open, which only the user can decide; Ready waits for its answer.
  d.chapter('launch').caption('launch.question');
  go(450);
  d.camera('spec-questions', { zoom: 1.45, duration: 900 });
  go(1130);

  // In their own words: the field, then the answer typed, and Answer.
  d.caption('launch.answer');
  point(`spec-question-${id}-text`, { click: true, duration: 550 });
  d.set((s) => ({ ...s, focus: 'spec-answer' }));
  go(80);
  d.type(answerField, d2[2], { speed: 37 });
  go(200);
  point(`spec-question-${id}-answer`, { click: true, duration: 450 });
  d.set((s) => question(answerField.write(s, ''), id, (each) => ({ ...each, answering: true })));
  go(300);

  // The daemon took it: the question folds away, D2 unfolds, Ready can be clicked.
  d.set((s) => ({
    ...spec(s, (page) => ({
      ...page,
      questions: page.questions.filter((each) => each.id !== id),
      decisions: [
        ...page.decisions,
        { id: d2[0], question: d2[1], decision: d2[2], setAside: d2[3] },
      ],
    })),
    focus: null,
  }));
  say(said.answer);
  d.camera(null, { duration: 700 });
  go(300);

  // Ready: the user's gesture alone.
  d.caption('launch.ready');
  point('spec-ready', { click: true, duration: 650 });
  d.set((s) => spec(s, (page) => ({ ...page, moving: true })));
  go(300);
  d.set((s) => spec(s, (page) => ({ ...page, moving: false, status: 'ready' })));
  say(said.ready);
  go(1090);

  // Launch development, clicked: disabled until the daemon answers.
  d.caption('launch.click');
  d.camera('spec-header', { zoom: 1.5, duration: 800 });
  point('spec-develop', { click: true, duration: 650 });
  d.set((s) => spec(s, (page) => ({ ...page, launching: true })));
  d.camera(null, { duration: 800 });
  go(1390);

  // The daemon made the workspace and started the session: it rises into the tree, on top.
  d.caption('launch.workspace');
  d.set((s) => ({
    ...s,
    sidebar: {
      ...s.sidebar,
      projects: s.sidebar.projects.map((project) =>
        project.name === opening.sidebar.projects[0]!.name
          ? { ...project, sessions: [developmentRow, ...project.sessions] }
          : project,
      ),
    },
  }));
  go(200);

  // Its answer: the spec is In progress, Launch development folds away, the toast says it.
  d.set((s) => spec(s, (page) => ({ ...page, status: 'in_progress', launching: false })));
  say(said.launched);
  go(1500);

  // The user opens the session from the tree: Specs' first message, the root at work.
  d.caption('launch.session');
  point(`session-${developmentRow.id}`, { click: true, duration: 700 });
  d.set((s) => ({ ...s, sidebar: { ...s.sidebar, selected: developmentRow.id }, page: opened }));

  // The toasts leave once their time is up; the window is then `opening`, where act 2 starts.
  settle();
  d.set(() => opening);
  d.hideCursor();
  go(200);
}
