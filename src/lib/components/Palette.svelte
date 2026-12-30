<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import MachineTag from "./MachineTag.svelte";
  import { tick, untrack } from "svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import type { Action } from "$lib/keymap";
  import { isMac } from "$lib/platform";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import {
    ALONE,
    AS_WHICH,
    askedProfilesHeading,
    askingChat,
    chipOf,
    closePalette,
    ONCE,
    palette,
    paletteItems,
    pickable,
    pickItem,
    projectOfSteps,
    setQuery,
    startingId,
    startsNow,
    stepBack,
    stepsLeft,
    WORKFLOWS,
    type PaletteItem,
  } from "$lib/palette.svelte";
  import { dotAge, isLive } from "$lib/sessions.svelte";
  import { teamByName, teamsFor } from "$lib/teams.svelte";
  import TeamFlow from "$lib/components/TeamFlow.svelte";
  import { conducting, isAsking } from "$lib/orchestrator.svelte";

  /**
   * The palette, over the workbench like the sessions to resume: a field
   * with the keyboard in it and a list under it. Enter or a click on an
   * entry does it, Escape puts the palette away. Asked who a new session
   * works as, with teams among the answers, it shows the entry under the
   * cursor beside the list: a team as its flow, an agent by its line, and of
   * either whether it starts in Chord where the project's sessions start in
   * a terminal.
   */

  interface Props {
    /** Does what an action's chord does. */
    perform: (action: Action) => void;
  }

  let { perform }: Props = $props();

  let dialog: HTMLDivElement;

  /** The moment a dot's age is read against, moved on every half minute. */
  let now = $state(Date.now());

  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  let field = $state<HTMLInputElement | null>(null);
  let list = $state<HTMLDivElement | null>(null);
  let chosen = $state<string | null>(null);

  // The keyboard is taken on the way in, and again when a list is opened
  // while this one is still fading out. Closing hands it back.
  $effect(() => {
    palette.opened;
    field?.focus();
  });

  // A palette fading out has no keyboard: it went to the pane that had it.
  $effect(() => {
    if (!palette.open && dialog.contains(document.activeElement)) field?.blur();
  });

  let items = $derived(paletteItems());

  // The cursor follows the item chosen, wherever the list moves it. When the
  // item chosen is gone it sits on the first item that does something.
  const cursor = $derived.by(() => {
    const at = items.findIndex((item) => item.id === chosen);
    return at >= 0 ? at : Math.max(0, items.findIndex(pickable));
  });

  // A new query, a new step, and the opening one, choose the entry the
  // step starts on, else the first that does something, so the list
  // changing under it does not move the cursor.
  $effect(() => {
    palette.query;
    palette.mode;
    palette.steps;
    palette.ready;
    palette.as;
    rested = null;
    moved = false;
    chosen = untrack(() => {
      const starting = startingId(items);
      return items.find((item) => item.id === starting)?.id ?? items.find(pickable)?.id ?? null;
    });
  });

  /** Whether the user moved the cursor since the list came up. */
  let moved = false;

  // A cursor nobody moved follows the entry the step starts on, as when the
  // setting it goes by is switched while the list is open.
  const starting = $derived(startingId(items));
  $effect(() => {
    const id = starting;
    if (id !== null && !moved && untrack(() => items.some((item) => item.id === id))) chosen = id;
  });

  /** Puts the cursor on an item for the user. */
  function moveTo(item: PaletteItem) {
    moved = true;
    chosen = item.id;
  }

  /** Where the pointer was as the list came up under it, until it leaves
      that place. */
  let rested: { x: number; y: number } | "left" | null = null;
  /** How far the pointer moves before it is taken as pointing, in pixels. */
  const SLACK = 6;

  /** Whether the pointer points at a row: it has moved from where it was
      as the list came up. A hand resting on it, or letting go of the button
      that opened the list, leaves the cursor where it starts. */
  function points(e: PointerEvent): boolean {
    if (e.movementX === 0 && e.movementY === 0) return false;
    if (rested === "left") return true;
    rested ??= { x: e.clientX - e.movementX, y: e.clientY - e.movementY };
    if (Math.hypot(e.clientX - rested.x, e.clientY - rested.y) <= SLACK) return false;
    rested = "left";
    return true;
  }

  /** The cursor moves to the next item in a direction that does something. */
  function step(direction: 1 | -1) {
    for (let at = cursor + direction; at >= 0 && at < items.length; at += direction) {
      if (pickable(items[at])) {
        moveTo(items[at]);
        return;
      }
    }
  }

  /** The cursor moves to the first item that does something, or the last. */
  function edge(direction: 1 | -1) {
    const found = direction === 1 ? items.find(pickable) : items.findLast(pickable);
    if (found !== undefined) moveTo(found);
  }

  /** The id an item's option carries, which follows the item and not its
      place in the list. */
  const optionId = (item: PaletteItem) =>
    `palette-opt-${item.id.replace(/[^A-Za-z0-9-]/g, (c) => `_${c.charCodeAt(0).toString(16)}`)}`;

  /** The list as runs of rows under one heading, each with the place its
      first row holds in the list. A new session's step is one list, which
      its field already names, so it has no heading, except how it runs when
      it offers workflows as well as agents, and what typing on the
      defaults' line finds, which answers more than one question. */
  const headed = $derived(
    palette.mode !== "new" ||
      palette.ready ||
      (items.some((item) => item.group === WORKFLOWS) && items.some((item) => item.group === ALONE)),
  );
  const sections = $derived.by(() => {
    const runs: { group: string | null; start: number; rows: PaletteItem[] }[] = [];
    items.forEach((item, index) => {
      const group = headed ? item.group : null;
      const last = runs[runs.length - 1];
      if (last !== undefined && last.group === group) last.rows.push(item);
      else runs.push({ group, start: index, rows: [item] });
    });
    return runs;
  });

  // The cursor stays in view.
  $effect(() => {
    const at = cursor;
    tick().then(() => {
      list?.querySelectorAll<HTMLElement>("[role='option']")[at]?.scrollIntoView?.({ block: "nearest" });
    });
  });

  /** Puts the palette away, then does what the item does, so where the
      item puts the keyboard is where it stays. */
  async function run(item: PaletteItem | undefined, alone = false) {
    if (item === undefined) return;
    const outcome = pickItem(item, alone);
    if (outcome.type === "stay") return;
    closePalette();
    await tick();
    if (outcome.type === "close") outcome.then();
    else perform(outcome.action);
  }

  function onInput(e: Event & { currentTarget: HTMLInputElement }) {
    setQuery(e.currentTarget.value);
    // A `>` leaves the field empty with the query unchanged, so the text
    // the field shows is put right by hand.
    e.currentTarget.value = palette.query;
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.isComposing) return;
    switch (e.key) {
      case "Escape":
        e.preventDefault();
        e.stopPropagation();
        closePalette();
        return;
      case "ArrowDown":
        step(1);
        break;
      case "ArrowUp":
        step(-1);
        break;
      case "Home":
      case "End":
        // The caret's keys while the field holds text, the list's while it
        // holds none.
        if (palette.query !== "") return;
        edge(e.key === "Home" ? 1 : -1);
        break;
      case "Enter":
        // Each of a new session's lists takes a press of its own, never a
        // key held down.
        if (e.repeat && palette.mode === "new") break;
        void run(items[cursor], isMac() ? e.metaKey : e.ctrlKey);
        break;
      case "Backspace":
        // An empty field steps back through the questions, one
        // step to a press, however long the key is held.
        if ((palette.mode !== "new" && palette.mode !== "move") || palette.query !== "") return;
        if (e.repeat) break;
        stepBack();
        break;
      default:
        return;
    }
    e.preventDefault();
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && !dialog.contains(e.target as Node)) closePalette();
  }

  const STARTS = "Enter starts it";
  const asking = $derived(stepsLeft(palette.steps)[0] ?? null);
  const placeholder = $derived(
    palette.mode === "goto"
      ? "Go to a session or project"
      : palette.mode === "commands"
        ? "Run a command, or find a setting"
        : palette.mode === "move" ? "Which machine"
        : palette.ready && palette.as
          ? items.some((item) => item.id.startsWith("as:team:"))
            ? `${AS_WHICH} or team`
            : AS_WHICH
          : palette.ready
            ? palette.query !== ""
              ? ""
              : stepsLeft(palette.steps).length === 0
                ? STARTS
                : `${STARTS}, or type to change`
            : asking === "project"
              ? "Which project"
              : asking === "account"
                ? "Under which account"
                : asking === "profile"
                  ? askedProfilesHeading()
                  : "How should it run",
  );
  /** The placeholder, and on the line that starts a session its first words
      alone, for a field too narrow for it. */
  const hints = $derived(placeholder.startsWith(`${STARTS},`) ? [placeholder, STARTS] : [placeholder]);
  let fieldWidth = $state(0);
  let hintWidths = $state<number[]>([]);
  /** The first the field holds whole, else the shortest. */
  const hint = $derived(hints.find((_, at) => (hintWidths[at] ?? 0) <= fieldWidth) ?? hints[hints.length - 1]);
  /** The palette asks for a new chat, which is in no project. */
  const chat = $derived(askingChat());
  /** The answers drawn as chips: a chat's folder is never one. */
  const chips = $derived(palette.steps.filter((step) => !(chat && step.kind === "project")));
  const heading = $derived(
    palette.mode === "goto"
      ? "Sessions and projects"
      : palette.mode === "commands"
        ? "Commands"
        : palette.mode === "move" ? "Move to"
        : chat
          ? "New chat"
          : "New session",
  );
  /** Who a new session works as, offered with a team among them: the
      list then has the one under the cursor beside it, a team as its
      flow. So has any list with one under the cursor that starts in Chord
      this once, to say so. */
  const isAs = (item: PaletteItem) => item.kind === "choice" && item.step.kind === "as";
  const isOnce = (item: PaletteItem | undefined) => item?.kind === "choice" && item.once === true;
  const split = $derived(
    palette.mode === "new" &&
      items.length > 0 &&
      (isOnce(items[cursor]) ||
        (items.every(isAs) &&
          items.some(
            (item) => isOnce(item) || (item.kind === "choice" && item.step.kind === "as" && item.step.team !== null),
          ))),
  );
  const under = $derived(split ? (items[cursor] ?? null) : null);
  const underTeam = $derived.by(() => {
    if (under === null || under.kind !== "choice" || under.step.kind !== "as" || under.step.team === null) return null;
    const project = projectOfSteps(palette.steps);
    return project === null ? null : (teamByName(under.step.team, teamsFor(project)) ?? null);
  });
  const nothingOpen = $derived(palette.mode === "goto" && palette.query.trim() === "");
  // What go to can do is what its list holds: sessions and projects to go to
  // and start in, the one row that opens a project when nothing is open, or
  // nothing.
  const goable = $derived(items.some((item) => item.kind === "session" || item.kind === "past" || item.kind === "project"));
  const modifier = isMac() ? "⌘" : "Ctrl+";
