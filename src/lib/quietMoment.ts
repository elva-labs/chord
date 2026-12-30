/**
 * A quiet moment to show something nobody asked for: Chord is in front,
 * and no dialog, menu or request is open.
 */

/** What anybody does that a quiet moment waits out. */
export const ACTIVITY = ["keydown", "keyup", "input", "pointerdown", "pointerup", "pointercancel"] as const;

// In-pane prompts and completion menus need not cover the native browser.
const OPEN = [
  "dialog[open]", '[role="dialog"]', '[role="alertdialog"]', '[aria-modal="true"]',
  '[role="menu"]', '[aria-haspopup][aria-expanded="true"]', ".menu", '.picker [role="listbox"]',
  ".wpop",
];

export const inFront = (): boolean => !document.hidden && document.hasFocus();

/** Whether something open or asked stands in the way. `cards` says which
    request cards count. */
export function interrupted(cards = ".ask-card"): boolean {
  return Array.from(document.querySelectorAll([...OPEN, cards].join(","))).some(
    (el) => el.getClientRects().length && !el.closest("[inert]"),
  );
}
