<script lang="ts">
  import { getContext, type Snippet } from "svelte";
  import { shownSteps, type Steps } from "$lib/steps.svelte";
  import { openFolds, toggle } from "$lib/folds";
  import StepList from "./StepList.svelte";
  import Plain from "./Plain.svelte";
  import type { Part } from "$lib/conversation.svelte";
  import McpApp from "$lib/components/conversation/McpApp.svelte";
  import { segments, stepOutput, foldKey, type Segment, type TimedResult } from "$lib/thread";
  import { elsewhere } from "$lib/computers.svelte";
  import Icon from "./Icon.svelte";
  import Markdown from "./Markdown.svelte";
  import WorkFold from "./WorkFold.svelte";

  /**
   * What the agent said and did, in order: its text as written, its plan
   * and the questions it asked in sight, and each stretch of work between
   * them folded into one line. A subagent's own run is drawn the same way
   * under the step that started it. Thinking the workbench's own calls
   * follow is in sight, marked as its thinking, and so is the thinking a
   * run that is over ends its work on, under that work's line.
   */
  interface Props {
    parts: Part[];
    results?: TimedResult[];
    row?: string;
    root: string | null;
    nested?: boolean;
    /** Runs a command the agent wrote in its text for the user to run.
        Its thinking and its plan, and a subagent's text, get no Run. */
    onrun?: (command: string, block: string) => void;
    /** The commands in a block of text that may be run, where not every one
        may. */
    offered?: (block: string) => ReadonlySet<string>;
    /** The parts are a review's. */
    review?: boolean;
    /** The run is over: nothing more comes into it. */
    over?: boolean;
  }

  let { parts, results = [], row = "", root, nested = false, onrun, offered, review = false, over = false }: Props = $props();

  // A host can show a tool's result in place, outside the work fold.
  const result = getContext<((call: string) => Snippet<[string]> | undefined) | undefined>("thread-tool-result");
  type Inline = { kind: "inline"; key: string; id: string; render: Snippet<[string]> };
  const drawn = $derived.by(() => {
    const all = segments(parts, over);
    if ((!result && !results.length) || nested) return all;
    const rows: (Segment | Inline)[] = [];
    let next = 0;
    function before(at: number) {
      while (next < results.length && results[next].at < at) {
        const { id, render } = results[next++];
        rows.push({ kind: "inline", key: "result-" + id, render, id });
      }
    }
    for (const segment of all) {
      if (segment.kind !== "work") { before(segment.part.at); rows.push(segment); continue; }
      let start = 0;
      const flush = (end: number) => {
        if (end > start) rows.push({ kind: "work", parts: segment.parts.slice(start, end),
          key: start ? foldKey("work", segment.parts[start]) : segment.key });
      };
      segment.parts.forEach((part, i) => {
        if (next < results.length && results[next].at < part.at) {
          flush(i);
          before(part.at);
          start = i;
        }
        if (part.kind !== "tool") return;
        const render = result?.(part.call);
        if (!render) return;
        flush(i);
        rows.push({ kind: "inline", key: "inline-" + part.call, id: part.call, render });
        start = i + 1;
      });
      flush(segment.parts.length);
    }
    before(Infinity);
    return rows;
  });

  const steps = getContext<Steps | undefined>(shownSteps);
  const folds = openFolds();
  const STEP = { done: "check", active: "chev", pending: "" } as const;
</script>

