<script lang="ts">
  import { untrack } from "svelte";
  import { fade } from "svelte/transition";
  import { hintMayShow, hintShown, wasShown } from "$lib/hints.svelte";
  import { OnScreen, QUIET_MS } from "$lib/hintRules";
  import { reduced } from "$lib/motion";
  import { ACTIVITY, inFront, interrupted } from "$lib/quietMoment";
  import type { Moment } from "$lib/sessionHints.svelte";
  import Icon from "./Icon.svelte";

  /**
   * One line above the composer about something Chord can do, in the gap
   * that is always there, so nothing moves. It comes after a few quiet
   * seconds and leaves when its moment is over. Only its words and its
   * cross take the pointer.
   */
  let { moment, atEnd, toComposer }: {
    moment: Moment | null;
    /** Whether the end of the thread is on screen. */
    atEnd: () => boolean;
    toComposer: () => void;
  } = $props();

  const LOOK_MS = 200;

  let strip = $state<HTMLElement | null>(null);
  let shown = $state<Moment | null>(null);
  /** The thread is scrolled up, so the line would stand over its text. */
  let away = $state(false);
  /** The hint on screen was counted here, so it stays though it counts as
      shown. */
  let counted = $state(false);
  let clock: OnScreen | null = null;
  /** Looks again whether something covers the line, while it is counted. */
  let looking: ReturnType<typeof setInterval> | undefined;
  /** The moment the core said no to. */
  let refused: string | null = null;

  let key = $derived(moment?.key ?? null);
  let due = $derived.by(() => {
    if (moment === null) return false;
    if (shown?.key === moment.key && counted) return true;
    return hintMayShow(moment.hint) && !wasShown(moment.hint);
  });

  function leave() {
    clearInterval(looking);
    clock?.leave();
    clock = null;
    shown = null;
  }

  $effect(() => {
    if (!due || key === null) return;
    const wanted = untrack(() => moment!);
    let timer: ReturnType<typeof setTimeout>;
    let over = false;
    let pointer: { x: number; y: number } | null = null;

    const inStrip = () => {
      const box = strip?.getBoundingClientRect();
      if (pointer === null || box === undefined) return false;
      return pointer.x >= box.left && pointer.x <= box.right && pointer.y >= box.top && pointer.y <= box.bottom;
    };
    const covered = () => interrupted(".ask-card, [data-testid='hosting-offer']");
    const blocked = () => !inFront() || covered() || !atEnd() || inStrip();
    function wait() {
      clearTimeout(timer);
      if (untrack(() => shown) === null && refused !== wanted.key) timer = setTimeout(come, QUIET_MS);
    }
    async function come() {
      if (blocked()) return wait();
      if (wanted.sure !== undefined && !(await wanted.sure())) {
        refused = wanted.key;
        return;
      }
      if (over) return;
      if (blocked() || !hintMayShow(wanted.hint)) return wait();
      counted = false;
      away = false;
      shown = wanted;
      clock = new OnScreen(() => {
        clearInterval(looking);
        counted = true;
        hintShown(wanted.hint);
      });
      looking = setInterval(look, LOOK_MS);
      look();
    }
    /** Counts the time only while the line can be seen. */
    function look() {
      if (untrack(() => shown) === null) return;
      away = !atEnd();
      clock?.front(inFront() && !away && !covered());
    }
    const moved = (e: PointerEvent) => {
      const was = inStrip();
      pointer = { x: e.clientX, y: e.clientY };
      // The pointer leaving the strip begins the quiet again.
      if (was !== inStrip()) wait();
    };
    for (const event of ACTIVITY) window.addEventListener(event, wait, true);
    window.addEventListener("pointermove", moved, true);
    window.addEventListener("scroll", look, true);
    window.addEventListener("focus", look);
    window.addEventListener("blur", look);
    document.addEventListener("visibilitychange", look);
    wait();
    return () => {
      over = true;
      clearTimeout(timer);
      leave();
      for (const event of ACTIVITY) window.removeEventListener(event, wait, true);
      window.removeEventListener("pointermove", moved, true);
      window.removeEventListener("scroll", look, true);
      window.removeEventListener("focus", look);
      window.removeEventListener("blur", look);
      document.removeEventListener("visibilitychange", look);
    };
  });

  function take() {
    const taken = shown;
    if (taken === null) return;
    hintShown(taken.hint);
    leave();
    taken.run();
  }

  function dismiss() {
    if (shown === null) return;
    hintShown(shown.hint);
    leave();
    toComposer();
  }
</script>

<div class="place">
  <div class="strip" role="status" bind:this={strip}>
    {#if shown !== null}
      <div class={["hint", { away }]} inert={away} data-testid="hint" data-hint={shown.hint} transition:fade={{ duration: reduced() ? 0 : 250 }}>
        <button type="button" class="do" tabindex="0" onclick={take} data-testid="hint-do">{shown.words}</button>
        <button type="button" class="x" tabindex="0" aria-label="Dismiss" title="Dismiss" onclick={dismiss} data-testid="hint-dismiss"
          ><Icon name="x" size={12} /></button
        >
      </div>
    {/if}
  </div>
</div>

<style>
  .place {
    position: relative;
    height: 0;
  }

  .strip {
    position: absolute;
    bottom: 1px;
    left: 0;
    right: 0;
    height: 18px;
    container-type: inline-size;
    pointer-events: none;
  }

  .hint {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 8px 0 14px;
    font-size: var(--conv-small);
    line-height: 18px;
    white-space: nowrap;
    transition: opacity 0.25s;
  }

  .hint.away {
    opacity: 0;
  }

  /* The longest line fits whole beside its cross in a narrow pane too, in
     either look's letters. */
  @container (max-width: 350px) {
    .hint {
      gap: 0;
      padding-right: 0;
    }

    :global(:root:not([data-look="modern"])) .hint {
      font-size: calc(var(--conv-small) * 0.9);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .hint {
      transition: none;
    }
  }

  button {
    min-width: 0;
    padding: 0;
    border: 0;
    border-radius: 4px;
    background: none;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
    pointer-events: auto;
  }

  .away button {
    pointer-events: none;
  }

  .do {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .do:hover {
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 0;
  }

  .x {
    display: grid;
    flex: none;
    place-items: center;
    width: 22px;
    height: 18px;
    margin-left: auto;
    color: var(--ink-2);
  }

  .x:hover {
    color: var(--ink);
  }
</style>
