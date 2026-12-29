import { untrack } from "svelte";
import { on } from "svelte/events";
import { returnFocus } from "./layout.svelte";

/**
 * Escape in an ask that floats over the window gives the keyboard back to
 * where it was before it came to the ask, and answers nothing. Where that
 * is gone or out of sight, the pane in use takes it.
 */
export function escapeGivesBack(node: HTMLElement): () => void {
  let before: HTMLElement | null = null;
  const off = [
    on(node, "focusin", (e) => {
      if (e.relatedTarget instanceof HTMLElement && !node.contains(e.relatedTarget)) before = e.relatedTarget;
    }),
    on(node, "keydown", (e) => {
      if (e.key !== "Escape" || e.metaKey || e.ctrlKey || e.altKey || e.defaultPrevented || e.isComposing) return;
      e.preventDefault();
      e.stopPropagation();
      if (before?.isConnected) before.focus();
      if (node.contains(document.activeElement)) returnFocus();
    }),
  ];
  return () => off.forEach((each) => each());
}

/**
 * Keeps the keyboard from being lost with an ask that floats over the
 * window. One that goes by itself while it has the keyboard passes it to
 * the card of the ask that takes its place, never to an answer, or gives it
 * back to the pane in use. What it returns gives the keyboard back at once,
 * for an ask the user answered.
 */
export function keepsKeyboard(ask: () => unknown, over: () => HTMLElement | null): () => void {
  let held = false;
  const has = () => over()?.contains(document.activeElement) === true;
  $effect.pre(() => {
    ask();
    untrack(() => (held = has()));
  });
  $effect(() => {
    ask();
    untrack(() => {
      if (!held) return;
      held = false;
      const owner = document.activeElement;
      if (owner !== null && owner !== document.body && owner.isConnected) return;
      const card = over()?.querySelector<HTMLElement>(".ask-card");
      if (card) card.focus({ preventScroll: true });
      else returnFocus();
    });
  });
  return () => {
    // Off the ask first, so the one that takes its place is not given it.
    if (has()) (document.activeElement as HTMLElement).blur();
    returnFocus();
  };
}
