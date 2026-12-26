/**
 * Markdown and sent messages drawn as HTML: what the agent said in a
 * conversation, a document in the viewer, and a message as it was sent.
 * Drawing needs no window and no core, so any build that shows a
 * conversation draws it the same way.
 */

import { Tokenizer, type TokenizerCallbacks } from "htmlparser2";
import {
  Lexer,
  marked,
  Tokenizer as Lexing,
  Parser,
  type Renderer,
  type TextRenderer,
  type Token,
  type Tokens,
  type TokensList,
} from "marked";
import { runnable } from "$lib/bang";
import type { Entry } from "$lib/conversation.svelte";
import { revealed, shown } from "$lib/unseen";

/** How many bytes of a project's images a document draws in all, an image
    counted every time it is named; past that, every image of the project
    after it shows as its text. */
export const IMAGE_BYTES = 64 * 1024 * 1024;

/** Where a link or an image in a document may point: the web, mail, or a
    place in the document, and for a document's image also a file of its
    project (see `image`). Anything else, a `javascript:` link above all,
    is rendered as its text. An image from the web is drawn only once the
    user allows its address (see `image`). */
const LINK = /^(?:https?:|mailto:|#)/i;
const IMAGE = /^https?:/i;

/** Whether a link's words read as an address: one with its scheme or
    `www.`, or a host under one of the common endings. */
const ADDRESS = /^(?:https?:\/\/|www\.)\S|^[^\s/@:]+\.(?:com|org|net|io|dev|app|ai|co|edu|gov|me|info|xyz)(?:[/:?#]\S*)?$/i;

/** Whether a link's words name an address other than the one it goes to. */
function elsewhere(words: string, href: string): boolean {
  const bare = (address: string) =>
    address
      .trim()
      .replace(/^https?:\/\//i, "")
      .replace(/\/+$/, "")
      .toLowerCase();
  return ADDRESS.test(words.trim()) && bare(words) !== bare(href);
}

/** A link drawn so that where it goes can be read: the window has no
    status bar, so the address stands in the link's title, after the
    title its Markdown gave it, and after the link itself when its words
    name another address. `text` is the link's words as HTML and `words`
    the same as text; `more` is further attributes. */
function anchor(href: string, title: string | null | undefined, text: string, words: string, more = ""): string {
  const named = escapeAttribute(shown(title ? `${title} (${href})` : href));
  const after = elsewhere(words, href) ? `<span class="goes"> (${escapeAttribute(shown(href))})</span>` : "";
  return `<a href="${escapeAttribute(href)}" title="${named}" rel="noopener noreferrer"${more}>${text}</a>${after}`;
}

const renderer = new marked.Renderer();
renderer.link = ({ href, title, tokens }) => {
  const text = renderer.parser.parseInline(tokens);
  if (!LINK.test(href)) return text;
  return anchor(href, title, text, renderer.parser.parseInline(tokens, renderer.parser.textRenderer));
};
renderer.image = ({ href, title, text }) => {
  const src = image(href);
  if (src === null) return escapeText(text);
  if (typeof src === "object") return placeholder([src.held], text);
  const named = title ? ` title="${escapeAttribute(title)}"` : "";
  return `<img src="${escapeAttribute(src)}" alt="${escapeAttribute(text)}"${named}>`;
};

/** The host an address on the web names, as it reads, or the address
    itself when it names none the window can read. */
function hostOf(address: string): string {
  try {
    return new URL(address).host || address;
  } catch {
    return address;
  }
}

/** How many hosts the line over a document names before it counts the
    rest. */
const HOSTS_NAMED = 3;

/** What the line over a document says of the images it holds back: how
    many, and the hosts they are from, those with the most first, each with
    its count when there are several, and past `HOSTS_NAMED` how many more
    hosts there are. */
export function heldFrom(addresses: string[]): string {
  const counts = new Map<string, number>();
  for (const address of addresses) {
    const host = shown(hostOf(address));
    counts.set(host, (counts.get(host) ?? 0) + 1);
  }
  const hosts = [...counts].sort((a, b) => b[1] - a[1]);
  const named = hosts
    .slice(0, HOSTS_NAMED)
    .map(([host, count]) => (hosts.length > 1 ? `${host} (${count})` : host))
    .join(", ");
  const rest = hosts.length - HOSTS_NAMED;
  const more = rest > 0 ? ` and ${rest} more ${rest > 1 ? "hosts" : "host"}` : "";
  const many = addresses.length === 1 ? "1 image" : `${addresses.length} images`;
  return `${many} from the web: ${named}${more}`;
}

/** What a document draws in place of images from the web it holds back:
    that they are not loaded, the hosts they are from, each address in
    full, and a button that loads them. The addresses ride on the element
    for the viewer to read back on the click; a document's own HTML can
    carry neither a button nor a data attribute, so none can pass itself
    off as this. `alt` is the image's own words, as text. */
function placeholder(addresses: string[], alt: string): string {
  for (const address of addresses) if (!heldBack.includes(address)) heldBack.push(address);
  const hosts = [...new Set(addresses.map(hostOf))].map((host) => escapeAttribute(shown(host)));
  const words = shown(alt.trim());
  const what = addresses.length > 1 ? "Images" : words === "" ? "An image" : `The image \u201c${escapeAttribute(words)}\u201d`;
  const from = hosts.map((host) => `<strong>${host}</strong>`).join(", ");
  const label = `Load ${addresses.length > 1 ? "the images" : "the image"} from ${hosts.join(", ")}`;
  const listed = addresses
    .map((address) => `<code class="held-address">${escapeAttribute(shown(address))}</code>`)
    .join("");
  return (
    `<span class="held" role="group" aria-label="${addresses.length > 1 ? "Images" : "Image"} not loaded" data-held="${escapeAttribute(JSON.stringify(addresses))}" data-testid="held-image">` +
    `<span class="held-head">Not loaded</span>` +
    `<span class="held-what">${what} from ${from}</span>` +
    listed +
    `<button type="button" class="held-load" aria-label="${label}" data-testid="held-load">Load</button>` +
    `</span>`
  );
}

/** The renderer for what an agent says in a conversation: the same, except
    that an image is loaded only from the text itself. One from anywhere
    else would be fetched the moment the words arrive, which would tell
    whoever serves it whatever the agent put in its address. */
const said = new marked.Renderer();
said.link = ({ href, title, tokens }) => {
  const text = said.parser.parseInline(tokens);
  return WEB.test(href) ? unnamed(href, title, text) : text;
};
said.image = ({ href, title, text }) => {
  if (/^data:image\//i.test(href)) {
    const named = title ? ` title="${escapeAttribute(title)}"` : "";
    return `<img src="${escapeAttribute(href)}" alt="${escapeAttribute(text)}"${named}>`;
  }
  if (!WEB.test(href)) return escapeText(text);
  return unnamed(href, null, escapeText(text || href));
};

/** A link of a reply before `addressed` says where it goes. */
function unnamed(href: string, title: string | null | undefined, text: string): string {
  return `<a href="${escapeAttribute(href)}" title="${escapeAttribute(title ?? "")}" rel="noopener noreferrer">${text}</a>`;
}

/** Everything a link may read as: its words with every fold inside it as
    it is drawn, and what each shut fold holds, together and a child at a
    time, which shows once it opens. Each is read without and with its
    images' words. Every element is read once, however deep the folds go. */
function readings(link: Element): string[] {
  const out: string[] = [];
  type Words = [string, string];
  const note = (words: Words) => (out.push(...words), words);
  const joined = (parts: Words[]): Words => [parts.map((part) => part[0]).join(""), parts.map((part) => part[1]).join("")];
  const read = (node: Node): Words => {
    if (node instanceof Text) return [node.data, node.data];
    if (!(node instanceof Element)) return ["", ""];
    if (node.tagName === "IMG") return ["", node.getAttribute("alt") ?? ""];
    const children = [...node.childNodes];
    if (node.tagName !== "DETAILS" || node.hasAttribute("open")) return joined(children.map(read));
    const summary = (child: Node) => child instanceof Element && child.tagName === "SUMMARY";
    note(joined(children.filter((child) => !summary(child)).map((child) => note(read(child)))));
    return joined(children.filter(summary).map(read));
  };
  note(read(link));
  return out;
}

/** A block of a reply with where each of its links goes said as `anchor`
    says it, whether Markdown or HTML wrote the link. It is read from the
    elements the block makes, so no markup among a link's words can pass
    one address off as another. */
function addressed(html: string): string {
  if (!html.includes("<a ")) return html;
  const made = document.createElement("template");
  made.innerHTML = html;
  for (const link of made.content.querySelectorAll("a[href]")) {
    const href = link.getAttribute("href")!;
    const title = link.getAttribute("title");
    link.setAttribute("title", shown(title ? `${title} (${href})` : href));
    if (!readings(link).some((words) => elsewhere(words, href))) continue;
    const goes = document.createElement("span");
    goes.className = "goes";
    goes.textContent = ` (${shown(href)})`;
    link.after(goes);
  }
  return made.innerHTML;
}

/** The languages a fenced block names when it holds words rather than
    code: such a block is a drafted message, a comment or a description
    for the reader to copy. A block with no language is one too, unless
    it holds text laid out by its lines (see `drawn`). Any other language
    is code, whose lines are kept as written. */
const PROSE = new Set(["text", "txt", "plain", "plaintext", "markdown", "md", "message", "email", "comment", "prose"]);

/** Whether a block's lines are laid out rather than written as prose: a
    table or tree drawn in text, aligned columns, command output, a stack
    trace, a diff. Such a block keeps its lines and scrolls sideways. */
function drawn(text: string): boolean {
  return text.split("\n").some((line) => {
    const trimmed = line.trim();
    return (
      /[\u2500-\u257f]/.test(line) ||
      (trimmed.length > 1 && trimmed.startsWith("|") && trimmed.endsWith("|")) ||
      /^(?:---|\+\+\+) |^@@ /.test(line) ||
      /\S(?: {2,}|\t+)\S/.test(line) ||
      /^\s*at \S.*:\d+(?::\d+)?\)?$|^\s*File ".*", line \d+|^Traceback /.test(line)
    );
  });
}

/** A line's hanging indent in characters: its leading whitespace and a
    list marker after it, so a continuation line starts under the words. */
function hang(line: string): number {
  const lead = /^[ \t]*/.exec(line)![0];
  const width = lead.replace(/\t/g, "        ").length;
  const marker = /^(?:[-*+]|\d{1,3}[.)]|>)[ \t]+/.exec(line.slice(lead.length));
  return width + (marker ? marker[0].length : 0);
}

/** The language a fence names, or "" when it names none. */
function languageOf(info: string | undefined): string {
  return (info ?? "").trim().split(/\s+/)[0].toLowerCase();
}

/** Whether a fenced block in `lang` holding `text` is prose, which wraps,
    rather than code or laid-out text, which keeps its lines. */
function wraps(lang: string, text: string): boolean {
  return lang === "" ? !drawn(text) : PROSE.has(lang);
}

/** The lines of a block that wraps, each as `draw` draws it, a block of
    its own that hangs its continuation lines under its words. The text of
    them together is the lines as written, line breaks included, and then
    `end`. */
function wrappedLines(text: string, draw: (line: string) => string, end: string): string {
  const lines = text.split("\n");
  return lines
    .map((line, at) => `<span class="line" style="--hang:${hang(line)}ch">${draw(line)}${at < lines.length - 1 ? "\n" : end}</span>`)
    .join("");
}

/** Every code block the agent wrote, at the top or in a list or a quote,
    stands in a box of its own that the conversation puts its Copy in. A
    block of prose wraps at the box's width. A line that is a command for
    the user to run is marked for its Run (see `runLine`). */
const drawCode = said.code;
said.code = function (this: typeof said, token) {
  const lang = languageOf(token.lang);
  if (!wraps(lang, token.text)) return `<div class="code" data-copy-host="code">${runLines(drawCode.call(this, token))}</div>`;
  const named = lang === "" ? "" : ` class="language-${escapeAttribute(lang)}"`;
  const lines = wrappedLines(token.text, (line) => runLine(escapeAttribute(line)), "\n");
  return `<div class="code" data-copy-host="code" data-wrap><pre><code${named}>${lines}</code></pre></div>\n`;
};

/** What marks an element as holding a command for the user to run. The
    command is drawn left to right in the order it runs, so right-to-left
    letters in it cannot reorder or mirror what is around them. */
const RUN = 'data-run="" dir="ltr" style="unicode-bidi: bidi-override"';

/** A line of code as HTML, held in an element marked `data-run` when it is
    a command for the user to run, `!` and a space and then the command, so
    the conversation puts a Run after it. Escaping leaves a line's `!` and
    space as they are and an empty line empty, so the escaped line tells
    as well as the line itself. */
function runLine(html: string): string {
  return runnable(html) === null ? html : `<span ${RUN}>${html}</span>`;
}

/** A code block as marked draws it, each of its lines through `runLine`. */
function runLines(html: string): string {
  const block = /^(<pre><code[^>]*>)([\s\S]*)(<\/code><\/pre>\n?)$/.exec(html);
  if (block === null) return html;
  return block[1] + block[2].split("\n").map(runLine).join("\n") + block[3];
}

/** A code span is marked `data-run` when it holds a command for the user
    to run, as a line of a block is. */
const drawSpan = said.codespan;
said.codespan = function (this: typeof said, token) {
  const html = drawSpan.call(this, token);
  return runnable(token.text) === null ? html : html.replace(/^<code>/, `<code ${RUN}>`);
};

/** What an attribute's value may be: the value to write, or null when the
    tag may not be drawn with it. */
type Check = (value: string) => string | null;
const ANY: Check = (value) => value;
/** A conversation's links lead only to the web, which is all a click in one
    opens. */
const HREF: Check = (value) => {
  const href = value.trim();
  return (speaking ? WEB : LINK).test(href) ? href : null;
};
/** An image's source: one held back is noted in `pending` for the tag
    that names it, which then draws the image's placeholder. */
const SRC: Check = (value) => {
  const src = image(value);
  if (src === null || typeof src === "string") return src;
  pending.push(src.held);
  return "";
};
/** A value that is one of `values`, in any case, written in lower case. */
const oneOf =
  (...values: string[]): Check =>
  (value) => {
    const kept = value.trim().toLowerCase();
    return values.includes(kept) ? kept : null;
  };
/** A size in whole pixels, at most 4096, or a percentage of at most 100. */
const SIZE: Check = (value) => {
  const size = /^(\d{1,4})(%?)$/.exec(value.trim());
  if (size === null) return null;
  const amount = Number(size[1]);
  return amount > (size[2] === "%" ? 100 : 4096) ? null : `${amount}${size[2]}`;
};
/** The query of a source for one colour scheme, light or dark. Any other
    would tell the image's host the window's width, density or settings,
    and when they change. */
const SCHEME: Check = (value) => {
  const scheme = /^\(\s*prefers-color-scheme\s*:\s*(light|dark)\s*\)$/i.exec(value.trim());
  return scheme === null ? null : `(prefers-color-scheme: ${scheme[1].toLowerCase()})`;
};
const ALIGN = new Map([["align", oneOf("left", "right", "center", "justify")]]);
const NONE = new Map<string, Check>();

/** The HTML a document or a reply may draw, a subset of what GitHub draws
    in a README: each element and the attributes it may carry. An image or
    a link points only where one written in Markdown may. No `id`, `name`,
    `class` or `data-` attribute, which could stand in for the app's own
    elements or a held image's placeholder, no `style`, which could load
    from a `url()`, and no `srcset` on an image, which would load what its
    `src` was checked not to. No element that loads anything but an image,
    so no frame, object, embed, video, audio, stylesheet link or SVG. */
const ALLOWED = new Map<string, Map<string, Check>>([
  ["p", ALIGN],
  ["div", ALIGN],
  ["h1", ALIGN],
  ["h2", ALIGN],
  ["h3", ALIGN],
  ["h4", ALIGN],
  ["h5", ALIGN],
  ["h6", ALIGN],
  [
    "img",
    new Map([
      ["src", SRC],
      ["alt", ANY],
      ["width", SIZE],
      ["height", SIZE],
      ["align", oneOf("left", "right", "top", "middle", "bottom")],
    ]),
  ],
  [
    "a",
    new Map([
      ["href", HREF],
      ["title", ANY],
    ]),
  ],
  ["details", new Map([["open", () => ""]])],
  ["summary", NONE],
  ["picture", NONE],
  [
    "source",
    new Map([
      ["srcset", sources],
      ["media", SCHEME],
    ]),
  ],
  ["br", NONE],
  ["hr", NONE],
  ["kbd", NONE],
  ["sub", NONE],
  ["sup", NONE],
  ["b", NONE],
  ["i", NONE],
  ["strong", NONE],
  ["em", NONE],
  ["code", NONE],
  ["pre", NONE],
]);

/** The elements that have no content and so are never closed. */
const VOID = new Set(["img", "br", "hr", "source"]);

/** The elements that close at the end of the block they were opened in,
    a paragraph, a heading, a list item, a table cell or a block of HTML,
    as Markdown's own links and emphasis do: one left open reaches no
    further than its block. */
const INLINE = new Set(["a", "b", "i", "strong", "em", "code", "kbd", "sub", "sup", "picture"]);

/** The elements of a reply's HTML that may hold the blocks after the one
    they were opened in. Any other closes at the end of its own. */
const HOLDING = new Set(["div", "details", "pre"]);

/** Whether a reply's folds are drawn as plain blocks, which show all they
    hold and cannot be shut. */
let unfolded = false;

/** The name an element is written with. */
function written(name: string): string {
  return unfolded && (name === "details" || name === "summary") ? "div" : name;
}

/** The most elements drawn open at once. An opening tag past them is
    shown as its text, which bounds both the work of a closing tag and the
    depth of what is drawn. */
const DEEPEST = 100;

/** A `srcset` with every image in it one `image` allows, written anew as
    the browser reads it: each address, and after it a width or a density
    if it has one. Null when an address or a descriptor is anything else.
    Every address is put to `image`, so each of the project's is read for
    the document even when one before it is not there yet. An address held
    back is left out and noted in `pending`; when that leaves none, the
    value is empty and the source is not drawn. */
function sources(srcset: string): string | null {
  const space = (at: number) => /[\t\n\f\r ]/.test(srcset[at]);
  const candidates: string[] = [];
  const heldHere: string[] = [];
  let refused = false;
  let at = 0;
  for (;;) {
    while (at < srcset.length && (space(at) || srcset[at] === ",")) at++;
    if (at >= srcset.length) break;
    let end = at;
    while (end < srcset.length && !space(end)) end++;
    let url = srcset.slice(at, end);
    let descriptor = "";
    if (url.endsWith(",")) {
      url = url.replace(/,+$/, "");
      at = end;
    } else {
      const comma = srcset.indexOf(",", end);
      const stop = comma === -1 ? srcset.length : comma;
      descriptor = srcset.slice(end, stop).trim();
      at = stop + 1;
    }
    const src = image(url);
    if (src === null || (descriptor !== "" && !/^\d+(?:\.\d+)?[wx]$/.test(descriptor))) refused = true;
    else if (typeof src === "object") heldHere.push(src.held);
    else candidates.push(descriptor === "" ? src : `${src} ${descriptor}`);
  }
  if (refused) return null;
  pending.push(...heldHere);
  if (candidates.length === 0) return heldHere.length === 0 ? null : "";
  return candidates.join(", ");
}

/** A file of its project read for a document: the image as a data URL,
    and its size in bytes. */
export interface ProjectImage {
  src: string;
  size: number;
}

/** The files of its project that a document's images are drawn from while
    it renders, by the address the document names them by, and the
    addresses it names that are not among them. */
let local: ReadonlyMap<string, ProjectImage> = new Map();
let wanted = new Set<string>();

/** How many bytes of the project's images the document has drawn so far,
    an image counted every time it is drawn, and whether one did not fit
    in `IMAGE_BYTES`, after which none of the project's is drawn. */
let spent = 0;
let full = false;

/** For each `<picture>` drawn and still open, the innermost last, where
    its images come from: the web or the project, by the first it names,
    or null before it names one. */
let pictures: ("web" | "project" | null)[] = [];

/** Whether an image from `place` would mix the innermost open picture's
    images, which come from the other place. The browser draws a picture's
    first image it can, so a picture of both would fetch one from the web
    only when a file of the project was not there, and so tell the web
    whether it is. An image written into the document is from neither. */
function mixes(place: "web" | "project"): boolean {
  if (pictures.length === 0) return false;
  const first = pictures.at(-1) ?? place;
  pictures[pictures.length - 1] = first;
  return first !== place;
}

/** Whether what is drawn is a reply in a conversation, whose HTML may draw
    an image only from the text itself, as its Markdown may. */
let speaking = false;

/** The addresses on the web the user allowed images of the document to
    load from, and those it names and holds back, in the order it first
    names them. */
let allowedHere: ReadonlySet<string> = new Set();
let heldBack: string[] = [];

/** The images on the web fetched for the document, as `data:` addresses
    by the address the document names, and the allowed addresses it names
    that are not among them. */
let webHere: ReadonlyMap<string, string> = new Map();
let webWanted = new Set<string>();

/** The addresses held back by the tag being read, which it draws a
    placeholder for once it is drawn at all. */
let pending: string[] = [];

/** For each `<picture>` drawn and still open, the innermost last, the
    addresses its sources hold back. Its image draws one placeholder for
    them and its own, so a picture is loaded as one. */
let pictureHeld: string[][] = [];

/** An image's address as it is drawn, `held` when it is held back, or null
    when the image is shown as its text. An image written into the
    address itself, a `data:` image, is drawn. One on the web, an address
    `IMAGE` allows, is drawn only when the user allowed that address, and
    held back otherwise, so nothing is fetched until they do. Once allowed
    it is drawn from the bytes the core fetched for it, and shows as its
    text until they are there or when they could not be fetched: the
    window loads no image from the web itself. One by a
    path relative to the document is drawn from the file of its project
    `load` read for it while the images of the project drawn before it
    leave room for it. Any other, an absolute path, a protocol-relative
    address or another scheme, shows as its text. In a picture, an image
    from the web or the project is drawn only when the picture's others
    come from the same place. A conversation draws only an image held in
    the address itself. */
function image(address: string): string | { held: string } | null {
  const src = address.trim();
  if (/^data:image\//i.test(src)) return src;
  if (speaking) return null;
  if (IMAGE.test(src)) {
    if (mixes("web")) return null;
    if (!allowedHere.has(src)) return { held: src };
    const fetched = webHere.get(src);
    if (fetched === undefined) webWanted.add(src);
    return fetched ?? null;
  }
  if (src === "" || /^[a-z][a-z0-9+.-]*:|^[/\\#?]/i.test(src) || mixes("project")) return null;
  const read = local.get(src);
  if (read === undefined) {
    wanted.add(src);
    return null;
  }
  full ||= spent + read.size > IMAGE_BYTES;
  if (full) return null;
  spent += read.size;
  return read.src;
}

/** The elements drawn from the document's HTML that are still open, the
    innermost last, and how many of each name. Raw HTML comes to the
    renderer a piece at a time, a `<details>` in one block and its
    `</details>` after the Markdown inside it, so what is open is kept
    across the pieces of one `render`. */
let opened: string[] = [];
const counted = new Map<string, number>();

function push(name: string) {
  opened.push(name);
  counted.set(name, (counted.get(name) ?? 0) + 1);
  if (name === "picture") {
    pictures.push(null);
    pictureHeld.push([]);
  }
}

/** How many of the elements open were opened outside the block being
    drawn, which its closing tags leave open. */
let floor = 0;

/** The closing tags of the elements open from `at` up, the innermost
    first, which are then open no longer. */
function closeFrom(at: number): string {
  let out = "";
  while (opened.length > at) {
    const name = opened.pop()!;
    counted.set(name, counted.get(name)! - 1);
    if (name === "picture") {
      pictures.pop();
      pictureHeld.pop();
    }
    out += `</${written(name)}>`;
  }
  return out;
}

/** An opening tag as it is drawn, or null when it is shown as its text: an
    element `ALLOWED` names, with no attribute it does not name, none
    twice, and each value one its check keeps, within `DEEPEST` of what is
    open. A `<source>` is drawn only directly in a `<picture>`.

    An image whose source is held back is drawn as its placeholder, and a
    source whose every image is held back is not drawn; their addresses
    join the picture's, whose image draws one placeholder for them all,
    after itself when it is drawn. */
function opening(name: string, attributes: [string, string][], closes: boolean): string | null {
  pending = [];
  const allowed = ALLOWED.get(name);
  if (allowed === undefined) return null;
  if (name === "source" && opened.at(-1) !== "picture") return null;
  const stays = !VOID.has(name) && !closes;
  if (stays && opened.length >= DEEPEST) return null;
  const seen = new Set<string>();
  let tag = `<${written(name)}`;
  let alt = "";
  let dropped = false;
  for (const [attribute, value] of attributes) {
    const check = allowed.get(attribute);
    if (check === undefined || seen.has(attribute)) return null;
    seen.add(attribute);
    const kept = check(value);
    if (kept === null) return null;
    if (attribute === "alt") alt = kept;
    // An empty source or set of sources is one held back.
    if (kept === "" && (attribute === "src" || attribute === "srcset")) {
      dropped = true;
      continue;
    }
    if (written(name) === name) tag += ` ${attribute}="${escapeAttribute(kept)}"`;
  }
  const inPicture = pictureHeld.length > 0 && opened.at(-1) === "picture";
  if (name === "source") {
    pictureHeld.at(-1)?.push(...pending);
    if (dropped) return "";
  }
  if (name === "img") {
    const picture = inPicture ? pictureHeld.at(-1)!.splice(0) : [];
    const holding = [...picture, ...pending];
    if (dropped) return placeholder(holding, alt);
    if (holding.length > 0) return `${tag}>${placeholder(holding, alt)}`;
  }
  if (name === "a") tag += ' rel="noopener noreferrer"';
  tag += ">";
  if (VOID.has(name)) return tag;
  // An element written as closing itself, `<b/>`, is drawn empty.
  if (closes) return `${tag}</${written(name)}>`;
  push(name);
  return tag;
}

/** A closing tag as it is drawn, or null when it is shown as its text. It
    closes an element drawn here that is still open, and any opened inside
    it; `</br>` is a line break and the close of another empty element is
    nothing, as a browser reads them. One with none of its name open is
    refused without a look at what is. */
function closing(name: string): string | null {
  if (name === "br") return "<br>";
  if (VOID.has(name)) return "";
  if (!counted.get(name)) return null;
  const at = opened.lastIndexOf(name);
  return at < floor ? null : closeFrom(at);
}

/** A piece of a document's raw HTML as HTML to draw. Each tag `opening`
    or `closing` allows is written anew from what was read of it; every
    other tag and the text between are escaped and shown as the letters
    they are. A comment is shown as its letters too, or left out where
    `hideComments` says, as a browser leaves it out: one not yet closed
    runs to the end. Nothing of the source passes through as markup, so a
    malformed tag the tokenizer reads otherwise than a browser would can
    change only what is shown, never what runs. */
function markup(html: string, hideComments = false): string {
  let out = "";
  /** Where the source not yet written out starts. */
  let from = 0;
  let tag: { start: number; name: string; attributes: [string, string][] } | null = null;
  let attribute: [string, string] | null = null;

  /** Writes the source up to `start` as text, then `drawn` for the tag
      that ends at `end`. */
  const draw = (start: number, end: number, drawn: string) => {
    out += escapeText(html.slice(from, start)) + drawn;
    from = end + 1;
  };
  const open = (end: number, closes: boolean) => {
    const read = tag;
    tag = null;
    if (read === null) return;
    const drawn = opening(read.name, read.attributes, closes);
    if (drawn !== null) draw(read.start, end, drawn);
  };

  const callbacks: TokenizerCallbacks = {
    onopentagname(start, end) {
      tag = { start: start - 1, name: html.slice(start, end).toLowerCase(), attributes: [] };
    },
    onattribname(start, end) {
      attribute = [html.slice(start, end).toLowerCase(), ""];
    },
    onattribdata(start, end) {
      if (attribute !== null) attribute[1] += html.slice(start, end);
    },
    onattribentity(codepoint) {
      if (attribute !== null) attribute[1] += String.fromCodePoint(codepoint);
    },
    onattribend() {
      if (tag !== null && attribute !== null) tag.attributes.push(attribute);
      attribute = null;
    },
    onopentagend: (end) => open(end, false),
    onselfclosingtag: (end) => open(end, true),
    onclosetag(start, end) {
      // The tokenizer passes over whatever follows the name, to the `>`.
      const close = html.indexOf(">", end);
      if (close === -1) return;
      const drawn = closing(html.slice(start, end).toLowerCase());
      if (drawn !== null) draw(start - 2, close, drawn);
    },
    ontext() {},
    ontextentity() {},
    oncomment(start, end) {
      if (!hideComments) return;
      const opened = html.lastIndexOf("<!", start);
      const closed = html.indexOf(">", end);
      if (opened !== -1) draw(opened, closed === -1 ? html.length - 1 : closed, "");
    },
    oncdata() {},
    ondeclaration() {},
    onprocessinginstruction() {},
    onend() {},
  };
  const tokenizer = new Tokenizer({ decodeEntities: true }, callbacks);
  tokenizer.write(html);
  tokenizer.end();
  return out + escapeText(html.slice(from));
}

/** Raw HTML, in a document and in a reply, is drawn as far as `markup`
    allows, a reply's comments left out: an agent may end a reply with a
    marker for itself in one, such as Antigravity CLI's for a goal it
    finished. Text is always escaped here: marked leaves text unescaped once
    it believes a raw block such as `<code>` has opened, and only what
    `markup` writes may be markup. Code is escaped by marked itself. */
const rawHtml =
  (ends: (name: string) => boolean, hideComments = false) =>
  ({ text, block }: Tokens.HTML | Tokens.Tag) => {
    const mark = opened.length;
    const html = markup(text, hideComments);
    if (!block) return html;
    const first = opened.findIndex((name, at) => at >= mark && ends(name));
    return first === -1 ? html : html + closeFrom(first);
  };
renderer.html = rawHtml((name) => INLINE.has(name));
said.html = rawHtml((name) => !HOLDING.has(name), true);
renderer.text = (token) =>
  "tokens" in token && token.tokens ? renderer.parser.parseInline(token.tokens) : escapeText(token.text);
said.text = (token) =>
  "tokens" in token && token.tokens ? said.parser.parseInline(token.tokens) : escapeText(token.text);

/** Text as HTML that draws it as text: `<` and `>` always escaped, and
    `&` escaped unless it starts an entity, which then draws as its
    character, as Markdown means it to. An entity can only ever be text: it
    is decoded after the markup is read, so `&lt;b&gt;` is the letters,
    never a tag. */
function escapeText(text: string): string {
  return text
    .replace(/&(?!(?:#\d{1,7}|#x[0-9a-f]{1,6}|[a-z][a-z0-9]{1,31});)/gi, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function escapeAttribute(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

/** The parser of a document. Each run of text, the inside of a paragraph,
    a heading, a list item, a table cell or a link, closes before it ends
    what its HTML opened in it, so an element left open reaches no further. */
class Scoped extends Parser {
  override parseInline(tokens: Token[], drawer?: Renderer | TextRenderer): string {
    const mark = opened.length;
    return super.parseInline(tokens, drawer) + closeFrom(mark);
  }
}

/** Forgets what the last rendering left open and read. */
function clear() {
  opened = [];
  counted.clear();
  floor = 0;
  speaking = false;
  unfolded = false;
  pictures = [];
  local = new Map();
  wanted = new Set();
  spent = 0;
  full = false;
  allowedHere = new Set();
  heldBack = [];
  webHere = new Map();
  webWanted = new Set();
  pending = [];
  pictureHeld = [];
}

/** A document drawn as `render` draws it, except that an image named by a
    path relative to it is drawn from `images`, the files of its project
    read for it by that path, as far as `image` allows, and an image from
    the web is drawn from `web` when `allowed` holds its address. Also the
    addresses of the images it names in its project that are not among
    `images`, the addresses on the web it holds back, and those allowed
    that are not among `web`. */
export function drawDocument(
  markdown: string,
  images: ReadonlyMap<string, ProjectImage>,
  allowed: ReadonlySet<string> = new Set(),
  web: ReadonlyMap<string, string> = new Map(),
): { html: string; wanted: string[]; held: string[]; web: string[] } {
  clear();
  local = images;
  allowedHere = allowed;
  webHere = web;
  try {
    const options = { ...marked.defaults, async: false, gfm: true };
    const html = new Scoped({ ...options, renderer }).parse(marked.lexer(markdown, options));
    return {
      html: html + closeFrom(0),
      wanted: [...wanted],
      held: [...heldBack],
      web: [...webWanted],
    };
  } finally {
    clear();
  }
}

/** Markdown rendered for the viewer. Raw HTML in the document is drawn
    only as far as `ALLOWED` goes and shown as its text beyond that, and a
    link or an image may point only where `LINK` and `IMAGE` allow, since
    the document is the agent's and the window is the app's. An image from
    the web is held back, drawn as a placeholder that names its address,
    unless `allowed` holds that address; then it is drawn from `web`, the
    `data:` address of what was fetched for it, and as its text without. An image named by a path relative
    to the document is shown as its text here; `load` draws it from the
    document's project. A `<picture>` draws images from the web or from
    the project, never both. An element the document leaves open is closed
    at the end of its block, or of the document. */
export function render(
  markdown: string,
  allowed: ReadonlySet<string> = new Set(),
  web: ReadonlyMap<string, string> = new Map(),
): string {
  return drawDocument(markdown, new Map(), allowed, web).html;
}

/** The addresses on the web a document holds back when `allowed` are
    allowed, in the order it names them. */
export function heldIn(markdown: string, allowed: ReadonlySet<string> = new Set()): string[] {
  return drawDocument(markdown, new Map(), allowed).held;
}

/** The top-level tokens of a reply drawn in order, `each` called with what
    one draws, its source, and whether nothing is open after it. A `<div>`,
    `<details>` or `<pre>` a block of HTML leaves open holds the blocks after it, up to the one
    that closes it or the end of the reply; any other block closes what was
    opened in it and nothing opened before it. */
function speak(
  tokens: TokensList,
  count: number,
  each: (html: string, raw: string, whole: boolean) => void,
  flat = false,
) {
  clear();
  speaking = true;
  unfolded = flat;
  try {
    const options = { ...marked.defaults, async: false, gfm: true, renderer: said };
    for (let at = 0; at < count; at++) {
      const token = tokens[at];
      if (token.type === "space") {
        each("", token.raw, opened.length === 0);
        continue;
      }
      const mark = opened.length;
      floor = token.type === "html" ? 0 : mark;
      // Each block is parsed with the whole text's link definitions, so a
      // reference link finds its address wherever it is defined.
      const one = Object.assign([token], { links: tokens.links });
      let html = new Scoped(options).parse(one);
      if (token.type !== "html") html += closeFrom(mark);
      each(html, token.raw, opened.length === 0);
    }
    if (count === tokens.length && opened.length > 0) each(closeFrom(0), "", true);
  } finally {
    clear();
  }
}

/** Markdown an agent wrote in a conversation, rendered as `render` does,
    raw HTML included, except that an image from anywhere but the text
    itself is not drawn: Markdown's shows as a link to it and HTML's as the
    tag's text. A link is drawn only to the web, and where it goes can be
    read from it. With `flat`, a fold is drawn as a plain block. */
export function renderSaid(markdown: string, flat = false): string {
  return saidBlocks(markdown, flat).join("");
}

/** Markdown an agent wrote, rendered as `renderSaid` does, a piece at a
    time, so a piece that is done is drawn once while the words after it
    still come. A piece is a top-level block, or the blocks an element of
    its HTML holds. */
export function saidBlocks(markdown: string, flat = false): string[] {
  const tokens = marked.lexer(markdown, { gfm: true });
  const out: string[] = [];
  let piece = "";
  let drawn = false;
  speak(
    tokens,
    tokens.length,
    (html, _, whole) => {
      piece += html;
      drawn ||= html !== "";
      if (!whole || !drawn) return;
      out.push(addressed(piece));
      piece = "";
      drawn = false;
    },
    flat,
  );
  return out;
}

/** The commands Markdown an agent wrote offers the user to run, without
    their `!`: those the conversation puts a Run after, found as it finds
    them. */
export function offers(markdown: string): string[] {
  const drawn = document.createElement("template");
  drawn.innerHTML = renderSaid(markdown, true);
  const found: string[] = [];
  for (const held of drawn.content.querySelectorAll("[data-run]")) {
    const command = runnable(held.textContent ?? "");
    if (command !== null) found.push(command);
  }
  return found;
}

/** Whether a line the user typed after a `!` is one the agent offered in
    what it last said: the words of the last turn in the thread that has
    any, across every run of that turn, so a turn that only called tools
    or has only just started leaves the offer standing, and so do a
    command or a tool call that split the turn's words. The line and each
    command are compared trimmed. */
export function offeredLast(entries: readonly Entry[], line: string): boolean {
  const typed = line.trim();
  if (typed === "") return false;
  const words = (entry: Entry) =>
    entry.kind === "agent"
      ? entry.parts.flatMap((part) => (part.kind === "text" && part.text.trim() !== "" ? [part.text] : []))
      : [];
  const last = entries.findLast((entry) => words(entry).length > 0);
  if (last?.kind !== "agent") return false;
  const said = entries
    .filter((entry) => entry.kind === "agent" && entry.turn === last.turn)
    .flatMap(words)
    .join("\n\n");
  return offers(said).includes(typed);
}

/** How much of Markdown that is still being written stands in whole
    blocks that nothing written after it can change: every block but the
    last, which may yet grow, up to where no element of its HTML is open.
    Rendered on its own, that much renders as it does at the head of the
    whole text, so it need only be rendered once. */
export function settled(markdown: string): number {
  const tokens = marked.lexer(markdown, { gfm: true });
  let last = tokens.length - 1;
  while (last >= 0 && tokens[last].type === "space") last--;
  let read = "";
  let whole = "";
  speak(tokens, Math.max(0, last), (_, raw, closed) => {
    read += raw;
    if (closed) whole = read;
  });
  // The lexer reads line ends its own way; what it read must be the text
  // as it stands for its length to say where the blocks end.
  return markdown.startsWith(whole) ? whole.length : 0;
}

/** The end of a text that may be the start of a tag: `<` or `</`, then a
    name, then what may be attributes, with no `>` yet. */
const HALF = /<\/?(?:([a-z][a-z0-9]*)([\s/][^<>]{0,500})?)?$/i;

/** Whether what follows a half tag's name may still be its attributes: each
    further line of it starts as one of the element's attributes or a `/`,
    and only the last, still being written, is empty or part of a name. A
    blank line ends it. */
function attributes(name: string, rest: string): boolean {
  const names = [...(ALLOWED.get(name)?.keys() ?? [])];
  return rest
    .split("\n")
    .slice(1)
    .every((line, at, lines) => {
      const last = at === lines.length - 1;
      const said = line.trim();
      if (said === "") return last;
      if (said.startsWith("/")) return true;
      const [, word, after] = /^([a-z]*)(.*)$/i.exec(said)!;
      const known = word.toLowerCase();
      if (last && after === "") return names.some((attribute) => attribute.startsWith(known));
      return names.includes(known) && /^(?:$|[\s=/])/.test(after);
    });
}

/** Markdown still being written without a tag or a comment at its end
    that has only half arrived and may yet be drawn, or left out as a
    reply's comment is, so its letters do not show and then give way.
    Code, where a tag is its letters, is left whole. */
export function arrived(markdown: string): string {
  const comment = halfComment(markdown);
  if (comment !== null) return inCode(markdown, comment) ? markdown : markdown.slice(0, comment);
  const half = HALF.exec(markdown);
  if (half === null) return markdown;
  const name = half[1]?.toLowerCase();
  if (name !== undefined) {
    const may = half[2] === undefined ? [...ALLOWED.keys()].some((known) => known.startsWith(name)) : ALLOWED.has(name);
    if (!may || !attributes(name, half[2] ?? "")) return markdown;
  }
  return inCode(markdown, half.index) ? markdown : markdown.slice(0, half.index);
}

/** Where a comment at the end of a text starts that is not closed yet:
    its `<!--` with no `-->` after it, or the start of one, `<!` or `<!-`,
    as the last letters. Null where there is none. */
function halfComment(markdown: string): number | null {
  const opened = markdown.lastIndexOf("<!--");
  if (opened !== -1 && !markdown.includes("-->", opened + 4)) return opened;
  for (const start of ["<!-", "<!"]) if (markdown.endsWith(start)) return markdown.length - start.length;
  return null;
}

/** Whether what starts at `at`, near the end of the text, is in code: an
    open code span on its line, or a code block the text ends in. */
function inCode(markdown: string, at: number): boolean {
  const line = markdown.slice(markdown.lastIndexOf("\n", at) + 1, at);
  if ((line.split("`").length - 1) % 2 === 1) return true;
  return marked.lexer(markdown, { gfm: true }).findLast((token) => token.type !== "space")?.type === "code";
}

// ---- what the user sent ----

/** Where a link in a message the user sent may point: the web. */
const WEB = /^https?:\/\//i;

/** How the lexer reads a message the user typed. A message is not a
    document, and what is not plainly meant as Markdown shows as typed: a
    `---` line, a table, a `~`, a reference definition, HTML,
    an indented line, a backslash, a character reference, a `_`, and a
    link or an image that points anywhere but the web. A quote is only
    its own `>` lines and a list ends at a line that is neither a list
    item nor indented under one, so the line typed after either is a line
    of its own and never drawn into it. */
class Typed extends Lexing {
  /** The lengths of `*` run that nothing closes from here on, in the
      text they were last looked for in. */
  #unclosed = { text: "", runs: new Set<number>() };

  /** A heading is one to six `#`, a space and words, at the start of a
      line. `#tag` and a lone `#` are text. */
  override heading(src: string): Tokens.Heading | undefined {
    if (!/^#{1,6}[ \t]+\S/.test(src)) return undefined;
    const token = super.heading(src);
    return token !== undefined && token.text !== "" ? token : undefined;
  }
  override lheading(): undefined {}
  override hr(): undefined {}
  override table(): undefined {}
  override def(): undefined {}
  override html(): undefined {}
  override del(): undefined {}
  override code(): undefined {}
  override escape(): undefined {}
  /** A line's leading spaces and tabs are text. */
  override paragraph(src: string): Tokens.Paragraph | undefined {
    const raw = this.rules.block.paragraph.exec(src)?.[0];
    if (raw === undefined) return undefined;
    const text = raw.replace(/\n$/, "");
    return { type: "paragraph", raw, text, tokens: this.lexer.inline(text) };
  }
  override text(src: string): Tokens.Text | undefined {
    const raw = this.rules.block.text.exec(src)?.[0];
    return raw === undefined ? undefined : { type: "text", raw, text: raw, tokens: this.lexer.inline(raw) };
  }
  override blockquote(src: string): Tokens.Blockquote | undefined {
    const lines = /^(?: {0,3}>[^\n]*(?:\n|$))+/.exec(src);
    return lines === null ? undefined : super.blockquote(lines[0]);
  }
  override list(src: string): Tokens.List | undefined {
    const lines = src.split("\n");
    const end = lines.findIndex((line, at) => at > 0 && /^\S/.test(line) && !/^(?:[*+-]|\d{1,9}[.)])(?:[ \t]|$)/.test(line));
    return super.list(end === -1 ? src : lines.slice(0, end).join("\n") + "\n");
  }
  override link(src: string): Tokens.Link | Tokens.Image | undefined {
    const token = super.link(src);
    return token !== undefined && WEB.test(typedBack(token.href)) ? token : undefined;
  }
  override autolink(src: string): Tokens.Link | undefined {
    const token = super.autolink(src);
    return token !== undefined && WEB.test(typedBack(token.href)) ? token : undefined;
  }
  override url(src: string): Tokens.Link | undefined {
    const token = super.url(src);
    return token !== undefined && WEB.test(typedBack(token.href)) ? token : undefined;
  }
  /** A line break is the end of a line, and what stands around it,
      a backslash before it or spaces after it, is text. */
  override br(src: string): Tokens.Br | undefined {
    const raw = /^ *\n/.exec(src)?.[0];
    return raw === undefined ? undefined : { type: "br", raw };
  }
  override inlineText(src: string): Tokens.Text | undefined {
    const token = super.inlineText(src);
    if (token !== undefined) token.text = token.raw;
    return token;
  }
  /** Emphasis is only a run of one to three `*` that opens after the
      start of a line or a space, before a word, and closes after a word,
      before a space, a mark other than `/`, or the end. A glob such as
      `src/*.ts` and a name such as `__init__.py` are neither. */
  override emStrong(src: string, maskedSrc: string): Tokens.Em | Tokens.Strong | undefined {
    const run = /^(\*{1,3})(?![\s*./])./.exec(src)?.[1].length;
    if (run === undefined) return undefined;
    const at = maskedSrc.length - src.length;
    if (at > 0 && !/\s/.test(maskedSrc[at - 1])) return undefined;
    if (this.#unclosed.text !== maskedSrc) this.#unclosed = { text: maskedSrc, runs: new Set() };
    if (this.#unclosed.runs.has(run)) return undefined;
    const runs = /\*+/g;
    runs.lastIndex = at + run;
    for (let found = runs.exec(maskedSrc); found !== null; found = runs.exec(maskedSrc)) {
      if (found[0].length !== run) continue;
      const before = maskedSrc[found.index - 1];
      const after = maskedSrc[found.index + run] ?? "";
      if (/\s/.test(before)) {
        // A run that opens in its turn: this one was never closed.
        if (after !== "" && !/\s/.test(after)) return undefined;
        continue;
      }
      if (before === "/" || before === "\\") continue;
      if (after !== "" && !/\s/.test(after) && (after === "/" || !/[\p{P}\p{S}]/u.test(after))) continue;
      const raw = src.slice(0, found.index - at + run);
      const text = raw.slice(run, -run);
      const strong = (): Tokens.Strong => ({
        type: "strong",
        raw: raw.slice(run - 2, raw.length - (run - 2)),
        text,
        tokens: this.lexer.inlineTokens(text),
      });
      if (run === 2) return strong();
      return { type: "em", raw, text: raw.slice(1, -1), tokens: run === 3 ? [strong()] : this.lexer.inlineTokens(text) };
    }
    this.#unclosed.runs.add(run);
    return undefined;
  }
}

/** The options a message is read and drawn with: GFM, and a line break
    where the user typed one. */
const TYPED = { async: false as const, gfm: true, breaks: true };

/** A message's text drawn as text: escaped, isolated left to right, each
    character that would change how it reads without being seen shown as
    its marker, as `Plain` draws it, in code as anywhere else. */
function reveal(text: string): string {
  const parts = revealed(text).map((part) =>
    part.unseen
      ? `<span class="unseen" data-testid="unseen-character">${escapeAttribute(part.text)}</span>`
      : escapeAttribute(part.text),
  );
  return `<span class="plain">${parts.join("")}</span>`;
}

/** The renderer for a message the user sent. It draws text only as text,
    loads nothing, and draws a link only to the web. */
const sent = new marked.Renderer();
sent.text = (token) =>
  "tokens" in token && token.tokens ? sent.parser.parseInline(token.tokens) : reveal(token.text);
sent.html = ({ text }) => reveal(text);
sent.codespan = ({ text }) => `<code>${reveal(text)}</code>`;
sent.code = ({ text, lang }) =>
  wraps(languageOf(lang), typedBack(text))
    ? `<div class="fence"><pre data-wrap><code>${wrappedLines(text, reveal, "")}</code></pre></div>\n`
    : `<div class="fence"><pre><code>${reveal(text)}</code></pre></div>\n`;
sent.checkbox = ({ checked }) => reveal(checked ? "[x] " : "[ ] ");
sent.link = ({ href, title, tokens }) => {
  const text = worded(sent.parser.parseInline(tokens));
  const address = typedBack(href);
  if (!WEB.test(address)) return text;
  const words = typedBack(sent.parser.parseInline(tokens, sent.parser.textRenderer));
  return anchor(address, title ? typedBack(title) : null, text, words, ' tabindex="-1"');
};
sent.image = ({ href, text }) => {
  const address = typedBack(href);
  const words = typedBack(text);
  if (!WEB.test(address)) return reveal(words);
  return anchor(address, null, reveal(words || address), words || address, ' tabindex="-1"');
};
/** Each blank line the user typed stands as a line of its own. */
sent.space = ({ raw }) => '<div class="gap"></div>'.repeat(raw.length);
/** Every item shows the marker the user typed: its number as typed, or a
    bullet. */
sent.list = ({ ordered, items }) => {
  const drawn = items.map((item) => {
    const number = /^[ \t]*(\d{1,9}[.)])/.exec(item.raw)?.[1];
    const marker =
      number === undefined ? '<span class="marker bullet"></span>' : `<span class="marker">${reveal(`${number} `)}</span>`;
    return `<li>${marker}<span class="item">${sent.parser.parse(item.tokens)}</span></li>`;
  });
  const tag = ordered ? "ol" : "ul";
  return `<${tag}>${drawn.join("")}</${tag}>\n`;
};

/** A piece of a message as `sentParts` splits it: words, or a mention of
    a file or folder by its path. */
export interface SentPart {
  text: string;
  path?: string;
}

/** The mentions of the message being drawn, each by the character that
    stands in for it while it is read (see `sentHtml`). */
let standIns = new Map<string, SentPart>();

/** Text with every mention standing in it as its `@` word again, for an
    address or a title, where it can only be text. */
function typedBack(text: string): string {
  let out = "";
  for (const char of text) out += standIns.get(char)?.text ?? char;
  return out;
}

/** A link's words as HTML with every mention in them as its plain `@`
    word: a link holds no button. */
function worded(html: string): string {
  let out = "";
  for (const char of html) {
    const part = standIns.get(char);
    out += part === undefined ? char : escapeAttribute(shown(part.text));
  }
  return out;
}

/** A mention as the bubble draws it, as a button that opens its file
    when it can be opened. */
function mentioned(part: SentPart, at: number, opens: boolean): string {
  const word = reveal(part.text);
  if (!opens) return `<span class="mention" data-testid="message-mention">${word}</span>`;
  const title = escapeAttribute(`Open ${shown(part.path!)}`);
  return `<button class="mention link-file" tabindex="-1" data-thread-item data-mention="${at}" title="${title}" data-testid="message-mention">${word}</button>`;
}

/** Whether what was read draws anything a plain paragraph would not: a
    message of plain paragraphs, line breaks and `<` words is drawn as
    typed instead. */
function plain(tokens: Token[]): boolean {
  return tokens.every(
    (token) =>
      token.type === "space" ||
      (token.type === "paragraph" && (token.tokens ?? []).every((inline) => ["text", "br", "html"].includes(inline.type))),
  );
}

/** The blank lines that end `text`, given that a line ends before them. */
function blanks(text: string): number {
  const lines = /\s*$/.exec(text)![0].split("\n").length - 1;
  return Math.max(0, lines - 1);
}

/** The blocks of a message as they are drawn. Every blank line between
    two blocks, and before the first, stands as a line (see `sent.space`).
    Paragraphs with no blank line between them are one paragraph, so the
    user's line break stays a line break where the lexer split them at a
    line it would have read as a heading or a rule. Lists with no blank
    line between them are one list, whatever marker each was typed with. */
function joined(tokens: Token[]): Token[] {
  const out: Token[] = [];
  const gap = (lines: number): Token => ({ type: "space", raw: "\n".repeat(lines) });
  let between = "";
  for (const token of tokens) {
    if (token.type === "space") {
      between += token.raw;
      continue;
    }
    if (token.type === "blockquote") token.tokens = joined(token.tokens ?? []);
    if (token.type === "list") {
      const items = token.items as Tokens.ListItem[];
      items.forEach((item, at) => {
        item.tokens = joined(item.tokens);
        const under = blanks(item.raw);
        if (under > 0 && at < items.length - 1) item.tokens.push(gap(under));
      });
    }
    const last = out.at(-1);
    const empty = last === undefined ? between.split("\n").length - 1 : blanks(between);
    if (empty > 0) out.push(gap(empty));
    else if (token.type === "paragraph" && last?.type === "paragraph") {
      last.tokens!.push({ type: "br", raw: "\n" }, ...token.tokens!);
      last.raw += token.raw;
      last.text += "\n" + token.text;
      between = /\s*$/.exec(token.raw)![0];
      continue;
    } else if (token.type === "list" && last?.type === "list") {
      (last.items as Tokens.ListItem[]).push(...(token.items as Tokens.ListItem[]));
      last.raw += token.raw;
      between = /\s*$/.exec(token.raw)![0];
      continue;
    }
    out.push(token);
    between = /\s*$/.exec(token.raw)![0];
  }
  return out;
}

/** A message the user typed as HTML, or null when it is plain text and
    is drawn as typed. Headings, quotes, lists, fenced and inline code, bold, italic
    and links to the web are drawn; anything else shows as typed. A
    mention is drawn as its `@` word, a button marked with its part's
    place in `parts` when `opens` says its file can be opened. */
export function sentHtml(parts: readonly SentPart[], opens: (path: string) => boolean = () => false): string | null {
  const text = parts.map((part) => part.text).join("");
  if (text === "") return null;
  // Each mention stands in the text as a character of its own that the
  // text does not hold, so the Markdown around it is read as typed.
  const used = new Set(text);
  let next = 0xe000;
  const standing = new Map<string, number>();
  let source = "";
  parts.forEach((part, at) => {
    if (part.path === undefined) {
      source += part.text;
      return;
    }
    while (used.has(String.fromCodePoint(next))) next++;
    const char = String.fromCodePoint(next++);
    standing.set(char, at);
    source += char;
  });
  standIns = new Map([...standing].map(([char, at]) => [char, parts[at]]));
  try {
    const tokens = new Lexer({ ...marked.defaults, ...TYPED, tokenizer: new Typed() }).lex(source);
    if (plain(tokens)) return null;
    const html = new Parser({ ...marked.defaults, ...TYPED, renderer: sent }).parse(joined(tokens));
    let out = "";
    for (const char of html) {
      const at = standing.get(char);
      out += at === undefined ? char : mentioned(parts[at], at, opens(parts[at].path!));
    }
    return out;
  } finally {
    standIns = new Map();
  }
}
