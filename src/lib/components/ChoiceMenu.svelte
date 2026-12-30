<script lang="ts">
  import { onMount, tick, untrack, type Snippet } from "svelte";
  import type { Choice } from "$lib/settingChoices";
  import Icon from "./conversation/Icon.svelte";
  import Plain from "./conversation/Plain.svelte";
  import Switch from "./Switch.svelte";
  import { clipArea } from "$lib/clipArea";

  /**
   * A small menu of one setting's choices, each with its name, a line on
   * what it does where there is one, and a tick on the one in use: the
   * model, the mode or the effort of an integrated session, wherever it is
   * offered. It opens with the keyboard on the choice in use, and is walked
   * with the arrows, Home and End; Enter picks, and Escape or Tab puts it
   * away, with the owner saying where the keyboard goes then. The choice
   * under the pointer takes the keyboard, so the pointer and the keyboard
   * are one mark. The keyboard going anywhere outside what holds the menu,
   * by a chord or a press, puts it away and leaves the keyboard there.
   *
   * A choice that cannot be taken here is walked to like the others and
   * says why in its line, but picking it does nothing.
   *
   * A long list can show only its first few, the one in use among them,
   * with a line on how many more there are; with `filter`, typing narrows
   * the whole list to the choices what is typed finds, Backspace widens
   * it again, and Escape clears it before it puts the menu away. Actions
   * after the choices, under a rule, stay whatever is typed.
   *
   * A switch can stand at its foot, under a rule, for something that holds
   * beside whichever choice is in use. The arrows reach it as they do a
   * choice, and turning it leaves the menu open.
   *
   * It opens above what holds it, or with `below` under it, from its left edge or with `end` from
   * its right, or at a place the owner gives, where what holds it cuts off
   * what overflows it. It moves sideways as far as it takes to stay inside
   * the box the owner names, or where it can be seen. It is never taller than the
   * room between what holds it and the edge it opens toward of where it
   * can be seen, the window less any pane or list that clips it; a
   * list longer than that scrolls inside it, with the choice the keyboard
   * is on kept in view.
   *
   * With `aside`, a choice can show more of itself beside the menu: the
   * marked one where it has something to show, else the one in use. Where
   * there is no room beside the menu, inside where it can be seen, the
   * choice's line says it instead.
   */
  interface Foot {
    name: string;
    /** What it does, in the choice in use. */
    about: string;
    on: boolean;
    /** It cannot be turned here. */
    off?: boolean;
    /** Its icon is a warning. */
    warns?: boolean;
    /** Who turned it on, with an icon ahead. */
    by?: { icon: string; text: string } | null;
    /** The keyboard starts on it, as when the menu comes back after it was
        turned. */
    first?: boolean;
    onturn: (on: boolean) => void;
  }

  interface Props {
    label: string;
    leadingChecks?: boolean;
    highlightSelection?: boolean;
    /** A heading over the choices, where the menu shows one. */
    heading?: string | null;
    choices: Choice[];
    /** A line under the choices. */
    note?: string | null;
    onpick: (value: string) => void;
    /** Escape or Tab put it away, or the keyboard went elsewhere. */
    onclose: (how: "escape" | "tab" | "away") => void;
    /** Where it stands in the window, by its left edge and its foot. */
    at?: { left: number; bottom: number } | null;
    /** It opens from the right edge of what holds it, for a holder near
        the right of a row. */
    end?: boolean;
    /** It opens under what holds it, as in a page that scrolls. */
    below?: boolean;
    /** What it stays inside, and what shows beside it must fit inside;
        where it can be seen when not given. */
    within?: HTMLElement | null;
    /** Opened with the pointer: the choice the keyboard is on is marked
        only while the pointer is on it or once a key is pressed, so a
        menu opened by a press marks nothing until the pointer or a key
        says where. */
    pointer?: boolean;
    /** The entries are actions, not choices with one in use. */
    actions?: boolean;
    /** Typing narrows the choices by name. */
    filter?: boolean;
    /** Whether what is typed, trimmed and in lower case, finds a choice,
        where its name is not all it is found by. */
    finds?: (choice: Choice, typed: string) => boolean;
    /** The most choices shown before typing narrows them. */
    most?: number | null;
    /** Actions under a rule after the choices, picked through `onpick`. */
    extra?: Choice[];
    /** A switch at the menu's foot. */
    foot?: Foot | null;
    /** What a choice shows beside the menu, by its value. */
    aside?: Snippet<[string]>;
    /** Whether a choice has something to show beside the menu. */
    asides?: (value: string) => boolean;
    testid: string;
    optionTestid: string;
  }

  let {
    label,
    leadingChecks = false,
    highlightSelection = false,
    heading = null,
    choices,
    note = null,
    onpick,
    onclose,
    at = null,
    end = false,
    below = false,
    within = null,
    pointer = false,
    actions = false,
    filter = false,
    finds = (choice, typed) => choice.name.toLowerCase().includes(typed),
    most = null,
    extra = [],
    foot = null,
    aside,
    asides = () => false,
    testid,
    optionTestid,
  }: Props = $props();

  let menu = $state<HTMLDivElement | null>(null);
  let pointing = $state(untrack(() => pointer));

  /** The choice the keyboard is on, by value, and whether the pointer is
      on a choice or what shows beside the menu. */
  let marked = $state<string | null>(null);
  let hovering = $state(false);
  /** Whether what a choice shows beside the menu fits there, once measured. */
  let roomBeside = $state(false);
  /** Whether a choice can show something beside the menu where it opens. */
  let opensAside = $derived(aside !== undefined && !end && !below && at === null);
  let menuWidth = $state(0);
  let besideBox = $state<HTMLDivElement | null>(null);
  /** The choice whose aside shows: the marked one while it is marked where
      it can be seen, else the one in use. */
  let beside = $derived.by(() => {
    if (aside === undefined || !roomBeside) return null;
    if (marked !== null && (!pointing || hovering)) return asides(marked) ? marked : null;
    return choices.find((choice) => choice.on && asides(choice.value))?.value ?? null;
  });

  /** What is typed to narrow the choices. */
  let query = $state("");
  let matching = $derived.by(() => {
    const words = query.trim().toLowerCase();
    return words === "" ? choices : choices.filter((choice) => finds(choice, words));
  });
  /** The choices on screen: the first few until something is typed, with
      the one in use kept among them. The parts of the list under their own
      headings always show whole, after them. */
  let shown = $derived.by(() => {
    const split = choices.findIndex((choice) => choice.section !== undefined);
    const head = split === -1 ? choices : choices.slice(0, split);
    const parts = split === -1 ? [] : choices.slice(split);
    if (query !== "" || most === null || head.length <= most) return matching;
    const first = head.slice(0, most);
    const using = head.find((choice) => choice.on);
    if (using === undefined || first.includes(using)) return [...first, ...parts];
    return [...first.slice(0, most - 1), using, ...parts];
  });
  let left = $derived(choices.length - shown.length);
  let said = $derived(
    query === "" ? (left > 0 ? `${left} more` : null) : matching.length === 0 ? `Nothing matches "${query}"` : `Matching "${query}"`,
  );

  /** Narrows the choices to what is typed, with the keyboard on the first
      left, or on the menu where none is. */
  async function narrow(next: string) {
    query = next;
    await tick();
    (items()[0] ?? menu)?.focus();
  }

  function items(): HTMLButtonElement[] {
    return [...(menu?.querySelectorAll<HTMLButtonElement>("[role^='menuitem']") ?? [])];
  }

  /** Where its left edge stands from what holds it, once measured. */
  let shift = $state<number | null>(null);
  /** A menu that narrows as something is typed keeps the width it opened
      with. */
  let opened = $state<number | null>(null);

  /** Puts it at the edge of what holds it that it opens from, or as near
      as it can be while inside `within`. */
  function place() {
    if (menu === null || at !== null) return;
    const holder = menu.parentElement?.getBoundingClientRect();
    if (holder === undefined) return;
    const width = menu.offsetWidth;
    const room = within?.getBoundingClientRect() ?? clipArea(menu);
    const left = Math.max(room.left, Math.min(end ? holder.right - width : holder.left, room.right - width));
    shift = left - holder.left;
    if (filter) opened ??= width;
  }

  /** The width of what shows beside the menu, and the least height it is
      shown in; less than that and the choice's line says it instead. */
  const ASIDE_WIDTH = 292;
  const ASIDE_LEAST = 160;
  /** How tall what shows beside the menu may be, once measured. */
  let besideRoom = $state<number | null>(null);

  /** How tall it may be, once measured. */
  let room = $state<number | null>(null);

  /** Measures the room between what holds it and the edge it opens
      toward of where it can be seen, leaving a little to spare. */
  function fit() {
    if (menu === null) return;
    const spare = 8;
    if (at !== null) {
      room = window.innerHeight - at.bottom - spare;
      return;
    }
    const holder = menu.parentElement?.getBoundingClientRect();
    if (holder === undefined) return;
    // What it can be seen in: the window, less any pane or list that clips it.
    const seen = clipArea(menu);
    room = below ? seen.bottom - holder.bottom - 6 - spare : holder.top - seen.top - 6 - spare;
    if (opensAside) {
      const right = Math.min(seen.right, within?.getBoundingClientRect().right ?? Infinity);
      besideRoom = holder.top - seen.top - 6 - spare;
      roomBeside = holder.left + menu.offsetWidth + 6 + ASIDE_WIDTH <= right && besideRoom >= ASIDE_LEAST;
    }
  }

  onMount(() => {
    place();
    fit();
    void tick().then(() => {
      const at = foot?.first === true ? "[role='menuitemcheckbox']" : "[role='menuitemradio'][aria-checked='true']";
      (menu?.querySelector<HTMLButtonElement>(at) ?? items()[0])?.focus();
    });
  });

  $effect(() => {
    const resized = () => {
      place();
      fit();
    };
    window.addEventListener("resize", resized);
    return () => window.removeEventListener("resize", resized);
  });

  function onkeydown(e: KeyboardEvent) {
    const all = items();
    const index = all.indexOf(document.activeElement as HTMLButtonElement);
    // Where nothing is marked, the first arrow marks the choice the
    // keyboard is on rather than moving past it unseen.
    const unmarked = pointing && !(all[index]?.matches(":hover") ?? false);
    pointing = false;
    if (filter && !e.metaKey && !e.ctrlKey && !e.altKey) {
      const typed = e.key.length === 1 && (e.key !== " " || query !== "");
      if (typed || (e.key === "Backspace" && query !== "")) {
        e.preventDefault();
        void narrow(typed ? query + e.key : query.slice(0, -1));
        return;
      }
      if (e.key === "Escape" && query !== "") {
        e.preventDefault();
        e.stopPropagation();
        void narrow("");
        return;
      }
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (unmarked && index >= 0) return;
      const step = e.key === "ArrowDown" ? 1 : -1;
      all[(index + step + all.length) % all.length]?.focus();
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      all[e.key === "Home" ? 0 : all.length - 1]?.focus();
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose("escape");
    } else if (e.key === "Tab") {
      onclose("tab");
    }
  }

  function onpointermove(e: PointerEvent) {
    pointing = true;
    const choice = (e.target as Element | null)?.closest<HTMLButtonElement>("[role^='menuitem']");
    // The menu's own padding keeps the mark, so the pointer can cross it on
    // its way to what shows beside the menu.
    if (choice != null) hovering = true;
    if (choice != null && choice !== document.activeElement) choice.focus({ preventScroll: true });
  }

  /** The pointer leaving for what shows beside the menu keeps the mark. */
  function onpointerleave(e: PointerEvent) {
    const next = e.relatedTarget as Node | null;
    if (next === null || besideBox === null || !besideBox.contains(next)) hovering = false;
  }

  function onfocusin(e: FocusEvent) {
    marked = (e.target as HTMLElement | null)?.dataset.value ?? null;
  }

  function onfocusout(e: FocusEvent) {
    const next = e.relatedTarget as Node | null;
    const holder = menu?.parentElement ?? menu;
    if (next !== null && holder !== null && !holder.contains(next)) onclose("away");
  }
