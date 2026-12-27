<script lang="ts">
  import { onMount } from "svelte";
  import type { PlanPart } from "$lib/conversation.svelte";
  import Icon from "./Icon.svelte";
  import Plain from "./Plain.svelte";

  let { plan, still = false, history = false }: { plan: PlanPart; still?: boolean; history?: boolean } = $props();
  let list: HTMLOListElement;
  onMount(() => {
    const current = list.querySelector<HTMLElement>(".active, .part");
    if (current && !history && list.scrollHeight > list.clientHeight)
      list.scrollTop = current.offsetTop - list.offsetTop - Math.max(0, Math.min(62, (list.clientHeight - current.offsetHeight) / 2));
  });
</script>

<ol data-find={history ? undefined : plan.listKey} bind:this={list} class={{ history }} tabindex="-1" aria-label="The agent’s steps" data-testid="step-list">
  {#each plan.steps as step}
    {const part = $derived(still && step.status === "active")}
    <li class={part ? "part" : step.status}>
      <span class="mark">{#if step.status === "done"}<Icon name="check" size={13} />{:else}<i></i>{/if}</span>
      <span><Plain text={step.text} />{#if !part}<span class="sr" data-find-skip>, {step.status === "done" ? "done" : step.status === "active" ? "under way" : "not started"}</span>{/if}</span>
      {#if part}<small data-find-skip>Not finished</small>{/if}
    </li>
  {/each}
</ol>

<style>
  ol {
    margin: 0;
    padding: 7px 11px 8px;
    list-style: none;
    max-height: 268px;
    overflow-y: auto;
    font-size: var(--conv-small);
    line-height: 1.45;
    scrollbar-width: thin;
    scrollbar-color: var(--rule-strong) transparent;
  }
  .history { padding: 2px 0; max-height: none; }
  li {
    position: relative;
    display: grid;
    grid-template-columns: 14px minmax(0, 1fr) auto;
    column-gap: 9px;
    padding: 4px 0;
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
  .mark { height: 1.45em; display: grid; place-items: center; color: var(--add); }
  i { width: 9px; height: 9px; border-radius: 50%; box-shadow: inset 0 0 0 1.5px var(--ink-3); }
  .active { color: var(--ink); font-weight: 500; }
  .active i { background: var(--accent); box-shadow: none; }
  .part { color: var(--ink); }
  .part i { background: linear-gradient(90deg, var(--ink-3) 50%, transparent 50%); }
  small { font-size: var(--conv-fine); font-weight: 400; color: color-mix(in srgb, var(--ink-2) 60%, var(--ink-3)); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
</style>
