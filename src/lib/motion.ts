/**
 * How panes and rows come and go.
 *
 * The sessions column eases between folded and open, and the changes column
 * eases between its working and reviewing widths, and the agent between them
 * takes and gives back the room as they go. The terminal panel eases up and
 * down the same way, with the panes above it giving up and taking back the
 * height. The terminals keep their size until the motion arrives, so a pty is
 * told its size once rather than on every frame. A row fades where it stands,
 * and the rows below it move only once it has gone.
 *
 * Nothing moves while the system asks for reduced motion: every transition
 * here is instant then, and what it was going to animate is simply the way it
 * ends up.
 */

import { cubicOut } from "svelte/easing";
import type { AnimationConfig } from "svelte/animate";
import type { TransitionConfig } from "svelte/transition";

/** How long a pane takes to fold, open, leave or arrive, in milliseconds. */
export const PANE_MOTION = 180;

/** How long a row takes to fade, and to move into the space another left. */
export const ROW_MOTION = 150;

/** Whether the system asks for as little movement as possible. */
export function reduced(): boolean {
  return (
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

/** A row arriving or going: a fade where it stands. */
export function rowFade(_node: Element): TransitionConfig {
  return {
    duration: reduced() ? 0 : ROW_MOTION,
    easing: cubicOut,
    css: (t) => `opacity: ${t}`,
  };
}

/** How a row moves when a row above it goes: straight up or down, whole. A
    change of the pane's width or of the rows' inset takes hold at once. With
    `held`, that the list holds the same rows in the same order, a row pushed
    down has one above it that grew, and it makes room at once: the new line
    is there already, and would show through it on the way. */
export function rowMove(_node: Element, { from, to }: { from: DOMRect; to: DOMRect }, held = false): AnimationConfig {
  const far = from.top - to.top;
  return {
    duration: reduced() || far === 0 || (held && far < 0) ? 0 : ROW_MOTION,
    easing: cubicOut,
    css: (_t, u) => `transform: translateY(${u * far}px)`,
  };
}
