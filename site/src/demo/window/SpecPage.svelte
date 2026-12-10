<script lang="ts">
  /**
   * A spec's page, on Flottille's feat/specs branch (flottille-window extensions/specs.rs,
   * `SpecPage::render`): in one column 880 px wide at most, its header (the crumb back to the
   * project's Specs, the title, its status said once in a chip under it, its tickets), its gestures
   * (Ready while a Draft, Launch development while Ready, Back to draft from Ready on), then the
   * spec: Problem, Expected behaviour, Decisions, Out of scope when it has some, What the agent
   * found, and the Sessions that worked on it.
   *
   * Opened, its blocks enter one after the other (`enter(key("header"), 0, …)`, the questions 1,
   * the problem 2, the behaviour 3, the decisions 4, out of scope 5, what was found 6, the sessions
   * 7). A status that changes fades back in (`changing("spec-status-words", …)`); a gesture that no
   * longer applies folds away and one that comes unfolds (`presence("spec-develop-block", …)`), and
   * so do the line saying why Ready cannot be clicked, an answered question's card with its section
   * (`presence("spec-questions-block", …)`, here at once rather than the card then its section) and
   * a decision that comes (`Listing`). A gesture is disabled from its click until the daemon
   * answers (`moving`, `launching`, a question's `answering`), which fades over HOVER (button.rs).
   *
   * The ticket's lines (the mode "the ticket is the spec") and the departures are not drawn: the
   * film's spec has no ticket.
   */
  import type { Focus, SpecPage } from '../state';
  import { strings } from '../strings';
  import Button from './Button.svelte';
  import Icon from './Icon.svelte';
  import { changing, enter, unfold, useFilm } from './motion';

  let { page, focus = null }: { page: SpecPage; focus?: Focus } = $props();

  const film = useFilm();

  const draft = $derived(page.status === 'draft');
  /** `Spec::not_ready`, and `can_ready`: a Draft, nothing asked, no question open, a C at least. */
  const why = $derived(
    draft ? strings.notReady(page.questions.length, page.behaviour.length) : null,
  );
  const canReady = $derived(draft && !page.moving && why === null);
  /** The first open question's text answer, as typed so far (`answerField`, scene.ts). */
  const typed = $derived(film.text('spec-answer', page.questions[0]?.answer ?? ''));
  const developable = $derived(page.status === 'ready');
  const sendable = $derived(['ready', 'in_progress', 'review'].includes(page.status));
  const status = $derived(strings.specStatus[page.status]);
</script>

