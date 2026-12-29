<script lang="ts" module>
  /** One answer an ask offers. */
  export interface AskChoice {
    /** Names the choice to the keyboard code, as its data-choice. */
    id: string;
    label: string;
    testid: string;
    /** The digit that picks it, shown on it; none for a choice the digits
        do not reach. */
    key?: number | null;
    /** Drawn filled: the yes, first. */
    primary?: boolean;
    /** Drawn without a border: the way out. */
    quiet?: boolean;
    /** Drawn in the colour of what ends something. */
    danger?: boolean;
    /** Kept behind More until the user opens it. */
    more?: boolean;
    title?: string;
    scope?: string;
    /** Takes no click at all, such as an answer not yet given. */
    disabled?: boolean;
    run: () => void;
  }

  /** What the answers say of a digit just pressed: that it answers nothing
      here, in place of what an answer does, or that the answer it marked
      takes a second press, after what that answer does. */
  export interface AskNote {
    text: string;
    instead: boolean;
  }

  /** How long an ask takes no answer after what it shows changed under the
      user: a new ask, or an answer behind More brought forward. */
  export const SETTLE = 500;
</script>

<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import { on } from "svelte/events";
  import AskKey from "$lib/components/AskKey.svelte";
  import { ANSWER_KEY } from "$lib/thread";

  /**
   * The answers of an ask, in a row: one stop for the keyboard, the arrows
   * and Home and End moving between them, and a digit picking the one it
   * is shown on. The first is the yes. The digits count anywhere on the
   * card but in a field. A click on the card gives the keyboard to the card
   * itself, where the digits count and Space and Enter answer nothing; the
   * arrows and Tab go from there to an answer. The pointer only changes
   * what the line under the answers says, never where the keyboard goes. A
   * digit no answer has says so, and which one refuses.
   *
   * Those behind More stay out of sight until it is opened. The digit of
   * one of them opens More and marks that answer, moving the keyboard to it
   * unless the card itself has it, and a second press takes it. The row
   * takes no answer for a moment after the first, so a key pressed again
   * too soon, held down or followed by Enter answers nothing the user has
   * not had time to see. A held key never answers. While the ask takes no
   * answer the buttons say so without being disabled, so the keyboard stays
   * on them.
   */
  interface Props {
    choices: AskChoice[];
    /** Whether the ask takes an answer now. */
    armed?: boolean;
    /** The line that says what the pointed choice does. */
    describedby?: string;
    /** The choice the keyboard or the pointer is on, by its id. */
    pointed?: string | null;
    /** The row's name, for those who hear it. */
    label?: string;
    /** Whether More is open. */
    open?: boolean;
    /** What the last digit pressed has to say, for the line that says what
        the pointed choice does. */
    note?: AskNote | null;
  }

  let { choices, armed = true, describedby, pointed = $bindable(null), label, open = $bindable(false), note = $bindable(null) }: Props = $props();

  let row = $state<HTMLDivElement | null>(null);
  /** An answer was brought forward a moment ago, and the row takes none yet. */
  let settling = $state(false);
  /** The answer behind More its digit was pressed for once. */
  let marked = $state<string | null>(null);
  /** The answer the keyboard was last on, or a digit marked. */
  let at = $state<string | null>(null);
  /** The card the answers stand in, or their row where there is none. */
  let card = $derived(row?.closest<HTMLElement>(".ask-card") ?? row);
  let timer: ReturnType<typeof setTimeout> | null = null;
  onDestroy(() => {
    if (timer !== null) clearTimeout(timer);
  });

  let takes = $derived(armed && !settling);

  let shown = $derived(choices.filter((each) => !each.more));
  let behind = $derived(choices.filter((each) => each.more));
  /** The one the Tab key lands on. */
  let stop = $derived(
    at === "more" && behind.length > 0
      ? "more"
      : [...shown, ...(open ? behind : [])].some((each) => each.id === at)
        ? at
        : (shown[0]?.id ?? null),
  );

  function pick(choice: AskChoice) {
    if (!takes || choice.disabled) return;
    unmark();
    choice.run();
  }

  /** The keyboard or the pointer is on a choice, which ends what was said
      of the last digit unless it is the one that digit marked. */
  function point(id: string) {
    pointed = id;
    if (id !== marked) unmark();
  }

  /** The keyboard on a choice. */
  function focused(id: string) {
    at = id;
    point(id);
  }

  function unmark() {
    marked = null;
    note = null;
  }

  /** The pointer on a choice. One a digit just brought under a pointer at
      rest is not pointed at. */
  function hover(id: string) {
    if (!(settling && marked !== null)) point(id);
  }

  /** Opens or closes More. The keyboard stays where it was; once opened,
      the row settles before it takes an answer. */
  function toggle() {
    unmark();
    open = !open;
    if (!open) {
      if (behind.some((each) => each.id === pointed)) pointed = "more";
      if (behind.some((each) => each.id === at)) at = "more";
      return;
    }
    settle();
  }

  function settle() {
    settling = true;
    if (timer !== null) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      settling = false;
    }, SETTLE);
  }

  function onKey(e: KeyboardEvent) {
    const buttons = [...(row?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const from = buttons.indexOf(document.activeElement as HTMLButtonElement);
    let next: number | null = null;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") next = (from + 1) % buttons.length;
    else if (e.key === "ArrowLeft" || e.key === "ArrowUp") next = (from - 1 + buttons.length) % buttons.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = buttons.length - 1;
    // A held Enter presses the button again and again.
    else if (e.key === "Enter" && e.repeat) e.preventDefault();
    if (next === null) return;
    e.preventDefault();
    const button = buttons[next];
    if (button === undefined) return;
    button.focus();
  }

  /** An arrow, Home or End while the card itself has the keyboard: on to
      the first thing the card takes, or back to the last answer. */
  function onCardKey(e: KeyboardEvent) {
    if (e.target !== card || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || e.isComposing || e.defaultPrevented) return;
    let next: HTMLElement | null | undefined;
    if (["ArrowRight", "ArrowDown", "Home"].includes(e.key))
      next = card?.querySelector<HTMLElement>("[data-choice], [data-option], input, textarea");
    else if (["ArrowLeft", "ArrowUp", "End"].includes(e.key))
      next = [...(row?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? [])].at(-1);
    else return;
    e.preventDefault();
    next?.focus();
  }

  /** A digit anywhere on the card. */
  function onDigit(e: KeyboardEvent) {
    if (!/^[0-9]$/.test(e.key) || e.metaKey || e.ctrlKey || e.altKey || e.isComposing || e.defaultPrevented) return;
    if (!choices.some((each) => each.key != null)) return;
    if (e.target instanceof Element && e.target.closest("input, textarea, select, [contenteditable]") !== null) return;
    e.preventDefault();
    if (e.repeat || !takes) return;
    const digit = Number(e.key);
    const choice = choices.find((each) => each.key === digit);
    if (choice === undefined) {
      marked = null;
      note = { text: missing(digit), instead: true };
    } else if (choice.more && marked !== choice.id) void bring(choice);
    else pick(choice);
  }

  /** What a digit no answer has says: that it is not there, and which one
      refuses. */
  function missing(digit: number): string {
    const no = choices.find((each) => each.key === ANSWER_KEY.deny) ?? choices.find((each) => each.key === ANSWER_KEY.cancel);
    return `There is no ${digit} here.${no === undefined ? "" : ` ${no.label} is ${no.key}.`}`;
  }

  /** Shows an answer behind More marked, for a second press to take, with
      the keyboard on it unless the card itself has it. */
  async function bring(choice: AskChoice) {
    open = true;
    marked = pointed = at = choice.id;
    note = { text: `Press ${choice.key} again to take it.`, instead: false };
    settle();
    await tick();
    if (document.activeElement !== card) focusOn(choice.id);
  }

  function focusOn(id: string) {
    const buttons = [...(row?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    buttons.find((each) => each.dataset.choice === id)?.focus({ preventScroll: true, focusVisible: true });
  }

  // The keys are the whole card's, which the answers stand in.
  $effect(() => {
    if (card === null) return;
    const all = card;
    const off = [
      on(card, "keydown", onCardKey),
      on(card, "keydown", onDigit),
      on(card, "focusout", (e) => {
        if (!(e.relatedTarget instanceof Node && all.contains(e.relatedTarget))) unmark();
      }),
    ];
    return () => off.forEach((each) => each());
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="choices" bind:this={row} role={label === undefined ? undefined : "group"} aria-label={label} onkeydown={onKey}>
  {#each shown as choice (choice.id)}{@render button(choice)}{/each}
  {#if open}{#each behind as choice (choice.id)}{@render button(choice)}{/each}{/if}
  {#if behind.length > 0}
    <button
      type="button"
      class="choice quiet more"
      tabindex={stop === "more" ? 0 : -1}
      aria-expanded={open}
      data-choice="more"
      data-testid="choice-more"
      onclick={toggle}
      onfocus={() => focused("more")}
      onpointerenter={() => hover("more")}>{open ? "Less" : "More"}</button
    >
  {/if}
  <span class="noted" role="status">{note?.text ?? ""}</span>
</div>

{#snippet button(choice: AskChoice)}
  <button
    type="button"
    class={["choice", {
      primary: choice.primary,
      quiet: choice.quiet,
      danger: choice.danger,
      keyed: choice.key != null,
      marked: choice.id === marked,
    }]}
    tabindex={choice.id === stop ? 0 : -1}
    disabled={choice.disabled}
    aria-disabled={takes ? undefined : "true"}
    aria-describedby={describedby}
    aria-keyshortcuts={choice.key == null ? undefined : String(choice.key)}
    title={choice.title}
    data-choice={choice.id}
    data-testid={choice.testid}
    onclick={() => pick(choice)}
    onfocus={() => focused(choice.id)}
    onpointerenter={() => hover(choice.id)}
    >{#if choice.key != null}<AskKey n={choice.key} />{/if}<span class="label"
      >{choice.label}</span
    ></button
  >
  {#if choice.scope}
    <span class="scope" data-testid="choice-scope"><b>{choice.label}</b>: {choice.scope}</span>
  {/if}
{/snippet}

<style>
  .scope {
    font-size: var(--ask-fine, 12px);
    overflow-wrap: anywhere;
    color: var(--ink-2);
  }
  .scope b { color: var(--ink); }

  /* What the last digit has to say, for those who hear it; the card draws
     it with what the answers do. */
  .noted {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .choices {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .choice {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    height: 28px;
    padding: 0 11px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: inherit;
    font-family: var(--chrome);
    font-size: var(--ask-size, 12.5px);
    font-weight: 500;
    letter-spacing: normal;
    text-transform: none;
    color: var(--ink);
    white-space: nowrap;
    cursor: pointer;
  }

  .choice.keyed {
    padding-left: 7px;
  }

  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .choice:hover:not([aria-disabled="true"], :disabled) {
    background: var(--surface-2);
  }

  .choice.primary {
    background: var(--accent);
    box-shadow: none;
    color: var(--surface);
  }

  .choice.primary:hover:not([aria-disabled="true"], :disabled) {
    background: color-mix(in srgb, var(--accent) 88%, var(--ink));
  }

  .choice.danger {
    color: var(--del);
  }

  .choice.quiet {
    box-shadow: none;
    color: var(--ink-2);
  }

  .choice.quiet:hover:not([aria-disabled="true"], :disabled) {
    color: var(--ink);
  }

  .choice:active:not(:disabled, [aria-disabled="true"]) {
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--ink-3);
  }

  .choice.primary:active:not(:disabled, [aria-disabled="true"]) {
    background: color-mix(in srgb, var(--accent) 78%, var(--ink));
  }

  .choice.primary:focus-visible {
    outline-offset: 2px;
  }

  /* The answer a digit marked, whether the keyboard is on it or on the
     card. */
  .choice.marked {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  /* An ask that takes no answer yet, settling in or with an answer on its
     way, says so by its buttons fading. One that takes an answer shows
     them whole at once, so no button that answers is ever drawn faint. */
  .choice[aria-disabled="true"],
  .choice:disabled {
    opacity: 0.5;
    cursor: default;
    transition: opacity 0.2s;
  }

  /* On the accent the key is set off toward the ink, which takes it further
     from the button's text rather than nearer. */
  .primary :global(.key) {
    background: color-mix(in srgb, var(--ink) 16%, transparent);
  }

  @media (prefers-reduced-motion: reduce) {
    .choice[aria-disabled="true"],
    .choice:disabled {
      transition: none;
    }
  }
</style>
