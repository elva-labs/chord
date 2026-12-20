<script lang="ts">
  import SessionBranch from "./SessionBranch.svelte";
  import SessionRow from "./SessionRow.svelte";
  import Chevron from "$lib/components/Chevron.svelte";
  import type { ListedSession } from "../phone";
  import { display, view, expanded, needsYou, sessionKey, startedWords, type SessionTree } from "../sessions.svelte";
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
    {#if open && node.children.length}<span class="rail-stem" data-testid="session-rail-stem" aria-hidden="true"></span>{/if}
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
        <i class="request-dot" aria-hidden="true"></i><span class="who">{child.session.title ?? child.session.harness}</span> <span class="asks">{child.session.waits === "permission" ? "needs permission" : "needs you"}</span><span aria-hidden="true">↗</span>
      </button>
    {/each}
  {/if}
  {#if open && node.children.length}
    <div class="children" data-testid="sub-sessions">
      {#each node.children as child, index (sessionKey(child.session))}
        <div class="child">
          <span class="rail-in" data-testid="session-rail-in" aria-hidden="true"></span>
          {#if index < node.children.length - 1}<span class="rail-on" data-testid="session-rail-on" aria-hidden="true"></span>{/if}
          <SessionBranch nested node={child} {all} {now} dim={!child.session.held && !display.pending(child.session.machine)} {onOpen} />
        </div>
      {/each}
    </div>
  {/if}
</div>
<style>
  .own {
    position: relative;
    border-radius: var(--radius);
  }

  .summary {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 8px;
    min-height: 48px;
    width: calc(100% - 20px);
    margin-left: 20px;
    /* The tap keeps its 48 pixels and reaches a little into the space below. */
    margin-bottom: -10px;
    padding: 4px 10px 20px;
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
  }

  /* The desktop rail's one-pixel borders and rounded elbow join the
     starter's dot column to each child's dot. The incoming rail ends at
     the dot; only a child with a following sibling carries it onward. */
  .child {
    position: relative;
  }

  .rail-stem,
  .rail-in,
  .rail-on {
    position: absolute;
    border-left: 1px solid var(--rule-strong);
    pointer-events: none;
  }

  .rail-stem {
    left: 13.5px;
    top: 24px;
    bottom: 0;
  }

  .rail-in,
  .rail-on {
    left: -14.5px;
  }

  .rail-in {
    top: 0;
    width: 24.5px;
    height: 20.5px;
    border-bottom: 1px solid var(--rule-strong);
    border-bottom-left-radius: var(--radius-sm);
  }

  .rail-on {
    top: 20px;
    bottom: 0;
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

  .who {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .asks {
    flex: 1 0 auto;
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
