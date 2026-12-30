/**
 * How large the text of conversations is drawn, as a percent of the look's
 * own size: one choice for all of them, set from the keyboard or in
 * Settings. What is said, what stands beside it and the field a message is
 * written in take it from one variable on the page. A terminal and the
 * editor have sizes of their own.
 *
 * It is kept in the window's storage, as the editor's size is, and not in
 * the settings file: it suits the screen it was chosen on.
 */

import { windowStorage } from "$lib/windowStorage";

const KEY = "chord.textSize";

/** The sizes a step goes through, in percent. */
export const TEXT_SIZES = [90, 100, 110, 125, 150, 175, 200];
const USUAL = 100;

export const textSize = $state({ percent: USUAL });

/** The size in words, as the status bar, Settings and the palette say it. */
export function textSizeWords(): string {
  return `${textSize.percent}\u00a0%`;
}

/** Whether there is a size left to step to. */
export function canStepText(step: 1 | -1): boolean {
  return textSize.percent !== (step === 1 ? TEXT_SIZES[TEXT_SIZES.length - 1] : TEXT_SIZES[0]);
}

/** One size larger or smaller, or back to the usual one. */
export function stepText(step: 1 | -1 | 0) {
  const at = TEXT_SIZES.indexOf(textSize.percent) + step;
  textSize.percent = step === 0 ? USUAL : TEXT_SIZES[Math.min(TEXT_SIZES.length - 1, Math.max(0, at))];
  draw();
  try {
    windowStorage.setItem(KEY, String(textSize.percent));
  } catch {
    // Non-fatal: the size lasts until the window closes.
  }
}

const holders = new Set<() => () => void>();

/** Runs `hold` right before every change of the size, and what it answers
    right after, before anything else is drawn: a thread keeps the reader's
    place so. Answers the way to stop. */
export function aroundTextSize(hold: () => () => void): () => void {
  holders.add(hold);
  return () => void holders.delete(hold);
}

function draw() {
  const root = document.documentElement;
  const after = [...holders].map((hold) => hold());
  if (textSize.percent === USUAL) root.style.removeProperty("--text-scale");
  else root.style.setProperty("--text-scale", String(textSize.percent / 100));
  for (const put of after) put();
}

/** Reads the size as a window last kept it, for the first frame. */
export function loadTextSize() {
  let kept = USUAL;
  try {
    kept = Number(windowStorage.getItem(KEY));
  } catch {
    // The usual size stands.
  }
  textSize.percent = TEXT_SIZES.includes(kept) ? kept : USUAL;
  draw();
}

// Another window of the app draws its conversations at the size chosen here.
if (typeof window !== "undefined")
  window.addEventListener("storage", (event) => {
    if (event.key === KEY || event.key === null) loadTextSize();
  });
