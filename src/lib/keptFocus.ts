/** What is pressed to act, not to open or to switch. */
const ACTS = ".s-btn, .btn";

/**
 * Lets only presses that were meant through to what is in a node: not an
 * Enter or Space held down, not the Enter that ends a composition, and not
 * the second click of two on a button that acts, since what stood under the
 * first may have made way for another. It stands where questions are asked,
 * once for each place, so no button or field in it has to look for itself.
 */
export function meant(node: HTMLElement) {
  function onKey(event: KeyboardEvent) {
    if (event.key !== "Enter" && event.key !== " ") return;
    if (event.key === "Enter" && event.isComposing) {
      event.stopPropagation();
      return;
    }
    // A space held in a field is typed.
    const pressed = (event.target as Element).closest(event.key === "Enter" ? "button, input" : "button");
    if (!event.repeat || pressed === null) return;
    event.preventDefault();
    event.stopPropagation();
  }
  function onClick(event: MouseEvent) {
    if (event.detail <= 1 || !(event.target as Element).closest(ACTS)) return;
    event.preventDefault();
    event.stopPropagation();
  }
  node.addEventListener("keydown", onKey, true);
  node.addEventListener("click", onClick, true);
  return {
    destroy() {
      node.removeEventListener("keydown", onKey, true);
      node.removeEventListener("click", onClick, true);
    },
  };
}

/**
 * Keeps the keyboard's place where what it stands on goes away by itself:
 * a question answered, a code that ran out, a sign-in that ended.
 *
 * It follows the focus in the parts of a node marked `data-keeps-focus`.
 * Once the element with the focus is removed and nothing else has taken it,
 * the focus goes to what `next` answers, given the mark's value. A press
 * meant for what was there before must not land on it, so Enter and Space
 * do nothing there for a moment after, and only presses that are `meant`
 * count.
 */
export const SETTLES_MS = 500;

export function keptFocus(node: HTMLElement, next: (mark: string) => HTMLElement | null) {
  const presses = meant(node);
  let last: { element: Element; mark: string } | null = null;
  let placed: { on: HTMLElement; at: number } | null = null;

  function onFocusIn(event: FocusEvent) {
    const element = event.target as Element;
    const mark = node.contains(element) ? element.closest<HTMLElement>("[data-keeps-focus]") : null;
    last = mark === null ? null : { element, mark: mark.dataset.keepsFocus ?? "" };
  }

  // The focus left for nothing while its element stays: the user let go.
  function onFocusOut() {
    setTimeout(() => {
      if (last?.element.isConnected && document.activeElement !== last.element && document.hasFocus()) last = null;
    });
  }

  const observer = new MutationObserver(() => {
    if (last === null || last.element.isConnected) return;
    const mark = last.mark;
    last = null;
    const to = next(mark);
    if (to === null) return;
    to.focus({ preventScroll: true });
    placed = { on: to, at: performance.now() };
  });
  observer.observe(node, { childList: true, subtree: true });

  function onKey(event: KeyboardEvent) {
    if (event.key !== "Enter" && event.key !== " ") return;
    if (!(event.target instanceof HTMLButtonElement)) return;
    if (placed?.on !== event.target || performance.now() - placed.at >= SETTLES_MS) return;
    event.preventDefault();
    event.stopPropagation();
  }

  document.addEventListener("focusin", onFocusIn);
  node.addEventListener("focusout", onFocusOut);
  node.addEventListener("keydown", onKey, true);
  return {
    destroy() {
      presses.destroy();
      observer.disconnect();
      document.removeEventListener("focusin", onFocusIn);
      node.removeEventListener("focusout", onFocusOut);
      node.removeEventListener("keydown", onKey, true);
    },
  };
}

/** Brings a question into view as it arrives, or once the field being
    typed in is left: the page does not move under the typing. */
export function reveal(node: HTMLElement) {
  const typing = () => {
    const field = document.activeElement?.closest("input, textarea, [contenteditable='true']") ?? null;
    return field !== null && !node.contains(field);
  };
  let shown = false;
  const stop = () => {
    shown = true;
    document.removeEventListener("focusin", soon);
    document.removeEventListener("focusout", soon);
  };
  function look() {
    if (shown || typing()) return;
    stop();
    node.scrollIntoView?.({ block: "nearest" });
  }
  // The focus is nowhere yet while it leaves, and brings what takes it into
  // view itself.
  const soon = () => void requestAnimationFrame(() => requestAnimationFrame(look));
  document.addEventListener("focusin", soon);
  document.addEventListener("focusout", soon);
  look();
  return { destroy: stop };
}
