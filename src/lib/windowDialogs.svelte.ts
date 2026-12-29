import { untrack } from "svelte";
import type { Attachment } from "svelte/attachments";
import { isDrawn, onDrawn } from "$lib/drawn";

/**
 * The dialogs that hold the window: everything drawn over it that the
 * shortcuts may not act behind, the settings, a sheet, a question, an
 * agent's ask that floats. Each puts itself here for as long as it is on
 * the page, with what closes it, so what is asked about dialogs is asked of
 * what is drawn. One in a conversation that is not in front is on the page
 * and not drawn, and holds nothing until it is. The palette, which has
 * shortcuts of its own, and menus are not among them.
 */
export interface WindowDialog {
  /** What is drawn over the window, by whose z-index it stands. */
  node: HTMLElement;
  /** Closes it as its Escape or Cancel does, or, where it cannot be closed
      now, does nothing. */
  close: () => void;
  /** It waits for every other dialog to go before it shows. */
  yields: boolean;
  /** An agent's ask over the panes, which takes no keyboard and stands
      under every other dialog. */
  floats: boolean;
}

const mounted = $state({ all: [] as WindowDialog[] });

/** Holds the window for the dialog while it is drawn: put on its outermost
    element with a z-index. */
export function windowDialog(close: () => void, { yields = false, floats = false } = {}): Attachment<HTMLElement> {
  return (node) =>
    untrack(() => {
      mounted.all = [...mounted.all, { node, close, yields, floats }];
      // A new list has whoever read it ask again which are drawn.
      const unwatch = onDrawn(node, () => (mounted.all = [...mounted.all]));
      return () => {
        unwatch();
        mounted.all = mounted.all.filter((one) => one.node !== node);
      };
    });
}

/** How high an element stands: a dialog the browser itself opened over the
    page is above every other. */
function height(node: HTMLElement): number {
  if (node instanceof HTMLDialogElement) return Infinity;
  return Number.parseInt(getComputedStyle(node).zIndex, 10) || 0;
}

/** The dialogs that hold the window, the one in front first: the highest,
    and of two as high the later on the page. */
export function windowDialogs(): WindowDialog[] {
  const all = mounted.all.filter((one) => isDrawn(one.node));
  if (all.length < 2) return all;
  return all.sort((a, b) => {
    const [one, other] = [height(a.node), height(b.node)];
    if (one !== other) return one > other ? -1 : 1;
    return a.node.compareDocumentPosition(b.node) & Node.DOCUMENT_POSITION_FOLLOWING ? 1 : -1;
  });
}
