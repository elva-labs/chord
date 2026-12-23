<script lang="ts">
  import { onMount } from "svelte";
  import type { Snippet } from "svelte";
  import { covered } from "../route.svelte";

  interface Props {
    title: string;
    children: Snippet;
    onClose: () => void;
    testid: string;
  }

  let { title, children, onClose, testid }: Props = $props();

  let sheet = $state<HTMLElement | null>(null);

  const options = () => [...(sheet?.querySelectorAll<HTMLElement>("button:not(:disabled), input") ?? [])];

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
  <button class="close" aria-label="Close {title}" onclick={onClose}>×</button>
  <div class="list">{@render children()}</div>
</div>

<style>
  .list :global(.primary) { margin: 12px 20px; width: calc(100% - 40px); min-height: 48px; justify-content: center; border-radius: 12px; background: var(--accent); color: var(--on-accent, var(--surface)); }
  .list :global(.secondary) { justify-content: center; }
  .list :global(.metrics) { display: flex; flex-wrap: wrap; gap: 20px; margin: 16px 20px; }
  .list :global(.metrics > div) { display: flex; flex-direction: column; }
  .list :global(.metrics strong) { font-size: 1.5rem; }
  .list :global(.metrics span) { color: var(--ink-2); }
  .close { position: absolute; right: calc(var(--inset-right) + 6px); top: 4px; width: 48px; height: 48px; border: 0; background: none; color: inherit; font-size: 24px; }
  .list :global(.value) { max-width: 46%; overflow-wrap: anywhere; text-align: right; color: var(--ink-2); font-size: .875rem; }
  .list :global(svg) { flex: none; }
  .list :global(p) { margin: 12px 20px; color: var(--ink-2); line-height: 1.5; }
  .list :global(input) { box-sizing: border-box; margin: 8px 20px; width: calc(100% - 40px); min-height: 48px; font: inherit; color: inherit; background: var(--surface-2); border: 1px solid var(--rule); border-radius: 8px; padding: 8px; }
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
    padding: 10px 56px 16px 20px;
    font-size: .875rem;
    font-weight: 600;
    color: var(--ink-2);
  }

  .list {
    overflow-y: auto;
  }

  .list :global(button) {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 64px;
    padding: 8px 20px;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
  }

  .list :global(button):active {
    background: var(--surface-2);
  }

  .list :global(button):disabled {
    opacity: 0.5;
  }

  .list :global(.words) {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .list :global(.name) {
    font-size: 1rem;
  }

  .list :global(.about) {
    font-size: .875rem;
    color: var(--ink-2);
  }

  /* On its side a phone is low, and the keyboard takes half of that. */
  @media (max-height: 500px) {
    .sheet {
      max-height: calc(100dvh - var(--inset-top) - 8px);
    }
  }
</style>
