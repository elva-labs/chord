/**
 * Mermaid diagrams the agent presents, drawn as pictures: a `.mmd` file on
 * its own, or a fenced block in a Markdown document.
 *
 * Mermaid lays a diagram out in a frame of its own, never in the window,
 * one frame for each document drawn, removed once its diagrams are done.
 * The frame loads its document from an address the app serves it at, so
 * it takes no policy from the window. It is sandboxed with scripts allowed
 * and nothing else, and its document carries a policy that loads nothing:
 * no network, no files, images and fonts only from `data:` addresses.
 * Scripts run there only when they carry the frame's nonce, a fresh random
 * value each time: the frame's own, and Mermaid's code, which reaches it
 * as text in a message and is run as a script the frame makes. An image shape, an image in a
 * label, a style's `url()` or an `@import` a diagram names is asked for
 * there and goes nowhere.
 *
 * That policy does not cover the frame navigating itself. The window's
 * does: its `frame-src` lets a frame load only what the app serves, where
 * an address names a document by a random token and a page's file comes
 * with a policy that runs and loads nothing. A diagram's text also never becomes markup
 * or script there: Mermaid's strict mode makes labels text, and only
 * scripts with the nonce run.
 *
 * The SVG the frame hands back is shown in the window as an image from a
 * `data:` address, with the window's fonts carried inside it. A picture
 * runs no script, loads nothing it names, takes no clicks and cannot
 * style the page. The library is large: its text is read once and handed
 * to each frame.
 */

import type { MermaidConfig } from "mermaid";
import { serveFrame } from "$lib/pageFrame";
import { resolvedTheme } from "$lib/theme.svelte";

/** What a frame's document may load: nothing but `data:` images and
    fonts and the styles it makes itself, and run only the scripts that
    carry `nonce`. */
export function framePolicy(nonce: string): string {
  return [
    "default-src 'none'",
    `script-src 'nonce-${nonce}'`,
    "style-src 'unsafe-inline'",
    "img-src data:",
    "font-src data:",
    "form-action 'none'",
    "base-uri 'none'",
    "webrtc 'block'",
  ].join("; ");
}

/** Runs in the frame. Takes Mermaid's code from the window and runs it
    under its own nonce, then draws each diagram asked for, one at a time,
    in the fonts the window gives, and posts back its SVG or why it could
    not be drawn. An image that cannot load decodes as an empty one, so a
    diagram that names one is drawn without it rather than not at all. */
const BOOT = String.raw`(function(){
var nonce=document.currentScript.nonce,queue=Promise.resolve(),decode=HTMLImageElement.prototype.decode;
HTMLImageElement.prototype.decode=function(){return decode.call(this).catch(function(){})};
function say(m){parent.postMessage(m,"*")}
function draw(d){document.getElementById("faces").textContent=d.faces;document.body.style.fontFamily=d.font;
var loads=[];document.fonts.forEach(function(f){loads.push(f.load().catch(function(){}))});
return Promise.all(loads).then(function(){mermaid.initialize(d.config);return mermaid.render(d.id,d.code)}).then(
function(r){say({drawn:d.draw,svg:r.svg})},function(x){say({drawn:d.draw,error:String(x&&x.message||x)})})}
addEventListener("message",function(e){if(e.source!==parent)return;var d=e.data;if(!d||typeof d!=="object")return;
if(typeof d.library==="string"){var s=document.createElement("script");s.nonce=nonce;s.textContent=d.library;document.head.appendChild(s);say({library:typeof mermaid!=="undefined"});return}
if(typeof d.draw==="number"&&typeof mermaid!=="undefined")queue=queue.then(function(){return draw(d)})});
say({ready:true});
})()`;

function frameDocument(nonce: string): string {
  return (
    `<!doctype html><html><head>` +
    `<meta http-equiv="Content-Security-Policy" content="${framePolicy(nonce)}">` +
    `<meta http-equiv="x-dns-prefetch-control" content="off">` +
    `<style id="faces"></style>` +
    `<script nonce="${nonce}">${BOOT}</script>` +
    `</head><body></body></html>`
  );
}

/** A fresh nonce: 16 random bytes, in base64. */
function freshNonce(): string {
  return btoa(String.fromCharCode(...crypto.getRandomValues(new Uint8Array(16))));
}

type Drawn = { svg: string } | { error: string };

/** A diagram as the window shows it: a picture and what it is called, or
    why it could not be drawn. */
export type Diagram = { src: string; alt: string } | { error: string };

/** Mermaid's code as text, read once. */
let library: Promise<string> | null = null;

function libraryText(): Promise<string> {
  library ??= import("mermaid/dist/mermaid.min.js?raw").then((module) => module.default);
  return library;
}

/** Draws diagrams in a frame of its own, made on the first one, until
    `close` removes it. The frame answers only what was asked of it. */
