/**
 * Mermaid diagrams the agent presents, rendered to SVG: a `.mmd` file on
 * its own, or a fenced block in a Markdown document.
 *
 * Mermaid lays a diagram out in a frame of its own, never in the window.
 * The frame is sandboxed with scripts allowed and nothing else, and its
 * document carries a policy that loads nothing from anywhere: no network,
 * no files, images and fonts only from `data:` addresses. Mermaid's code
 * reaches it as text in a message, which the frame runs as a script of its
 * own, so the policy allows scripts the frame's document makes and nothing
 * fetched. Whatever a diagram names, an image shape, an image in a label, a
 * style's `url()`, an `@import`, is asked for there and goes nowhere.
 *
 * The SVG the frame hands back is parsed in the window without being drawn,
 * cleared of everything that could load from outside the document, and only
 * then put in the window. The library is large and sent to the frame on the
 * first diagram only.
 */

import type { MermaidConfig } from "mermaid";
import { resolvedTheme } from "$lib/theme.svelte";

/** What the frame's document may load: nothing but `data:` images and
    fonts, the styles and scripts it makes itself. */
export const FRAME_POLICY = [
  "default-src 'none'",
  "script-src 'unsafe-inline'",
  "style-src 'unsafe-inline'",
  "img-src data:",
  "font-src data:",
  "form-action 'none'",
  "base-uri 'none'",
].join("; ");

/** Runs in the frame. Takes Mermaid's code from the window and runs it,
    then draws each diagram asked for, one at a time, in the fonts the
    window gives, and posts back its SVG or why it could not be drawn. An
    image that cannot load decodes as an empty one, so a diagram that names
    one is drawn without it rather than not at all. */
const BOOT = String.raw`(function(){
var queue=Promise.resolve(),decode=HTMLImageElement.prototype.decode;
HTMLImageElement.prototype.decode=function(){return decode.call(this).catch(function(){})};
function say(m){parent.postMessage(m,"*")}
function draw(d){document.getElementById("faces").textContent=d.faces;document.body.style.fontFamily=d.font;
var loads=[];document.fonts.forEach(function(f){loads.push(f.load().catch(function(){}))});
return Promise.all(loads).then(function(){mermaid.initialize(d.config);return mermaid.render(d.id,d.code)}).then(
function(r){say({drawn:d.draw,svg:r.svg})},function(x){say({drawn:d.draw,error:String(x&&x.message||x)})})}
addEventListener("message",function(e){if(e.source!==parent)return;var d=e.data;if(!d||typeof d!=="object")return;
if(typeof d.library==="string"){var s=document.createElement("script");s.textContent=d.library;document.head.appendChild(s);say({library:typeof mermaid!=="undefined"});return}
if(typeof d.draw==="number"&&typeof mermaid!=="undefined")queue=queue.then(function(){return draw(d)})});
say({ready:true});
})()`;

function frameDocument(): string {
  return (
    `<!doctype html><html><head>` +
    `<meta http-equiv="Content-Security-Policy" content="${FRAME_POLICY}">` +
    `<meta http-equiv="x-dns-prefetch-control" content="off">` +
    `<style id="faces"></style>` +
    `<script>${BOOT}</script>` +
    `</head><body></body></html>`
  );
}

type Drawn = { svg: string } | { error: string };

let frame: Promise<Window> | null = null;
const waiting = new Map<number, (drawn: Drawn) => void>();
let count = 0;

/** The frame diagrams are drawn in, once Mermaid runs there. Made on the
    first diagram and kept for the window's life, out of sight. */
