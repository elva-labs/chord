<script lang="ts">
  import { tick } from "svelte";
  import { cardTarget, foundNothing, tagPriorities } from "$lib/review";
  import { clock, exactTime } from "$lib/thread";
  import Icon from "./Icon.svelte";
  import Markdown from "./Markdown.svelte";
  import Plain from "./Plain.svelte";

  /**
   * A review the agent wrote, at the end of its turn: headed by what it
   * reviewed and when, its text drawn as any of the agent's messages is,
   * with each priority mark the agent wrote, such as `[P1]`, drawn as a
   * tag in its level's tone. Under a review that found something, Fix
   * these writes a message into the composer asking the agent to fix it,
   * and Show changes, where the review looked at changes the diff shows,
   * opens them there. A review that found nothing is drawn quiet, with a
   * check and neither button.
   */
  interface Props {
    /** What was reviewed, in the agent's words. */
    target: string;
    review: string;
    /** When the review was written. */
    at: number | null;
    /** Writes the message asking to fix what was found into the composer;
        absent where the thread has no composer. */
    onfix?: () => void;
    /** Opens the changes reviewed in the diff; absent where the viewer
        cannot show what was reviewed. */
    onchanges?: () => void;
  }

  let { target, review, at, onfix, onchanges }: Props = $props();

  let clean = $derived(foundNothing(review));
  let head = $derived(cardTarget(target));

  let body = $state<HTMLDivElement | null>(null);

  // Once the text is drawn, and each time it is drawn again.
  $effect(() => {
    review;
    const node = body;
    if (node !== null) void tick().then(() => tagPriorities(node));
  });
</script>

<section class={["card", { clean }]} data-testid="review-card" data-clean={clean ? "" : undefined}>
  <header class="head">
    <span class="ic"><Icon name={clean ? "goal-met" : "review"} size={13} /></span>
    <b>Review</b>
    {#if head !== ""}<span class="tgt" data-testid="review-card-target">· <Plain text={head} /></span>{/if}
    <span class="sp"></span>
    {#if at !== null}<time class="num" datetime={new Date(at).toISOString()} title={exactTime(at)}>{clock(at)}</time>{/if}
  </header>
  <div class="body" data-testid="review-text" bind:this={body}>
    <Markdown text={review} />
  </div>
  {#if !clean && (onfix !== undefined || onchanges !== undefined)}
    <div class="ways">
      {#if onfix !== undefined}
        <button type="button" class="btn pri" tabindex="-1" data-thread-item onclick={onfix} data-testid="review-fix"
          >Fix these</button
        >
      {/if}
      {#if onchanges !== undefined}
        <button type="button" class="btn" tabindex="-1" data-thread-item onclick={onchanges} data-testid="review-changes"
          >Show changes</button
        >
      {/if}
    </div>
  {/if}
</section>

<style>
  .card {
    min-width: 0;
    /* Twice the look's corner, at most 12px: square where the look is. */
    border-radius: min(12px, calc(var(--radius) * 2));
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    overflow: hidden;
  }

  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    padding: 8px 12px;
    border-bottom: 1px solid var(--divider, var(--rule));
    font-size: var(--conv-meta);
    color: var(--ink-2);
  }

  .head b {
    flex: none;
    font-weight: 600;
    color: var(--ink);
  }

  .ic {
    display: grid;
    place-items: center;
    color: var(--accent);
  }

  .card.clean .ic {
    color: var(--add);
  }

  .tgt {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sp {
    flex: 1;
  }

  time {
    flex: none;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .body {
    padding: 10px 14px 12px;
    font-size: var(--conv-small);
    line-height: 1.5;
  }

  /* A priority mark, `[P1]` as written, drawn as a tag: the first level
     in the tone of what is taken out, the second in the warm tone, the
     rest quiet. */
  .body :global(.priority) {
    display: inline-block;
    margin-right: 2px;
    padding: 0 5px;
    border-radius: var(--radius-tag);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: 600 10.5px/1.5 var(--chrome);
    color: var(--ink-3);
    vertical-align: 1px;
  }

  .body :global(.priority.p1) {
    color: var(--del);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--del) 50%, transparent);
  }

  .body :global(.priority.p2) {
    color: var(--dormant);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--dormant) 50%, transparent);
  }

  .ways {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 14px 12px;
  }

  .btn {
    flex: none;
    display: inline-flex;
    align-items: center;
    height: 26px;
    padding: 0 11px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: 500 12px var(--chrome);
    color: var(--ink);
    white-space: nowrap;
    cursor: pointer;
  }

  .btn:hover {
    background: var(--surface-2);
  }

  .btn.pri {
    background: var(--accent);
    box-shadow: none;
    color: var(--surface);
  }

  .btn.pri:hover {
    background: color-mix(in srgb, var(--accent) 88%, var(--ink));
  }
</style>
