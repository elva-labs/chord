<script lang="ts">
  import { accountOf, accountLabel, names } from "$lib/accounts.svelte";
  import { chordFor, describe, keys as keySettings } from "$lib/keys.svelte";
  import { installed, harnessLabel } from "$lib/harness.svelte";
  import { fade } from "svelte/transition";
  import { tick, untrack, onMount } from "svelte";
  import { chats, chatRows, pastChats } from "$lib/chats.svelte";
  import { quickChats, clickChat, toggleQuickChats, windowKey } from "$lib/quickChats.svelte";
  import { byKey, create, sessions, shownName, markRead, type Session, type HistoryEntry } from "$lib/sessions.svelte";
  import { focusPane } from "$lib/layout.svelte";
  import { goTo, activate, workspace } from "$lib/workspace.svelte";
  import { compact } from "$lib/compact.svelte";
  import { handleOf, launch, linkFor, settleChatStart, unspoken, interrupt } from "$lib/integrated.svelte";
  import { itemsFor } from "$lib/media.svelte";
  import { showMedia } from "$lib/files.svelte";
  import ConversationView from "./conversation/ConversationView.svelte";
  import Icon from "./conversation/Icon.svelte";

  let panel = $state<HTMLElement>();
  let draggedTitle = false;
  let bubble = $state<HTMLButtonElement>();
  let previous: HTMLElement | null = null;
  let list = $state(false);
  let query = $state("");
  let selected = $state(0);
  let bottom = $state(70);
  let bubbleBottom = $state(36);
  let paneWidth = $state(300);
  let left = $state(8);
  let moved = $state(false);
  let movedBottom = $state(0);
  let width = $state(400);
  let height = $state(520);
  let askingHeight = $state(0);
  function resize(e: PointerEvent, edge: string) {
    e.preventDefault();
    const x = e.clientX, y = e.clientY, w = width, h = height, l = left, b = moved ? movedBottom : bottom;
    const move = (event: PointerEvent) => {
      const dx = event.clientX - x, dy = event.clientY - y;
      if (edge.includes("e")) width = Math.max(340, Math.min(innerWidth - left - 8, w + dx));
      if (edge.includes("w")) { width = Math.max(340, Math.min(l + w - 8, w - dx)); left = l + w - width; }
      if (edge.includes("n")) height = Math.max(360, Math.min(innerHeight - b - 8, h - dy));
      if (edge.includes("s")) { height = Math.max(360, Math.min(h + b - 8, h + dy)); moved = true; movedBottom = b + h - height; }
    };
    const end = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", end); };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", end);
  }
  function drag(e: PointerEvent) {
    if ((e.target as Element).closest("button:not(.title)")) return;
    const x = e.clientX, y = e.clientY, wasLeft = left, wasBottom = moved ? movedBottom : bottom;
    const move = (event: PointerEvent) => {
      if (Math.abs(event.clientX - x) + Math.abs(event.clientY - y) < 3) return;
      draggedTitle = true;
      moved = true;
      left = Math.max(8, Math.min(innerWidth - width - 8, wasLeft + event.clientX - x));
      movedBottom = Math.max(8, Math.min(innerHeight - 80, wasBottom - event.clientY + y));
    };
    const end = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", end); };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", end);
  }
  let current = $derived(quickChats.key === null ? null : byKey(quickChats.key));
  let target = $derived(clickChat());
  let asking = $derived(target?.needs === "permission");
  let title = $derived(target === null ? "New chat" : shownName(target));
  let rows = $derived(chatRows().filter(s => shownName(s).toLowerCase().includes(query.toLowerCase())));
  let past = $derived(pastChats().filter(s => (s.title ?? "Chat").toLowerCase().includes(query.toLowerCase())));

  function measure() {
    if (moved) movedBottom = Math.min(movedBottom, innerHeight - 80);
    left = Math.max(8, Math.min(left, innerWidth - Math.min(width, innerWidth - 16) - 8));
    const bar = document.querySelector('[data-testid="status-bar"]')?.getBoundingClientRect();
    const top = bar?.top ?? innerHeight - 24;
    paneWidth = document.querySelector('section[data-pane="sessions"]')?.getBoundingClientRect().width ?? 300;
    bubbleBottom = compact.on ? innerHeight - (bar?.bottom ?? innerHeight) + Math.max(0, ((bar?.height ?? 24) - 24) / 2) : innerHeight - top + 8;
    bottom = compact.on ? innerHeight - top + 8 : bubbleBottom + 34 + 8;
  }
  onMount(() => {
    try {
      const saved = JSON.parse(localStorage.getItem("chord.quickChatGeometry") ?? "null");
      if (saved && [saved.left, saved.bottom, saved.width, saved.height].every(Number.isFinite)) {
        left = Math.max(8, saved.left); movedBottom = Math.max(8, saved.bottom);
        width = Math.max(340, saved.width); height = Math.max(360, saved.height); moved = saved.moved === true;
      }
    } catch { /* Geometry defaults apply when no saved geometry can be read. */ }

    const observer = new ResizeObserver(measure);
    observer.observe(document.documentElement);
    const bar = document.querySelector('[data-testid="status-bar"]');
    if (bar) observer.observe(bar);
    const pane = document.querySelector('section[data-pane="sessions"]');
    if (pane) observer.observe(pane);
    measure();
    return () => observer.disconnect();
  });
  $effect(() => {
    const geometry = { left, bottom: movedBottom, width, height, moved };
    try { localStorage.setItem("chord.quickChatGeometry", JSON.stringify(geometry)); } catch { /* Geometry remains for this window. */ }
  });
  $effect(() => {
    const needsRoom = quickChats.open && current?.needs === "permission";
    if (!needsRoom) { askingHeight = 0; return; }
    let alive = true;
    void tick().then(() => {
      if (!alive || !panel) return;
      const card = panel.querySelector<HTMLElement>(".ask-card");
      const composer = panel.querySelector<HTMLElement>('[data-testid="composer"]');
      if (card && composer) {
        const needed = card.scrollHeight + composer.scrollHeight + 96;
        askingHeight = needed > height ? Math.max(600, needed) : 0;
      }
    });
    return () => { alive = false; };
  });
  $effect(() => { compact.on; untrack(measure); });

  async function focus() {
    await tick();
    (panel?.querySelector<HTMLElement>(list ? "input" : '[data-testid="composer-input"]') ?? panel?.querySelector<HTMLElement>("button"))?.focus();
  }
  $effect(() => { if (quickChats.focused && current?.unread) markRead(current.key); });
  function close() {
    quickChats.open = false;
    quickChats.focused = false;
    list = false;
    (previous?.isConnected ? previous : bubble)?.focus();
  }
  async function choose(session: Session) {
    if (session.kind === "terminal") { close(); goTo(session.key); focusPane("agent"); return; }
    quickChats.key = session.key;
    quickChats.open = true;
    list = false;
    markRead(session.key);
    if (handleOf(session.key) === null) void launch(session.key);
    await focus();
  }
  function fresh() {
    if (!chats.dir) return;
    const active = sessions.active;
    const session = create(chats.dir, null, installed()[0], null, null, null, accountOf(chats.dir), null, "integrated");
    sessions.active = active;
    void choose(session);
  }
  function resume(entry: HistoryEntry) {
    if (!chats.dir) return;
    const active = sessions.active;
    const session = create(chats.dir, entry.id, entry.agent, null, null, null, entry.account);
    sessions.active = active;
    void choose(session);
    return session;
  }
  function toggle() {
    if (quickChats.open && panel?.contains(document.activeElement) && clickChat()?.key === quickChats.key) { close(); return; }
    previous = document.activeElement as HTMLElement;
    const chosen = clickChat();
    if (chosen) void choose(chosen);
    else if (pastChats()[0]) resume(pastChats()[0]);
    else fresh();
  }
  let request = quickChats.request;
  $effect(() => {
    const next = quickChats.request;
    if (next !== request) {
      request = next;
      untrack(() => {
        const key = quickChats.requestedKey;
        quickChats.requestedKey = null;
        if (key !== null) {
          previous = document.activeElement as HTMLElement;
          const session = byKey(key);
          if (quickChats.returnTo !== null) goTo(quickChats.returnTo);
          else if (quickChats.returnProject !== null) { activate(quickChats.returnProject); sessions.active = null; }
          if (session) void choose(session);
        } else toggle();
      });
    }
  });
  let listShift = $derived(Object.values(keySettings.bindings).some(c => c.key === "k" && !c.shift && !c.alt));
  function keys(e: KeyboardEvent) {
    if (list && ["ArrowDown", "ArrowUp", "Enter"].includes(e.key)) {
      e.preventDefault(); e.stopPropagation();
      const entries = [...rows, ...past];
      if (e.key === "ArrowDown") selected = Math.min(entries.length - 1, selected + 1);
      else if (e.key === "ArrowUp") selected = Math.max(0, selected - 1);
      else {
        const entry = entries[selected];
        let session: Session | undefined;
        if (entry && "key" in entry) { session = entry; void choose(entry); }
        else if (entry) session = resume(entry);
        if (session && (e.metaKey || e.ctrlKey)) {
          quickChats.returnTo = sessions.active; quickChats.returnProject = workspace.active;
          quickChats.open = false; quickChats.focused = false; goTo(session.key); focusPane("agent");
        }
      }
      return;
    }
    const action = windowKey(e, undefined, listShift);
    if (action) {
      e.preventDefault(); e.stopPropagation();
      if (action === "new") fresh();
      else { list = true; selected = rows.findIndex(s => s.key !== quickChats.key); selected = Math.max(0, selected); void focus(); }
    } else if (e.key === "Escape" && !e.defaultPrevented) {
      const menu = panel?.querySelector<HTMLDetailsElement>("details[open]");
      if (menu) { e.preventDefault(); e.stopPropagation(); menu.open = false; menu.querySelector("summary")?.focus(); return; }
      e.preventDefault(); e.stopPropagation();
      if (list) { list = false; void focus(); } else if (current?.working) interrupt(current.key); else close();
    }
  }
