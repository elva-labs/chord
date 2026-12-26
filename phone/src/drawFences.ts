import { tick } from "svelte";

/** Wait for the new Markdown blocks. Failed diagrams keep their source. */
export function drawFences(node: HTMLElement, dark: boolean, ready?: (image: HTMLImageElement) => void) {
  let active = true;
  let stop: (() => void) | undefined;
  void tick().then(async () => {
    if (!active || !node.querySelector("code.language-mermaid")) return;
    const library = await import("./diagrams").catch(() => null);
    if (active) stop = library?.diagrams(node, dark, ready);
  });
  return () => { active = false; stop?.(); };
}
