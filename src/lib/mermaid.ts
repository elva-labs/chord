/**
 * Mermaid diagrams the agent presents, rendered to SVG: a `.mmd` file on
 * its own, or a fenced block in a Markdown document. The library is large
 * and loaded on the first diagram only.
 */

import { resolvedTheme } from "$lib/theme.svelte";

type Mermaid = typeof import("mermaid").default;

let library: Promise<Mermaid> | null = null;
let count = 0;

function mermaid(): Promise<Mermaid> {
  if (library === null) {
    library = import("mermaid").then((module) => {
      const api = module.default;
      api.initialize({
        startOnLoad: false,
        // Labels are text: the diagram is the agent's, the window is the app's.
        securityLevel: "strict",
        theme: resolvedTheme() === "dark" ? "dark" : "neutral",
        fontFamily: "inherit",
        layout: "dagre",
        look: "classic",
      });
      return api;
    });
  }
  return library;
}

/** The diagram as SVG, or the reason it could not be drawn. */
export async function renderDiagram(
  code: string,
): Promise<{ svg: string } | { error: string }> {
  try {
    const api = await mermaid();
    const { svg } = await api.render(`workbench-diagram-${++count}`, code);
    return { svg };
  } catch (error) {
    return { error: String(error instanceof Error ? error.message : error) };
  }
}

/** Whether a diagram's source names an address on the web anywhere, read
    as the browser and Mermaid could come to read it: with tabs and line
    breaks taken out, as a browser takes them out of an address, and with
    Mermaid's `#…;` codes, HTML's character references and CSS escapes
    decoded, a few times over. Mermaid draws an image shape, an image in
    an HTML label and a style's `url()` while it lays the diagram out, in
    the window itself, so a diagram that names the web anywhere is held
    back whole until the user asks for it. An address is `http:` or
    `https:`, with or without slashes, or begins with two slashes or
    backslashes, which the page's own scheme would complete. */
export function namesWeb(code: string): boolean {
  const WEB = /https?:|[\\/][\\/]/i;
  const decoder = document.createElement("textarea");
  let text = code.replace(/[\t\n\r]/g, "");
  for (let pass = 0; pass < 4; pass++) {
    if (WEB.test(text)) return true;
    const before = text;
    // A textarea reads its markup as text with references, never as tags,
    // and one that is not in the page loads nothing.
    decoder.innerHTML = text
      .replace(/</g, "&lt;")
      .replace(/(?<!&)#(\d+);/g, "&#$1;")
      .replace(/(?<!&)#([a-z]\w*);/gi, "&$1;");
    text = decoder.value
      .replace(/\\([0-9a-f]{1,6})[ \t\n\r\f]?/gi, (_, hex: string) => {
        const point = parseInt(hex, 16);
        return point > 0 && point <= 0x10ffff ? String.fromCodePoint(point) : "";
      })
      .replace(/\\([^0-9a-f])/gi, "$1")
      .replace(/[\t\n\r]/g, "");
    if (text === before) break;
  }
  return WEB.test(text);
}

/** What a document's diagrams may draw: the sources of those that name
    the web the user asked to draw, and what to call when they ask for
    one. */
export interface Fences {
  html: string;
  allowed: ReadonlySet<string>;
  allow: (source: string) => void;
}

/** A Svelte action: every fenced mermaid block in a rendered document is
    replaced by its diagram, as it is drawn. One whose source names the
    web (see `namesWeb`) stays as its source, with a note under it and a
    button that draws it, until `allowed` holds its source. */
export function fences(node: HTMLElement, given: Fences) {
  let options = given;
  const draw = () => {
    for (const code of node.querySelectorAll("pre > code.language-mermaid")) {
      const pre = code.parentElement;
      if (pre === null || pre.dataset.drawn === "1") continue;
      const source = code.textContent ?? "";
      if (namesWeb(source) && !options.allowed.has(source)) {
        if (pre.dataset.drawn !== "held") {
          pre.dataset.drawn = "held";
          pre.after(heldDiagram(() => options.allow(source)));
        }
        continue;
      }
      if (pre.dataset.drawn === "held") pre.nextElementSibling?.remove();
      pre.dataset.drawn = "1";
      void renderDiagram(source).then((result) => {
        if (!pre.isConnected) return;
        if ("error" in result) {
          pre.title = result.error;
          return;
        }
        const figure = document.createElement("figure");
        figure.className = "diagram";
        figure.innerHTML = result.svg;
        pre.replaceWith(figure);
      });
    }
  };
  draw();
  return {
    update: (next: Fences) => {
      options = next;
      draw();
    },
  };
}

/** The note under a diagram held back, in the look of a held image's, and
    its button, which calls `draw`. */
export function heldDiagram(draw: () => void): HTMLElement {
  const box = document.createElement("div");
  box.className = "held held-diagram";
  box.setAttribute("role", "group");
  box.setAttribute("aria-label", "Diagram not drawn");
  box.dataset.testid = "held-diagram";
  const head = document.createElement("span");
  head.className = "held-head";
  head.textContent = "Not drawn";
  const what = document.createElement("span");
  what.className = "held-what";
  what.textContent = "The diagram above names an address on the web, which drawing it could load";
  const button = document.createElement("button");
  button.type = "button";
  button.className = "held-load";
  button.textContent = "Draw";
  button.setAttribute("aria-label", "Draw the diagram");
  button.dataset.testid = "held-draw";
  button.addEventListener("click", (e) => {
    e.preventDefault();
    e.stopPropagation();
    draw();
  });
  box.append(head, what, button);
  return box;
}
