<script lang="ts">
  /**
   * The one-time hint about notifications, in a row over the composer. The
   * row comes with a sent message, when everything moves, and keeps its
   * height once the hint has gone, so nothing moves while the user writes.
   * It lives until the next message is sent.
   */
  import { onDestroy } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { OnScreen } from "$lib/hintRules";
  import { hintShown, hintsOn } from "../hints.svelte";
  import { push } from "../route.svelte";

  interface Props {
    /** Something is written in the composer. */
    writing: boolean;
    /** The user can see the row: nothing lies over it, and Chord is in front. */
    inView: boolean;
    /** Where the focus goes when the button that held it leaves. */
    onLeft: () => void;
  }
  let { writing, inView, onLeft }: Props = $props();

  let gone = $state(false);
  let row = $state<HTMLElement | null>(null);
  const clock = new OnScreen(hintShown);
  onDestroy(() => clock.leave());

  $effect(() => {
    if (writing || !hintsOn()) leave();
  });
  $effect(() => clock.front(inView && !gone));

  function leave() {
    if (gone) return;
    gone = true;
    clock.leave();
    if (row?.contains(document.activeElement)) onLeft();
  }

  function take() {
    hintShown();
    push({ screen: "notifications" });
  }

  function dismiss() {
    hintShown();
    leave();
  }

  /** A tap leaves the focus in the field, so the keyboard stays as it is. */
  const keep = (event: MouseEvent) => event.preventDefault();
</script>

<div class={["hint", { gone }]} inert={gone} bind:this={row} data-testid="hint">
  <button type="button" class="do" onmousedown={keep} onclick={take} data-testid="hint-do">Get a notification when it is done</button>
  <button type="button" class="x" aria-label="Dismiss" onmousedown={keep} onclick={dismiss} data-testid="hint-dismiss"><Icon name="x" size={14} /></button>
</div>

<style>
  .hint {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 48px;
    margin: 0 10px;
    padding-left: 12px;
    font-size: 14px;
    transition: opacity 0.25s;
  }

  .gone {
    opacity: 0;
  }

  button {
    min-width: 0;
    height: 48px;
    padding: 0;
    border: 0;
    border-radius: 4px;
    background: none;
    color: var(--accent);
    font: inherit;
  }

  .do {
    overflow: hidden;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .x {
    display: grid;
    flex: none;
    place-items: center;
    width: 48px;
    margin-left: auto;
    color: var(--ink-2);
  }

  @media (prefers-reduced-motion: reduce) {
    .hint {
      transition: none;
    }
  }
</style>
