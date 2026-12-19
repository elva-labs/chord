<script lang="ts">
  import SessionBranch from "./SessionBranch.svelte";
  import SessionRow from "./SessionRow.svelte";
  import Chevron from "$lib/components/Chevron.svelte";
  import type { ListedSession } from "../phone";
  import { view, expanded, needsYou, sessionKey, startedWords, type SessionTree } from "../sessions.svelte";
  let { node, all, now, pinned = false, dim = false, nested = false, machine, onOpen }: {
    node: SessionTree; all: ListedSession[]; now: number; pinned?: boolean;
    dim?: boolean; nested?: boolean; machine?: string; onOpen: (session: ListedSession) => void;
  } = $props();
  const session = $derived(node.session);
  const key = $derived(sessionKey(session));
  const kids = $derived(all.filter(s => s.starter === session.token && s.token !== session.token));
  const starter = $derived(all.find(s => s.token === session.starter));
  const open = $derived(view.query.trim() !== "" || Boolean(expanded[key]));
  function requests(nodes: SessionTree[]): SessionTree[] {
    return nodes.flatMap(n => [...(needsYou(n.session) ? [n] : []), ...requests(n.children)]);
  }
  const attention = $derived(requests(node.children));
</script>
<div class="branch" data-testid="session-branch" data-token={session.token}>
  <div class="own">
    <SessionRow {session} {now} {pinned} {dim} {machine} {onOpen} />
    {#if starter && !nested}
      <div class="context">Started by {starter.title ?? starter.harness ?? "Untitled session"}</div>
    {/if}
    {#if kids.length}
      <button class="summary" data-testid="sub-sessions-fold" aria-expanded={open}
        aria-label={startedWords(kids) + '. Sessions started by ' + (session.title ?? session.harness)}
        onclick={() => expanded[key] = !open}>
        <span>{startedWords(kids)}</span><Chevron open={open} size={14} />
      </button>
    {/if}
  </div>
  {#if !open}
    {#each attention as child}
      <button class="attention" data-testid="sub-session-attention" onclick={() => onOpen(child.session)}>
        <i class="request-dot" aria-hidden="true"></i><span>{child.session.title ?? child.session.harness} {child.session.waits === "permission" ? "needs permission" : "needs you"}</span><span aria-hidden="true">↗</span>
      </button>
    {/each}
  {/if}
  {#if open && node.children.length}
    <div class="children" data-testid="sub-sessions">
      {#each node.children as child (sessionKey(child.session))}
        <SessionBranch nested node={child} {all} {now} dim={!child.session.held} {onOpen} />
      {/each}
    </div>
  {/if}
</div>
<style>
  .own {
    border-radius: var(--radius);
  }

  .summary {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 48px;
    width: calc(100% - 30px);
    margin-left: 30px;
    padding: 8px 10px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    color: var(--ink-2);
    font: inherit;
    font-size: 0.8667rem;
    text-align: left;
  }

  .summary:active {
    background: var(--surface-2);
  }

  .children {
    margin-left: 28px;
    border-left: 1px solid var(--rule-strong);
  }

  .context {
    padding: 0 10px 5px 30px;
    color: var(--ground-quiet);
    font-size: 0.8rem;
    overflow-wrap: anywhere;
  }

  .attention {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 48px;
    margin: 0 10px 0 30px;
    width: calc(100% - 40px);
    padding: 8px 10px;
    border: 0;
    border-radius: var(--radius);
    background: var(--accent-soft);
    color: var(--accent);
    font: inherit;
    font-size: 0.8667rem;
    text-align: left;
  }

  .attention span:first-of-type {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .request-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border: 1.5px solid var(--accent);
    border-radius: 50%;
    box-shadow: 0 0 0 2px var(--accent-soft);
  }
</style>
