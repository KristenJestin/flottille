import { describe, expect, it } from 'vitest';
import { filmTexts } from '../captions';
import {
  cameraRegions,
  check,
  cursorTargets,
  differences,
  generic,
  textsKnown,
  typedFields,
} from '../player/continuity';
import { type Director, director } from '../player/director';
import { stateAt } from '../player/timeline';
import type { RailRun, SessionPage, SpecPage, WaitingRequest } from '../state';
import { railRows } from '../window/rail';
import { agents, invoiceSpec, specAnswer, specSession } from '../world';
import {
  bellCountsWaiting,
  developByClick,
  filmRules,
  needsYouWhileWaiting,
  requestsOnce,
  runsEnd,
  toastsStay,
  userActsByClick,
} from './continuity';
import { hasRegion, hasTarget } from './has';
import { filmTimeline } from './index';
import {
  answerField,
  dismiss,
  drafting,
  type Film,
  opening,
  runs,
  session,
  spec,
  toast,
  waiting,
} from './scene';

const row = (state: Film) =>
  state.sidebar.projects
    .flatMap((project) => project.sessions)
    .find((session) => session.id === specSession.id);

const started = performance.now();
const timeline = filmTimeline();
const compiled = performance.now() - started;

/** The state an act ends on: just before the next chapter starts. */
const endOf = (id: string) => {
  const chapter = timeline.chapters.find((each) => each.id === id);
  if (!chapter) throw new Error(`no chapter ${id}`);
  return stateAt(timeline, chapter.end - 1e-6);
};