</script>

{#snippet entry(choice: Choice, action: boolean)}
  <button
    role={action ? "menuitem" : "menuitemradio"}
    aria-checked={action ? undefined : (choice.on ?? false)}
    aria-disabled={choice.off ? "true" : undefined}
    class={{ on: choice.on, off: choice.off }}
    data-value={choice.value}
    onclick={() => {
      if (!choice.off) onpick(choice.value);
    }}
    data-testid={optionTestid}
  >
    <span class={["name", { marked: choice.icon !== undefined || choice.lock || choice.end !== undefined }]}
      >{#if choice.icon !== undefined}<span class={["ic", { warns: choice.warns }]}><Icon name={choice.icon} size={13} /></span>{/if}{#if choice.end !== undefined}<span class="nm"><Plain text={choice.name} /></span>{:else}<Plain
          text={choice.name}
        />{/if}{#if choice.end !== undefined || choice.lock}<span
          class="end"
          >{#if choice.end !== undefined}<span class="end-t" data-testid="{optionTestid}-end">{choice.end}</span>{/if}{#if choice.lock}<span
              class="lock"
              title="Reads only"
              data-testid="{optionTestid}-lock"><Icon name="lock" size={11} /></span
            >{/if}</span
        >{/if}</span
    >
    {#if choice.about}<span class={["about", {
      under: choice.icon !== undefined,
      loose: opensAside,
      unseen: roomBeside && asides(choice.value),
    }]}><Plain text={choice.about} /></span>{/if}
    {#if choice.on}<span class="tick"><Icon name="check" size={12} /></span>{/if}
  </button>
{/snippet}

<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
  bind:this={menu}
  class={["menu", {
    highlightSelection,
    leadingChecks,
    fitted: !below && at === null,
    placed: at !== null,
    opensAside,
    end,
    below,
    pointing,
  }]}
  data-card
  {onpointermove}
  {onpointerleave}
  {onfocusin}
  {onfocusout}
  bind:offsetWidth={menuWidth}
  style:left={at !== null ? `${at.left}px` : shift !== null ? `${shift}px` : undefined}
  style:right={shift !== null ? "auto" : undefined}
  style:width={opened !== null ? `${opened}px` : undefined}
  style:bottom={at === null ? undefined : `${at.bottom}px`}
  style:max-height={room === null ? undefined : `${Math.max(room, 96)}px`}
  role="menu"
  tabindex="-1"
  aria-label={label}
  {onkeydown}
  data-testid={testid}
>
  {#if heading !== null && (query.trim() === "" || shown[0]?.section === undefined)}<p class="heading" data-testid="{testid}-heading">{heading}</p>{/if}
  {#each shown as choice, at (choice.value)}
    {const starts = $derived(choice.section !== undefined && shown[at - 1]?.section !== choice.section)}
    {#if at > 0 && (choice.rule || starts)}<div class="rule" role="separator" data-testid="{testid}-rule"></div>{/if}
    {#if starts}<p class="heading" data-testid="{testid}-section">{choice.section}</p>{/if}
    {@render entry(choice, actions)}
  {/each}
  {#if said !== null}
    <p class="menu-note" data-testid="{testid}-said">{said}</p>
  {/if}
  {#if extra.length > 0}
    <div class="rule"></div>
    {#each extra as choice (choice.value)}
      {@render entry(choice, true)}
    {/each}
  {/if}
  {#if foot !== null}
    {const turns = $derived(foot)}
    <div class="rule" role="separator"></div>
    <button
      class={["foot", { off: turns.off }]}
      role="menuitemcheckbox"
      aria-checked={turns.on}
      aria-disabled={turns.off ? "true" : undefined}
      onclick={() => {
        if (!turns.off) turns.onturn(!turns.on);
      }}
      data-testid="{testid}-switch"
    >
      <span class="name marked"
        ><span class={["ic", { warns: turns.warns, lit: turns.on && !turns.warns }]}
          ><Icon name={turns.warns ? "warn" : "lock"} size={13} /></span
        ><Plain text={turns.name} /></span
      >
      <Switch drawn compact on={turns.on} disabled={turns.off} />
      <span class="about under" data-testid="{testid}-switch-about"><Plain text={turns.about} /></span>
      {#if turns.by}<span class="by" data-testid="{testid}-switch-by"><Icon name={turns.by.icon} size={11} /><Plain text={turns.by.text} /></span>{/if}
    </button>
  {/if}
  {#if note !== null}
    <p class="menu-note" data-testid="{testid}-note">{note}</p>
  {/if}
</div>
{#if aside !== undefined && roomBeside}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    bind:this={besideBox}
    class="beside"
    hidden={beside === null}
    style:left="{menuWidth}px"
    style:width="{ASIDE_WIDTH + 6}px"
    onpointerleave={(e) => {
      if (!(menu?.contains(e.relatedTarget as Node | null) ?? false)) hovering = false;
    }}
    aria-hidden="true"
    data-testid="{testid}-beside"
  >
    <div class="card" data-card style:max-height={besideRoom === null ? undefined : `${besideRoom}px`}>
      {#if beside !== null}{@render aside(beside)}{/if}
    </div>
  </div>
{/if}

<style>
  .menu {
    position: absolute;
    left: 0;
    bottom: calc(100% + 6px);
    z-index: 5;
    min-width: 220px;
    max-width: 320px;
    display: flex;
    flex-direction: column;
    padding: 4px;
    border-radius: calc(var(--radius) + 2px);
    background: var(--paint-surface);
    box-shadow:
      0 0 0 1px var(--divider, var(--rule)),
      0 12px 32px color-mix(in srgb, black 24%, transparent);
    font-family: var(--chrome);
    white-space: normal;
    text-transform: none;
    letter-spacing: normal;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .menu > :global(*) {
    flex-shrink: 0;
  }

  .menu.below {
    top: calc(100% + 6px);
    bottom: auto;
  }

  .menu.placed {
    position: fixed;
    z-index: 30;
  }

  /* As wide as its choices need, from the usual minimum up to 330px, and
     no wider than the conversation it opens over, whose width the view
     gives it, or the window where there is none. */
  .menu.end {
    left: auto;
    right: 0;
  }

  .menu.fitted {
    width: max-content;
    max-width: min(330px, calc(var(--conv-width, 100vw) - 32px));
  }

  .menu.fitted.opensAside {
    min-width: min(240px, calc(var(--conv-width, 100vw) - 32px));
  }

  .highlightSelection .name { font-weight: 600; }
  .highlightSelection .on:not(.off),
  .highlightSelection.pointing .on:not(.off):focus:not(:hover) {
    color: var(--accent);
    background: var(--accent-soft);
  }

  .menu.leadingChecks { min-width: 228px; }
  .leadingChecks .heading { font-weight: 400; margin: 6px 8px 4px; letter-spacing: normal; text-transform: none; }
  .leadingChecks button:focus { background: var(--surface-2); }
  .leadingChecks button { grid-template-columns: 16px minmax(0, 1fr); }
  .leadingChecks .name { grid-column: 2; grid-row: 1; }
  .leadingChecks .tick { grid-column: 1; grid-row: 1; }
  button {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 16px;
    align-items: center;
    column-gap: 8px;
    padding: 5px 8px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    font-size: var(--row-size);
    color: var(--ink-2);
    text-align: left;
    cursor: pointer;
  }

  /* The one mark: the choice with the keyboard, which the pointer moves
     too. Opened by a press, it shows only while the pointer is on it,
     until a key is pressed. */
  button:focus {
    background: var(--accent-soft);
    color: var(--ink);
    outline: none;
  }

  .pointing button:focus:not(:hover) {
    background: none;
    color: var(--ink-2);
  }

  .on,
  .pointing .on:focus:not(:hover) {
    color: var(--ink);
  }

  .off,
  .off:focus,
  .pointing .off:focus:not(:hover) {
    color: var(--ink-3);
    cursor: default;
  }

  .off .about {
    color: var(--ink-3);
  }

  .foot {
    grid-template-columns: minmax(0, 1fr) auto;
    column-gap: 10px;
    row-gap: 1px;
    padding: 6px 8px 5px;
    color: var(--ink);
  }

  .pointing .foot:focus:not(:hover) {
    color: var(--ink);
  }

  .foot.off,
  .foot.off:focus,
  .pointing .foot.off:focus:not(:hover) {
    color: var(--ink);
  }

  .foot.off .about {
    color: var(--ink-2);
  }

  .foot .about,
  .foot .by {
    grid-column: 1 / span 2;
    max-width: 300px;
  }

  .by {
    display: flex;
    align-items: center;
    gap: 5px;
    margin-top: 3px;
    padding-left: 19px;
    font-size: calc(var(--meta-size) - 0.5px);
    color: var(--ink-3);
  }

  .name {
    grid-column: 1;
  }

  .name.marked {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  /* A name with words at its end keeps to one line, the menu widening
     for it as far as it may. Past that the name is cut short, and the
     words at the end too where they take more than 60% of the row. */
  .menu:has(.nm) {
    width: max-content;
  }

  .name:has(.nm) {
    overflow: hidden;
  }

  .name:has(.nm):not(:has(.ic)) {
    align-items: baseline;
  }

  .nm {
    flex: 0 1 auto;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .name .end {
    display: flex;
    flex: none;
    max-width: 60%;
    align-items: center;
    gap: 4px;
    margin-left: auto;
    padding-left: 10px;
    font-size: calc(var(--meta-size) - 0.5px);
    font-weight: 400;
    color: var(--ink-3);
  }

  .end-t {
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .lock {
    display: flex;
    flex: none;
  }

  .menu:focus {
    outline: none;
  }

  .ic {
    display: flex;
    flex: none;
    color: var(--ink-3);
  }

  .ic.lit {
    color: var(--accent);
  }

  .ic.warns {
    color: var(--dormant);
  }

  /* Under the name, clear of the icon ahead of it. */
  .about.under {
    padding-left: 19px;
  }

  .about {
    grid-column: 1;
    font-size: calc(var(--meta-size) - 0.5px);
    color: var(--ink-2);
  }

  .tick {
    grid-column: 2;
    grid-row: 1;
    color: var(--accent);
  }

  .rule {
    height: 1px;
    margin: 4px 6px;
    background: var(--divider, var(--rule));
  }

  .heading {
    margin: 2px 8px 2px;
    font-size: calc(var(--meta-size) - 0.5px);
    font-weight: 600;
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
    color: var(--ink-3);
  }

  /* Beside the menu, its foot level with the menu's. Its left padding
     bridges the gap to the menu, so the pointer crossing it stays on one
     or the other. */
  .beside {
    position: absolute;
    bottom: calc(100% + 6px);
    z-index: 5;
    box-sizing: border-box;
    padding-left: 6px;
  }

  .card {
    box-sizing: border-box;
    padding: 10px 12px;
    border-radius: calc(var(--radius) + 2px);
    background: var(--paint-surface);
    box-shadow:
      0 0 0 1px var(--divider, var(--rule)),
      0 12px 32px color-mix(in srgb, black 24%, transparent);
    overflow-y: auto;
    white-space: normal;
    text-transform: none;
    letter-spacing: normal;
  }

  .beside[hidden] {
    display: none;
  }

  /* Said by what shows beside the menu, and still read aloud. */
  /* Where a choice can show something beside the menu, the lines under the
     names wrap in the menu's width and never widen it, so they do not take
     the room beside it. */
  .about.loose {
    contain: inline-size;
  }

  .about.unseen {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  .menu-note {
    margin: 4px 8px 2px;
    font-size: calc(var(--meta-size) - 0.5px);
    color: var(--ink-2);
  }
</style>
