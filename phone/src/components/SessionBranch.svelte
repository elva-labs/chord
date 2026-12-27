<script lang="ts">
  import SessionBranch from "./SessionBranch.svelte";
  import SessionFold from "./SessionFold.svelte";
  import SessionRow from "./SessionRow.svelte";
  import Chevron from "$lib/components/Chevron.svelte";
  import type { ListedSession } from "../phone";
  import { display, view, expanded, currentChild, needsYou, sessionKey, startedWords, type SessionTree } from "../sessions.svelte";
  let { node, now, pinned = false, dim = false, nested = false, machine, onOpen }: {
    node: SessionTree; now: number; pinned?: boolean;
    dim?: boolean; nested?: boolean; machine?: string; onOpen: (session: ListedSession) => void;
  } = $props();
  const session = $derived(node.session);
  const key = $derived(sessionKey(session));
  const kids = $derived(node.started);
  const starter = $derived(node.starter);
  const searching = $derived(view.query.trim() !== "");
  const open = $derived(searching || Boolean(expanded[key]));
  const current = $derived(searching ? node.children : node.children.filter(currentChild));
  const done = $derived(searching ? [] : node.children.filter(child => !currentChild(child)));
  const showDone = $derived(Boolean(expanded["done:" + key]));
  function requests(nodes: SessionTree[]): SessionTree[] {
    return nodes.flatMap(n => [...(needsYou(n.session) ? [n] : []), ...requests(n.children)]);
  }
  const attention = $derived(requests(node.children));
</script>
<div class="branch" data-testid="session-branch" data-token={session.token}>
  <div class="own">
    {#if kids.length}<span class="rail-stem" data-testid="session-rail-stem" aria-hidden="true"></span>{/if}
    <SessionRow {session} {now} {pinned} {dim} {machine} {onOpen} />
    {#if starter && !nested}
      <div class="context">Started by {starter.title ?? starter.harness ?? "Untitled session"}</div>
    {/if}
  </div>
  {#if kids.length}
    <div class="count">
      <span class="rail-in" data-testid="count-rail" aria-hidden="true"></span>
      {#if open && node.children.length}<span class="rail-on" data-testid="count-on" aria-hidden="true"></span>{/if}
      <button class="summary" data-testid="sub-sessions-fold" aria-expanded={open}
        aria-label={startedWords(kids) + '. Sessions started by ' + (session.title ?? session.harness)}
        onclick={() => expanded[key] = !open}>
        <span>{startedWords(kids)}</span><Chevron open={open} size={14} />
      </button>
    </div>
  {/if}
  {#if !open}
    {#each attention as child}
      <button class="attention" data-testid="sub-session-attention" onclick={() => onOpen(child.session)}>
        <i class="request-dot" aria-hidden="true"></i><span class="who">{child.session.title ?? child.session.harness}</span> <span class="asks">{child.session.waits === "permission" ? "needs permission" : "needs you"}</span><span aria-hidden="true">↗</span>
      </button>
    {/each}
  {/if}
  {#if open && node.children.length}
    <div class="children" data-testid="sub-sessions">
      {#snippet branch(child: SessionTree, more: boolean)}
        <div class="child">
          <span class="rail-in" data-testid="session-rail-in" aria-hidden="true"></span>
          {#if more}<span class="rail-on" data-testid="session-rail-on" aria-hidden="true"></span>{/if}
          <SessionBranch nested node={child} {now} dim={!child.session.held && !display.pending(child.session.machine)} {onOpen} />
        </div>
      {/snippet}
      {#each current as child, index (sessionKey(child.session))}
        {@render branch(child, index < current.length - 1 || done.length > 0)}
      {/each}
      {#if done.length}
        <div class="child">
          <span class="rail-in fold-rail" aria-hidden="true"></span>
          {#if showDone}<span class="rail-on" aria-hidden="true"></span>{/if}
          <SessionFold id={key} count={done.length} done />
        </div>
        {#if showDone}
          {#each done as child, index (sessionKey(child.session))}
            {@render branch(child, index < done.length - 1)}
          {/each}
        {/if}
      {/if}
    </div>
  {/if}
</div>
<style>
  .own {
    position: relative;
    border-radius: var(--radius);
  }

  .count { position: relative; }
  .count .rail-in, .count .rail-on { left: 13.5px; }
  .count .rail-in { width: 12px; height: calc(50% + 0.5px); }
  .count .rail-on { top: calc(50% - var(--radius-sm)); }

  .summary {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 48px;
    width: 100%;
    padding: 8px 10px 8px 30px;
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
    top: calc(13px + max(11px, 0.725em));
    bottom: 0;
  }

  .rail-in,
  .rail-on {
    left: -14.5px;
  }

  .rail-in {
    top: 0;
    width: 24.5px;
    height: calc(9.5px + max(11px, 0.725em));
    border-bottom: 1px solid var(--rule-strong);
    border-bottom-left-radius: var(--radius-sm);
  }

  .fold-rail { height: 24.5px; width: 21px; }

  .rail-on {
    top: calc(9px + max(11px, 0.725em) - var(--radius-sm));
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
