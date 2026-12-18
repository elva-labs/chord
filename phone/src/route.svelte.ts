/**
 * The phone's back stack: the sessions list at its root, and what a row
 * pushes over it. Each push is an entry of the page's history, so the
 * system's back gesture, which goes back in the WebView's history, pops
 * it, as the arrow in a pushed screen's top bar does.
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
  if (route.stack.length > 1) history.back();
}

/** Follows the history's back and forward until the returned function is
    called. */
export function followHistory(): () => void {
  const popped = (event: PopStateEvent) => {
    const depth = typeof event.state?.depth === "number" ? event.state.depth : 0;
    route.stack.length = Math.max(1, Math.min(route.stack.length, depth + 1));
  };
  window.addEventListener("popstate", popped);
  return () => window.removeEventListener("popstate", popped);
}

/** Test seam. */
export function resetRoute() {
  route.stack = [{ screen: "sessions" }];
}
