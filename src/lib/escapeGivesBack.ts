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
