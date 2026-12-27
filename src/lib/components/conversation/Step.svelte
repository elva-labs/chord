<script lang="ts">
  import { decided, explanation, provenance } from "$lib/permissionRules";
  import type { TextPart, ToolCall } from "$lib/conversation.svelte";
  import { openFolds, toggle } from "$lib/folds";
  import {
    answered,
    callInput,
    foldKey,
    glyph,
    isOwn,
    longCommand,
    secretsNamed,
    mcpName,
    showsFields,
    showsOutput,
    span,
    stepInput,
    stepOutput,
    stepTitle,
  } from "$lib/thread";
  import { markedCall } from "$lib/callShown.svelte";
  import { conductedElsewhere, elsewhere } from "$lib/computers.svelte";
  import { askingCalls } from "$lib/stepAsking";
  import { callerToken } from "$lib/stepCaller";
  import { threadHost } from "$lib/threadHost";
  import { threadOpener } from "$lib/subagentThread.svelte";
  import { asked } from "$lib/subagents";
  import Copy from "./Copy.svelte";
  import FileChange from "./FileChange.svelte";
  import Icon from "./Icon.svelte";
  import Markdown from "./Markdown.svelte";
  import Parts from "./Parts.svelte";
  import Plain from "./Plain.svelte";
  import SecretPill from "../SecretPill.svelte";
  import { maskedPieces } from "$lib/secretText";

  /**
   * One step of the agent's work: a tool call, or a stretch of thinking.
   * The row says what it did to what, and how it went; opened, it shows
   * the input, the output as it came, the files it changed, and for a
   * subagent what that subagent said and did. A command has a Copy drawn
   * over its row's end and another on its output.
   */
  interface Props {
    part: ToolCall | TextPart;
    root: string | null;
  }

  let { part, root }: Props = $props();

  const folds = openFolds();
  let fold = $derived(foldKey("step", part));
  let open = $derived(folds().has(fold));
  const id = $props.id();


  const asking = askingCalls();
  const caller = callerToken();
  const openThread = threadOpener();
  const host = threadHost();

  /** The run of a subagent the call set working, for a call that started
      one or set one working again. */
  let run = $derived(
    part.kind === "tool" && (part.tool === "agent" || part.tool === "subagents")
      ? (part.tasks.findLast((task) => task.kind === "agent" && !task.ambient) ?? null)
      : null,
  );
  /** What a subagent with a conversation of its own was given, as its
      step shows it opened: what it was asked, its kind and its model. */
  function subagentGiven(call: ToolCall): { name: string; value: string }[] {
    const input = callInput(call) as Record<string, unknown> | null;
    const text = (value: unknown) => (typeof value === "string" && value.trim() !== "" ? value : null);
    const prompt = text(input?.prompt) ?? text(run?.prompt);
    const kind = asked(call).kind;
    const model = text(input?.model);
    const effort = text(input?.effort);
    const out: { name: string; value: string }[] = [];
    if (prompt !== null) out.push({ name: "asked", value: prompt });
    if (kind !== null) out.push({ name: "role", value: kind });
    if (model !== null) out.push({ name: "model", value: effort === null ? model : `${model} · ${effort}` });
    return out;
  }

  /** The subagent's own conversation, where it has one to open. */
  let thread = $derived(openThread !== null ? (run?.thread ?? null) : null);

  let title = $derived(
    part.kind === "tool"
      ? stepTitle(part, root, thread !== null)
      : { lead: [part.done ? "Thought" : "Thinking"], object: null },
  );

  /** Where a call on a conductor's tool was carried out, where that was
      another computer than this one. */
  let there = $derived.by(() => {
    if (part.kind !== "tool") return null;
    const named = mcpName(part.name);
    return named === null || !isOwn(named.server)
      ? null
      : conductedElsewhere(caller(), named.tool, callInput(part));
  });

  /** How a step went, and on or from which other computer, if any. */
  interface Status {
    text: string;
    tone: "run" | "bad" | "quiet";
    place?: string;
    word?: "on" | "from";
  }

  let status = $derived.by((): Status | null => {
    if (part.kind !== "tool") return null;
    // A call another computer carries out says where: waiting on the
    // user there, or once done, that it was done from there.
    if (there !== null && !part.done && there.waiting)
      return { text: "Waiting for you", tone: "run", place: there.label };
    if (there !== null && part.done && !part.error)
      return { text: "", tone: "quiet", place: there.label, word: "from" };
    // A call whose subagent asks says so, as the subagent's row does.
    if (part.tool === "agent" && asking().has(part.call)) return { text: "asking", tone: "run" };
    // Allowed once here says nothing; on another computer it says where.
    const place = part.answer === null ? null : elsewhere(part.answer.by);
    if (part.answer !== null && (part.answer.choice !== "allow" || place !== null))
      return {
        text: answered(part.answer.choice),
        tone: part.answer.choice === "deny" || part.answer.choice === "cancel" ? "bad" : "quiet",
        ...(place === null ? {} : { place }),
      };
    if (part.withdrawn && part.answer === null) return { text: "permission withdrawn", tone: "quiet" };
    if (part.checking && !part.done) return { text: "Checking command…", tone: "run" };
    // A subagent that runs on after the call that started it returned
    // says how it stands, not how the call did.
    if (!part.done || run?.status === "running") return { text: "running", tone: "run" };
    if (run?.status === "failed") return { text: "failed", tone: "bad" };
    if (part.error) return { text: "failed", tone: "bad" };
    const took = part.until - part.at;
    return took >= 1000 ? { text: span(took), tone: "quiet" } : null;
  });

  /** The input as the user reads it, leaving out what the row says. */
  let input = $derived(part.kind === "tool" ? stepInput(part, title) : null);

  /** The command a step ran, as typed, once its input is whole. */
  let command = $derived(input !== null && "command" in input ? input.command : null);

  let output = $derived(part.kind === "tool" ? stepOutput(part) : "");
  /** The secrets a call of Chord's secret tools names, whose `[NAME]`
      marks in its output stand where the core hid a value. */
  let secretNames = $derived(part.kind === "tool" ? secretsNamed(part) : []);
  let outputPieces = $derived(maskedPieces(output, secretNames));
  let tasks = $derived(part.kind === "tool" ? part.tasks.filter((task) => !task.ambient) : []);
