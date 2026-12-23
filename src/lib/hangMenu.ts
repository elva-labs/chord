/**
 * Hangs a menu from the element it stands in, whole inside the window. The
 * menu keeps its natural width, its right edge a row's padding in from the
 * anchor's, or its left edge at the anchor's with `start`, and moves over
 * where it would cross the window's edge. It
 * hangs under the anchor, or stands over it when it carries the `up` class
 * or the room under is too small.
 *
 * It is shown as a manual popover, in the top layer, so no pane or list
 * clips it or paints over it, and stays the anchor's child, so events and
 * scoped styles reach it as any other. It follows the anchor while open.
 */
export function hangMenu(node: HTMLElement, options: { gap?: number; start?: boolean } = {}) {
  const anchor = node.parentElement!;
  const gap = options.gap ?? 2;
  const edge = 4;
  node.popover = "manual";
  node.showPopover?.();

  /** Whether the anchor is scrolled wholly out of the list holding it. */
  const gone = (at: DOMRect) => {
    for (let box = anchor.parentElement; box !== null; box = box.parentElement) {
      if (!/auto|scroll/.test(getComputedStyle(box).overflowY)) continue;
      const within = box.getBoundingClientRect();
      return at.height > 0 && (at.bottom <= within.top || at.top >= within.bottom);
    }
    return false;
  };

  let placed = "";
  const place = () => {
    const at = anchor.getBoundingClientRect();
    const width = node.offsetWidth;
    const height = node.offsetHeight;
    const inset = parseFloat(getComputedStyle(node).getPropertyValue("--row-pad-x")) || 0;
    const left = Math.max(edge, Math.min(options.start ? at.left : at.right - inset - width, window.innerWidth - width - edge));
    const under = at.bottom + gap;
    const over = at.top - gap - height;
    const fitsUnder = under + height <= window.innerHeight - edge;
    const fitsOver = over >= edge;
    const up = node.classList.contains("up") ? fitsOver || !fitsUnder : !fitsUnder && fitsOver;
    const top = Math.max(edge, Math.min(up ? over : under, window.innerHeight - height - edge));
    const visibility = gone(at) ? "hidden" : "";
    const next = `${left} ${top} ${visibility}`;
    if (next === placed) return;
    placed = next;
    node.style.left = `${left}px`;
    node.style.top = `${top}px`;
    node.style.visibility = visibility;
  };

  let frame = 0;
  const follow = () => {
    place();
    frame = requestAnimationFrame(follow);
  };
  follow();

  return { destroy: () => cancelAnimationFrame(frame) };
}

/**
 * Hangs a menu's submenu beside the item it opens from, whole inside the
 * window: on the menu's right with its first item level with that item,
 * or on its left where the window leaves no room on the right. With the
 * `up` class it stands with its last item level with the item instead,
 * as the menu it opens from stands over its anchor. The item is the
 * element just before it.
 *
 * It is shown as a manual popover, like the menu it belongs to, and
 * follows the item while open.
 */
export function hangBeside(node: HTMLElement, options: { gap?: number } = {}) {
  const item = node.previousElementSibling as HTMLElement;
  const menu = node.parentElement!;
  const gap = options.gap ?? 2;
  const edge = 4;
  node.popover = "manual";
  node.showPopover?.();

  let placed = "";
  const place = () => {
    const at = item.getBoundingClientRect();
    const box = menu.getBoundingClientRect();
    const width = node.offsetWidth;
    const height = node.offsetHeight;
    const style = getComputedStyle(node);
    const lead = (parseFloat(style.paddingTop) || 0) + (parseFloat(style.borderTopWidth) || 0);
    const tail = (parseFloat(style.paddingBottom) || 0) + (parseFloat(style.borderBottomWidth) || 0);
    const right = box.right + gap;
    const left =
      right + width <= window.innerWidth - edge
        ? right
        : Math.max(edge, Math.min(box.left - gap - width, window.innerWidth - width - edge));
    const wanted = node.classList.contains("up") ? at.bottom + tail - height : at.top - lead;
    const top = Math.max(edge, Math.min(wanted, window.innerHeight - height - edge));
    const next = `${left} ${top}`;
    if (next === placed) return;
    placed = next;
    node.style.left = `${left}px`;
    node.style.top = `${top}px`;
  };

  let frame = 0;
  const follow = () => {
    place();
    frame = requestAnimationFrame(follow);
  };
  follow();

  return { destroy: () => cancelAnimationFrame(frame) };
}
