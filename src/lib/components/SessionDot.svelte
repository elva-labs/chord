<script lang="ts">
  import { dotAge, isLive, type Session } from "$lib/sessions.svelte";
  import { conducting, stateWord } from "$lib/orchestrator.svelte";
  import { secretWaits } from "$lib/secrets.svelte";
  import { trustPending } from "$lib/conductor.svelte";
  let { session, now = Date.now(), current = false, testid = "chat-state-mark" }: {
    session: Session; now?: number; current?: boolean; testid?: string;
  } = $props();
  let quiet = $derived(current && !conducting(session) && !session.unread && session.needs !== "permission" && !secretWaits(session.token));
</script>
<span class={["dot", {
  live: !quiet && isLive(session),
  recent: !quiet && dotAge(session, now) === "recent",
  stale: !quiet && dotAge(session, now) === "stale",
  working: conducting(session),
  unread: session.unread,
  permission: session.needs === "permission" || secretWaits(session.token) || trustPending(session.key),
}]} title={stateWord(session)} data-testid={testid}></span>
<style>
  .dot { width: var(--dot, 7px); height: var(--dot, 7px); flex: none; box-sizing: border-box; border-radius: 50%; border: 1px solid color-mix(in srgb, var(--ink-3) 60%, transparent); background: color-mix(in srgb, var(--ink-3) 60%, transparent); }
  .live, .recent { background: var(--add); border-color: var(--add); }
  .stale { background: var(--dormant); border-color: var(--dormant); }
  .working { animation: breathe 1.2s ease-in-out infinite; }
  .unread { background: var(--accent); border-color: var(--accent); box-shadow: 0 0 0 2px var(--accent-soft); }
  .permission { background: var(--clear-surface); border-color: var(--accent); box-shadow: 0 0 0 2px var(--accent-soft); animation: none; }
  @keyframes breathe { 50% { opacity: .35; } }
  @media (prefers-reduced-motion: reduce) { .working { animation: none; } }
</style>
