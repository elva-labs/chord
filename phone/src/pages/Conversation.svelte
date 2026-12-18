<script lang="ts">
  /**
   * A session's conversation, pushed over the list: its top bar, with the
   * way back, the session's name, and its project and machine. What it
   * holds is drawn by the conversation screen.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { back } from "../route.svelte";
  import { following, machineName } from "../sessions.svelte";

  let { machine, token }: { machine: string; token: string } = $props();

  const session = $derived(following.list?.sessions.find((s) => s.machine === machine && s.token === token));
  const where = $derived(
    following.list?.machines.find((m) => m.device === machine),
  );
</script>

<main class="conversation" data-testid="conversation" data-token={token}>
  <header class="top">
    <button class="ib" aria-label="Back" data-testid="back" onclick={back}><Icon name="up" size={20} /></button>
    <span class="tt">
      <b>{session?.title ?? session?.harness ?? "Session"}</b>
      <small>{[session?.projectName, machineName(where)].filter(Boolean).join(" · ")}</small>
    </span>
  </header>
</main>

<style>
  .conversation {
    min-height: 100vh;
    min-height: 100dvh;
    padding: var(--inset-top) var(--inset-right) var(--inset-bottom) var(--inset-left);
    background: var(--deep);
    color: var(--ink);
  }

  .top {
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 52px;
    padding: 0 8px 0 6px;
  }

  .ib {
    flex: none;
    width: 40px;
    height: 40px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--ink);
  }

  .ib :global(svg) {
    transform: rotate(-90deg);
  }

  .tt {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .tt b,
  .tt small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tt b {
    font-size: 17px;
    font-weight: 600;
    color: var(--accent);
  }

  .tt small {
    font-size: 12.5px;
    color: var(--ground-quiet);
  }
</style>