<div class={["parts", { nested }]}>
  {#each drawn as segment (segment.kind === "inline" || segment.kind === "work" ? segment.key : segment.kind === "text" || segment.kind === "thought" ? segment.part.block : segment.kind === "question" ? segment.part.key : segment.kind === "app" ? segment.app : segment.part.listKey ?? `plan-${segment.part.at}`)}
    {#if segment.kind === "inline"}
      {@render segment.render(segment.id)}
    {:else if segment.kind === "text"}
      <div class="text" data-testid="agent-text" data-find={segment.part.block}>
        <Markdown text={segment.part.text} streaming={!segment.part.done} onrun={nested || onrun === undefined ? undefined : (command) => onrun(command, segment.part.block)} runs={offered?.(segment.part.block)} row={nested ? "" : row} />
        {#if segment.part.gap && segment.part.done}
          <p class="gap" data-find-skip>Some of this did not reach the window.</p>
        {/if}
      </div>
    {:else if segment.kind === "thought"}
      <div class="thought" data-testid="agent-thought" data-find={segment.part.block}>
        <p class="thought-head" data-find-skip><Icon name="thought" size={13} />Summary of the agent's thinking</p>
        <Markdown text={segment.part.text} />
      </div>
    {:else if segment.kind === "work"}
      <WorkFold parts={segment.parts} fold={segment.key} {root} {review} row={nested ? "" : row} />
    {:else if segment.kind === "app"}
      <McpApp app={segment.app} {row} result={stepOutput(segment.part)} />
    {:else if segment.kind === "plan"}
      {const plan = $derived(segment.part)}
      {#if steps && plan.listKey}
        {const key = $derived(plan.listKey)}
        {const n = $derived(plan.steps.length)}
        {const all = $derived(plan.steps.every((step) => step.status === "done"))}
        {#if n > 1}
          <div data-testid="planned">
            {#if steps.line?.plan === plan}
              <span class="planned still">Planned {n} steps</span>
            {:else}
              {const open = $derived(folds().has(key))}
              <button class="planned" tabindex="-1" data-thread-item onclick={() => toggle(folds(), key)} aria-expanded={open} data-testid="planned-toggle">
                <Icon name="chev" size={12} />Planned {n} steps{all ? ", all done" : ""}
              </button>
              {#if open}
                <div class="kept" data-find={key}><StepList {plan} still={over} history /></div>
              {/if}
            {/if}
          </div>
        {/if}
      {:else}
        <div class="plan" data-testid="plan" data-find={plan.listKey ?? `plan-${plan.at}`}>
          <div class="plan-head" data-find-skip><Icon name="plan" size={13} />Plan</div>
          {#if plan.steps.length > 0}
            <ol class="plan-steps">
              {#each plan.steps as step, at (at)}
                <li class={step.status}>
                  <span class="mark" data-find-skip>{#if STEP[step.status]}<Icon name={STEP[step.status]} size={12} />{/if}</span>
                  <span><Plain text={step.text} /></span>
                </li>
              {/each}
            </ol>
          {/if}
          {#if plan.text}
            <div class="plan-text"><Markdown text={plan.text} flat /></div>
          {/if}
        </div>
      {/if}
    {:else if segment.kind === "question"}
      {const part = $derived(segment.part)}
      {const place = $derived(elsewhere(part.by))}
      <div class="asked" data-testid="asked" data-find={part.key}>
        {#each part.questions as question, at (at)}
          <p class="question"><span class="label" data-find-skip>Asked</span><Plain text={question.question} /></p>
          {#if part.outcome === "answered"}
            {const answer = $derived(part.answers?.[at] ?? null)}
            <p class="answer">
              <span class="label" data-find-skip>You</span>{#if answer === null}<span class="quiet" data-find-skip
                  >answered. The answer is not shown.</span
                >{:else if answer.length === 0}<span class="quiet" data-find-skip>Left blank</span>{:else}<Plain
                  text={answer.join(", ")}
                />{/if}{#if place !== null && at === part.questions.length - 1}<span
                  class="where"
                  data-find-skip
                  data-testid="answered-on">Answered <b>on <Plain text={place} /></b></span
                >{/if}
            </p>
          {/if}
        {/each}
        {#if part.outcome === "declined"}
          <p class="answer quiet" data-find-skip>
            You chose not to answer{#if place !== null}<span data-testid="answered-on"> on <Plain text={place} /></span>{/if}.
          </p>
        {:else if part.outcome === "inChat"}
          <p class="answer quiet" data-find-skip>You replied in a message instead.</p>
        {:else if part.outcome === "withdrawn"}
          <p class="answer quiet" data-find-skip>The agent stopped waiting for an answer.</p>
        {/if}
      </div>
    {/if}
  {/each}
</div>

<style>
  .parts {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }

  .parts.nested {
    gap: 6px;
    font-size: var(--conv-small);
  }

  .text {
    min-width: 0;
  }

  /* Words that follow words of another part keep the room a paragraph or a
     heading has after a block inside one part: the part's own first margin
     is zero, so the room comes from here, short of the gap between parts. */
  .text + .text {
    margin-top: max(0px, calc(0.7em - 8px));
  }

  .text + .text:has(> :global(.md) > :global(:is(h1, h2, h3, h4):first-child)) {
    margin-top: max(0px, calc(1em - 8px));
  }

  .thought {
    min-width: 0;
    max-width: var(--conv-measure);
    padding-left: 11px;
    border-left: 2px solid var(--rule-strong);
  }

  .thought-head {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 4px;
    font-family: var(--chrome);
    font-size: var(--conv-meta);
    font-weight: 600;
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
    color: var(--ink-2);
  }

  .gap {
    margin: 4px 0 0;
    font-size: var(--conv-fine);
    color: var(--ink-2);
  }

  .planned {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 2px 6px 2px 2px;
    margin-left: -2px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--ink-2);
    font: inherit;
    font-size: var(--conv-small);
    line-height: 1.5;
    cursor: pointer;
  }
  .planned.still { padding-left: 20px; cursor: default; }
  button.planned:hover { background: var(--surface-2); color: var(--ink); }
  .planned :global(svg) { color: var(--ink-3); }
  .planned[aria-expanded=true] :global(svg) { transform: rotate(90deg); }
  .kept { margin: 0 0 2px 8px; padding-left: 10px; border-left: 1px solid var(--rule); }

  .plan {
    max-width: var(--conv-measure);
    border: 1px solid var(--divider, var(--rule));
    border-radius: calc(var(--radius) + 3px);
    padding: 8px 12px 9px;
    background: var(--clear-surface);
  }

  .plan-head {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 4px;
    font-family: var(--chrome);
    font-size: var(--conv-meta);
    font-weight: 600;
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
    color: var(--ink-2);
  }

  .plan-steps {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: var(--conv-small);
  }

  .plan-steps li {
    display: flex;
    align-items: baseline;
    gap: 7px;
  }

  .plan-steps .mark {
    flex: none;
    width: 12px;
    height: 12px;
    align-self: center;
    display: grid;
    place-items: center;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
  }

  .plan-steps .done {
    color: var(--ink-2);
  }

  .plan-steps .done .mark {
    box-shadow: none;
    color: var(--add);
  }

  .plan-steps .active {
    color: var(--ink);
    font-weight: 500;
  }

  .plan-steps .active .mark {
    box-shadow: inset 0 0 0 1px var(--accent);
    color: var(--accent);
  }

  .plan-text {
    font-size: var(--conv-small);
  }

  .asked {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 10px;
    border-radius: var(--radius);
    background: var(--surface-2);
    max-width: var(--conv-measure);
  }

  .asked p {
    margin: 0;
    font-size: var(--conv-small);
  }

  .label {
    display: inline-block;
    min-width: 48px;
    margin-right: 6px;
    font-family: var(--chrome);
    font-size: var(--conv-fine);
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
    color: var(--ink-2);
  }

  .answer {
    color: var(--ink);
  }

  .quiet {
    color: var(--ink-2);
  }

  /* The other computer a question was answered on, at the line's end. */
  .where {
    float: right;
    margin-left: 12px;
    font-family: var(--chrome);
    font-size: var(--conv-fine);
    color: var(--ink-2);
  }

  .where b {
    font-weight: 500;
    color: var(--ink);
  }
</style>
