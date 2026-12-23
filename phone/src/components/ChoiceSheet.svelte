<script lang="ts">
  /**
   * A sheet that rises from the foot with one list of choices, the model
   * or the effort, each with its line on what it does and the one in use
   * ticked. A choice is taken at once and the sheet goes; a press above it,
   * Escape and the system's back put it away too. The focus goes to the
   * choice in use, stays in the sheet while it is up, and goes back to
   * where it was.
   */
  import { onMount } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import type { Choice } from "$lib/runChoices";
  import { covered } from "../route.svelte";

  interface Props {
    title: string;
    choices: Choice[];
    onPick: (value: string) => void;
    onClose: () => void;
    testid: string;
  }

  let { title, choices, onPick, onClose, testid }: Props = $props();

  let sheet = $state<HTMLElement | null>(null);

  const options = () => [...(sheet?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];

  onMount(() => {
    const from = document.activeElement;
    const uncover = covered(() => onClose());
    const first = options();
    (first.find((option) => option.getAttribute("aria-selected") === "true") ?? first[0] ?? sheet)?.focus();
    return () => {
      uncover();
      if (from instanceof HTMLElement && from.isConnected) from.focus({ preventScroll: true });
    };
  });

  function pressed(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      onClose();
    } else if (event.key === "Tab") {
      event.preventDefault();
      const among = options();
      const at = among.indexOf(document.activeElement as HTMLButtonElement);
      const step = event.shiftKey ? -1 : 1;
      among[at === -1 ? 0 : (at + step + among.length) % among.length]?.focus();
    }
  }
</script>

<svelte:window onkeydown={pressed} />

<button class="shade" tabindex="-1" aria-label="Close" data-testid="{testid}-shade" onclick={onClose}></button>
<div bind:this={sheet} class="sheet" role="dialog" aria-modal="true" aria-label={title} tabindex="-1" data-testid={testid}>
  <div class="grip"></div>
  <div class="head">{title}</div>
  <div class="list" role="listbox" aria-label={title}>
    {#each choices as choice (choice.value)}
      <button
        role="option"
        aria-selected={choice.on === true}
        disabled={choice.off === true}
        data-testid="{testid}-choice"
        data-value={choice.value}
        onclick={() => {
          onClose();
          if (choice.on !== true) onPick(choice.value);
        }}
      >
        <span class="words">
          <span class="name">{choice.name}</span>
          {#if choice.about !== null}<span class="about">{choice.about}</span>{/if}
        </span>
        {#if choice.on}<span class="tick"><Icon name="check" size={18} /></span>{/if}
      </button>
    {/each}
  </div>
</div>

<style>
  .shade {
    position: fixed;
    inset: 0;
    z-index: 5;
    border: 0;
    background: rgb(0 0 0 / 0.32);
  }

  .sheet {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 6;
    max-height: 70vh;
    display: flex;
    flex-direction: column;
    padding: 6px var(--inset-right) calc(max(var(--inset-bottom), var(--inset-keyboard)) + 10px) var(--inset-left);
    border-radius: 18px 18px 0 0;
    background: var(--surface);
    color: var(--ink);
    box-shadow: 0 -8px 28px -12px rgb(0 0 0 / 0.4);
  }

  .sheet:focus {
    outline: none;
  }

  .grip {
    align-self: center;
    width: 36px;
    height: 4px;
    margin: 4px 0 8px;
    border-radius: 2px;
    background: var(--rule-strong);
  }

  .head {
    padding: 4px 20px 8px;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink-2);
  }

  .list {
    overflow-y: auto;
  }

  .list button {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 52px;
    padding: 8px 20px;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
  }

  .list button:active {
    background: var(--surface-2);
  }

  .list button:disabled {
    opacity: 0.5;
  }

  .words {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .name {
    font-size: 15.5px;
  }

  .about {
    font-size: 13px;
    color: var(--ink-2);
  }

  .tick {
    flex: none;
    color: var(--accent);
    display: inline-flex;
  }

  /* On its side a phone is low, and the keyboard takes half of that. */
  @media (max-height: 500px) {
    .sheet {
      max-height: calc(100dvh - var(--inset-top) - 8px);
    }
  }
</style>
