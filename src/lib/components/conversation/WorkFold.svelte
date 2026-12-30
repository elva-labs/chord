<script lang="ts">
  import { getContext, tick, untrack } from "svelte";
  import { fileLinks, type FileLinks } from "$lib/fileLinks";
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
   * Where the work changed one file that can be opened, the words that say
   * so open it, and the rest of the line opens the steps.
   */
  interface Props {
    parts: (ToolCall | TextPart)[];
    /** The key the line opens and shuts by. */
    fold: string;
    root: string | null;
    /** The work is a review's. */
    review?: boolean;
    /** The run the work is in. */
    row?: string;
  }

  let { parts, fold, root, review = false, row = "" }: Props = $props();

  const folds = openFolds();
  let open = $derived(folds().has(fold));
  let now = $state(Date.now());

  /** What the agent asked the user, given by the thread. */
  const waits = getContext<(() => Wait[]) | undefined>("thread-waits");

  let summary = $derived(workSummary(parts, now, review, waits?.()));

  const links = getContext<FileLinks | undefined>(fileLinks);
  /** The one file the work changed, where it can be opened. */
  let file = $derived(
    links === undefined || row === "" || summary.files.length !== 1 ? null : links.find(summary.files[0]),
  );
  /** What the line says of the files it changed, which comes first, and
      what it says after it. */
  let said = $derived.by(() => {
    const end = summary.detail.indexOf(", ");
    return end === -1 ? [summary.detail, ""] : [summary.detail.slice(0, end), summary.detail.slice(end)];
  });

  let line = $state<HTMLButtonElement | null>(null);
  let opens = $state<HTMLButtonElement | null>(null);
  let linked = $derived(file !== null);
  // The line is drawn anew as the words become a link, or stop being one
  // when the work changes a second file: the keyboard on it stays there.
  $effect.pre(() => {
    linked;
    untrack(() => {
      const owner = document.activeElement;
      if (owner === null || (owner !== opens && owner !== line)) return;
      void tick().then(() => line?.focus({ preventScroll: true }));
    });
  });

  $effect(() => {
    if (!summary.running) return;
    now = Date.now();
    if (summary.waiting) return;
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
</script>

<div class={["fold", { open }]} data-testid="work">
  {#snippet head()}
    <span class="chev"><Icon name="chev" size={12} /></span>
    <span class={["head", { running: summary.running && !summary.waiting }]}>{summary.head}{summary.detail ? "," : ""}</span>
  {/snippet}
  {#if file !== null}
    <!-- The pointer opens the steps from anywhere on the line but the
         file; the keyboard has a stop for each. -->
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="line" onclick={() => toggle(folds(), fold)} data-testid="work-row">
      <button class="part" bind:this={line} tabindex="-1" data-thread-item aria-expanded={open} data-testid="work-line">{@render head()}</button>
      <span class="detail"
        ><button
          class="part opens"
          bind:this={opens}
          tabindex="-1"
          data-thread-item
          title="Open {file.path}"
          onclick={(e) => {
            e.stopPropagation();
            links!.open(file!, row, e.currentTarget);
          }}
          data-testid="work-file">{said[0]}</button
        >{said[1]}</span
      >
    </div>
  {:else}
    <button class="line" bind:this={line} tabindex="-1" data-thread-item onclick={() => toggle(folds(), fold)} aria-expanded={open} data-testid="work-line">
      {@render head()}
      {#if summary.detail}<span class="detail">{summary.detail}</span>{/if}
    </button>
  {/if}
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

  /* The parts of a line that opens two things, drawn as the words of one. */
  .part {
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    color: inherit;
    cursor: pointer;
  }

  button.part[data-testid="work-line"] {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }

  .opens {
    text-decoration: underline;
    text-decoration-color: var(--ink-3);
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }

  .opens:hover {
    text-decoration-color: currentColor;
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
