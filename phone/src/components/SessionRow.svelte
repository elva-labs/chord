<script lang="ts">
  /**
   * One session in the list: its dot, its name and when it was last active
   * on the first line, and under it what the row needs to say. A row that
   * needs the person, pinned in Needs you, carries its project and machine
   * as tags and says what it waits on. A terminal session is dimmed: it is
   * read on the desktop.
   */
  import { onDestroy } from "svelte";
  import SessionMenu from "./SessionMenu.svelte";
  import MachineTag from "$lib/components/MachineTag.svelte";
  import type { ListedSession } from "../phone";
  import { dotOf, needsWords, timeWords } from "../sessions.svelte";

  interface Props {
    session: ListedSession;
    now: number;
    /** It stands in Needs you, away from its project. */
    pinned?: boolean;
    machine?: string;
    /** Its machine is away. */
    dim?: boolean;
    onOpen: (session: ListedSession) => void;
  }

  let { session, now, pinned = false, machine, dim = false, onOpen }: Props = $props();

  const id = $props.id();
  let menu = $state(false);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let suppress = false;
  let start = { x: 0, y: 0 };
  function cancel() { if (timer !== null) clearTimeout(timer); timer = null; }
  function down(event: PointerEvent) {
    cancel(); suppress = false;
    start = { x: event.clientX, y: event.clientY };
    timer = setTimeout(() => { suppress = true; menu = true; }, 500);
  }
  onDestroy(cancel);
  const dot = $derived(dotOf(session, now));
  const asks = $derived(needsWords(session));
  const name = $derived(session.title ?? session.harness ?? "Untitled session");
  const strong = $derived(session.unread || session.waits !== null);
</script>

<div class="session-item">
<button
  class="row"
  class:muted={session.terminal}
  class:dim
  data-testid="session-row"
  data-token={session.token}
  aria-haspopup="dialog"
  aria-label={name}
  aria-describedby={`${id}-status`}
  onpointerdown={down}
  onpointermove={(event) => { if (Math.hypot(event.clientX - start.x, event.clientY - start.y) > 10) cancel(); }}
  onpointerup={cancel}
  onpointercancel={cancel}
  oncontextmenu={(event) => { event.preventDefault(); cancel(); suppress = true; menu = true; }}
  onkeydown={(event) => { if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) { event.preventDefault(); menu = true; } }}
  onclick={() => { if (suppress) { suppress = false; return; } onOpen(session); }}
>
  <span class="dotcol"><i class="dot {dot}" data-testid="session-dot" data-dot={dot}></i></span>
  <span class="txt">
    <span id={`${id}-status`} class="sr-only">{[session.projectName, machine, asks, session.terminal ? "Read on the desktop" : null].filter(Boolean).join(". ")}</span>
    <span class="first">
      <span class="name" class:strong class:quiet={!session.live && !strong}>{name}</span>
      <time>{timeWords(session, now)}</time>
    </span>
    {#if pinned}
      <span class="second">
        <MachineTag name={session.projectName} />
        {#if machine}<MachineTag name={machine} />{/if}
        {#if asks}<em class:asks={session.waits !== null}>{asks}</em>{/if}
      </span>
    {:else if session.terminal}
      <span class="second"><MachineTag name="Terminal" /><em>Read on the desktop</em></span>
    {:else if asks}
      <span class="second"><em class:asks={session.waits !== null}>{asks}</em></span>
    {/if}
  </span>
</button>

<button class="menu-action" aria-label={`Session menu for ${name}`} onclick={() => (menu = true)}>⋯</button>
</div>

{#if menu}<SessionMenu {session} onClose={() => (menu = false)} onOpen={() => onOpen(session)} />{/if}

<style>
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  .session-item { position: relative; }
  /* Beside the long press, for a reader of the screen and a keyboard: out
     of sight until a key reaches it. */
  .menu-action { position: absolute; right: 4px; top: 4px; width: 40px; height: 40px; border: 0; border-radius: var(--radius); background: var(--surface); color: var(--ink-2); font: inherit; }
  .menu-action:not(:focus-visible) { width: 1px; height: 1px; padding: 0; overflow: hidden; clip-path: inset(50%); }
  .row {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    width: 100%;
    min-height: 48px;
    padding: 9px 10px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
  }

  .row:active {
    background: color-mix(in srgb, var(--ink) 8%, transparent);
  }

  .row.muted,
  .row.dim {
    opacity: 0.62;
  }

  /* As tall as the title's line at any text size. */
  .dotcol {
    height: max(22px, 1.45em);
    display: flex;
    align-items: center;
  }

  .txt {
    flex: 1;
    min-width: 0;
  }

  .first {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 15px;
    color: var(--ink);
  }

  .name.quiet {
    color: var(--ink-2);
  }

  .name.strong {
    font-weight: 500;
  }

  time {
    flex: none;
    font-size: 12.5px;
    color: var(--ground-quiet);
  }

  .second {
    display: flex;
    gap: 6px;
    align-items: center;
    margin-top: 1px;
    overflow: hidden;
    font-size: 13px;
    color: var(--ground-quiet);
    white-space: nowrap;
  }

  /* The desktop's tag, at the size a phone reads. */
  .second :global(.machine-tag) {
    padding: 0 6px;
    font-size: 11.5px;
    line-height: 1.5;
  }

  em {
    font-style: normal;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  em.asks {
    color: var(--accent);
  }

  /* The desktop's dots, a step larger for a thumb's list. */
  .dot {
    --size: 8px;
    --done: color-mix(in srgb, var(--ink-3) 60%, transparent);
    display: inline-block;
    flex: none;
    width: var(--size);
    height: var(--size);
    border: 1px solid var(--done);
    border-radius: 50%;
    background: var(--done);
  }

  .dot.live {
    background: var(--add);
    border-color: var(--add);
  }

  .dot.stale {
    background: var(--dormant);
    border-color: var(--dormant);
  }

  .dot.working {
    animation: breathe 1.2s ease-in-out infinite;
  }

  .dot.unread {
    background: var(--accent);
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }

  .dot.permission {
    background: transparent;
    border: 1.5px solid var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }

  .dot.away {
    background: none;
    border-color: var(--ink-3);
    animation: none;
  }

  .dot.away.working {
    border-color: var(--add);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--add) 22%, transparent);
  }

  @keyframes breathe {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.35;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .dot.working {
      animation: none;
    }
  }
</style>
