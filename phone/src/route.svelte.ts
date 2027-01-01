/**
 * The root shows the account's sessions or Welcome. The demo pushes its
 * own list above the root. Each push is an entry of the page's history, so the
 * system's back gesture, which goes back in the WebView's history, pops
 * it, as the arrow in a pushed screen's top bar does. What covers a
 * screen for a while, as a sheet does, is an entry too, which goes back to
 * the screen it covers. Each entry says how many screens and covers stand
 * at it, so where the history lands is known however it came there.
 */

export type Route =
  | { screen: "sessions" }
  | { screen: "new" }
  | { screen: "settings" }
  | { screen: "notifications" }
  | { screen: "session"; tappedAt?: number; viewerClosed?: boolean; first?: { id: string; text: string }; notice?:import("./notifications.svelte").Destination; machine: string; token: string; /** The message it opens at. */ unsent?: string }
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
  returning = true;
  history.go(steps);
}

/** A cover can still be going back when the lock screen replaces its page.
    Finish that traversal before going home, then push only at the root. */
let returning = false;
/** A reloaded page starts on the entry the last one stood at. Its way back
    to the root is not done yet. */
export const startup = $state({ rewinding: false });
let atRoot: (() => void) | null = null;

export function whenHome(open: () => void) {
  if (leaving || route.stack.length > 1 || returning) {
    atRoot = open;
    if (!leaving) home();
    return;
  }
  open();
}

/** A new history entry must follow the traversal that dismisses a sheet. */
export async function sheetClosed() {
  while (leaving) {
    await new Promise<void>(resolve => window.addEventListener("popstate", () => resolve(), { once: true }));
  }
}

/** Goes back one screen, as the system's back does. */
export function back() {
  if (leaving) { afterCover = true; return; }
  if (route.stack.length > 1) history.back();
}

/** What covers the screen on top, the last over the others, each put away
    by its `close`. */
let covers: { close: () => void; pushed: boolean; length: number }[] = [];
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
    cover.length = history.length;
  });
}

/** Covers the screen on top, so the system's back calls `close` instead
    of leaving the screen. The returned function says the cover is gone. */
export function covered(close: () => void, embedded = false): () => void {
  const mine = { close, pushed: false, length: 0 };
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
    // Chromium caps joint history at 50. Once full, length no longer
    // tells us how many entries the frame displaced. Rebuild the stack
    // instead of waiting for a popstate that might never arrive.
    if (embedded && history.length === 50) {
      history.replaceState({ depth: 0 }, "");
      for (let depth = 1; depth < route.stack.length; depth++) history.pushState({ depth }, "");
      for (const cover of covers) cover.pushed = false;
      pushCovers();
      return;
    }
    leaving = true;
    // Fragment changes in an embedded document share the joint history.
    const extra = history.length - mine.length;
    if (embedded && extra > 0 && history.state?.covers === covers.length + 1) history.go(-1 - extra);
    else history.back();
  };
}

function finishHome() {
  returning = false;
  startup.rewinding = false;
  const open = atRoot;
  atRoot = null;
  open?.();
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
      if (atRoot && route.stack.length > 1) home();
      else if (!atRoot) pushCovers();
      if (atRoot && !event.state?.depth) finishHome();
      return;
    }
    const depth: number = event.state?.depth ?? 0;
    if (startup.rewinding && rewind()) return;
    // A back under way as a cover came lands under more than that cover.
    const gone = covers.splice(event.state?.covers ?? 0);
    for (const cover of gone.reverse()) cover.close();
    // One under way as the stack dropped to its root lands over the root.
    const over = depth + 1 - route.stack.length;
    if (over > 0) history.go(-over);
    else route.stack.length = depth + 1;
    if (depth === 0) finishHome();
  };
  window.addEventListener("popstate", popped);
  return () => window.removeEventListener("popstate", popped);
}

/** Goes back over the entries the page left before a reload, so the root
    is the first entry again. Called once, as the page starts. */
export function startAtRoot(): () => void {
  if (!rewind()) return () => {};
  startup.rewinding = returning = true;
  // A full history can have dropped the root, and then nothing moves.
  const late = setTimeout(() => {
    if (!startup.rewinding) return;
    history.replaceState({ depth: 0 }, "");
    finishHome();
  }, 1000);
  return () => clearTimeout(late);
}

/** An entry's state counts those under it. */
function rewind() {
  if (route.stack.length > 1) return false;
  const under = (history.state?.depth ?? 0) + (history.state?.covers ?? 0);
  if (under > 0) history.go(-under);
  return under > 0;
}

/** Test seam. */
export function resetRoute() {
  returning = false;
  startup.rewinding = false;
  atRoot = null;
  covers = [];
  leaving = false;
  owed = 0;
  afterCover = false;
  route.stack = [{ screen: "sessions" }];
}
