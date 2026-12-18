<script lang="ts">
  import { dotAge, isLive, type Session } from "$lib/sessions.svelte";
  import { conducting, stateWord } from "$lib/orchestrator.svelte";
  import { secretWaits } from "$lib/secrets.svelte";
  let { session, now = Date.now(), current = false }: { session: Session; now?: number; current?: boolean } = $props();
  let quiet = $derived(current && !conducting(session) && !session.unread && session.needs !== "permission" && !secretWaits(session.token));
</script>
<span class="dot" class:live={!quiet && isLive(session)} class:recent={!quiet && dotAge(session, now) === "recent"}
  class:stale={!quiet && dotAge(session, now) === "stale"} class:working={conducting(session)} class:unread={session.unread}
  class:permission={session.needs === "permission" || secretWaits(session.token)} title={stateWord(session)} data-testid="chat-state-mark"></span>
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
