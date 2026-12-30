<script lang="ts">
  import { windowStorage } from "$lib/windowStorage";
  import { accountOf, accountLabel } from "$lib/accounts.svelte";
  import { chordFor, describe, keys as keySettings } from "$lib/keys.svelte";
  import { installed } from "$lib/harness.svelte";
  import { fade } from "svelte/transition";
  import { tick, untrack, onMount } from "svelte";
  import { chats, chatRows, pastChats } from "$lib/chats.svelte";
  import { drops, quickDropId } from "$lib/drops.svelte";
  import { quickChats, clickChat, toggleQuickChats, windowKey } from "$lib/quickChats.svelte";
  import { byKey, create, openPast, historyLabel, sessions, shownName, markRead, loadHistory, activeShown, since, turnAt, type Session, type HistoryEntry } from "$lib/sessions.svelte";
  import { finishedBy, type FinishedChild } from "$lib/orchestrator.svelte";
  import { resumePast, readPastForGoTo } from "$lib/palette.svelte";
  import { focusPane } from "$lib/layout.svelte";
  import { goTo, restoreChatBehind } from "$lib/workspace.svelte";
  import { compact } from "$lib/compact.svelte";
  import { handleOf, launch, linkFor, interrupt } from "$lib/integrated.svelte";
  import { itemsFor, presentationTurn } from "$lib/media.svelte";
  import ConversationView from "./conversation/ConversationView.svelte";
  import SessionDot from "./SessionDot.svelte";
  import PresentedCard from "./PresentedCard.svelte";
  import Icon from "./conversation/Icon.svelte";

  let panel = $state<HTMLElement>();
  let draggedTitle = false;
  let opening = 0;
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
  function saveGeometry() {
    try { windowStorage.setItem("chord.quickChatGeometry", JSON.stringify({ left, bottom: movedBottom, width, height, moved })); }
    catch { /* Geometry remains for this window. */ }
  }
  function capturePointer(e: PointerEvent, move: (event: PointerEvent) => boolean, target = e.currentTarget as HTMLElement) {
    const id = e.pointerId;
    let changed = false;
    const moving = (event: PointerEvent) => {
      if (event.pointerId === id) changed = move(event) || changed;
    };
    const end = (event: PointerEvent) => {
      if (event.pointerId !== id) return;
      target.removeEventListener("pointermove", moving);
      target.removeEventListener("pointerup", end);
      target.removeEventListener("pointercancel", end);
      target.removeEventListener("lostpointercapture", end);
      if (target.hasPointerCapture(id)) target.releasePointerCapture(id);
      if (changed) saveGeometry();
    };
    target.addEventListener("pointermove", moving);
    target.addEventListener("pointerup", end);
    target.addEventListener("pointercancel", end);
    target.addEventListener("lostpointercapture", end);
    target.setPointerCapture(id);
  }
  function resize(e: PointerEvent, edge: string) {
    if (e.button !== 0) return;
    e.preventDefault();
    const x = e.clientX, y = e.clientY, w = width, h = height, l = left, b = moved ? movedBottom : bottom;
    capturePointer(e, event => {
      const dx = event.clientX - x, dy = event.clientY - y;
      if (edge.includes("e")) width = Math.max(340, Math.min(innerWidth - left - 8, w + dx));
      if (edge.includes("w")) { width = Math.max(340, Math.min(l + w - 8, w - dx)); left = l + w - width; }
      if (edge.includes("n")) height = Math.max(360, Math.min(innerHeight - b - 8, h - dy));
      if (edge.includes("s")) { height = Math.max(360, Math.min(h + b - 8, h + dy)); moved = true; movedBottom = b + h - height; }
      return true;
    });
  }
  function drag(e: PointerEvent) {
    draggedTitle = false;
    if (e.button !== 0 || (e.target as Element).closest("button:not(.title)")) return;
    const x = e.clientX, y = e.clientY, wasLeft = left, wasBottom = moved ? movedBottom : bottom;
    const target = (e.target as Element).closest<HTMLElement>(".title") ?? e.currentTarget as HTMLElement;
    capturePointer(e, event => {
      if (Math.abs(event.clientX - x) + Math.abs(event.clientY - y) < 3) return false;
      draggedTitle = true;
      moved = true;
      left = Math.max(8, Math.min(innerWidth - width - 8, wasLeft + event.clientX - x));
      movedBottom = Math.max(8, Math.min(innerHeight - 80, wasBottom - event.clientY + y));
      return true;
    }, target);
  }
  function resetGeometry() {
    left = 8; moved = false; width = 400; height = 520;
    saveGeometry();
  }
  let now = $state(Date.now());
  onMount(() => { const timer = setInterval(() => now = Date.now(), 30_000); return () => clearInterval(timer); });
  let current = $derived(quickChats.key === null ? null : byKey(quickChats.key));
  let dropId = $derived(!list && current ? quickDropId(current.key) : "");
  let target = $derived(clickChat());
  let asking = $derived(!!target?.needsUser || target?.needs === "permission");
  let title = $derived(target === null ? "New chat" : shownName(target));
  /** Whether a name holds every word searched for. */
  function found(name: string): boolean {
    const text = name.toLowerCase();
    return query.toLowerCase().split(/\s+/).every(word => text.includes(word));
  }
  let rows = $derived(chatRows().filter(s => found(shownName(s))).sort((a, b) => {
    const rank = (session: Session) => session.needsUser || session.needs === "permission" ? 0 : session.unread ? 1 : session.key === current?.key ? 2 : 3;
    return rank(a) - rank(b);
  }));
  let allPast = $derived(pastChats().filter(s => found(historyLabel(s))));

  let past = $derived(query.trim() === "" ? allPast.slice(0, 7) : allPast);
  let older = $derived(allPast.length - past.length);
  let count = $derived(chatRows().length + pastChats().length);
  $effect(() => {
    if (list && chats.dir !== null) {
      const dir = chats.dir;
      untrack(() => { void loadHistory(dir); readPastForGoTo(); });
    }
  });
  function showList() {
    if (draggedTitle) { draggedTitle = false; return; }
    list = !list;
    if (list) selected = Math.max(0, rows.findIndex(row => row.key !== current?.key));
    void focus();
  }
  function middle() {
    if (!current) return;
    quickChats.open = false; quickChats.focused = false;
    goTo(current.key); focusPane("agent");
  }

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
      const saved = JSON.parse(windowStorage.getItem("chord.quickChatGeometry") ?? "null");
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
    opening += 1;
    quickChats.open = false;
    quickChats.focused = false;
    list = false;
    (previous?.isConnected ? previous : bubble)?.focus();
  }
  async function choose(session: Session) {
    if (session.kind === "terminal") { close(); goTo(session.key); focusPane("agent"); return; }
    restoreChatBehind(session.key);
    quickChats.key = session.key;
    quickChats.open = true;
    list = false;
    markRead(session.key);
    if (handleOf(session.key) === null) void launch(session.key);
    await focus();
  }
  function openChild(child: FinishedChild) {
    close();
    if ("session" in child) goTo(child.session.key);
    else resumePast(child.path, child.transcript);
    focusPane("agent");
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
    const session = openPast(chats.dir, entry, null);
    sessions.active = active;
    void choose(session);
    return session;
  }
  async function toggle() {
    if (quickChats.open && panel?.contains(document.activeElement) && clickChat()?.key === quickChats.key) { close(); return; }
    previous = document.activeElement as HTMLElement;
    const chosen = clickChat();
    if (chosen) { void choose(chosen); return; }
    const attempt = ++opening;
    if (chats.dir !== null) await loadHistory(chats.dir);
    if (attempt !== opening) return;
    if (pastChats()[0]) resume(pastChats()[0]);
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
        const asked = quickChats.requestedNew;
        quickChats.requestedNew = false;
        if (key !== null) {
          previous = document.activeElement as HTMLElement;
          const session = byKey(key);
          restoreChatBehind(key);
          if (session) void choose(session);
        } else if (asked) {
          previous = document.activeElement as HTMLElement;
          fresh();
        } else toggle();
      });
    }
  });
  let listShift = $derived(Object.values(keySettings.bindings).some(c => c.key === "k" && !c.shift && !c.alt));
  function keys(e: KeyboardEvent) {
    if (list && e.key === "Enter" && (e.target as Element).closest("details")) return;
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
      e.preventDefault(); e.stopPropagation();
      if (list) { list = false; void focus(); } else if (current?.working) interrupt(current.key); else close();
    }
  }