describe('the film', () => {
  it('compiles once, quickly', () => {
    console.info(
      `film: ${Math.round(timeline.duration)} ms, ${timeline.snapshots.length} snapshots, ` +
        `compiled in ${compiled.toFixed(1)} ms; chapters ${timeline.chapters
          .map((c) => `${c.id} ${Math.round(c.start)}–${Math.round(c.end)}`)
          .join(', ')}`,
    );
    expect(compiled).toBeLessThan(500);
    expect(timeline.chapters.map((chapter) => chapter.id)).toEqual([
      'launch',
      'split',
      'request',
      'run',
      'child',
    ]);
  });

  it('runs without a jump', () => {
    const rules = [
      ...generic<Film>(),
      cursorTargets(hasTarget),
      cameraRegions(hasRegion),
      typedFields([answerField]),
      ...(['en', 'fr'] as const).map((locale) =>
        textsKnown<Film>({
          captions: Object.keys(filmTexts[locale].captions),
          chapters: Object.keys(filmTexts[locale].chapters),
        }),
      ),
      ...filmRules,
    ];
    expect(check(timeline, rules)).toEqual([]);
  });

  it('opens on the page of a spec still a Draft, one question open', () => {
    const first = stateAt(timeline, 0);
    expect(first).toBe(drafting);
    expect(first.page).toMatchObject({ kind: 'spec', status: 'draft', launching: false });
    expect((first.page as SpecPage).questions).toHaveLength(1);
    expect(first.sidebar.selected).toBeNull();
    expect(row(first)).toBeUndefined();
    expect(first.toasts ?? []).toEqual([]);
  });

  it('types the answer, which becomes D2, then makes the spec Ready, then launches it', () => {
    const runs = timeline.typing[answerField.id] ?? [];
    expect(runs.map((run) => run.full)).toEqual([specAnswer]);
    expect(timeline.sounds.filter((sound) => sound.id === 'key').length).toBeGreaterThan(30);
    const pages = timeline.snapshots.flatMap(({ t, state }) =>
      state.page.kind === 'spec' ? [{ t, state, page: state.page as SpecPage }] : [],
    );
    const answered = pages.find(({ page }) => page.questions.length === 0)!;
    expect(answered.page.status).toBe('draft');
    expect(answered.page.decisions.at(-1)).toMatchObject({
      id: 'D2',
      decision: specAnswer,
      setAside: invoiceSpec.decisions[1][3],
    });
    expect(answered.t).toBeGreaterThan(runs[0]!.end);
    const ready = pages.find(({ page }) => page.status === 'ready')!;
    expect(ready.t).toBeGreaterThan(answered.t);
    expect(ready.state.toasts?.map((each) => each.title)).toEqual(['Answer sent', 'Spec ready']);
    // What the development's first message holds is the spec as it was made Ready.
    const message = (opening.page as SessionPage).conversation.items[0];
    expect(message?.kind === 'message' && message.text).toContain(
      `- **D2** ${invoiceSpec.decisions[1][1]} ${specAnswer} (set aside: `,
    );
  });

  it('ends its first act exactly where the second starts: the development session open', () => {
    const end = endOf('launch');
    expect(differences(end, opening)).toEqual([]);
    expect(end).toBe(opening);
    expect(stateAt(timeline, timeline.chapters[1]!.start).page.kind).toBe('session');
    const page = end.page as SessionPage;
    expect(end.sidebar.selected).toBe(specSession.id);
    expect(page.place).toBe(specSession.place);
    expect(page.conversation.items.map((item) => item.kind)).toEqual(['message']);
  });

  it('launches the development at a click, and says it once the daemon answers', () => {
    const launch = timeline.chapters.find((chapter) => chapter.id === 'launch')!;
    const during = timeline.snapshots.filter(({ t }) => t >= launch.start && t < launch.end);
    const specs = during.flatMap(({ t, state }) =>
      state.page.kind === 'spec' ? [{ t, state, page: state.page as SpecPage }] : [],
    );
    // Clicked: busy, Ready still; answered: In progress, the toast, the session in the tree.
    const busy = specs.find(({ page }) => page.launching);
    expect(busy?.page.status).toBe('ready');
    const answered = specs.find(({ page }) => page.status === 'in_progress');
    expect(answered?.page.launching).toBe(false);
    expect(answered!.t).toBeGreaterThan(busy!.t);
    const launched = answered?.state.toasts?.at(-1);
    expect(launched).toMatchObject({ kind: 'success', title: 'Development launched' });
    expect(launched?.detail).toContain(specSession.place);
    expect(row(answered!.state)).toMatchObject({ mark: 'running', place: specSession.place });
    // The session in the tree before the answer: started before the daemon answered.
    const listed = specs.find(({ state }) => row(state));
    expect(listed!.t).toBeLessThan(answered!.t);
  });

  it('ends its second act where the third starts: the session, a worker running, one ended', () => {
    const end = endOf('split');
    expect(end.page.kind).toBe('session');
    const page = end.page as SessionPage;
    expect(page.reply).toMatchObject({
      mode: 'auto',
      running: true,
      status: 'Thinking…',
      text: '',
    });
    expect(page.rail.waiting).toEqual([]);
    const state = Object.fromEntries(page.rail.agents.map((a) => [a.id, a.state]));
    expect(state).toEqual({
      [agents.root]: 'running',
      [agents.api]: 'running',
      [agents.web]: 'completed',
    });
    expect(
      railRows(page.rail).map((row) => (row.kind === 'agent' ? row.agent.id : 'ended')),
    ).toEqual([agents.root, agents.api, 'ended']);
    expect(page.conversation.items.map((item) => item.id)).toEqual([
      'm1',
      'g0',
      't1',
      'g1',
      's1',
      'r1',
    ]);
  });

  it('ends its third act with the request allowed: nothing waits, the command allowed by you', () => {
    const end = endOf('request');
    const page = end.page as SessionPage;
    expect(end.top.bell).toBe(0);
    expect(page.rail.waiting).toEqual([]);
    expect(page.rail.runs).toEqual([]);
    expect(page.reply).toMatchObject({ running: true, status: 'Thinking…' });
    expect(page.conversation.items.map((item) => item.id)).toEqual([
      'm1',
      'g0',
      't1',
      'g1',
      's1',
      'r1',
      't2',
      'g2',
      't3',
      'c1',
    ]);
    expect(page.conversation.items.at(-1)).toMatchObject({
      kind: 'command',
      line: 'pnpm test',
      allowedBy: 'you',
      ending: { kind: 'exited', code: 0 },
    });
    expect(row(end)?.mark).toBe('running');
  });

  it('asks once: the request waits, the bell counts it, the root and its session need you', () => {
    const request = timeline.chapters.find((chapter) => chapter.id === 'request')!;
    const waits = timeline.snapshots.filter(
      ({ t, state }) =>
        t >= request.start &&
        t < request.end &&
        state.page.kind === 'session' &&
        state.page.rail.waiting.length > 0,
    );
    expect(waits.length).toBeGreaterThan(0);
    const { state } = waits[0]!;
    const page = state.page as SessionPage;
    expect(state.top.bell).toBe(1);
    expect(page.rail.waiting[0]).toMatchObject({
      number: 1,
      asked: 'Run pnpm test',
      call: 'pnpm test',
      source: 'asked by the conversation · #1',
    });
    expect(page.rail.agents.find((a) => a.id === agents.root)?.state).toBe('needs-you');
    expect(row(state)?.mark).toBe('needs-you');
  });

  it('ends its fourth act on the conversation, the run ended, nothing open, the pointer hidden', () => {
    const end = stateAt(timeline, timeline.duration);
    const page = end.page as SessionPage;
    expect(page.shown).toBe(agents.root);
    expect(page.drawer).toBeNull();
    expect(page.rail.waiting).toEqual([]);
    expect(end.top.bell).toBe(0);
    expect(page.rail.runs).toHaveLength(1);
    expect(page.rail.runs[0]).toMatchObject({
      line: 'pnpm test',
      task: 'test',
      ending: { kind: 'exited', code: 0 },
    });
    expect(page.reply.running).toBe(false);
    expect(row(end)).toMatchObject({ mark: 'running', commands: 0 });
    expect(timeline.cursor.shown.at(-1)?.value).toBe(false);
    const run = timeline.chapters.find((chapter) => chapter.id === 'run')!;
    const drawers = timeline.snapshots.flatMap(({ t, state }) =>
      t >= run.start && t < run.end && state.page.kind === 'session' && state.page.drawer
        ? [state.page.drawer.output.length]
        : [],
    );
    expect(new Set(drawers).size).toBeGreaterThan(3);
  });

  it('is the same film from the same seed', () => {
    expect(JSON.stringify(filmTimeline())).toBe(JSON.stringify(timeline));
  });
});

