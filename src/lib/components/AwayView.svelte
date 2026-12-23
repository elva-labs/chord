<script lang="ts">
  /**
   * A session of another of the user's machines that is not open live: its
   * machine is out of reach or still opening, or the session is on its way
   * here. It reads as the last copy the account holds, read only, above a
   * composer that is off. Its line says why, and from when the copy is.
   * Reading it moves nothing: the session stays its machine's.
   */
  import { onDestroy, tick, untrack } from "svelte";
  import MoveLine from "$lib/components/MoveLine.svelte";
  import Thread from "$lib/components/conversation/Thread.svelte";
  import { continuing } from "$lib/continuing.svelte";
  import { Conversation } from "$lib/conversation.svelte";
  import { core, type ElsewhereSession, type NoCopy } from "$lib/core";
  import { elsewhere, machineName } from "$lib/elsewhere.svelte";
  import { harnessLabel, harnessName } from "$lib/harness.svelte";
  import { withImagesOf } from "$lib/historyImages";
  import { stillLine } from "$lib/moveWords";
  import { openOnOf } from "$lib/openable";
  import { openOn } from "$lib/openOn.svelte";
  import { hostOf } from "$lib/remotePath";
  import { readsAt } from "$lib/spot";

  let { session, project }: { session: ElsewhereSession; project: string } = $props();

  /** The copy on screen, by the id it is held under. */
  let copy = $state.raw<{ id: string; conversation: Conversation; root: string } | null>(null);
  /** Why there is no copy to show. */
  let none = $state.raw<{ why: NoCopy; reason: string | null } | null>(null);
  let thread = $state<Thread | null>(null);
  /** The read under way; one that ends after another began is let go. */
  let reading: string | null = null;

  const done = (id: string | null) => {
    if (id !== null) void core().accountLastCopyDone(id).catch(() => {});
  };

  async function read() {
    done(reading);
    const id = crypto.randomUUID();
    reading = id;
    const { token } = session;
    const folder = project === "" || hostOf(project) !== null ? null : project;
    let missing: { why: NoCopy; reason: string | null };
    try {
      const found = await core().accountLastCopy(id, token, folder);
      if (reading !== id) return done(id);
      if (found.state === "here") {
        const of = {
          agent: found.agent,
          project: found.project,
          cwd: found.cwd,
          session: found.session,
          configDir: found.configDir,
        };
        const history = await core().integratedHistory({ ...of, imagesApart: true });
        if (reading !== id) return done(id);
        const conversation = new Conversation();
        // All of it is from before: a turn it stops in is over here.
        const items = (history?.items ?? []).map((item) => ({ ...withImagesOf(item, of), conversationId: of.session }));
        conversation.lay({ items, cut: history?.cut ?? false }, { at: null, since: null });
        // A newer copy takes the place of an older one under the reader.
        const spot = thread?.spot() ?? null;
        const before = copy?.id ?? null;
        copy = { id, conversation, root: found.cwd };
        none = null;
        reading = null;
        done(before);
        await tick();
        if (spot !== null) await thread?.goToSpot(spot);
        return;
      }
      missing = { why: found.why, reason: found.reason };
    } catch (error) {
      missing = { why: "failed", reason: error instanceof Error ? error.message : String(error) };
    }
    done(id);
    if (reading !== id) return;
    reading = null;
    // An older copy on screen stays while a newer one cannot be read.
    if (copy === null) none = missing;
  }

  /** The copy the account holds now: a newer one is read as it comes. */
  let head = $derived(session.copy?.head ?? null);
  $effect(() => {
    if (head !== null) untrack(() => void read());
  });
  let missing = $derived(copy !== null ? null : head === null ? { why: "notSynced" as const, reason: null } : none);

  $effect(() => {
    const { token } = session;
    return readsAt(token, () => thread?.spot() ?? null);
  });
  onDestroy(() => {
    done(reading);
    done(copy?.id ?? null);
    reading = null;
  });

  function again() {
    none = null;
    void read();
  }

  let there = $derived(openOnOf(session, elsewhere.now));
  let still = $derived(stillLine(session, there, openOn.failed[session.token] ?? null, missing, again));
  let agent = $derived(session.harness === null ? "the agent" : harnessLabel(session.harness));
  let empty = $derived(copy?.conversation.entries.length === 0);
</script>

<div class="away" data-testid="away-view">
  {#if copy !== null && !empty}
    {#key copy.id}
      <Thread bind:this={thread} conversation={copy.conversation} root={copy.root} intro={null} {agent} />
    {/key}
  {:else}
    <div class="body">
      {#if missing !== null}
        {#if there?.kind !== "open" && continuing.moves[session.token] === undefined}
          <p data-testid="away-hint">Its conversation shows here once {machineName(session)} is back{still.move ? ", or once it moves here" : ""}.</p>
        {/if}
      {:else}
        <p role="status" data-testid="away-reading">{empty ? "This copy holds no messages." : "Reading its conversation…"}</p>
      {/if}
    </div>
  {/if}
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
    --conv-size: 13.5px;
    --conv-small: var(--row-size);
    --conv-meta: var(--meta-size);
    --conv-fine: calc(var(--meta-size) - 0.5px);
    --conv-measure: 140ch;
  }
  .away > :global(*) {
    --conv-gutter: clamp(24px, 2.5%, 48px);
    --conv-wide: calc((100% - 520px) * 1000);
  }
  :global(:root:not([data-look="modern"])) .away {
    --conv-size: 12.5px;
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