export function diagrams() {
  let made: {
    element: HTMLIFrameElement;
    ready: Promise<Window>;
    listen: (e: MessageEvent) => void;
    forget: () => void;
  } | null = null;
  const waiting = new Map<number, (drawn: Drawn) => void>();
  let count = 0;

  function frame(): Promise<Window> {
    if (made !== null) return made.ready;
    const element = document.createElement("iframe");
    let listen: (e: MessageEvent) => void = () => {};
    let fail: () => void = () => {};
    const ready = new Promise<Window>((resolve, reject) => {
      fail = () => reject(new Error("Diagrams could not be drawn"));
      listen = (e: MessageEvent) => {
        const inside = element.contentWindow;
        if (inside === null || e.source !== inside) return;
        const data = e.data as Record<string, unknown> | null;
        if (data === null || typeof data !== "object") return;
        if (data.ready === true) {
          libraryText().then(
            (text) => inside.postMessage({ library: text }, "*"),
            (error: unknown) => reject(error instanceof Error ? error : new Error(String(error))),
          );
        } else if (typeof data.library === "boolean") {
          if (data.library) resolve(inside);
          else reject(new Error("Mermaid could not be started"));
        } else if (typeof data.drawn === "number") {
          const answer = waiting.get(data.drawn);
          waiting.delete(data.drawn);
          answer?.(typeof data.svg === "string" ? { svg: data.svg } : { error: String(data.error) });
        }
      };
    });
    element.sandbox.add("allow-scripts");
    element.setAttribute("aria-hidden", "true");
    element.tabIndex = -1;
    element.title = "Diagrams";
    element.dataset.testid = "diagram-frame";
    // Laid out, for Mermaid measures its labels, but never seen.
    element.style.cssText =
      "position:fixed;left:-10000px;top:0;width:1200px;height:800px;border:0;visibility:hidden;pointer-events:none";
    const forget = serveFrame(
      frameDocument(freshNonce()),
      (address) => (element.src = address),
      () => {
        // The next diagram asks for a frame afresh.
        close();
        fail();
      },
    );
    window.addEventListener("message", listen);
    document.body.append(element);
    made = { element, ready, listen, forget };
    return ready;
  }

  /** The diagram as a picture, or the reason it could not be drawn. */
  async function draw(code: string): Promise<Diagram> {
    try {
      const inside = await frame();
      const font = getComputedStyle(document.body).fontFamily;
      const rules = await facesFor(font);
      const id = ++count;
      const drawn = await new Promise<Drawn>((answer) => {
        waiting.set(id, answer);
        inside.postMessage(
          {
            draw: id,
            id: `diagram-${id}`,
            code,
            config: config(font),
            font,
            faces: rules,
          },
          "*",
        );
      });
      if ("error" in drawn) return drawn;
      const src = asImage(drawn.svg, rules);
      return src === null ? { error: "The diagram could not be drawn" } : { src, alt: altFor(code) };
    } catch (error) {
      return { error: String(error instanceof Error ? error.message : error) };
    }
  }

  /** Removes the frame. A diagram still being drawn is not answered. */
  function close() {
    if (made === null) return;
    window.removeEventListener("message", made.listen);
    made.forget();
    made.element.remove();
    made = null;
    waiting.clear();
  }

  return { draw, close };
}

/** One diagram drawn in a frame of its own. */
export async function renderDiagram(code: string): Promise<Diagram> {
  const drawer = diagrams();
  try {
    return await drawer.draw(code);
  } finally {
    drawer.close();
  }
}

/** What Mermaid is set up with for each diagram. A diagram's own
    directives and front matter cannot change what is on `secure`. */
function config(font: string): MermaidConfig {
  return {
    startOnLoad: false,
    // Labels are text: the diagram is the agent's.
    securityLevel: "strict",
    theme: resolvedTheme() === "dark" ? "dark" : "neutral",
    // Named, for a picture inherits no font from the page.
    fontFamily: font,
    layout: "dagre",
    look: "classic",
    secure: [
      "secure",
      "securityLevel",
      "startOnLoad",
      "maxTextSize",
      "suppressErrorRendering",
      "maxEdges",
      "fontFamily",
      "themeCSS",
      "themeVariables",
      "htmlLabels",
    ],
  };
}

/** The window's text faces, as `@font-face` rules whose fonts are `data:`
    addresses, for the frame to measure labels in and the picture to draw
    them in. Read from the window's own stylesheets and its own files, by
    the families the text is set in. */
const faces = new Map<string, Promise<string>>();

