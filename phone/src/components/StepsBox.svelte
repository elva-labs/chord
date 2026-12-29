<script lang="ts">
  /**
   * The step of its plan the agent is on, in a line over the composer or
   * the question. A press opens the whole list over the line, which stays
   * where it is. The system's back closes the list.
   */
  import { tick, untrack } from "svelte";
  import StepLine from "$lib/components/conversation/StepLine.svelte";
  import StepList from "$lib/components/conversation/StepList.svelte";
  import type { Steps } from "$lib/steps.svelte";
  import { ownSheet, placeOf } from "../place.svelte";
  import { covered } from "../route.svelte";

  let { steps, onGone }: { steps: Steps; /** The line leaves with the focus in it. */ onGone: () => void } = $props();
  let box = $state<HTMLElement | null>(null);
  let uncover = () => {};

  /** Gives up the list's place in the back stack, for a way out of the
      screen that is no press of back. */
  export function release() {
    uncover();
  }

  const page = placeOf();
  // A lock or a restart left the list open. It opens again with its line,
  // unless a question has the place or the person has moved on.
  let restore = page.steps;
  ownSheet(page, "steps", () => steps.line ? true : null);
  const open = $derived(steps.open);
  $effect(() => {
    if (restore && page.steps && !steps.asked()) {
      if (!steps.line) return;
      restore = false;
      if (open) return;
      steps.toggle(false);
      return;
    }
    restore = false;
    page.steps = open;
  });
  $effect(() => {
    if (!open) return;
    uncover = untrack(() => covered(() => steps.toggle(false)));
    return uncover;
  });

  // What holds the focus is about to be taken away.
  const shown = $derived(steps.line !== null);
  $effect.pre(() => {
    const listed = open;
    const lined = shown;
    const at = document.activeElement;
    const within = untrack(() => box);
    if (!within?.contains(at)) return;
    if (!lined) onGone();
    else if (!listed && at instanceof HTMLElement && at.closest("ol")) within.querySelector("button")?.focus();
  });

  /** A press made without a pointer, as a keyboard's is, goes on into the
      list it opened. */
  async function onclick(event: MouseEvent) {
    if (event.detail !== 0) return;
    await tick();
    if (steps.open) box?.querySelector<HTMLElement>("ol")?.focus({ preventScroll: true });
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || !steps.open) return;
    event.preventDefault();
    steps.toggle(false);
  }
</script>

{#if steps.line}
  <!-- A press leaves the focus where it is, so the keyboard stays as it is. -->
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div class={["steps", { leaving: steps.leaving }]} bind:this={box} {onclick} {onkeydown} onmousedown={(event) => event.preventDefault()} data-testid="steps-box">
    {#if steps.open}<StepList plan={steps.line.plan} still={steps.line.still} />{/if}
    <StepLine {steps} />
  </div>
{/if}

<style>
  .steps {
    --conv-small: 14px;
    --conv-meta: 14px;
    --conv-fine: 13px;
    flex: none;
    display: flex;
    flex-direction: column;
    /* With the keyboard up the list gives way, and the thread and the
       composer keep their room. On a small phone the list is about one
       step tall, and scrolls. */
    max-height: max(92px, min(50%, 100% - 230px));
    margin: 0 10px 8px;
    border-radius: 14px;
    background: var(--field-bg);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
  }

  .steps :global(button) {
    flex: none;
    gap: 10px;
    padding: 0 13px;
    border-radius: 14px;
  }

  .steps :global(button:not(.leaving)) {
    height: 48px;
  }

  .steps :global(button[aria-expanded="true"]) {
    border-radius: 0 0 14px 14px;
  }

  .steps :global(ol) {
    flex: 0 1 auto;
    min-height: 0;
    padding: 7px 13px;
    overscroll-behavior: contain;
  }

  .steps :global(li) {
    column-gap: 10px;
    padding: 6px 0;
  }

  .leaving {
    margin-bottom: 0;
    opacity: 0;
    transition: opacity 0.2s, margin-bottom 0.18s 0.16s;
  }

  /* A finger leaves no pointer resting on the line. */
  @media (hover: none) {
    .steps :global(button:hover) {
      background: none;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .leaving {
      transition: none;
    }
  }
</style>
