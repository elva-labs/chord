<script lang="ts">
  import { getContext } from "svelte";
  import type { TextPart, ToolCall } from "$lib/conversation.svelte";
  import { openFolds, toggle } from "$lib/folds";
  import { workSummary, type Wait } from "$lib/thread";
  import Icon from "./Icon.svelte";
  import Step from "./Step.svelte";

  /**
   * What the agent did between two things it said, folded into one line:
   * how long it worked and what came of it. Opened, the steps one per row.
   * The line counts the time while the work goes on, and stands still
   * while the agent waits for the user's answer.
   */
  interface Props {
    parts: (ToolCall | TextPart)[];
    /** The key the line opens and shuts by. */
    fold: string;
    root: string | null;
    /** The work is a review's. */
    review?: boolean;
  }

  let { parts, fold, root, review = false }: Props = $props();

  const folds = openFolds();
  let open = $derived(folds().has(fold));
  let now = $state(Date.now());

  /** What the agent asked the user, given by the thread. */
  const waits = getContext<(() => Wait[]) | undefined>("thread-waits");

  let summary = $derived(workSummary(parts, now, review, waits?.()));

  $effect(() => {
    if (!summary.running) return;
    now = Date.now();
    if (summary.waiting) return;
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
</script>

<div class={["fold", { open }]} data-testid="work">
  <button class="line" tabindex="-1" data-thread-item onclick={() => toggle(folds(), fold)} aria-expanded={open} data-testid="work-line">
    <span class="chev"><Icon name="chev" size={12} /></span>
    <span class={["head", { running: summary.running && !summary.waiting }]}>{summary.head}{summary.detail ? "," : ""}</span>
    {#if summary.detail}<span class="detail">{summary.detail}</span>{/if}
  </button>
  {#if open}
    <div class="steps" data-testid="work-steps">
      {#each parts as part (part.kind === "tool" ? part.call : part.block)}
        <Step {part} {root} />
      {/each}
    </div>
  {/if}
</div>

<style>
  .fold {
    min-width: 0;
  }

  .line {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: min(100%, var(--conv-measure));
    padding: 2px 6px 2px 2px;
    margin-left: -2px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    color: var(--ink-2);
    cursor: pointer;
    text-align: left;
    min-width: 0;
  }

  .line > * {
    font-size: var(--conv-small);
  }

  .line:hover {
    background: var(--surface-2);
    color: var(--ink);
  }

  .chev {
    flex: none;
    color: var(--ink-3);
    transition: transform 0.15s;
  }

  .open > .line .chev {
    transform: rotate(90deg);
  }

  .head {
    flex: none;
    font-variant-numeric: tabular-nums;
  }

  .head.running {
    color: var(--accent);
  }

  .detail {
    min-width: 0;
    color: var(--ink-2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .steps {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin: 4px 0 2px 8px;
    padding-left: 10px;
    border-left: 1px solid var(--rule);
  }

  @media (prefers-reduced-motion: reduce) {
    .chev {
      transition: none;
    }
  }
</style>
