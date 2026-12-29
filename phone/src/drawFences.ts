import { tick } from "svelte";

/** Wait for the new Markdown blocks. Failed diagrams keep their source.
    `done` says none is left to draw. */
export function drawFences(node: HTMLElement, dark: boolean, ready?: (image: HTMLImageElement) => void, done?: () => void) {
  let active = true;
  let stop: (() => void) | undefined;
  void tick().then(async () => {
    if (!active) return;
    if (!node.querySelector("code.language-mermaid")) return done?.();
    const library = await import("./diagrams").catch(() => null);
    if (!active) return;
    if (library) stop = library.diagrams(node, dark, ready, done);
    else done?.();
  });
  return () => { active = false; stop?.(); };
}
