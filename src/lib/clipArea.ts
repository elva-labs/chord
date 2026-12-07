/** A box in the window's coordinates. */
export interface Area {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/**
 * The part of the window an element can be seen in: the window, cut by
 * each ancestor that clips it. An ancestor clips the element when its
 * overflow is not visible and the element's containing block is inside it,
 * so a positioned element escapes the static ancestors between it and its
 * containing block, and a fixed one escapes them all.
 */
export function clipArea(node: Element): Area {
  const area: Area = { left: 0, top: 0, right: window.innerWidth, bottom: window.innerHeight };
  let el: Element = node;
  while (el.parentElement !== null) {
    const position = getComputedStyle(el).position;
    if (position === "fixed") break;
    let holder: Element | null = el.parentElement;
    if (position === "absolute")
      while (holder !== null && holder !== document.documentElement && getComputedStyle(holder).position === "static")
        holder = holder.parentElement;
    if (holder === null) break;
    const style = getComputedStyle(holder);
    const box = holder.getBoundingClientRect();
    if (style.overflowX !== "visible") {
      area.left = Math.max(area.left, box.left);
      area.right = Math.min(area.right, box.right);
    }
    if (style.overflowY !== "visible") {
      area.top = Math.max(area.top, box.top);
      area.bottom = Math.min(area.bottom, box.bottom);
    }
    el = holder;
  }
  return area;
}