function facesFor(font: string): Promise<string> {
  const known = faces.get(font);
  if (known !== undefined) return known;
  const families = new Set(font.split(",").map((one) => one.trim().replace(/^["']|["']$/g, "")));
  const rules: CSSFontFaceRule[] = [];
  for (const sheet of document.styleSheets) {
    let list: CSSRuleList;
    try {
      list = sheet.cssRules;
    } catch {
      continue;
    }
    for (const rule of list) {
      if (!(rule instanceof CSSFontFaceRule)) continue;
      const family = rule.style.getPropertyValue("font-family").trim().replace(/^["']|["']$/g, "");
      if (families.has(family)) rules.push(rule);
    }
  }
  const made = Promise.all(
    rules.map(async (rule) => {
      const from = /url\(\s*["']?([^"')]+)["']?\s*\)/.exec(rule.style.getPropertyValue("src"))?.[1];
      if (from === undefined) return "";
      const url = new URL(from, rule.parentStyleSheet?.href ?? location.href);
      // By scheme and host: `URL.origin` is "null" for the app's own
      // scheme in a packaged build.
      if (url.protocol !== location.protocol || url.host !== location.host) return "";
      try {
        const blob = await (await fetch(url)).blob();
        const data = await new Promise<string>((done, fail) => {
          const reader = new FileReader();
          reader.onload = () => done(String(reader.result));
          reader.onerror = () => fail(reader.error);
          reader.readAsDataURL(blob);
        });
        const style = rule.style;
        return (
          `@font-face{font-family:${style.getPropertyValue("font-family")};` +
          `font-style:${style.getPropertyValue("font-style") || "normal"};` +
          `font-weight:${style.getPropertyValue("font-weight") || "400"};` +
          (style.getPropertyValue("unicode-range")
            ? `unicode-range:${style.getPropertyValue("unicode-range")};`
            : "") +
          `src:url("${data}")}`
        );
      } catch {
        return "";
      }
    }),
  ).then((all) => all.join("\n"));
  faces.set(font, made);
  return made;
}

/** Largest SVG the frame may hand back, in characters. */
export const MOST = 8_000_000;

/** The SVG Mermaid drew as a picture: a `data:` address of the SVG with
    the window's faces in a style of its own, at the size it was laid out
    at. Null when it is not an SVG or is larger than `MOST`. */
export function asImage(svg: string, faces: string): string | null {
  if (svg.length > MOST) return null;
  const parsed = new DOMParser().parseFromString(`<!doctype html><body>${svg}`, "text/html");
  const root = parsed.body.firstElementChild;
  if (root === null || root.namespaceURI !== "http://www.w3.org/2000/svg" || root.localName !== "svg")
    return null;
  // Mermaid sizes the SVG to its box; a picture needs its own size.
  const box = (root.getAttribute("viewBox") ?? "")
    .trim()
    .split(/[\s,]+/)
    .map(Number);
  if (box.length === 4 && box.every(Number.isFinite) && box[2] > 0 && box[3] > 0) {
    root.setAttribute("width", String(box[2]));
    root.setAttribute("height", String(box[3]));
    (root as SVGSVGElement).style.removeProperty("max-width");
  }
  // An HTML label's `xmlns` is a plain attribute once parsed as HTML; the
  // serialiser writes each element's namespace itself.
  for (const element of root.querySelectorAll("[xmlns]"))
    if (element.getAttributeNodeNS(null, "xmlns") !== null) element.removeAttributeNS(null, "xmlns");
  if (faces !== "") {
    const style = parsed.createElementNS("http://www.w3.org/2000/svg", "style");
    style.textContent = faces;
    root.prepend(style);
  }
  const xml = new XMLSerializer().serializeToString(root);
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(xml)}`;
}

/** What a diagram is called for a screen reader: its title, or its first
    line that is not front matter or a comment, or "Diagram". */
export function altFor(code: string): string {
  const lines = code.split(/\r?\n/).map((line) => line.trim());
  let first = 0;
  if (lines[0] === "---") {
    const end = lines.indexOf("---", 1);
    const title = lines
      .slice(1, end === -1 ? lines.length : end)
      .map((line) => /^title:\s*(.+)$/.exec(line)?.[1])
      .find((one) => one !== undefined);
    if (title !== undefined) return title.replace(/^["']|["']$/g, "");
    first = end === -1 ? lines.length : end + 1;
  }
  const line = lines.slice(first).find((one) => one !== "" && !one.startsWith("%%"));
  return line === undefined ? "Diagram" : line.slice(0, 200);
}

/** A Svelte action: every fenced mermaid block in a rendered document is
    replaced by its diagram, as it is drawn, in one frame for the document
    that is removed once they are. Given the document's HTML, so it runs
    again when that changes. */
export function fences(node: HTMLElement, _html: string) {
  const open = new Set<() => void>();
  const draw = () => {
    const blocks = [...node.querySelectorAll<HTMLElement>("pre > code.language-mermaid")].filter(
      (code) => code.parentElement !== null && code.parentElement.dataset.drawn !== "1",
    );
    if (blocks.length === 0) return;
    const drawer = diagrams();
    open.add(drawer.close);
    const done = blocks.map(async (code) => {
      const pre = code.parentElement!;
      pre.dataset.drawn = "1";
      const result = await drawer.draw(code.textContent ?? "");
      if (!pre.isConnected) return;
      if ("error" in result) {
        pre.title = result.error;
        return;
      }
      const figure = document.createElement("figure");
      figure.className = "diagram";
      figure.dataset.testid = "document-diagram";
      const image = document.createElement("img");
      image.src = result.src;
      image.alt = result.alt;
      figure.append(image);
      pre.replaceWith(figure);
    });
    void Promise.allSettled(done).then(() => {
      drawer.close();
      open.delete(drawer.close);
    });
  };
  draw();
  return {
    update: draw,
    destroy: () => {
      for (const close of open) close();
    },
  };
}
