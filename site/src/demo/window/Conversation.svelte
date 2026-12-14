<script lang="ts">
  /**
   * One agent's conversation (flottille-window session.rs, `ConversationView` and `Row::render`):
   * a column 780 px wide at most, 18 px between its rows, following its end. A message the agent
   * was sent is a bubble on the right; what it said, its thoughts, the line of a group of its
   * work, the sub-agents it launched, a report, a request that reached the user and a command's
   * result are each drawn as the window draws them.
   *
   * It follows the end as the window does: when the rows are taller than the room, the last ones
   * show and the first ones are cut above; when they are not, they start at the top.
   *
   * A row enters when it first shows (`ConversationView::row_element`: `enter(…, 0, row)`), the
   * rows of a page just opened too; a group's line, the folded steps' and the sub-agents' fade back
   * in as their words change (`changing`); a report's body or a thought's folds (`presence`).
   */
  import type { Conversation, RailAgent } from '../state';
  import { strings } from '../strings';
  import Icon from './Icon.svelte';
  import Markdown from './Markdown.svelte';
  import { changing, enter, unfold, useFilm } from './motion';
  import Pill from './Pill.svelte';
  import RunMark from './RunMark.svelte';
  import StateIcon from './StateIcon.svelte';

  interface Props {
    conversation: Conversation;
    /** The tree's agents, which the sub-agents card lists. */
    agents: readonly RailAgent[];
  }

  let { conversation, agents }: Props = $props();

  const film = useFilm();

  const agent = (id: string) => agents.find((a) => a.id === id);
  const counts = (ids: readonly string[]) => {
    const states = ['completed', 'running', 'waiting', 'idle', 'stopped', 'failed'] as const;
    return states.map((s) => [s, ids.filter((id) => agent(id)?.state === s).length] as [typeof s, number]);
  };
</script>