</script>

{#snippet finishedChats(starter: Session | HistoryEntry)}
  {const done = $derived(finishedBy(starter))}
  {#if done.length}
    <details data-testid="quick-chat-done">
      <summary>Done · {done.length}</summary>
      {#each done as child}
        <button class="chat-row" data-testid="quick-chat-child" onclick={() => openChild(child)}>
          <span class="chat-name">{child.label}</span>
          <span class="when">{since(child.at, now)}</span>
        </button>
      {/each}
    </details>
  {/if}
{/snippet}

{#snippet chatCards(turn: number)}
  {#if current}
    {#each itemsFor(current.id ?? current.key, current.token).filter(item => presentationTurn(item, linkFor(current!.key).conversation) === turn) as item (item.id)}
      <PresentedCard {item}/>
    {/each}
  {/if}
{/snippet}

{#if chats.dir !== null}
  <div class={["launcher", { "window-open": quickChats.open, compact: compact.on }]} data-drop="" style:bottom={`${bubbleBottom}px`} style:max-width={`${compact.on ? 400 : Math.max(34, paneWidth - 24)}px`}>
    <button bind:this={bubble} class={["bubble", { asking, pressed: quickChats.open }]}
      aria-label={`${title}${asking ? ", asking" : target?.unread ? ", unread" : ""}`} aria-expanded={quickChats.open}
      aria-describedby="quick-chats-tip" data-testid="quick-chats-bubble"
      onclick={() => quickChats.open && !asking ? close() : toggleQuickChats()}>
      <Icon name="chat" size={16}/>{#if target === null}<span class="new-plus"><Icon name="plus" size={8}/></span>{/if}
      {#if target?.unread && !asking}<span class="dot" data-testid="quick-chats-unread"></span>{:else if target?.working && !linkFor(target.key).conversation.compacting && !asking}<span class="dot working"></span>{/if}
    </button>
    <span class="tip" id="quick-chats-tip" role="tooltip">{target === null ? "New chat, outside any project" : title}<small>{asking ? "Asking · " : target?.unread ? "Unread answer · " : ""}{describe(chordFor("chat.new"))}</small></span>
    {#if asking}<span class="asks" data-testid="quick-chats-asking">{title}</span>{/if}
  </div>
{/if}
{#if quickChats.open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div tabindex="-1" bind:this={panel} class={["window", { target: drops.over === dropId }]} style:left={`${left}px`} style:bottom={`${moved ? movedBottom : bottom}px`} style:width={`${Math.min(width, innerWidth - 16)}px`} style:height={`${Math.max(height, askingHeight)}px`} out:fade={{ duration: 110 }}
    style:max-height={`calc(100dvh - ${(moved ? movedBottom : bottom) + 8}px)`} role="dialog" aria-label="Quick chats"
    data-drop={dropId}
    data-testid="quick-chats-window" onfocusin={() => quickChats.focused = true} onfocusout={(e) => { if (!panel?.contains(e.relatedTarget as Node)) quickChats.focused = false; }} onkeydown={keys}>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <header data-testid="quick-chats-header" onpointerdown={drag} ondblclick={resetGeometry}>
      <button class={["title", { list }]} title={`Chats · ${describe({ key: "k", shift: listShift, alt: false })}`} onclick={showList} data-testid="quick-chats-title">
        <span class="title-icon"><Icon name={list ? "back" : "chat"} size={14}/></span>
        <span class="title-text">{list ? "Chats" : current ? shownName(current) : "New chat"}</span>
        {#if !list}<span class="title-chevron"><Icon name="down" size={12}/></span>{/if}
      </button>
      <button class="head-action" data-testid="quick-chat-new" aria-label="New chat" title="New chat" onclick={fresh}><Icon name="plus" size={14}/></button>
      {#if !list}<button class="head-action" aria-label="Open in the middle" title="Open in the middle" onclick={middle}><Icon name="expand" size={14}/></button>{/if}
      <button class="head-action" aria-label="Close" title="Close" onclick={close}><Icon name="x" size={14}/></button>
    </header>
    {#if list}
      <div class="history">
        <label class="search"><Icon name="search" size={14}/><input oninput={() => selected = 0} aria-label="Search chats" placeholder={`Search ${count} chats`} bind:value={query}/></label>
        <div class="history-scroll">
          {#if rows.length > 0}<p class="group-heading">Open</p>{/if}
          {#each rows as row, at}
            <button class={["chat-row", { selected: at === selected }]} data-testid="quick-chat-row" onclick={() => choose(row)}>
              <span class="mark-slot"><SessionDot session={row} {now} current={row.key === current?.key}/></span><span class={["chat-name", { strong: !!row.needsUser || row.needs === "permission" || row.unread }]}>{shownName(row)}</span>
              {#if chats.dir && row.account !== accountOf(chats.dir)}<span class="account-tag">{accountLabel(row.account)}</span>{/if}
              {#if !!row.needsUser || row.needs === "permission"}<span class="asking-word">asks</span>{/if}
              <span class="when">{row.key === current?.key ? "on screen" : since(activeShown(row, now), now)}</span>
            </button>
            {@render finishedChats(row)}
          {/each}
          {#if past.length > 0}<p class="group-heading">Earlier</p>{/if}
          {#each past as entry, at}
            <button class={["chat-row", { selected: rows.length + at === selected }]} data-testid="quick-chat-past" onclick={() => resume(entry)}>
              <span class="mark-slot"></span><span class="chat-name">{historyLabel(entry)}</span>
              {#if chats.dir && (entry.account ?? null) !== accountOf(chats.dir)}<span class="account-tag">{accountLabel(entry.account ?? null)}</span>{/if}
              <span class="when">{since(turnAt(entry), now)}</span>
            </button>
            {@render finishedChats(entry)}
          {/each}
          {#if older > 0}<p class="older" data-testid="quick-chats-older">{older} older. Type to search them all.</p>{/if}
        </div>
        <footer><span><kbd>↵</kbd> Open</span><span><kbd>{describe({ key: "Enter", shift: false, alt: false })}</kbd> Open in the middle</span><span><kbd>esc</kbd> Back</span></footer>
      </div>
    {:else if current}
      {#key current.key}
      <ConversationView session={current} active={true} floating={true} {chatCards}/>

      {/key}
    {/if}
    {#each ["n", "s", "e", "w", "ne", "nw", "se", "sw"] as edge}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div data-testid={`quick-chats-resize-${edge}`} class="resize {edge}" onpointerdown={(e) => resize(e, edge)}></div>
    {/each}
  </div>
{/if}

<style>
  details { margin-left: 24px; }
  summary { padding: 5px 8px; color: var(--ink-3); font-size: 12px; cursor: pointer; }
  summary:hover { color: var(--ink); }
  .resize { position: absolute; z-index: 3; }
  .n, .s { left: 8px; right: 8px; height: 5px; cursor: ns-resize; }
  .n { top: 0; } .s { bottom: 0; }
  .e, .w { top: 8px; bottom: 8px; width: 5px; cursor: ew-resize; }
  .e { right: 0; } .w { left: 0; }
  .ne, .nw, .se, .sw { width: 8px; height: 8px; }
  .ne, .nw { top: 0; } .se, .sw { bottom: 0; }
  .ne, .se { right: 0; } .nw, .sw { left: 0; }
  .ne, .sw { cursor: nesw-resize; } .nw, .se { cursor: nwse-resize; }
  .tip { display: none; position: absolute; bottom: calc(100% + 8px); left: 0; width: max-content; min-width: 180px; max-width: 260px; padding: 8px 10px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--ground); color: var(--ink); font-size: 12px; box-shadow: 0 4px 12px #0003; }
  .tip small { display: block; color: var(--ink-3); padding-top: 4px; }
  .launcher:not(.window-open):has(.bubble:hover) .tip, .launcher:not(.window-open):has(.bubble:focus-visible) .tip { display: block; }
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
  .window { position: fixed; z-index: 26; width: min(400px, calc(100dvw - 16px)); height: 520px; font: 13px/1.5 var(--chrome); display: flex; flex-direction: column; overflow: hidden; border: 1px solid var(--rule-strong); border-radius: 12px; background: var(--surface); color: var(--ink); box-shadow: 0 8px 26px #0004; animation: appear 160ms ease-out; transform-origin: bottom left; }
  .window:focus-within { border-top-color: var(--accent); box-shadow: inset 0 1px 0 var(--accent), 0 8px 26px #0004; }
  .window:not(:focus-within) { box-shadow: 0 3px 12px #0002; }
  .title.list { font-weight: 600; }
  header { user-select: none; touch-action: none; display: flex; flex: none; align-items: center; gap: 2px; height: 38px; padding: 5px 6px; border-bottom: 1px solid var(--rule); }
  button, input { font: inherit; color: inherit; }
  header button { display: flex; align-items: center; gap: 8px; border: 0; border-radius: var(--radius); background: transparent; padding: 0 6px; height: 26px; cursor: pointer; color: var(--ink-3); }
  header button:hover { color: var(--ink); background: var(--surface-2); }
  .head-action { width: 26px; flex: none; justify-content: center; }
  .title { flex: 1; min-width: 0; font-size: 13px; text-align: left; color: var(--ink-2); }
  .title-text { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .title-chevron { display: flex; color: var(--ink-3); }
  .title-icon { display: flex; flex: none; color: var(--ink-3); }
  .window:focus-within .title { color: var(--accent); }
  .history { display: flex; flex: 1; min-height: 0; flex-direction: column; }
  .search { margin: 10px 10px 6px; padding: 0 9px; display: flex; align-items: center; gap: 8px; height: 30px; flex: none; border: 1px solid var(--rule); border-radius: 7px; color: var(--ink-3); background: var(--surface-2); }
  .search:focus-within { border-color: var(--accent); }
  .search input { width: 100%; min-width: 0; outline: 0; border: 0; padding: 0; background: none; font-size: 13px; color: var(--ink); }
  .history-scroll { flex: 1; min-height: 0; overflow-y: auto; padding: 0 6px; }
  .group-heading { margin: 0; padding: 8px 8px 3px; font-size: 11.5px; color: var(--ink-3); }
  .chat-row { display: flex; align-items: center; gap: 8px; width: 100%; height: 30px; padding: 0 8px; border: 0; border-radius: var(--radius); background: none; color: var(--ink-2); cursor: pointer; text-align: left; font-size: 13px; }
  .chat-row:hover, .chat-row.selected { background: var(--surface-2); }
  .mark-slot { display: flex; align-items: center; justify-content: flex-start; width: 8px; flex: none; }
  .chat-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
  .strong { font-weight: 600; color: var(--ink); }
  .when { color: var(--ink-3); font-size: 11.5px; min-width: 26px; text-align: right; flex: none; }
  .asking-word { color: var(--accent); font-size: 12px; }
  .account-tag { color: var(--ink-3); font-size: 10.5px; line-height: 15px; border: 1px solid var(--rule-strong); border-radius: var(--radius-tag); padding: 0 5px; }
  .older { margin: 0; padding: 7px 8px 0 24px; color: var(--ink-3); font-size: 11.5px; }
  footer { display: flex; align-items: center; gap: 14px; flex: none; border-top: 1px solid var(--divider); padding: 7px 14px 8px; font-size: 11.5px; color: var(--ink-3); }
  footer kbd { font: inherit; color: var(--ink-2); }
  .resize { touch-action: none; }
  .window :global(.conv) { position: relative; inset: auto; flex: 1; min-height: 0; width: 100%; }
  @keyframes appear { from { opacity: 0; transform: scale(.96); } to { opacity: 1; transform: none; } }
  @media (prefers-reduced-motion: reduce) { .window { animation: fade 60ms linear; } }
  @keyframes fade { from { opacity: 0; } to { opacity: 1; } }
</style>
