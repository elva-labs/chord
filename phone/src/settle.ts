import { SETTLE } from "$lib/components/AskChoices.svelte";

/** Takes no taps for a moment after `node` comes up, as the second tap of a
    double tap was meant for what stood there before. */
export function settle(node: HTMLElement) {
  node.style.pointerEvents = "none";
  const timer = setTimeout(() => { node.style.pointerEvents = ""; }, SETTLE);
  return () => clearTimeout(timer);
}
