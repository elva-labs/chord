/**
 * The phone's back stack: the sessions list at its root, or Welcome while
 * the phone is in no account, and what is pushed over it. Each push is an entry of the page's history, so the
 * system's back gesture, which goes back in the WebView's history, pops
 * it, as the arrow in a pushed screen's top bar does. What covers a
 * screen for a while, as a sheet does, is an entry too, which goes back to
 * the screen it covers. Each entry says how many screens and covers stand
 * at it, so where the history lands is known however it came there.
 */

export type Route =
  | { screen: "sessions" }
  | { screen: "settings" }
  | { screen: "notifications" }
  | { screen: "session"; notice?:import("./notifications.svelte").Destination; machine: string; token: string; /** The message it opens at. */ unsent?: string }
  /** The camera, pushed over Welcome. */
  | { screen: "scan" }
  /** The typed pairing code, pushed over Welcome or in place of Scan. */
  | { screen: "code" };

export const route = $state<{ stack: Route[] }>({ stack: [{ screen: "sessions" }] });

/** The screen on top. */
export function current(): Route {
  return route.stack[route.stack.length - 1];
}

export function push(next: Route) {
  route.stack.push(next);
  history.pushState({ depth: route.stack.length - 1 }, "");
}

/** Puts `next` in place of the screen on top. */
export function replace(next: Route) {
  route.stack[route.stack.length - 1] = next;
  history.replaceState({ depth: route.stack.length - 1 }, "");
}

/** Goes back to the root. The stack drops to it at once, so a second call
    before the history has moved goes back no further. */
export function home() {
  if (route.stack.length === 1) return;
  const steps = 1 - route.stack.length - covers.filter((cover) => cover.pushed).length;
  covers = [];
  route.stack.length = 1;
  history.go(steps);
}

/** Goes back one screen, as the system's back does. */
export function back() {
  if (leaving) { afterCover = true; return; }
  if (route.stack.length > 1) history.back();
}

/** What covers the screen on top, the last over the others, each put away
    by its `close`. */
let covers: { close: () => void; pushed: boolean }[] = [];
/** The entry of a cover put away by the page is being left: the history
    goes back on its own time. Another put away meanwhile is `owed`. */
let leaving = false;
let owed = 0;
let afterCover = false;

function pushCovers() {
  if (leaving) return;
  covers.forEach((cover, i) => {
    if (cover.pushed) return;
    cover.pushed = true;
    history.pushState({ depth: route.stack.length - 1, covers: i + 1 }, "");
  });
}

/** Covers the screen on top, so the system's back calls `close` instead
    of leaving the screen. The returned function says the cover is gone. */
export function covered(close: () => void): () => void {
  const mine = { close, pushed: false };
  covers.push(mine);
  pushCovers();
  return () => {
    if (!covers.includes(mine)) return;
    covers = covers.filter((cover) => cover !== mine);
    if (!mine.pushed) return;
    if (leaving) {
      owed += 1;
      return;
    }
    leaving = true;
    history.back();
  };
}

/** Follows the history's back and forward until the returned function is
    called. */
export function followHistory(): () => void {
  const popped = (event: PopStateEvent) => {
    if (leaving) {
      if (owed > 0) {
        owed -= 1;
        history.back();
        return;
      }
      leaving = false;
      if (afterCover) { afterCover = false; back(); return; }
      pushCovers();
      return;
    }
    const depth: number = event.state?.depth ?? 0;
    // A back under way as a cover came lands under more than that cover.
    const gone = covers.splice(event.state?.covers ?? 0);
    for (const cover of gone.reverse()) cover.close();
    // One under way as the stack dropped to its root lands over the root.
    const over = depth + 1 - route.stack.length;
    if (over > 0) history.go(-over);
    else route.stack.length = depth + 1;
  };
  window.addEventListener("popstate", popped);
  return () => window.removeEventListener("popstate", popped);
}

/** Test seam. */
export function resetRoute() {
  covers = [];
  leaving = false;
  owed = 0;
  afterCover = false;
  route.stack = [{ screen: "sessions" }];
}
