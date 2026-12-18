/**
 * The phone's back stack: the sessions list at its root, and what a row
 * pushes over it. Each push is an entry of the page's history, so the
 * system's back gesture, which goes back in the WebView's history, pops
 * it, as the arrow in a pushed screen's top bar does. What covers a
 * screen for a while, as a sheet does, is an entry too, which goes back to
 * the screen it covers.
 */

export type Route = { screen: "sessions" } | { screen: "session"; machine: string; token: string };

export const route = $state<{ stack: Route[] }>({ stack: [{ screen: "sessions" }] });

/** The screen on top. */
export function current(): Route {
  return route.stack[route.stack.length - 1];
}

export function push(next: Route) {
  route.stack.push(next);
  history.pushState({ depth: route.stack.length - 1 }, "");
}

/** Goes back one screen, as the system's back does. */
export function back() {
  if (leaving) { afterCover = true; return; }
  if (route.stack.length > 1) history.back();
}

/** What covers the screen on top, put away by `close`. */
let cover: { close: () => void; pushed: boolean } | null = null;
/** The entry of a cover put away by the page is being left: the history
    goes back on its own time. */
let leaving = false;
let afterCover = false;

function pushCover() {
  if (cover === null || leaving) return;
  cover.pushed = true;
  history.pushState({ depth: route.stack.length - 1 }, "");
}

/** Covers the screen on top, so the system's back calls `close` instead
    of leaving the screen. The returned function says the cover is gone. */
export function covered(close: () => void): () => void {
  const mine = { close, pushed: false };
  cover = mine;
  pushCover();
  return () => {
    if (cover !== mine) return;
    cover = null;
    if (!mine.pushed) return;
    leaving = true;
    history.back();
  };
}

/** Follows the history's back and forward until the returned function is
    called. */
export function followHistory(): () => void {
  const popped = (event: PopStateEvent) => {
    if (leaving) {
      leaving = false;
      if (afterCover) { afterCover = false; back(); return; }
      pushCover();
      return;
    }
    if (cover !== null) {
      const { close } = cover;
      cover = null;
      close();
      return;
    }
    const depth = typeof event.state?.depth === "number" ? event.state.depth : 0;
    route.stack.length = Math.max(1, Math.min(route.stack.length, depth + 1));
  };
  window.addEventListener("popstate", popped);
  return () => window.removeEventListener("popstate", popped);
}

/** Test seam. */
export function resetRoute() {
  cover = null;
  leaving = false;
  afterCover = false;
  route.stack = [{ screen: "sessions" }];
}
