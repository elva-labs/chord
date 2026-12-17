/**
 * How tall the frame of a page is, one the agent presented or a plugin's.
 *
 * The frame is as tall as the page says it is, and never taller than the
 * pane can show at once, so its end is always in reach; a taller page
 * scrolls inside. The bound also holds a page laid out by the viewport, a
 * stage of `100vh` or a canvas a script sizes to its window: such a page is
 * taller in a taller frame, and stops at the bound.
 */

/** No frame is shorter than this, whatever the page or the pane. */
const LEAST = 120;
/** A presented page's frame has a border, a pixel above and one below. */
const BORDER = 2;

/** The frame's height for a page `reported` tall in a pane that shows
    `room`. A page that has not reported yet is given all of it, so one laid
    out by the viewport starts where it ends. */
export function frameHeight(reported: number | null, room: number): number {
  const wanted = reported === null ? room : Math.ceil(reported) + BORDER;
  return Math.max(LEAST, Math.min(wanted, room));
}

/** The pane `element` scrolls in. */
function paneOf(element: HTMLElement): HTMLElement {
  let at = element.parentElement;
  while (at !== null && !/auto|scroll/.test(getComputedStyle(at).overflowY)) at = at.parentElement;
  return at ?? document.documentElement;
}

/** What stays over the top of `pane` as it scrolls. */
function stuckIn(pane: HTMLElement): HTMLElement[] {
  return ([...pane.children] as HTMLElement[]).filter(
    (child) => getComputedStyle(child).position === "sticky",
  );
}

/** The tallest `frame` its pane shows whole: the pane's height less what
    stays over its top, and less the padding around the frame. */
export function roomFor(frame: HTMLElement): number {
  const pane = paneOf(frame);
  let room = pane.clientHeight;
  for (const child of stuckIn(pane)) room -= child.getBoundingClientRect().height;
  for (let at = frame.parentElement; at !== null; at = at.parentElement) {
    const style = getComputedStyle(at);
    room -= (parseFloat(style.paddingTop) || 0) + (parseFloat(style.paddingBottom) || 0);
    if (at === pane) break;
  }
  return Math.floor(room);
}

/** Tells `use` the room for `frame`, now and whenever its pane is resized.
    A pane that is not laid out has none to tell. The function returned
    stops it. */
export function watchRoom(frame: HTMLElement, use: (room: number) => void): () => void {
  const pane = paneOf(frame);
  const measure = () => {
    if (pane.clientHeight > 0) use(roomFor(frame));
  };
  measure();
  const observer = new ResizeObserver(measure);
  for (const element of [pane, ...stuckIn(pane)]) observer.observe(element);
  return () => observer.disconnect();
}

/** For the script put in front of a page: calls the page's `r`, which
    reports its height, whenever the page's root or a block of its body
    changes size. The root alone does not tell, since one that fills its
    window keeps its size while the blocks in it change theirs. */
export const WATCH_BLOCKS =
  "if(window.ResizeObserver&&document.documentElement){var sizes=new ResizeObserver(r);sizes.observe(document.documentElement);" +
  "new MutationObserver(function(all){all.forEach(function(one){if(one.target===document.body)one.addedNodes.forEach(function(n){if(n.nodeType===1)sizes.observe(n)})})}).observe(document,{childList:true,subtree:true})}";
