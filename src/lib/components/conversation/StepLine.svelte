<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import type { Steps } from "$lib/steps.svelte";
  import Plain from "./Plain.svelte";
  import Icon from "./Icon.svelte";

  let { steps, compact = false }: { steps: Steps; compact?: boolean } = $props();
  onDestroy(() => steps.hover(false));
  const circle = 12 * Math.PI;
  let line = $derived(steps.line);
  let label = $derived(line?.label ?? "");
  let number = $derived(line?.prefix ?? "");
  let words = $state("");
  let prefix = $state("");
  let fading = $state(false);
  $effect(() => {
    const next = label;
    const count = number;
    const before = untrack(() => words);
    if (!before || !next || before === next || matchMedia("(prefers-reduced-motion: reduce)").matches) {
      words = next;
      prefix = count;
      fading = false;
      return;
    }
    fading = true;
    const timer = setTimeout(() => {
      words = next;
      prefix = count;
      fading = false;
    }, 120);
    return () => clearTimeout(timer);
  });
</script>

{#if line}
  <button
    type="button"
    class={{ compact, still: line.still, leaving: steps.leaving }}
    aria-expanded={steps.open}
    aria-disabled={steps.asked()}
    title={line.label}
    onclick={(event) => steps.toggle(event.detail === 0)}
    onpointerenter={() => steps.hover(true)}
    onpointerleave={() => steps.hover(false)}
    data-testid={compact ? "step-count" : "step-line"}
  >
    {#if line.complete}
      <span class="check"><Icon name="check" /></span>
    {:else}
      <svg viewBox="0 0 14 14" aria-hidden="true">
        <circle cx="7" cy="7" r="6" />
        <circle class="progress" cx="7" cy="7" r="6" stroke-dasharray={circle} stroke-dashoffset={circle * (1 - line.done / line.n)} />
      </svg>
    {/if}
    {#if compact}
      {line.count}
    {:else}
      {#if prefix}<span class={["of", { wide: line.n > 9 }]}>{prefix}</span>{/if}
      <span data-testid="step-words" class={["words", { fading, quiet: !prefix }]}><Plain text={words} /></span>
      <span class="go"><Icon name={steps.open ? "down" : "upc"} size={12} /></span>
    {/if}
  </button>
{/if}

<style>
  button {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    height: calc(32px * max(1, var(--text-scale, 1)));
    padding: 0 10px 0 11px;
    border: 0;
    border-radius: 12px;
    background: none;
    text-align: left;
    white-space: nowrap;
    color: var(--ink-2);
    font: inherit;
    font-size: var(--conv-meta);
    font-variant-numeric: tabular-nums;
    cursor: pointer;
    overflow: hidden;
  }
  button:hover { background: color-mix(in srgb, var(--ink) 3%, transparent); }
  button[aria-expanded=true]:not(.compact) {
    border-top: 1px solid var(--divider, var(--rule));
    border-radius: 0 0 12px 12px;
  }
  svg { flex: none; width: 14px; height: 14px; transform: rotate(-90deg); }
  circle { fill: none; stroke-width: 2; stroke: var(--rule-strong); }
  .progress { stroke: var(--accent); transition: stroke-dashoffset .25s ease; }
  .still .progress { stroke: var(--ink-3); }
  .check { display: grid; place-items: center; color: var(--add); }
  .of { flex: none; text-align: right; }
  .wide { min-width: calc(4ch + 1.6em); }
  .words { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; color: var(--ink); transition: opacity .12s; }
  .quiet { color: var(--ink-2); }
  .fading { opacity: 0; }
  .go { display: flex; color: var(--ink-3); }
  .compact { width: auto; flex: none; gap: 6px; height: calc(22px * max(1, var(--text-scale, 1))); padding: 0 7px; border-radius: 6px; }
  .compact:hover { background: color-mix(in srgb, var(--ink) 6%, transparent); }
  .compact svg { width: 12px; height: 12px; }
  .leaving { opacity: 0; transition: opacity .2s, height .18s .16s; }
  .leaving:not(.compact) { height: 0; }
  @media (prefers-reduced-motion: reduce) {
    .words, .progress, .leaving { transition: none; }
  }
</style>
