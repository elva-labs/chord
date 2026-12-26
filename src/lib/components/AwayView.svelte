<script lang="ts">
  import type { ElsewhereSession } from "$lib/core";
  import { harnessName } from "$lib/harness.svelte";
  import MoveLine from "./MoveLine.svelte";
  import { openOnOf } from "$lib/openable";
  import { openingSaid } from "$lib/openOn.svelte";
  import { continuing } from "$lib/continuing.svelte";
  import { elsewhere, machineName } from "$lib/elsewhere.svelte";

  let { session }: { session: ElsewhereSession } = $props();

  const there = $derived(openOnOf(session, elsewhere.now));
  const failed = $derived(openingSaid(session));
  const unavailable = $derived(there?.kind === "closed" || there?.kind === "off" ? there : null);
  const still = $derived({
    text: failed ?? unavailable?.line ?? (there ? `Opening on ${machineName(session)}…` : "This machine is unavailable."),
    tip: unavailable?.tip ?? null,
    move: there?.kind === "open",
  });
</script>

<div class="away" tabindex="-1" data-testid="away-view">
  <div class="body">{#if there?.kind !== "open" && !continuing.moves[session.token]}<p data-testid="away-hint">Its conversation opens when {machineName(session)} is back.</p>{/if}</div>
  <div class="foot">
    <MoveLine token={session.token} {still} />
    <div class="compose" aria-disabled="true" data-testid="away-composer">
      Message {session.harness === null ? "the agent" : harnessName(session.harness)}
    </div>
  </div>
</div>

<style>
  .away {
    position: absolute;
    inset: 0;
    z-index: 2;
    outline: none;
    display: flex;
    flex-direction: column;
    background: var(--surface);
    font-family: var(--chrome);
    color: var(--ink);
  }
  .away > :global(*) {
    --conv-gutter: clamp(24px, 2.5%, 48px);
    --conv-wide: calc((100% - 520px) * 1000);
  }
  :global(:root[data-cards]) .away {
    background: var(--paint-surface);
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    place-items: center;
    padding: 24px;
  }
  .body p {
    margin: 0;
    max-width: 44ch;
    text-align: center;
    font-size: 12.5px;
    color: var(--ink-3);
  }
  .foot {
    flex: none;
    padding: 0 max(14px, min(var(--conv-gutter), var(--conv-wide))) 14px;
  }
  .compose {
    height: 64px;
    padding: 10px 12px;
    border-radius: calc(var(--radius) + 5px);
    background: var(--field-bg);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font-size: 13px;
    color: var(--ink-3);
    opacity: 0.55;
  }
</style>
