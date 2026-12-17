/**
 * How tall the frame of a presented page is.
 *
 * A page reports its height with the height of the frame it was measured
 * in, again each time either changes. A page whose height is its own gets
 * a frame that fits it. One laid out by the viewport, with a stage of
 * `100vh` say, is taller in a taller frame, so no frame fits it: it gets
 * the height of the pane and scrolls inside.
 *
 * The two are told apart by measuring the page at two frame heights. When
 * the page changes with a resize of the frame, the resize is undone once:
 * a page laid out by the viewport undoes its change too, and one that
 * changed for its own reasons just then, a picture loaded say, does not.
 */

/** The page's height, and the height of the frame it was measured in. */
export interface Report {
  height: number;
  frame: number;
}

export interface Fit {
  /** The frame's height, its border included; null for the pane's. */
  height: number | null;
  /** Whether the page is laid out by the viewport. Holds for as long as
      the page is drawn, so the frame never goes between the two. */
  follows: boolean;
  /** The last report the page was fitted to. */
  last: Report | null;
  /** The report that came with a resize and differs from `last`, while
      that resize is being undone. */
  doubted: Report | null;
}

const LEAST = 120;
const MOST = 2400;
/** The frame's border, above and below. */
const BORDER = 2;

/** A frame no shorter than can be read and no taller than is sensible. */
export function bounded(height: number): number {
  return Math.max(LEAST, Math.min(MOST, Math.ceil(height)));
}

/** The fit of a page about to be drawn, in a frame `height` tall. */
export function unfitted(height: number | null): Fit {
  return { height, follows: false, last: null, doubted: null };
}

/** The way from one height to another, rounding aside. A whole pixel
    counts, since a frame that grows by one at a time grows to the bound. */
function way(from: number, to: number): number {
  return Math.abs(to - from) <= 0.5 ? 0 : Math.sign(to - from);
}

/** The fit once the page has reported. */
export function fitted(fit: Fit, report: Report): Fit {
  // A frame that is not laid out has no height to measure a page in.
  if (fit.follows || report.frame <= 0) return fit;
  const { last, doubted } = fit;
  if (last !== null && doubted !== null) {
    // Until the frame is on its way back, the page is only measured anew.
    const back = Math.sign(report.frame - doubted.frame) === Math.sign(last.frame - doubted.frame);
    if (!back) return { ...fit, doubted: report };
    const changed = way(last.height, doubted.height);
    if (changed !== 0 && way(doubted.height, report.height) === -changed)
      return { height: null, follows: true, last: null, doubted: null };
  } else if (last !== null) {
    const resized = Math.sign(report.frame - last.frame);
    const changed = way(last.height, report.height);
    // A page shorter in a taller frame may only have lost its scrollbar
    // and rewrapped, and then the frame fits it.
    if (resized !== 0 && changed !== 0 && !(resized > 0 && changed < 0))
      return { ...fit, height: last.frame + BORDER, doubted: report };
  }
  return {
    height: bounded(report.height + BORDER),
    follows: false,
    last: report,
    doubted: null,
  };
}

/** The part of `pane` a frame in it can fill: its height, less what stays
    at its top as it scrolls. */
export function visibleHeight(pane: HTMLElement): number {
  let height = pane.clientHeight;
  for (const child of pane.children)
    if (getComputedStyle(child).position === "sticky") height -= child.getBoundingClientRect().height;
  return bounded(Math.floor(height));
}

/** The pane `element` scrolls in. */
export function paneOf(element: HTMLElement): HTMLElement {
  let at = element.parentElement;
  while (at !== null && !/auto|scroll/.test(getComputedStyle(at).overflowY)) at = at.parentElement;
  return at ?? document.documentElement;
}
