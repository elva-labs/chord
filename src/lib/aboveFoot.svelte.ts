import { untrack } from "svelte";
import { agentVisible, layout } from "$lib/layout.svelte";
import { sessions } from "$lib/sessions.svelte";

/** The room kept between a floating ask and the foot it stands above. */
const GAP = 12;
/** The room kept between a floating ask and the window's edges. */
const EDGE = 24;
/** Where an ask stands from the bottom of the room it floats in with no
    conversation on screen to stand above. */
const LOW = 16;

/** The conversation on screen, while the agent pane shows it. */
function conversationOnScreen(): HTMLElement | null {
  if (!agentVisible()) return null;
  return document.querySelector<HTMLElement>('[data-testid="conversation"].active');
}

/** Where a floating ask may stand: within the agent pane while it shows,
    else in the window above its status bar. */
function room(): { top: number; bottom: number; left: number; right: number } {
  const pane = agentVisible() ? document.querySelector<HTMLElement>('section[data-pane="agent"]') : null;
  const rect = pane?.getBoundingClientRect() ?? null;
  if (rect !== null && rect.width > 0 && rect.height > 0)
    return { top: rect.top + GAP, bottom: rect.bottom, left: rect.left, right: rect.right };
  const bar = document.querySelector<HTMLElement>('[data-testid="status-bar"]')?.getBoundingClientRect() ?? null;
  const bottom = bar !== null && bar.height > 0 ? bar.top : innerHeight;
  return { top: EDGE, bottom, left: 0, right: innerWidth };
}

/** A conversation's foot, its composer or ended bar with the dock above,
    while it is drawn. */
function footOf(conversation: HTMLElement | null): HTMLElement | null {
  const foot = conversation?.querySelector<HTMLElement>(":scope > [data-foot]") ?? null;
  if (foot === null) return null;
  const rect = foot.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0 ? foot : null;
}

/**
 * An action for an ask that floats over the window: it stands above the
 * foot of the conversation on screen, centred over it, so it never covers
 * the composer or the dock, and is kept inside the agent pane while it
 * shows, else inside the window above its status bar. Its height is held
 * to the room above the foot. With no conversation on screen it stands
 * low in that room, in its middle. It is placed again when the foot or
 * the ask changes size, the window does, the conversation on screen
 * changes, the agent pane changes size, or that conversation draws its
 * foot or a gate instead. The
 * element is placed by its centre, so its style keeps `translateX(-50%)`.
 */
export function aboveFoot(node: HTMLElement) {
  let foot: HTMLElement | null = null;
  const sizes = new ResizeObserver(() => place());
  const parts = new MutationObserver(() => watch());

  function place() {
    const half = node.offsetWidth / 2;
    const rect = foot?.isConnected ? foot.getBoundingClientRect() : null;
    const within = room();
    const middle = rect === null ? (within.left + within.right) / 2 : rect.left + rect.width / 2;
    const left = Math.max(EDGE, within.left + EDGE) + half;
    const right = Math.min(innerWidth - EDGE, within.right - EDGE) - half;
    // A card wider than the room stands from the room's left edge, drawn
    // back only as far as keeps it inside the window.
    const centre =
      left <= right ? Math.max(left, Math.min(middle, right)) : Math.max(EDGE + half, Math.min(left, innerWidth - EDGE - half));
    const low = innerHeight - within.bottom + LOW;
    const bottom = rect === null ? low : Math.max(low, innerHeight - rect.top + GAP);
    node.style.left = `${centre}px`;
    node.style.bottom = `${bottom}px`;
    node.style.maxHeight = `${Math.max(0, innerHeight - bottom - within.top)}px`;
  }

  function watch() {
    sizes.disconnect();
    parts.disconnect();
    const conversation = conversationOnScreen();
    foot = footOf(conversation);
    sizes.observe(node);
    if (conversation !== null) {
      sizes.observe(conversation);
      parts.observe(conversation, { childList: true });
    }
    if (foot !== null) sizes.observe(foot);
    const pane = document.querySelector<HTMLElement>('section[data-pane="agent"]');
    if (pane !== null) sizes.observe(pane);
    place();
  }

  const stop = $effect.root(() => {
    $effect(() => {
      void sessions.active;
      void layout.mode;
      void agentVisible();
      untrack(watch);
    });
  });
  addEventListener("resize", place);
  return {
    destroy() {
      stop();
      sizes.disconnect();
      parts.disconnect();
      removeEventListener("resize", place);
    },
  };
}