<div class="frame">
  <div class="scroll" data-camera-region="spec">
    <div class="column">
      <div class="head" data-camera-region="spec-header" in:enter|global={{ film, index: 0 }}>
        <header class="header">
          <span class="crumb hoverable" data-cursor-target="spec-crumb">{strings.specCrumb(page.project)}</span>
          <h1 class="title">{page.title}</h1>
          <div class="below">
            {#key status}
              <span class="status" in:changing={{ film }}>{status}</span>
            {/key}
            {#if page.tickets.length > 0}
              <span class="tickets">{strings.specTickets(page.tickets)}</span>
            {/if}
          </div>
        </header>
        <div class="gesture-block">
        <div class="gestures">
          {#if draft}
            <span class="block" transition:unfold={{ film }}>
              <Button
                kind="primary"
                label={strings.specReady}
                disabled={!canReady}
                target="spec-ready"
              />
            </span>
          {/if}
          {#if developable}
            <span class="block" transition:unfold={{ film }}>
              <Button
                kind="primary"
                label={strings.specDevelop}
                disabled={page.launching}
                target="spec-develop"
              />
            </span>
          {/if}
          {#if sendable}
            <span class="block" transition:unfold={{ film }}>
              <Button kind="secondary" label={strings.specDraft} target="spec-draft" />
            </span>
          {/if}
        </div>
        {#if why}
          <p class="why" transition:unfold={{ film }}>{why}</p>
        {/if}
        </div>
      </div>

      {#if page.questions.length > 0}
        <section
          class="section"
          data-camera-region="spec-questions"
          in:enter|global={{ film, index: 1 }}
          out:unfold={{ film }}
        >
          <div class="section-head">
            <h2 class="section-title">{strings.specQuestions}</h2>
            <span class="count">{page.questions.length}</span>
          </div>
          <p class="sentence">{strings.specQuestionsSentence}</p>
          {#each page.questions as question, at (question.id)}
            {@const id = `spec-question-${question.id}`}
            {@const answer = at === 0 ? typed : question.answer}
            {@const focused = at === 0 && focus === 'spec-answer'}
            <div class="question" data-camera-region={id}>
              <p class="question-text">{question.text}</p>
              <div class="options">
                {#each question.options as option, n (option)}
                  <div
                    class={['option', 'hoverable', { recommended: option === question.recommended }]}
                    data-cursor-target={`${id}-option-${n + 1}`}
                  >
                    <span class="option-text">{option}</span>
                    {#if option === question.recommended}
                      <span class="recommended-tag">{strings.recommended}</span>
                    {/if}
                  </div>
                {/each}
              </div>
              <p class="reason">{strings.recommendedBecause(question.reason)}</p>
              <div class="own">
                <div class="field">
                  <span class="label">{strings.ownWords}</span>
                  <span class="input" data-cursor-target={`${id}-text`}
                    >{#if answer}{answer}{:else if !focused}<span class="placeholder"
                          >{strings.anotherAnswer}</span
                        >{/if}{#if focused}<span class="caret"></span>{/if}</span
                  >
                </div>
                <Button
                  kind="secondary"
                  label={strings.answer}
                  disabled={question.answering}
                  target={`${id}-answer`}
                />
              </div>
            </div>
          {/each}
        </section>
      {/if}

      <section class="section" in:enter|global={{ film, index: 2 }}>
        <div class="section-head"><h2 class="section-title">{strings.specProblem}</h2></div>
        <p class="sentence">{strings.specProblemSentence}</p>
        <p class={['paragraph', { none: !page.problem.trim() }]}>
          {page.problem.trim() || strings.notWrittenYet}
        </p>
      </section>

      <section class="section" data-camera-region="spec-behaviour" in:enter|global={{ film, index: 3 }}>
        <div class="section-head">
          <h2 class="section-title">{strings.specBehaviour}</h2>
          <span class="count">{page.behaviour.length}</span>
        </div>
        <p class="sentence">{strings.specBehaviourSentence}</p>
        {#if page.behaviour.length === 0}
          <p class="paragraph none">{strings.notWrittenYet}</p>
        {:else}
          <div class="lines">
            {#each page.behaviour as line (line.id)}
              <div class="numbered">
                <span class="number">{line.id}</span>
                <span class="text">{line.text}</span>
              </div>
            {/each}
          </div>
        {/if}
      </section>

      <section class="section" in:enter|global={{ film, index: 4 }}>
        <div class="section-head">
          <h2 class="section-title">{strings.specDecisions}</h2>
          <span class="count">{page.decisions.length}</span>
        </div>
        <p class="sentence">{strings.specDecisionsSentence}</p>
        {#if page.decisions.length === 0}
          <p class="paragraph none">{strings.notWrittenYet}</p>
        {:else}
          <div class="lines">
            {#each page.decisions as decision (decision.id)}
              <div class="numbered" in:unfold={{ film }}>
                <span class="number">{decision.id}</span>
                <span class="text">
                  {decision.decision}
                  <span class="under">{strings.specDecisionBelow(decision.question, decision.setAside)}</span>
                </span>
              </div>
            {/each}
          </div>
        {/if}
      </section>

      {#if page.outOfScope.length > 0}
        <section class="section" in:enter|global={{ film, index: 5 }}>
          <div class="section-head"><h2 class="section-title">{strings.specOutOfScope}</h2></div>
          <p class="sentence">{strings.specOutOfScopeSentence}</p>
          <div class="lines">
            {#each page.outOfScope as line, i (i)}
              <div class="numbered">
                <span class="number"></span>
                <span class="text">
                  {line.text}
                  {#if line.why}<span class="under">{line.why}</span>{/if}
                </span>
              </div>
            {/each}
          </div>
        </section>
      {/if}

      <section class="section" in:enter|global={{ film, index: 6 }}>
        <div class="section-head"><h2 class="section-title">{strings.specFound}</h2></div>
        <p class="sentence">{strings.specFoundSentence}</p>
        <div class="lines">
          <p class={['paragraph', { none: !page.notes.trim() }]}>
            {page.notes.trim() || strings.notWrittenYet}
          </p>
          {#each page.verification as line (line.id)}
            <div class="numbered">
              <span class="number">{line.id}</span>
              <span class="text">{line.text}</span>
            </div>
          {/each}
        </div>
      </section>

      <section class="section" in:enter|global={{ film, index: 7 }}>
        <div class="section-head">
          <h2 class="section-title">{strings.specSessions}</h2>
          <span class="count">{page.sessions.length}</span>
        </div>
        <p class="sentence">{strings.specSessionsSentence}</p>
        {#if page.sessions.length > 0}
          <div class="list">
            {#each page.sessions as session (session.id)}
              <div class="list-row">
                <span class="leading"><Icon name="agents" class="faint" /></span>
                <span class="body">
                  <span class="row-title">{session.title}</span>
                  <span class="row-line">{strings.writesTheSpec}</span>
                </span>
              </div>
            {/each}
          </div>
        {/if}
      </section>
    </div>
  </div>
</div>

<style>
  .frame {
    position: relative;
    width: 100%;
    height: 100%;
  }
  .scroll {
    width: 100%;
    height: 100%;
    overflow: hidden;
  }
  /* `SpecPage::render`: max_w(COLUMN + 2 × XXL), px XXL, pt XXL, pb XXXL, gap XXL. */
  .column {
    max-width: calc(var(--w-width-column) + 2 * var(--w-space-xxl));
    width: 100%;
    margin: 0 auto;
    padding: var(--w-space-xxl) var(--w-space-xxl) var(--w-space-xxxl);
    display: flex;
    flex-direction: column;
    gap: var(--w-space-xxl);
  }
  .column :global(.faint) {
    color: var(--w-faint);
  }
  /* The header's block: the header, the gestures, LG between them. */
  .head {
    display: flex;
    flex-direction: column;
    gap: var(--w-space-lg);
  }
  /* page.rs `PageHeader`: the crumb 13 px faint, 2 px over the title; what is below 10 px under. */
  .header {
    display: flex;
    flex-direction: column;
  }
  .crumb {
    align-self: flex-start;
    margin-bottom: var(--wd-gap-2);
    font-size: var(--wd-text-13);
    color: var(--w-faint);
  }
  .crumb:global([data-hover]) {
    background: transparent;
    color: var(--w-text);
  }
  .title {
    margin: 0;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--wd-text-22);
    line-height: var(--wd-leading-title);
    font-weight: var(--w-weight-semibold);
  }
  .below {
    margin-top: var(--wd-gap-10);
    display: flex;
    align-items: center;
    gap: var(--w-space-md);
  }
  /* The status chip: px SM, rounded 6, a line2 round it, 12 px mute. */
  .status {
    padding: 0 var(--w-space-sm);
    border: 1px solid var(--w-line2);
    border-radius: var(--wd-spec-status-radius);
    font-size: var(--wd-text-12);
    color: var(--w-mute);
  }
  .tickets {
    font-size: var(--wd-text-12-5);
    color: var(--w-faint);
  }
  /* The gestures: one row, SM between the buttons; why Ready cannot be clicked SM under them. */
  .gestures {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .block {
    display: flex;
  }
  .gesture-block {
    display: flex;
    flex-direction: column;
  }
  /* `presence_of("spec-ready-why-block", …).gap(SM)`: its gap folds with it. */
  .why {
    margin: 0;
    padding-top: var(--w-space-sm);
    font-size: var(--wd-text-12-5);
    color: var(--w-mute);
  }
  /* `question_card`: LG inside, MD between its parts, rounded 12, on the card, a line round it. */
  .question {
    padding: var(--w-space-lg);
    display: flex;
    flex-direction: column;
    gap: var(--w-space-md);
    border: 1px solid var(--w-line);
    border-radius: var(--w-radius-card);
    background: var(--w-card);
  }
  .question-text {
    margin: 0;
    font-size: var(--w-text-body);
  }
  .options {
    display: flex;
    flex-direction: column;
    gap: var(--w-space-sm);
  }
  /* An option: px MD, py SM, rounded 8, a line round it, the running ink round the recommended. */
  .option {
    padding: var(--w-space-sm) var(--w-space-md);
    border: 1px solid var(--w-line);
    border-radius: var(--wd-spec-option-radius);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    font-size: var(--wd-text-13);
  }
  .option.recommended {
    border-color: var(--w-run);
  }
  .option-text {
    flex: 1;
    min-width: 0;
  }
  .recommended-tag {
    flex: none;
    font-size: var(--wd-text-11-5);
    color: var(--w-run);
  }
  .reason {
    margin: 0;
    font-size: var(--wd-text-12-5);
    color: var(--w-mute);
  }
  /* Its own words: the field, then Answer, SM apart, at the bottom of the row. */
  .own {
    display: flex;
    align-items: flex-end;
    gap: var(--w-space-sm);
  }
  /* field.rs `Field`: its label over the control, 6 px apart. */
  .field {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--wd-gap-6);
  }
  .label {
    font-size: var(--wd-text-12-5);
    line-height: var(--wd-leading-field-label);
    font-weight: var(--w-weight-medium);
  }
  /* project_settings.rs `field_frame`: 32 px, px MD, rounded 8, on the field, line2, mono 12.5. */
  .input {
    height: var(--wd-spec-field);
    padding: 0 var(--w-space-md);
    border: 1px solid var(--w-line2);
    border-radius: var(--wd-spec-option-radius);
    background: var(--w-field);
    display: flex;
    align-items: center;
    overflow: hidden;
    white-space: pre;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12-5);
    line-height: var(--wd-mono-leading-12-5);
  }
  .placeholder {
    color: var(--w-faint);
  }
  .caret {
    flex: none;
    width: 1px;
    height: var(--wd-mono-leading-12-5);
    background: var(--w-text);
  }
  /* page.rs `Section`: a 30 px title row, its sentence 6 px closer, its content 12 px under. */
  .section {
    display: flex;
    flex-direction: column;
    gap: var(--w-space-md);
  }
  .section-head {
    min-height: var(--wd-section-head);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
  }
  .section-title {
    margin: 0;
    font-size: var(--w-text-body);
    font-weight: var(--w-weight-semibold);
  }
  .count {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  .sentence {
    margin: var(--wd-section-sentence-pull) 0 0;
    max-width: var(--wd-section-sentence);
    font-size: var(--wd-text-13);
    color: var(--w-mute);
  }
  /* `paragraph`: 13 px; faint when it is not written yet. */
  .paragraph {
    margin: 0;
    font-size: var(--wd-text-13);
  }
  .paragraph.none {
    color: var(--w-faint);
  }
  /* `block`: MD between its lines. */
  .lines {
    display: flex;
    flex-direction: column;
    gap: var(--w-space-md);
  }
  /* `numbered`: the number in a 32 px faint column, MD before the text; what is under it 12.5 mute. */
  .numbered {
    display: flex;
    gap: var(--w-space-md);
    font-size: var(--wd-text-13);
  }
  .number {
    flex: none;
    width: var(--wd-spec-number);
    color: var(--w-faint);
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--w-space-xs);
  }
  .under {
    font-size: var(--wd-text-12-5);
    color: var(--w-mute);
  }
  /* rows.rs `ListCard` and its `ListRow`: the session that wrote the spec. */
  .list {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--w-line);
    border-radius: var(--w-radius-card);
    background: var(--w-card);
  }
  .list-row {
    min-height: var(--wd-list-row-min);
    padding: var(--wd-list-row-y) var(--w-space-sm) var(--wd-list-row-y) var(--wd-pad-14);
    display: flex;
    align-items: center;
    gap: var(--w-space-md);
  }
  .leading {
    width: var(--wd-mark);
    flex: none;
    display: flex;
    justify-content: center;
  }
  .body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--wd-gap-1);
  }
  .row-title {
    font-weight: var(--w-weight-medium);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .row-line {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--wd-text-12-5);
    color: var(--w-mute);
  }
</style>