</script>

<svelte:window onkeydown={onWindowKeydown} />

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class={["scrim", { leaving: !palette.open }]}
  onclick={closePalette}
  {@attach fromAction(coversBrowser)}
  data-testid="palette-scrim"
>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="dialog"
    data-card
    role="dialog"
    aria-modal={palette.open ? "true" : undefined}
    aria-label="Palette"
    tabindex="-1"
    bind:this={dialog}
    onclick={(e) => e.stopPropagation()}
    onkeydown={onKeydown}
    data-testid="palette"
    data-mode={palette.mode}
  >
    <div class="entry">
      {#if palette.mode === "commands"}
        <span class="prefix" data-testid="palette-prefix">&gt;</span>
      {:else if palette.mode === "move"}
        <span class="chip" data-testid="palette-chip">Move to</span>
      {:else if palette.mode === "goto"}
        <svg class="search" viewBox="0 0 16 16" aria-hidden="true" data-testid="palette-search">
          <circle cx="7" cy="7" r="4.5" />
          <path d="M10.5 10.5 14 14" />
        </svg>
      {:else}
        <span class="chip" id="palette-chip-new" data-testid="palette-chip">{chat ? "New chat" : "New session"}</span>
        {#each chips as step (step.kind)}
          <span class="chip" id="palette-chip-{step.kind}" data-testid="palette-chip" data-step={step.kind}
            >{chipOf(step)}</span
          >
        {/each}
      {/if}
      <input
        bind:this={field}
        value={palette.query}
        bind:clientWidth={fieldWidth}
        oninput={onInput}
        placeholder={hint}
        autocomplete="off"
        spellcheck="false"
        role="combobox"
        aria-expanded="true"
        aria-controls="palette-list"
        aria-activedescendant={items[cursor] === undefined ? undefined : optionId(items[cursor])}
        aria-describedby={palette.mode === "new"
          ? ["new", ...chips.map((step) => step.kind)].map((id) => `palette-chip-${id}`).join(" ")
          : undefined}
        aria-label={heading}
        data-testid="palette-field"
      />
      {#each hints as words, at (at)}
        <span class="measure" aria-hidden="true" bind:offsetWidth={hintWidths[at]}>{words}</span>
      {/each}
    </div>
    <div class={["body", { split }]}>
    <div class="list" id="palette-list" role="listbox" aria-label={heading} bind:this={list}>
      {#each sections as section (section.group ?? "")}
        <div
          class="section"
          role={section.group === null ? "presentation" : "group"}
          aria-labelledby={section.group === null ? undefined : `palette-group-${section.start}`}
        >
          {#if section.group !== null}
            <div class="group" id="palette-group-{section.start}" aria-hidden="true" data-testid="palette-group">{section.group}</div>
          {/if}
          {#each section.rows as item, offset (item.id)}
            {const index = $derived(section.start + offset)}
            <button
              class={["row", { cursor: index === cursor, off: !pickable(item) }]}
              id={optionId(item)}
              role="option"
              aria-selected={index === cursor}
              aria-disabled={!pickable(item)}
              tabindex="-1"
              onclick={(e) => {
                // The second click of a double click falls on whatever list
                // the first one opened.
                if (e.detail > 1 && palette.mode === "new") return;
                void run(item);
              }}
              onpointerdown={(e) => e.preventDefault()}
              onpointermove={(e) => {
                if (points(e) && pickable(item)) moveTo(item);
              }}
              data-testid="palette-row"
              data-kind={item.kind === "listed" ? "session" : item.kind}
            >
              {#if item.kind === "session"}
                <span
                  class={["dot", {
                    recent: dotAge(item.session, now) === "recent",
                    stale: dotAge(item.session, now) === "stale",
                    working: isLive(item.session) && conducting(item.session),
                    unread: item.session.unread,
                    permission: isAsking(item.session),
                  }]}
                  data-testid="palette-dot"
                ></span>
              {:else if item.kind === "listed"}
                <span class={["dot", { unread: item.waiting }]}></span>
              {:else if item.kind === "past"}
                <span class="dot" data-testid="palette-dot"></span>
              {:else if item.kind === "project" || (item.kind === "choice" && item.step.kind === "project")}
                <svg class="folder" viewBox="0 0 16 16" aria-hidden="true">
                  <path
                    d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v6a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 12z"
                  />
                </svg>
              {:else if item.kind === "ready" && chat}
                <span class="bubble"><Icon name="chat" size={14} /></span>
              {:else if item.kind === "choice" && item.icon !== undefined}
                <span class="glyph" data-testid="palette-icon" data-icon={item.icon}><Icon name={item.icon} size={14} /></span>
              {/if}
              <span
                class={["label", { unnamed: (item.kind === "session" || item.kind === "past") && item.unnamed }]}
                data-testid="palette-label">{item.label}</span
              >
              {#if item.kind === "ready"}
                <span class="detail" data-testid="palette-detail">{item.detail}</span>
                <kbd>↵</kbd>
              {:else if item.kind === "change"}
                <span class="detail"></span>
              {:else if item.kind === "as"}
                <span class="detail" data-testid="palette-detail">{item.detail}</span>
                <span class="end" data-testid="palette-end">{item.end}</span>
              {:else if item.kind === "session" || item.kind === "listed"}
                {#if item.machine}<MachineTag name={item.machine} testid="palette-machine" />{/if}
                <span class="detail" data-testid="palette-detail">{item.project}</span>
                <span class="end" data-testid="palette-end">{item.when}</span>
              {:else if item.kind === "past"}
                <span class="detail" data-testid="palette-detail">{item.project}</span>
                <span class="end" data-testid="palette-end">{item.when}</span>
              {:else if item.kind === "target"}
                <span class="detail"></span>
                <span class="end" data-testid="palette-end">{item.target.why ?? item.target.hint ?? ""}</span>
              {:else if item.kind === "choice"}
                <span class="detail" data-testid="palette-detail">{item.detail}</span>
                {#if item.once}<span class="heard">{ONCE}</span>{/if}
                <span class="end" data-testid="palette-end"
                  >{item.end}{#if item.lock}<span class="lock" role="img" aria-label="Reads only" data-testid="palette-lock" title="Reads only"
                      ><Icon name="lock" size={12} /></span
                    >{/if}</span
                >
              {:else if item.kind === "project"}
                <span class="detail"></span>
                <span class="end" data-testid="palette-end">{item.end}</span>
              {:else if item.kind === "setting"}
                <span class="detail" data-testid="palette-detail">{item.detail}</span>
                <span class="end" data-testid="palette-end">{item.end}</span>
              {:else if item.kind === "plugin"}
                <span class="detail" data-testid="palette-detail">{item.detail}</span>
              {:else if item.kind === "attention"}
                <span class="detail">{item.waiting === 0 ? "nothing waiting" : `${item.waiting} waiting`}</span>
                <kbd>{item.chord}</kbd>
              {:else}
                <span class="detail" data-testid={item.kind === "command" && item.detail !== undefined ? "palette-detail" : undefined}
                  >{item.kind === "command" ? (item.detail ?? "") : ""}</span
                >
                {#if item.chord !== ""}<kbd>{item.chord}</kbd>{/if}
              {/if}
            </button>
          {/each}
        </div>
      {/each}
    </div>
    {#if split && under !== null && under.kind === "choice"}
      <div class="side" aria-hidden="true" data-testid="palette-side">
        {#if underTeam !== null}
          <TeamFlow team={underTeam} notes={under.once ? [ONCE] : []} testid="palette-team" />
        {:else}
          <p class="side-name">{under.label}</p>
          <p class="side-about">{under.detail !== "" ? under.detail : "The session works as no agent."}</p>
          {#if under.lock}<p class="side-lock"><Icon name="lock" size={11} />Reads only</p>{/if}
          {#if under.once}<p class="side-about once" data-testid="palette-once">{ONCE}</p>{/if}
        {/if}
      </div>
    {/if}
    </div>
    {#if isOnce(items[cursor])}<p class="note below" aria-hidden="true" data-testid="palette-once-below">{ONCE}</p>{/if}
    {#if items.length === 0}
      <p class="note">{nothingOpen ? "Nothing is open." : "Nothing matches."}</p>
    {/if}
    <div class="foot" data-testid="palette-hints">
      {#if palette.mode === "goto"}
        {#if goable}
          <span><kbd>↵</kbd> go to</span>
          <span><kbd>{modifier}↵</kbd> new session in the project</span>
        {:else if items.length > 0}
          <span><kbd>↵</kbd> open</span>
        {/if}
        <span><kbd>&gt;</kbd> commands</span>
        <span><kbd>esc</kbd> close</span>
      {:else if palette.mode === "move"}
        {#if items[cursor] && pickable(items[cursor])}<span><kbd>↵</kbd> move</span>{/if}
        {#if palette.query === ""}<span><kbd>⌫</kbd> back</span>{/if}
        <span><kbd>esc</kbd> close</span>
      {:else if palette.mode === "new"}
        {#if items[cursor]}<span><kbd>↵</kbd> {startsNow(items[cursor]) ? "start" : "choose"}</span>{/if}
        <span><kbd>⌫</kbd> back</span>
        <span><kbd>esc</kbd> close</span>
      {:else}
        {#if items[cursor]}<span><kbd>↵</kbd> {items[cursor].kind === "setting" ? "open" : "run"}</span>{/if}
        <span><kbd>esc</kbd> close</span>
      {/if}
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 20;
    background: color-mix(in srgb, black 42%, transparent);
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding-top: 12vh;
  }

  .scrim.leaving {
    opacity: 0;
    pointer-events: none;
  }

  @media (prefers-reduced-motion: no-preference) {
    .scrim {
      animation: arrive 110ms ease-out;
      transition: opacity 110ms ease-out;
    }
  }

  @keyframes arrive {
    from {
      opacity: 0;
    }
  }

  .dialog {
    width: min(620px, calc(100vw - 32px));
    max-height: 70vh;
    display: flex;
    flex-direction: column;
    background: var(--paint-surface);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    box-shadow: 0 18px 48px color-mix(in srgb, black 35%, transparent);
    outline: none;
    overflow: hidden;
  }

  .entry {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px var(--pane-pad);
    border-bottom: 1px solid var(--rule);
    font-family: var(--chrome);
    font-size: 13px;
  }

  .prefix {
    flex: none;
    color: var(--accent);
  }

  .search {
    width: 12px;
    height: 12px;
    flex: none;
    fill: none;
    stroke: var(--ink-3);
    stroke-width: 1.4;
    stroke-linecap: round;
  }

  .section {
    display: flex;
    flex-direction: column;
  }

  .chip {
    flex: none;
    padding: 1px 8px;
    border-radius: var(--radius-tag);
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 11.5px;
    white-space: nowrap;
  }

  input {
    flex: 1;
    min-width: 0;
    font: inherit;
    height: calc(var(--line-ui) * 1em);
    padding: 0;
    border: 0;
    background: none;
    color: var(--ink);
    outline: none;
  }

  /* As wide as the placeholder's words, to tell whether the field holds them. */
  .measure {
    position: absolute;
    visibility: hidden;
    pointer-events: none;
    white-space: nowrap;
  }

  input::placeholder {
    color: var(--ink-3);
  }

  .body {
    flex: 1 1 auto;
    display: flex;
    min-height: 0;
  }

  /* Beside the list, what the entry under the cursor is: a team's flow. */
  .side {
    flex: none;
    width: 236px;
    box-sizing: border-box;
    padding: 10px 12px;
    border-left: 1px solid var(--divider, var(--rule));
    overflow-y: auto;
    font-family: var(--chrome);
    font-size: 12px;
    color: var(--ink-2);
  }

  .side-name {
    margin: 0 0 6px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--ink);
  }

  .side-about {
    margin: 0;
    line-height: 1.45;
  }

  .side-about.once {
    margin-top: 8px;
  }

  .side-lock {
    display: flex;
    align-items: center;
    gap: 5px;
    margin: 8px 0 0;
    color: var(--ink-3);
  }

  /* The flow takes the place of the line beside each entry, which is
     still read aloud. */
  @media (min-width: 592px) {
    .split .row .detail {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
      white-space: nowrap;
    }

    .note.below {
      display: none;
    }
  }

  /* Read aloud with its row, and drawn beside the list or under it. */
  .heard {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  /* Where there is no room beside the list, each entry keeps its line,
     a team's the one that sums up its flow. */
  @media (max-width: 591px) {
    .side {
      display: none;
    }
  }

  .list {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
    overflow-y: auto;
    padding: 6px;
  }

  .group {
    padding: 8px 8px 3px;
    font-family: var(--chrome);
    font-size: 10.5px;
    font-weight: 500;
    letter-spacing: var(--label-track);
    text-transform: var(--label-case);
    color: var(--ink-3);
  }

  .row {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    text-align: left;
    padding: 5px 8px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    font-family: var(--chrome);
    font-size: 12px;
    color: var(--ink-2);
    cursor: pointer;
  }

  .row.cursor {
    background: var(--accent-soft);
    color: var(--ink);
  }

  .row.off {
    color: var(--ink-3);
    cursor: default;
  }

  /* The defaults a new session starts with, on one line Enter accepts. */
  /* A session nothing names yet reads "New session", quietly. */
  .label.unnamed {
    color: var(--ink-3);
  }

  .row[data-kind="ready"] .label {
    color: var(--ink);
    font-weight: 500;
  }

  .row[data-kind="ready"] .detail,
  .row[data-kind="as"] .detail {
    font-size: 12px;
    color: var(--ink-2);
  }

  .row[data-kind="as"].off .detail {
    color: var(--ink-3);
  }

  .row[data-kind="change"] {
    color: var(--accent);
  }

  .label {
    flex: none;
    max-width: 60%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  [data-kind="session"] :global(.machine-tag) { max-width: 25%; overflow: hidden; text-overflow: ellipsis; }
  .detail {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 10.5px;
    color: var(--ink-3);
  }

  .end {
    flex: none;
    margin-left: auto;
    padding-left: 12px;
    font-size: 10.5px;
    color: var(--ink-3);
    white-space: nowrap;
  }

  .row[data-kind="target"] .end {
    flex-shrink: 1;
    min-width: 0;
    white-space: normal;
    overflow-wrap: anywhere;
    text-align: right;
  }

  kbd {
    flex: none;
    margin-left: auto;
    font-family: var(--chrome);
    font-size: 10.5px;
    color: var(--ink-3);
  }

  /* A new chat's line leads with the chats' bubble. */
  .bubble {
    display: flex;
    flex: none;
    color: var(--ink-3);
  }

  /* An agent or a team to start as leads with its figure. */
  .glyph {
    display: flex;
    flex: none;
    color: var(--ink-3);
  }

  /* An agent that reads only ends on a lock. */
  .lock {
    display: inline-flex;
    vertical-align: -2px;
    margin-left: 4px;
    color: var(--ink-3);
  }

  .folder {
    width: 12px;
    height: 12px;
    flex: none;
    fill: none;
    stroke: var(--ink-3);
    stroke-width: 1.2;
    stroke-linejoin: round;
  }

  .dot {
    width: var(--dot);
    height: var(--dot);
    flex: none;
    border: 1px solid var(--ink-3);
    border-radius: 50%;
  }

  .dot.recent {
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
  }

  .dot.permission {
    background: var(--clear-surface);
    border-color: var(--accent);
    animation: none;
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

  .note.below {
    border-top: 1px solid var(--rule);
  }

  .note {
    margin: 0;
    padding: 10px var(--pane-pad);
    font-size: 12px;
    color: var(--ink-3);
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    gap: 16px;
    padding: 8px var(--pane-pad);
    border-top: 1px solid var(--rule);
    font-family: var(--chrome);
    font-size: 10.5px;
    color: var(--ink-3);
  }

  .foot kbd {
    margin: 0;
  }

  /* A session's name and its last line are the agent's or a caller's text:
     set apart, so nothing in them turns the row around. */
  .label,
  .detail {
    unicode-bidi: isolate;
  }
</style>