describe('the film’s own rules', () => {
  const scripted = (script: (d: Director<Film>) => void) => {
    const d = director(opening);
    script(d);
    return d.wait(10).compile();
  };
  const messages = (issues: { message: string }[]) => issues.map((issue) => issue.message);
  const card: WaitingRequest = {
    number: 1,
    asked: 'Run make',
    call: 'make',
    base: false,
    judgement: null,
    why: null,
    source: null,
    open: false,
    busy: false,
  };
  const run = (ending: RailRun['ending']): RailRun => ({
    id: 'r',
    line: 'make',
    task: 'build',
    by: null,
    ending,
    time: '1.0s',
    last: '',
  });

  it('see a bell that does not count what waits, and a root that does not need you', () => {
    const t = scripted((d) =>
      d.wait(10).set((s) => (s.page.kind === 'session' ? { ...s, top: { bell: 1 } } : s)),
    );
    expect(messages(bellCountsWaiting(t))).toContain('the bell says 1, 0 wait in the rail');
    const asked = scripted((d) => d.wait(10).set((s) => waiting(s, () => [card])));
    expect(needsYouWhileWaiting(asked).length).toBeGreaterThan(0);
  });

  it('see a request that leaves unanswered, then waits again', () => {
    const t = scripted((d) =>
      d
        .wait(10)
        .set((s) => waiting(s, () => [card]))
        .wait(700)
        .set((s) => waiting(s, () => []))
        .wait(700)
        .set((s) => waiting(s, () => [card])),
    );
    expect(messages(userActsByClick(t))).toContain('request #1 left with no answer sent');
    expect(messages(requestsOnce(t))).toContain('request #1 waits again');
  });

  it('see a launch with no click, a session opened with none, a toast gone too soon', () => {
    const t = (() => {
      const d = director(drafting);
      d.wait(10)
        .set((s) => spec(s, (page) => ({ ...page, launching: true })))
        .wait(10)
        .set((s) =>
          toast(
            spec(s, (page) => ({ ...page, launching: false, status: 'in_progress' })),
            { id: 1, kind: 'success', title: 'x', detail: null },
          ),
        )
        .wait(700)
        .set((s) => dismiss({ ...s, page: opening.page }, 1));
      return d.wait(10).compile();
    })();
    expect(messages(developByClick(t))).toEqual([
      'a launch without a click on it',
      `${specSession.id} opened without a click`,
    ]);
    expect(messages(toastsStay(t))).toEqual(['toast 1 left after 700 ms']);
  });

  it('see a run that runs again, and a drawer that opens with no click', () => {
    const t = scripted((d) =>
      d
        .wait(10)
        .set((s) => runs(s, () => [run({ kind: 'exited', code: 0 })]))
        .wait(10)
        .set((s) => runs(s, () => [run({ kind: 'running' })]))
        .wait(10)
        .set((s) =>
          session(s, (page) => ({
            ...page,
            drawer: {
              run: { ...run({ kind: 'running' }), by: 'you' },
              where: 'main',
              ago: '1.0s',
              output: [],
            },
          })),
        ),
    );
    expect(messages(runsEnd(t))).toContain('run r ended, then ran again');
    expect(messages(userActsByClick(t))).toContain('the drawer of r without a click on it');
  });
});