</script>

<div
  class={["step", { open, marked: part.kind === "tool" && markedCall.call === part.call }]}
  data-testid="step"
  data-tool={part.kind === "tool" ? part.tool : "thinking"}
  data-call={part.kind === "tool" ? part.call : undefined}
>
  <!-- The row's button reaches over the whole line, its status too, so a
       click anywhere on it folds, but on the Copy, which stands above it. -->
  <div class="head" data-copy-host="command" data-testid="step-head">
    <button
      class="row"
      tabindex="-1"
      data-thread-item
      onclick={() => toggle(folds(), fold)}
      aria-expanded={open}
      aria-describedby={status !== null ? `${id}-status` : undefined}
      data-testid="step-row"
    >
      <span class="chev"><Icon name="chev" size={12} /></span>
      <span class="glyph"
        ><Icon name={title.secrets !== undefined ? "lock" : glyph(part.kind === "tool" ? part.tool : "thinking")} size={13} /></span
      >
      <span class="title" data-testid="step-title">
        <span class="verb"
          >{#each title.lead as piece, at (at)}{#if typeof piece === "string"}{piece}{:else}<Plain text={piece.name} />{/if}{/each}</span
        >
        {#if title.object !== null && title.quoted}<span class="named" data-find={part.kind === "tool" ? part.call : null}>“<Plain text={title.object} />”</span>{:else if title.object !== null}<code class="object" data-find={part.kind === "tool" ? part.call : null}><Plain text={title.object} /></code>{/if}{#each title.secrets ?? [] as use, at (at)}{#if use.before !== ""}<span class="verb">{use.before}</span>{/if}{#each use.names as name, n (name)}{#if n > 0}<span class="verb">{n === use.names.length - 1 ? "and" : ","}</span>{/if}<SecretPill {name} testid="step-secret" />{/each}{#if use.after !== ""}<span class="verb">{use.after}</span>{/if}{/each}{#if title.tail}<span class="tail">{title.tail}</span>{/if}
        {#if part.kind === "tool" && part.inputTruncated}<span class="cut-mark" data-testid="step-cut">cut short</span>{/if}
      </span>
      {#if part.kind === "tool" && part.decisions?.length}
        <span class="permissions">
          {#each part.decisions as decision, index (index)}
            <span class={{ refused: decision.outcome === "refused" }} data-testid="tool-permission-line">{decision.modeLabel} <Plain text={decided(decision)} /></span>
          {/each}
        </span>
      {/if}
    </button>
    {#if command !== null || status !== null || thread !== null}
      <!-- The status at the row's end, and the Copy drawn over the end of
           the title just before it, so at rest the title has the row. -->
      <span class="end">
        {#if thread !== null}
          <button
            class="open-thread"
            tabindex="-1"
            data-thread-item
            onclick={() => part.kind === "tool" && thread !== null && openThread?.(part.call, thread)}
            data-testid="step-open-thread">Open<Icon name="open" size={11} /></button
          >
        {/if}
        {#if command !== null}
          <Copy label="Copy command" text={() => command ?? ""} host="command" place="overlay" testid="copy-command" />
        {/if}
        {#if status !== null}
          <span class="status {status.tone}" id="{id}-status" data-testid="step-status"
            >{status.text}{#if status.place !== undefined}{#if status.text !== ""}{" "}{/if}<b class="place">{status.word ?? "on"} <Plain text={status.place} /></b>{/if}</span
          >
        {/if}
      </span>
    {/if}
  </div>

  {#if open}
    {#if part.kind === "tool"}
      {#each part.decisions ?? [] as decision, index (index)}
        <div class="permission-detail" data-testid="tool-permission-detail"><Plain text={explanation(decision)} />{#if decision.review}<br />{:else}{" · "}{/if}<Plain text={provenance(decision, decision.review ? host.harnessLabel(decision.review.route) : null)} /></div>
      {/each}
    {/if}
    <div class="detail" data-testid="step-detail" data-find={part.kind === "tool" ? `${part.call}:shows` : part.block}>
      {#if part.kind !== "tool"}
        <div class="thinking"><Markdown text={part.text} /></div>
      {:else}
        {#if part.tool === "agent"}
          {#if thread !== null}
            {const given = $derived(subagentGiven(part))}
            {#if given.length > 0}
              <dl class="block fields" data-testid="step-subagent">
                {#each given as field (field.name)}
                  <dt data-find-skip>{field.name}</dt>
                  <dd><Plain text={field.value} /></dd>
                {/each}
              </dl>
            {/if}
            <button
              class="link thread-link"
              tabindex="-1"
              data-thread-item
              onclick={() => thread !== null && openThread?.(part.call, thread)}
              data-testid="step-thread-link"><Icon name="agent" size={12} />Open its thread</button
            >
          {/if}
          {#if tasks.length > 0 && thread === null}
            <ul class="tasks" data-find-skip>
              {#each tasks as task (task.task)}
                <li class={task.status}>
                  <span class="dot"></span>{#if task.description}<Plain text={task.description} />{:else}Task{/if}
                  <span class="task-state"
                    >{#if task.status === "running"}{#if task.tool}using <Plain text={task.tool} />{:else}running{/if}{:else}{task.status}{/if}</span
                  >
                </li>
              {/each}
            </ul>
          {/if}
          {#if part.parts.length > 0}
            <div class="nested" data-testid="subagent" data-find-skip><Parts parts={part.parts} {root} nested /></div>
          {/if}
        {:else}
          {#if input !== null}
            {#if "command" in input}
              <!-- The row shows a short command whole; a long one is here. -->
              {#if longCommand(input.command)}
                <pre class="block command"><span class="prompt" data-find-skip>$ </span><Plain text={input.command} /></pre>
              {/if}
            {:else if "fields" in input}
              {#if showsFields(part)}
                <dl class="block fields" data-testid="step-input">
                  {#each input.fields as field (field.name)}
                    <dt data-find-skip><Plain text={field.name} /></dt>
                    <dd><Plain text={field.value} /></dd>
                  {/each}
                </dl>
              {/if}
            {:else}
              <pre class="block input"><Plain text={input.json} /></pre>
            {/if}
          {/if}
          {#each part.changes as change (change.path)}
            <FileChange {change} {root} />
          {/each}
          {#if tasks.length > 0}
            <ul class="tasks" data-find-skip>
              {#each tasks as task (task.task)}
                <li class={task.status}>
                  <span class="dot"></span>{#if task.description}<Plain text={task.description} />{:else}Background task{/if}
                  <span class="task-state">{task.status === "running" ? "in the background" : task.status}</span>
                </li>
              {/each}
            </ul>
          {/if}
        {/if}
        {#if showsOutput(part)}
          <div class="copyable" data-copy-host="output">
            <pre class={["block output", { bad: part.error }]} data-testid="step-output">{#each outputPieces as piece, at (at)}{#if piece.secret !== undefined}<SecretPill name={piece.secret} testid="step-output-secret" />{:else}<Plain text={piece.text} />{/if}{/each}</pre>
            <Copy label="Copy output" text={() => output} host="output" place="corner" testid="copy-output" />
          </div>
        {/if}
        {#if part.truncated || part.inputTruncated}
          <p class="cut" data-find-skip>Some of this was cut short on its way to the window.</p>
        {:else if part.gap}
          <p class="cut" data-find-skip>Some of the output did not reach the window; the result will hold all of it.</p>
        {/if}
        {#if part.answer?.message}
          <p class="said"><span data-find-skip>You told the agent: </span><Plain text={part.answer.message} /></p>
        {/if}
      {/if}
    </div>
  {/if}
</div>

<style>
  .row:has(.permissions) .title { flex: 0 1 auto; }
  .permissions {
    min-width: 0;
    max-width: 60%;
    flex: 0 0 auto;
    font-size: var(--conv-fine);
    color: var(--accent);
  }
  .permissions span {
    display: block;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .permissions .refused { color: var(--del); }
  .permission-detail {
    margin: 0 0 4px 38px;
    color: var(--ink-2);
    font-size: var(--conv-meta);
    overflow-wrap: anywhere;
  }

  .step {
    min-width: 0;
  }

  /* The call a session was opened at, marked for a moment. */
  .step.marked > .head {
    box-shadow: 0 0 0 2px var(--accent);
  }

  .head {
    position: relative;
    width: calc(100% + 12px);
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 3px 6px;
    margin: 0 -6px;
    box-sizing: border-box;
    border-radius: var(--radius-sm);
    color: var(--ink-2);
    /* Ends where the prose does: the list of steps is indented 19px and the
       row reaches 6px past its step. */
    max-width: calc(var(--conv-measure) - 13px);
    min-width: 0;
  }

  .head > * {
    font-size: var(--conv-small);
  }

  .head:hover {
    background: var(--surface-2);
    color: var(--ink);
  }

  .row {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .row::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: var(--radius-sm);
  }

  .row:focus-visible {
    outline: none;
  }

  .row:focus-visible::after {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  /* Clicks pass through to the row's button under it, but on the Copy. */
  .end {
    position: relative;
    flex: none;
    pointer-events: none;
    align-self: stretch;
    display: flex;
    align-items: center;
  }

  .glyph {
    color: var(--ink-3);
  }

  .title {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 6px;
    white-space: nowrap;
    overflow: hidden;
  }

  .verb {
    flex: none;
  }

  /* What the row shows was cut on its way to the window. */
  .cut-mark {
    flex: none;
    color: var(--del);
    font-size: var(--conv-fine);
  }

  .object,
  .command {
    unicode-bidi: isolate;
    direction: ltr;
  }

  /* A name the agent chose, in the row's own type between quotes. */
  .named {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    unicode-bidi: isolate;
    color: var(--ink);
  }

  .tail {
    flex: none;
  }

  .object {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-family: var(--mono);
    font-size: var(--conv-fine);
    color: var(--ink);
  }

  /* The way to a subagent's own conversation, at the row's end while the
     pointer or the keyboard is on the row. */
  .open-thread {
    pointer-events: auto;
    display: none;
    align-items: center;
    gap: 3px;
    margin-left: 6px;
    padding: 0 5px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    font-size: var(--conv-fine);
    color: var(--accent);
    cursor: pointer;
  }

  .head:hover .open-thread,
  .head:focus-within .open-thread,
  .open-thread:focus-visible {
    display: inline-flex;
  }

  .open-thread:hover {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }

  .thread-link {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    margin: 6px 0 2px;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: var(--conv-small);
    color: var(--accent);
    cursor: pointer;
  }

  .thread-link:hover {
    text-decoration: underline;
  }

  .status {
    flex: none;
    margin-left: 4px;
    font-size: var(--conv-fine);
    color: var(--ink-2);
    font-variant-numeric: tabular-nums;
  }

  .status.run {
    color: var(--accent);
  }

  /* The other computer an answer came from. */
  .status .place {
    font-weight: 500;
    color: var(--ink);
  }

  .status.bad {
    color: var(--del);
  }

  .chev {
    flex: none;
    color: var(--ink-3);
    transition: transform 0.15s;
  }

  .open > .head .chev {
    transform: rotate(90deg);
  }

  .detail {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 4px 0 8px 20px;
    min-width: 0;
  }

  .block {
    margin: 0;
    padding: 7px 10px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--surface-2);
    font: var(--conv-fine)/1.5 var(--mono);
    color: var(--ink);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 280px;
    overflow: auto;
    user-select: text;
    -webkit-user-select: text;
  }

  .fields {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 2px 12px;
  }

  .fields dt {
    color: var(--ink-2);
  }

  .fields dd {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .prompt {
    color: var(--ink-3);
    user-select: none;
    -webkit-user-select: none;
  }

  .copyable {
    position: relative;
    min-width: 0;
  }

  .output {
    background: var(--clear-surface);
    color: var(--ink-2);
  }

  .output.bad {
    color: var(--del);
  }

  /* A hidden value's pill sits in the output's lines as a word does, on
     their baseline. */
  .output :global(.secret-pill) {
    display: inline;
    padding-block: 2px;
    line-height: inherit;
  }

  .output :global(.secret-pill svg) {
    display: inline-block;
    margin-right: 3px;
    vertical-align: -1px;
  }

  .thinking {
    color: var(--ink-2);
    font-size: var(--conv-small);
  }

  .nested {
    padding-left: 12px;
    border-left: 1px solid var(--rule-strong);
  }

  .tasks {
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: var(--conv-meta);
    color: var(--ink-2);
  }

  .tasks li {
    display: flex;
    align-items: center;
    gap: 7px;
  }

  .tasks .dot {
    width: var(--dot);
    height: var(--dot);
    border-radius: 50%;
    background: var(--ink-3);
    flex: none;
  }

  .tasks .running .dot {
    background: var(--add);
    animation: breathe 1.6s ease-in-out infinite;
  }

  .tasks .failed .dot,
  .tasks .lost .dot {
    background: var(--del);
  }

  .task-state {
    margin-left: auto;
    color: var(--ink-2);
  }

  .cut,
  .said {
    margin: 0;
    font-size: var(--conv-fine);
    color: var(--ink-2);
  }

  @keyframes breathe {
    50% {
      opacity: 0.35;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .tasks .running .dot {
      animation: none;
    }

    .chev {
      transition: none;
    }
  }
</style>