</script>

{#snippet chatCards()}
{#if current}
      {#each itemsFor(current.id ?? current.key, current.token) as item}
        <div class="presented">{item.caption ?? item.files.join(", ")} <button onclick={() => showMedia(item)}>Open</button></div>
      {/each}
{/if}
{/snippet}

{#snippet chatControls()}
      {#if current && unspoken(current)}
        <details class="choices"><summary>{accountLabel(current.account)}</summary><div class="account-menu">
          <select aria-label="Chat account" value={current.account ?? ""} onchange={(e) => { if (current) { current.account = e.currentTarget.value || null; current.accountNamed = true; settleChatStart(current.key); } }}>
            <option value="">{accountLabel(null)}</option>
            {#each names() as name}<option value={name}>{name}</option>{/each}
          </select>
          <select aria-label="Chat harness" value={current.agent} onchange={(e) => { if (current) { const agent = installed().find(a => a === e.currentTarget.value); if (agent) { current.agent = agent; current.model = null; settleChatStart(current.key); } } }}>
            {#each installed() as agent}<option value={agent}>{harnessLabel(agent)}</option>{/each}
          </select>
        </div></details>
      {/if}
{/snippet}

{#if chats.dir !== null}
  <div class="launcher" class:compact={compact.on} style:bottom={`${bubbleBottom}px`} style:max-width={`${compact.on ? 400 : Math.max(34, paneWidth - 24)}px`}>
    <button bind:this={bubble} class="bubble" class:asking class:pressed={quickChats.open}
      aria-label={`${title}${asking ? ", asking" : target?.unread ? ", unread" : ""}`} aria-expanded={quickChats.open}
      aria-describedby="quick-chats-tip" data-testid="quick-chats-bubble"
      onclick={() => quickChats.open && !asking ? close() : toggleQuickChats()}>
      <Icon name="chat" size={16}/>{#if target === null}<span class="new-plus">+</span>{/if}
      {#if target?.unread && !asking}<span class="dot" data-testid="quick-chats-unread"></span>{:else if target?.working && !linkFor(target.key).conversation.compacting && !asking}<span class="dot working"></span>{/if}
    </button>
    <span class="tip" id="quick-chats-tip" role="tooltip">{title}<small>{asking ? "Asking · " : target?.unread ? "Unread answer · " : ""}{describe(chordFor("chat.new"))}</small></span>
    {#if asking}<span class="asks" data-testid="quick-chats-asking">{title}</span>{/if}
  </div>
{/if}
{#if quickChats.open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div tabindex="-1" bind:this={panel} class="window" style:left={`${left}px`} style:bottom={`${moved ? movedBottom : bottom}px`} style:width={`${Math.min(width, innerWidth - 16)}px`} style:height={`${Math.max(height, askingHeight)}px`} out:fade={{ duration: 110 }}
    style:max-height={`calc(100dvh - ${(moved ? movedBottom : bottom) + 8}px)`} role="dialog" aria-label="Quick chats"
    data-testid="quick-chats-window" onfocusin={() => quickChats.focused = true} onfocusout={(e) => { if (!panel?.contains(e.relatedTarget as Node)) quickChats.focused = false; }} onkeydown={keys}>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <header onpointerdown={drag} ondblclick={() => { left = 8; moved = false; width = 400; height = 520; }}>
      <button class="title" title={`Chats · ${describe({ key: "k", shift: listShift, alt: false })}`} onclick={() => { if (draggedTitle) { draggedTitle = false; return; } list = !list; void focus(); }}>{list ? "‹ Chats" : current ? shownName(current) : "New chat"}</button>
      <button data-testid="quick-chat-new" aria-label="New chat" onclick={fresh}><Icon name="plus" size={14}/></button>
      <button aria-label="Open in the middle" onclick={() => { if (current) { quickChats.returnTo = sessions.active; quickChats.returnProject = workspace.active; quickChats.open = false; quickChats.focused = false; goTo(current.key); focusPane("agent"); } }}>↗</button>
      <button aria-label="Put away" onclick={close}>×</button>
    </header>
    {#if list}
      <div class="history">
        <input oninput={() => selected = 0} aria-label="Search chats" placeholder={`Search ${rows.length + past.length} chats`} bind:value={query}/>
        {#if rows.length > 0}<small>Open</small>{/if}
        {#each rows as row, at}<button class:selected={at === selected} onclick={() => choose(row)}>{row.needs === "permission" ? "◌ " : row.unread ? "• " : ""}{shownName(row)}{#if chats.dir && row.account !== accountOf(chats.dir)}<small>{accountLabel(row.account)}</small>{/if}</button>{/each}
        {#if past.length > 0}<small>Recent</small>{/if}
        {#each past as entry, at}<button class:selected={rows.length + at === selected} onclick={() => resume(entry)}>{entry.title ?? "Chat"}{#if chats.dir && entry.account !== accountOf(chats.dir)}<small>{accountLabel(entry.account ?? null)}</small>{/if}</button>{/each}
      </div>
    {:else if current}
      {#key current.key}
      <ConversationView session={current} active={true} floating={true} {chatControls} {chatCards}/>

      {/key}
    {/if}
    {#each ["n", "s", "e", "w", "ne", "nw", "se", "sw"] as edge}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="resize {edge}" onpointerdown={(e) => resize(e, edge)}></div>
    {/each}
  </div>
{/if}

<style>
  .resize { position: absolute; z-index: 3; }
  .n, .s { left: 8px; right: 8px; height: 5px; cursor: ns-resize; }
  .n { top: 0; } .s { bottom: 0; }
  .e, .w { top: 8px; bottom: 8px; width: 5px; cursor: ew-resize; }
  .e { right: 0; } .w { left: 0; }
  .ne, .nw, .se, .sw { width: 8px; height: 8px; }
  .ne, .nw { top: 0; } .se, .sw { bottom: 0; }
  .ne, .se { right: 0; } .nw, .sw { left: 0; }
  .ne, .sw { cursor: nesw-resize; } .nw, .se { cursor: nwse-resize; }
  .tip { display: none; position: absolute; bottom: calc(100% + 8px); left: 0; min-width: 180px; padding: 8px 10px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--ground); color: var(--ink); font-size: 12px; box-shadow: 0 4px 12px #0003; }
  .tip small { display: block; color: var(--ink-3); padding-top: 4px; }
  .launcher:has(.bubble:hover) .tip, .launcher:has(.bubble:focus-visible) .tip { display: block; }
  .history button small { float: right; color: var(--ink-3); margin-left: 6px; }
  .launcher { position: fixed; left: 12px; z-index: 25; display: flex; align-items: center; gap: 8px; max-width: 260px; }
  .bubble { position: relative; flex: none; width: 34px; height: 34px; border-radius: 50%; display: grid; place-items: center; border: 1px solid var(--rule); background: var(--surface-1, var(--ground)); color: var(--ink-3); cursor: pointer; }
  .bubble:hover, .pressed { background: var(--surface-2); color: var(--ink); }
  .bubble:focus-visible { outline: 2px solid var(--accent); outline-offset: 3px; }
  .new-plus { position: absolute; right: 4px; bottom: 3px; font-size: 11px; background: var(--ground); line-height: 1; }
  .bubble.asking { color: var(--accent); border-color: var(--accent); box-shadow: 0 0 0 3px var(--accent-soft); }
  .asks { color: var(--accent); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; }
  .dot { position: absolute; right: 0; top: 0; width: 6px; height: 6px; background: var(--accent); border-radius: 50%; }
  .working { background: var(--add); }
  .compact { left: 8px; }
  .compact .bubble { width: 24px; height: 24px; border: 0; background: transparent; }
  .window { position: fixed; z-index: 26; width: min(400px, calc(100dvw - 16px)); height: 520px; display: flex; flex-direction: column; overflow: hidden; border: 1px solid var(--rule); border-radius: 12px; background: var(--ground); color: var(--ink); box-shadow: 0 8px 26px #0004; animation: appear 160ms ease-out; transform-origin: bottom left; }
  .window:focus-within { border-top-color: var(--accent); }
  header { user-select: none; display: flex; flex: none; align-items: center; padding: 6px; border-bottom: 1px solid var(--rule); }
  button, input { font: inherit; color: inherit; }
  header button { border: 0; background: transparent; padding: 6px; cursor: pointer; }
  .title { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; text-align: left; }
  .window:focus-within .title { color: var(--accent); }
  .choices { position: relative; font-size: 11px; }
  .choices summary { cursor: pointer; border: 1px solid var(--rule); border-radius: 20px; padding: 4px 8px; color: var(--ink-2); }
  .account-menu { position: absolute; bottom: 32px; left: 0; display: flex; flex-direction: column; padding: 8px; gap: 8px; background: var(--ground); border: 1px solid var(--rule); z-index: 20; }

  .choices select { background: var(--surface-2); color: var(--ink-2); border: 1px solid var(--rule); border-radius: var(--radius); max-width: 220px; }
  .presented { padding: 8px; border-top: 1px solid var(--rule); }
  .history { display: flex; flex-direction: column; overflow: auto; padding: 8px; gap: 4px; }
  .history .selected { border-color: var(--accent); }
  .history input, .history button { padding: 8px; background: var(--surface-2); border: 1px solid var(--rule); border-radius: var(--radius); text-align: left; }
  .window :global(.conv) { position: relative; inset: auto; flex: 1; min-height: 0; width: 100%; }
  @keyframes appear { from { opacity: 0; transform: scale(.96); } to { opacity: 1; transform: none; } }
  @media (prefers-reduced-motion: reduce) { .window { animation: fade 60ms linear; } }
  @keyframes fade { from { opacity: 0; } to { opacity: 1; } }
</style>