<div class="follow" data-camera-region="conversation">
  <div class="items">
    {#each conversation.items as item (item.id)}
      <div class="item" data-item={item.kind} data-id={item.id} in:enter|global={{ film }}>
        {#if item.kind === 'message'}
          <div class="said end">
            <div class="bubble">
              {#if item.from}<div class="from">{item.from}</div>{/if}
              <div class="bubble-text"><Markdown text={item.text} /></div>
            </div>
            <div class="said-line"></div>
          </div>
        {:else if item.kind === 'text'}
          <div class="said">
            <div class="reply">
              {#if item.author}
                <div class="author">
                  <span class="letter">{item.author.charAt(0).toUpperCase()}</span>
                  <span>{item.author}</span>
                </div>
              {/if}
              <Markdown text={item.text} />
            </div>
            <div class="said-line"></div>
          </div>
        {:else if item.kind === 'thought'}
          <div class="thought">
            <div class="thought-head" data-cursor-target={`thought-${item.id}`}>
              <span class={{ pulsing: item.running }}
                >{item.running ? strings.thinking : item.time ? strings.thoughtFor : strings.thought}</span
              >
              {#if item.time}<span class="timer">{item.time}</span>{/if}
              <Icon name="chevron" size="var(--wd-glyph-12)" turn={item.open ? 0 : -90} />
            </div>
            {#if item.open}<div class="thought-text" transition:unfold={{ film }}><Markdown text={item.text} muted /></div>{/if}
          </div>
        {:else if item.kind === 'group'}
          {@const said = strings.groupLine(item.steps, item.kinds, item.failed, item.running, item.time)}
          <div class="line" data-cursor-target={`group-${item.id}`}>
            <Icon name="chevron" size="var(--wd-glyph-12)" turn={-90} />
            {#key said}<span class="line-said" in:changing={{ film }}>{said}</span>{/key}
          </div>
        {:else if item.kind === 'steps'}
          {@const last = item.calls[item.calls.length - 1]}
          {@const runningCalls = item.calls.filter((c) => c.state === 'running').length}
          {#if item.open}
            <div class="card">
              <div class="card-head">
                <span class="card-title"
                  >{strings.agentSteps}<Icon name="chevron" size="var(--wd-glyph-12)" class="faint" /></span
                >
                <span class="card-meta"
                  >{strings.stepsMeta(item.calls.length - runningCalls, item.calls.length, runningCalls)}</span
                >
              </div>
              <div class="steps">
                {#each item.calls as call (call.id)}
                  <div class="step">
                    <StateIcon
                      state={call.state === 'running'
                        ? 'running'
                        : call.state === 'failed'
                          ? 'failed'
                          : call.state === 'interrupted'
                            ? 'stopped'
                            : 'completed'}
                    />
                    <span class="step-body">
                      <span class="step-name"
                        >{call.name}{#if call.allowedBy}<span class="allowed">{strings.allowedBy(call.allowedBy)}</span
                          >{/if}</span
                      >
                      <span class="step-args">{call.args}</span>
                    </span>
                    <span class="step-time">{call.time ?? '…'}</span>
                  </div>
                {/each}
              </div>
            </div>
          {:else if last}
            {@const said = strings.stepsLine(
              item.calls.length,
              last.name,
              item.calls.map((c) => c.allowedBy),
            )}
            <div class="line">
              <Icon name="chevron" size="var(--wd-glyph-12)" turn={-90} />
              {#key said}<span class="line-said" in:changing={{ film }}>{said}</span>{/key}
            </div>
          {/if}
        {:else if item.kind === 'sub-agents'}
          {@const listed = item.agents.map(agent).filter((a) => a !== undefined)}
          {@const said = item.open
            ? strings.subAgents
            : strings.subAgentsLine(counts(item.agents), item.agents.length)}
          <div class="card" data-camera-region="sub-agents">
            <div class="card-head">
              <span class="card-title" data-cursor-target="sub-agents">
                {#key said}<span in:changing={{ film }}>{said}</span>{/key}
                <Icon name="chevron" size="var(--wd-glyph-12)" turn={item.open ? 0 : -90} class="faint" />
              </span>
              <span class="card-meta">{strings.launchedBy(item.by)}</span>
            </div>
            {#if item.open}
              <div class="card-block sub-list" transition:unfold={{ film }}>
                {#each listed as child (child.id)}
                  <div class="sub-row" data-cursor-target={`sub-agent-${child.id}`}>
                    <span class="sub-mark"><StateIcon state={child.state} /></span>
                    <span class="sub-title">
                      <span class="sub-name">{child.name}</span>
                      <span class="sub-detail">{child.provider} · {child.model}</span>
                    </span>
                    <span class="sub-meta">{child.doing}</span>
                    <!-- `ListRow::trailing`: its slot stays, and its gap, when the pill is quiet. -->
                    <span class="sub-trailing"><Pill state={child.state} quietRunning quietNeedsYou /></span>
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {:else if item.kind === 'report'}
          <div class="card">
            <div class="card-head">
              <span class="card-title" data-cursor-target={`report-${item.id}`}>
                {strings.reportFrom(item.from)}
                <Icon name="chevron" size="var(--wd-glyph-12)" turn={item.open ? 0 : -90} class="faint" />
              </span>
            </div>
            {#if item.open}
              <div class="card-block report-text" transition:unfold={{ film }}><Markdown text={item.text} /></div>
            {/if}
          </div>
        {:else if item.kind === 'approval'}
          <!-- `render_card`: the waiting line folds away and the record unfolds in its place. -->
          {#if item.decision}
            <div class="record" transition:unfold={{ film }}>
              {strings.record(item.decision, item.asked, item.asker, item.number)}
            </div>
          {:else}
            <div
              class={['approval', { base: item.base }]}
              data-cursor-target={`request-line-${item.number}`}
              transition:unfold={{ film }}
            >
              <span class="approval-dot"></span>
              <span class="approval-said">{strings.requestLine(item.number, item.asked)}</span>
              <span class="approval-where">{strings.inTheRail}</span>
            </div>
          {/if}
        {:else if item.kind === 'command'}
          <div class="command" data-cursor-target={`command-${item.run}`}>
            <Icon name="terminal" size="var(--wd-glyph-13)" class="faint" />
            <span class="command-line">{item.line}</span>
            {#if item.allowedBy}<span class="allowed">{strings.allowedBy(item.allowedBy)}</span>{/if}
            <span class={['exit', item.ending.kind === 'exited' && item.ending.code === 0 ? 'ok' : 'fail']}>
              <RunMark ending={item.ending} />{strings.ending(item.ending)}
            </span>
            {#if item.time}<span class="seconds">{item.time}</span>{/if}
          </div>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  /* Follows the end: in a reversed column, the rows' own margin takes the room left above. */
  .follow {
    height: 100%;
    overflow: hidden;
    display: flex;
    flex-direction: column-reverse;
  }
  .items {
    margin-bottom: auto;
    width: 100%;
    max-width: var(--wd-column);
    margin-inline: auto;
    padding: var(--w-space-xxl) var(--w-space-xxl) 0;
    display: flex;
    flex-direction: column;
  }
  .item {
    padding-bottom: var(--wd-row-gap);
  }
  .item:last-child {
    padding-bottom: var(--wd-last-gap);
  }
  .items :global(.faint) {
    color: var(--w-faint);
  }
  /* `said`: the row, then its unseen line of time and Copy, which keeps its room. */
  .said {
    display: flex;
    flex-direction: column;
  }
  .said.end {
    align-items: flex-end;
  }
  .said-line {
    height: var(--wd-said-line);
    margin-top: var(--w-space-xs);
  }
  /* `Block::Message`: the bubble, rounded 14 but where it points from. */
  .bubble {
    max-width: var(--wd-bubble);
    padding: var(--w-space-sm);
    display: flex;
    flex-direction: column;
    gap: var(--w-space-sm);
    background: var(--w-card2);
    border-radius: var(--wd-bubble-radius) var(--wd-bubble-radius) var(--wd-bubble-tail)
      var(--wd-bubble-radius);
  }
  .from {
    display: flex;
    justify-content: flex-end;
    padding: 0 var(--w-space-sm);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-faint);
  }
  .bubble-text {
    padding: var(--w-space-xs) var(--w-space-sm);
  }
  /* `Block::Text`. */
  .reply {
    max-width: var(--wd-reply-text);
  }
  .author {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    margin-bottom: var(--wd-gap-5);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-faint);
  }
  .letter {
    width: var(--wd-avatar);
    height: var(--wd-avatar);
    border-radius: var(--wd-avatar-radius);
    background: var(--w-text);
    color: var(--w-bg);
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: var(--wd-text-10);
    line-height: var(--wd-mono-leading-10);
    font-weight: var(--w-weight-semibold);
  }
  /* `Block::Thought`. */
  .thought-head {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    font-size: var(--wd-text-13);
    color: var(--w-faint);
  }
  /* reveal.rs `PulsingLabel`: its ink goes from faint to text and back once a pulse. */
  .pulsing {
    animation: think var(--wd-pulse-period) ease-in-out infinite;
  }
  @media (prefers-reduced-motion: reduce) {
    .pulsing {
      animation: none;
    }
  }
  .timer {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    line-height: var(--wd-mono-leading-12);
  }
  .thought-text {
    margin: var(--w-space-sm) 0 0 var(--wd-thought-indent);
    padding-left: var(--w-space-lg);
    border-left: 1px solid var(--w-line);
    font-size: var(--wd-text-13);
  }
  /* `render_group_line` and the folded steps: mono 12, faint, a chevron. */
  .line {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    padding: var(--w-space-xs) 0;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    line-height: var(--wd-mono-leading-12);
    color: var(--w-faint);
  }
  .line-said {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  /* flottille-ui card.rs `Card`. */
  .card {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--w-line);
    border-radius: var(--w-radius-card);
    background: var(--w-card);
  }
  .card-head {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    padding: var(--wd-card-head-y) var(--wd-pad-14);
    font-size: var(--wd-text-13);
    font-weight: var(--w-weight-medium);
  }
  .card-title {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    overflow: hidden;
    white-space: nowrap;
    color: var(--w-mute);
  }
  .card-meta {
    flex: none;
    margin-left: auto;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    font-weight: normal;
    color: var(--w-faint);
  }
  .card-block {
    border-top: 1px solid var(--w-line);
  }
  .sub-list {
    padding: var(--w-space-xs);
  }
  /* rows.rs `ListRow`, not in a card: 10 px apart, 10 × 8 of padding, rounded 8. */
  .sub-row {
    display: flex;
    align-items: center;
    gap: var(--wd-gap-10);
    padding: var(--w-space-sm) var(--wd-gap-10);
    border-radius: var(--w-radius-list-row);
  }
  .sub-mark {
    width: var(--wd-mark);
    flex: none;
    display: flex;
    justify-content: center;
  }
  .sub-title {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: var(--wd-gap-6);
    overflow: hidden;
    white-space: nowrap;
  }
  .sub-name {
    font-weight: var(--w-weight-medium);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sub-detail {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-faint);
  }
  .sub-meta {
    flex: none;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
    white-space: nowrap;
  }
  .sub-trailing {
    flex: none;
    display: flex;
  }
  .report-text {
    padding: var(--w-space-md) var(--w-space-lg);
  }
  /* `render_card`: the line that leads to the request's card in the rail. */
  .approval {
    height: var(--wd-approval-line);
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    padding: 0 var(--w-space-md);
    border: 1px solid var(--w-line);
    border-radius: var(--wd-approval-radius);
    font-size: var(--wd-text-13);
    color: var(--w-mute);
  }
  .approval-dot {
    flex: none;
    width: var(--wd-dot);
    height: var(--wd-dot);
    border-radius: 50%;
    background: var(--w-wait);
  }
  .base .approval-dot {
    background: var(--w-fail);
  }
  .approval-said {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .approval-where {
    flex: none;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  .record {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12);
    line-height: var(--wd-mono-leading-12);
    color: var(--w-faint);
  }
  /* runs.rs `card`: a command's result, one compact line. */
  .command {
    display: flex;
    align-items: center;
    gap: var(--w-space-sm);
    padding: var(--w-space-sm) var(--w-space-md);
    border: 1px solid var(--w-line);
    border-radius: var(--wd-command-radius);
  }
  .command-line {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12-5);
    line-height: var(--wd-mono-leading-12-5);
  }
  .allowed {
    flex: none;
    margin-left: var(--w-space-sm);
    font-family: var(--wd-font-ui);
    font-size: var(--wd-text-11-5);
    color: var(--w-faint);
  }
  .exit {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--w-space-xs);
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
  }
  .exit :global(.run-mark) {
    width: auto;
  }
  .ok {
    color: var(--w-ok);
  }
  .fail {
    color: var(--w-fail);
  }
  .seconds {
    flex: none;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  /* The steps of an open card. */
  .steps {
    border-top: 1px solid var(--w-line);
    padding: var(--w-space-sm) var(--w-space-md);
  }
  .step {
    display: flex;
    gap: var(--w-space-md);
    padding: var(--w-space-sm) var(--w-space-xs);
  }
  .step-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .step-name {
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-12-5);
    line-height: var(--wd-mono-leading-12-5);
  }
  .step-args {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11-5);
    line-height: var(--wd-mono-leading-11-5);
    color: var(--w-faint);
  }
  .step-time {
    flex: none;
    font-family: var(--wd-font-mono);
    font-size: var(--wd-text-11);
    line-height: var(--wd-mono-leading-11);
    color: var(--w-faint);
  }
  @keyframes think {
    50% {
      color: var(--w-text);
    }
  }
</style>
