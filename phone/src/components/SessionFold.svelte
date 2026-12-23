<script lang="ts">
  import Chevron from "$lib/components/Chevron.svelte";
  import { earlierLabel } from "$lib/sessionFold";
  import { expanded } from "../sessions.svelte";

  let { id, count, done = false }: { id: string; count: number; done?: boolean } = $props();
  const key = $derived((done ? "done:" : "earlier:") + id);
  const open = $derived(Boolean(expanded[key]));
</script>

<button data-testid={done ? "done-fold" : "earlier-fold"} aria-expanded={open}
  onclick={() => expanded[key] = !open}>
  <Chevron {open} size={14} />
  <span>{done ? `Done · ${count}` : earlierLabel(count)}</span>
</button>

<style>
  button {
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: 48px;
    width: 100%;
    padding: 0 7px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    color: var(--ground-quiet);
    font: inherit;
    font-size: 0.8667rem;
    text-align: left;
  }
  button:active { background: var(--surface-2); }
</style>
