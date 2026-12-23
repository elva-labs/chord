<script lang="ts">
  /**
   * A session of another of the user's machines that is not open live: its
   * machine is out of reach, or the session is on its way here. Its line
   * says which, above a composer that is off.
   */
  import MoveLine from "$lib/components/MoveLine.svelte";
  import { continuing } from "$lib/continuing.svelte";
  import type { ElsewhereSession } from "$lib/core";
  import { elsewhere, machineName } from "$lib/elsewhere.svelte";
  import { harnessName } from "$lib/harness.svelte";
  import { copyFrom, copyLine } from "$lib/moveWords";
  import { openOnOf } from "$lib/openable";
  import { openOn } from "$lib/openOn.svelte";
  import { atStart } from "$lib/relay.svelte";

  let { session }: { session: ElsewhereSession } = $props();

  let there = $derived(openOnOf(session, elsewhere.now));
  let failed = $derived(openOn.failed[session.token] ?? null);
  /** Why it is not open live, and how far the account's copy goes. */
  let still = $derived.by(() => {
    if (failed !== null) return { text: failed, tip: null, copy: false };
    if (there?.kind === "open" || there?.kind === "looking") return null;
    if (session.turn !== "idle" || (session.workSince ?? null) !== null) return { ...copyLine(session), copy: true };
    const why = there?.line ?? `${atStart(machineName(session))} cannot be reached now.`;
    const from = copyFrom(session);
    return { text: `${why} Move here uses its ${from === null ? "last copy" : `copy from ${from}`}.`, tip: there?.tip ?? null, copy: true };
  });
</script>

<div class="away" data-testid="away-view">
  <div class="body">
    {#if still !== null && failed === null && continuing.moves[session.token] === undefined}
      <p data-testid="away-hint">Its conversation shows here once {machineName(session)} is back, or once it moves here.</p>
    {/if}
  </div>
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
    display: flex;
    flex-direction: column;
    background: var(--surface);
    font-family: var(--chrome);
    color: var(--ink);
    --conv-gutter: clamp(24px, 2.5%, 48px);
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
    padding: 0 max(14px, var(--conv-gutter)) 14px;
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