function diagramFrame(): Promise<Window> {
  if (frame !== null) return frame;
  frame = new Promise((resolve, reject) => {
    const element = document.createElement("iframe");
    element.sandbox.add("allow-scripts");
    element.setAttribute("aria-hidden", "true");
    element.tabIndex = -1;
    element.title = "Diagrams";
    element.dataset.testid = "diagram-frame";
    // Laid out, for Mermaid measures its labels, but never seen.
    element.style.cssText =
      "position:fixed;left:-10000px;top:0;width:1200px;height:800px;border:0;visibility:hidden;pointer-events:none";
    element.srcdoc = frameDocument();
    window.addEventListener("message", (e: MessageEvent) => {
      const inside = element.contentWindow;
      if (inside === null || e.source !== inside) return;
      const data = e.data as Record<string, unknown> | null;
      if (data === null || typeof data !== "object") return;
      if (data.ready === true) {
        import("mermaid/dist/mermaid.min.js?raw").then(
          (library) => inside.postMessage({ library: library.default }, "*"),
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
    });
    document.body.append(element);
  });
  return frame;
}

/** What Mermaid is set up with for each diagram. A diagram's own
    directives and front matter cannot change what is on `secure`. */
function config(): MermaidConfig {
  return {
    startOnLoad: false,
    // Labels are text: the diagram is the agent's.
    securityLevel: "strict",
    theme: resolvedTheme() === "dark" ? "dark" : "neutral",
    fontFamily: "inherit",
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
    addresses, for the frame to measure labels in what the window draws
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
      if (url.origin !== location.origin) return "";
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

/** The diagram as SVG for the window, or the reason it could not be
    drawn. */
export async function renderDiagram(
  code: string,
): Promise<{ svg: SVGSVGElement } | { error: string }> {
  try {
    const inside = await diagramFrame();
    const font = getComputedStyle(document.body).fontFamily;
    const draw = ++count;
    const drawn = await new Promise<Drawn>((answer) => {
      waiting.set(draw, answer);
      void facesFor(font).then((rules) =>
        inside.postMessage(
          { draw, id: `workbench-diagram-${draw}`, code, config: config(), font, faces: rules },
          "*",
        ),
      );
    });
    if ("error" in drawn) return drawn;
    const svg = cleanDiagram(drawn.svg);
    return svg === null ? { error: "The diagram could not be drawn" } : { svg };
  } catch (error) {
    return { error: String(error instanceof Error ? error.message : error) };
  }
}

/** Elements that load what they name, or could change what another names,
    or that a diagram has no use for. Lower case. */
const DROPPED = new Set([
  "image",
  "use",
  "feimage",
  "script",
  "animate",
  "animatemotion",
  "animatetransform",
  "set",
  "discard",
  "cursor",
  "font-face-uri",
  "color-profile",
  "img",
  "picture",
  "source",
  "video",
  "audio",
  "track",
  "iframe",
  "frame",
  "frameset",
  "object",
  "embed",
  "applet",
  "portal",
  "link",
  "meta",
  "base",
  "input",
  "form",
]);

/** Attributes whose element loads what they name. */
const LOADING = new Set(["src", "srcset", "background", "poster", "lowsrc", "dynsrc", "imagesrcset"]);

/** Attributes that send or open somewhere: dropped wherever they are. */
const SENDING = new Set([
  "action",
  "formaction",
  "ping",
  "target",
  "download",
  "codebase",
  "archive",
  "longdesc",
  "manifest",
]);

/** Whether CSS could load something from outside the document: a `url()`
    that is not a `#` reference, an `@import`, an image set, or `src()`. A
    backslash counts too, since an escape can spell any of them. */
export function cssLoads(css: string): boolean {
  return /\\|@import|image-set|\bsrc\s*\(|url\s*\((?!\s*["']?\s*#)/i.test(css);
}

/** The SVG Mermaid drew, parsed without being drawn, cleared of all that
    could load from outside the document, and taken into the window. Null
    when it is not an SVG.

    Dropped whole: elements that load or could make another load (see
    `DROPPED`), any with an attribute that loads (see `LOADING`), and a
    `style` element whose CSS could load. Dropped from an element: event
    handlers, attributes that send or open (see `SENDING`), an `href` that
    is not a `#` reference or a `data:` address, and any attribute whose
    value could load as CSS. A link keeps an `http:` or `https:` address,
    as a plain `href`, which the viewer opens outside the app. */
export function cleanDiagram(svg: string): SVGSVGElement | null {
  const parsed = new DOMParser().parseFromString(`<!doctype html><body>${svg}`, "text/html");
  const root = parsed.body.firstElementChild;
  if (root === null || root.namespaceURI !== "http://www.w3.org/2000/svg" || root.localName !== "svg")
    return null;
  for (const element of [root, ...root.querySelectorAll("*")]) {
    if (element !== root && !root.contains(element)) continue;
    const name = element.localName.toLowerCase();
    if (
      DROPPED.has(name) ||
      [...element.attributes].some((one) => LOADING.has(one.localName.toLowerCase())) ||
      (name === "style" && cssLoads(element.textContent ?? ""))
    ) {
      element.remove();
      continue;
    }
    for (const attribute of [...element.attributes]) {
      const local = attribute.localName.toLowerCase();
      const value = attribute.value.trim();
      if (local === "href" && name === "a") {
        element.removeAttributeNode(attribute);
        if (/^https?:\/\//i.test(value) && !cssLoads(value)) element.setAttribute("href", value);
        continue;
      }
      if (
        local.startsWith("on") ||
        SENDING.has(local) ||
        (local === "href" && !value.startsWith("#") && !/^data:/i.test(value)) ||
        cssLoads(attribute.value)
      )
        element.removeAttributeNode(attribute);
    }
  }
  return document.importNode(root, true) as SVGSVGElement;
}

/** A Svelte action: every fenced mermaid block in a rendered document is
    replaced by its diagram, as it is drawn. Given the document's HTML, so
    it runs again when that changes. */
export function fences(node: HTMLElement, _html: string) {
  const draw = () => {
    for (const code of node.querySelectorAll("pre > code.language-mermaid")) {
      const pre = code.parentElement;
      if (pre === null || pre.dataset.drawn === "1") continue;
      pre.dataset.drawn = "1";
      void renderDiagram(code.textContent ?? "").then((result) => {
        if (!pre.isConnected) return;
        if ("error" in result) {
          pre.title = result.error;
          return;
        }
        const figure = document.createElement("figure");
        figure.className = "diagram";
        figure.dataset.testid = "document-diagram";
        figure.append(result.svg);
        pre.replaceWith(figure);
      });
    }
  };
  draw();
  return { update: draw };
}
