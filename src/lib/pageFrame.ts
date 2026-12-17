/**
 * The frames an HTML page the agent presented is drawn in, and the policy
 * they hold it to.
 *
 * The outer frame loads its document from an address the app serves it at
 * (see `serveFrame`), so it takes no policy from the window.
 *
 * The page sits in a frame inside a frame, both sandboxed with scripts
 * allowed and nothing else, so neither has an origin, storage, forms,
 * popups or a way to navigate anything above it. A policy's `frame-src`
 * binds the frames inside a document, so the outer frame, which holds only
 * the inner one, stops the page navigating its own frame anywhere, and the
 * window's `frame-src` lets the outer frame go only where the app serves
 * a document by a random token or a file under a policy that runs nothing.
 * Both frames' documents carry the same policy: nothing from the network,
 * and of files only those in the page's own folder, which the app serves
 * at the page's base address under a token for that page.
 *
 * A line of script put in front of the page reports its height, catches
 * a click on a link, and tells the window what did not load, so the
 * window can say why.
 *
 * A drawing the user asked to load anyhow has a base address that holds
 * the folders from the page's project down to its own, under the drawing's
 * token (see `Anyhow`). Its policy lets the page's images, styles, fonts
 * and media come from anywhere under that token, which the app answers
 * only for the files it allowed, and its scripts from the address of each
 * script file allowed, and from nowhere else.
 */

import { core, type AnyhowFile } from "$lib/core";

/** What a frame is answered with in place of a document the app no
    longer keeps: it posts its own address to the window (see `serveFrame`). */
export const GONE = "workbenchFrameGone";

/** Asks the app for the address a frame loads `html` from, and hands it to
    `use` once given. The function returned lets the document go, and one
    still being asked for is let go as soon as it is given. `failed` is told
    when the app cannot serve the document.

    The app keeps a bounded number of documents and lets the oldest go, so
    a frame that stays open while many others are drawn, and loads again,
    can find its document gone. The app then answers with a page that posts
    its address to the window, and the document is handed over again under
    a new address. A document goes only once that many newer ones are kept,
    so this never repeats without them. */
export function serveFrame(
  html: string,
  use: (address: string) => void,
  failed: () => void,
  drawing?: string,
): () => void {
  let current = true;
  let given: string | null = null;
  const forget = (address: string) => void core().forgetPageFrame(address).catch(() => {});
  const ask = () =>
    core()
      .pageFrame(html, drawing)
      .then(
        (address) => {
          if (current) {
            given = address;
            use(address);
          } else forget(address);
        },
        () => {
          if (current) failed();
        },
      );
  const gone = (e: MessageEvent) => {
    const data = e.data as Record<string, unknown> | null;
    if (!current || given === null || data === null || typeof data !== "object") return;
    if (data[GONE] !== given) return;
    given = null;
    void ask();
  };
  window.addEventListener("message", gone);
  void ask();
  return () => {
    current = false;
    window.removeEventListener("message", gone);
    if (given !== null) forget(given);
  };
}

/** A drawing the user asked to load anyhow: where its token's addresses
    begin, and the addresses of the script files it may run. */
export interface Anyhow {
  top: string;
  scripts: string[];
}

/** What may be loaded from the page's folder: anything at its base
    address, which names this page's folder and no other. Without one the
    page loads nothing but what it carries itself. A drawing loaded anyhow
    loads from anywhere under its token, and runs the script files allowed
    it. */
export function pagePolicy(base: string | null, anyhow: Anyhow | null = null): string {
  const at = anyhow?.top ?? base;
  const files = at === null ? "" : ` ${at}`;
  const scripts = anyhow === null ? "" : anyhow.scripts.map((script) => ` ${script}`).join("");
  return [
    "default-src 'none'",
    `img-src${files} data: blob:`,
    `media-src${files} data: blob:`,
    `font-src${files} data:`,
    `style-src${files} 'unsafe-inline'`,
    `script-src 'unsafe-inline' 'unsafe-eval'${scripts}`,
    "connect-src 'none'",
    "frame-src 'none'",
    "child-src 'none'",
    "worker-src 'none'",
    "object-src 'none'",
    "manifest-src 'none'",
    "form-action 'none'",
    `base-uri ${base ?? "'none'"}`,
  ].join("; ");
}

function attribute(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
}

/** Runs in the page before anything of its own. Posts to the window, two
    frames up: the page's height and that of the frame it was measured in,
    whenever either changes, a link clicked, a file that did not load;
    and takes from the window why, to draw in place of an image. */
const PRELUDE = String.raw`(function(){
var host=parent.parent,base=document.querySelector("base[data-workbench]");base=base?base.href:null;
function post(m){host.postMessage(m,"*")}
function px(v){return parseFloat(v)||0}
function h(){var body=document.body,c=body?body.children:[],m=0,last=null;for(var i=0;i<c.length;i++){var b=c[i].getBoundingClientRect().bottom+scrollY;if(b>m){m=b;last=c[i]}}if(!last)return document.documentElement.scrollHeight;
var s=getComputedStyle(body),under=px(getComputedStyle(last).marginBottom)+px(s.paddingBottom)+px(s.borderBottomWidth)+px(s.marginBottom)+px(getComputedStyle(document.documentElement).paddingBottom);return m+Math.max(16,under)}
function r(){post({workbenchHeight:h(),workbenchFrame:innerHeight})}
addEventListener("load",r);addEventListener("resize",r);if(window.ResizeObserver&&document.documentElement)new ResizeObserver(r).observe(document.documentElement);setTimeout(r,0);
var told={};
function whole(u){try{return new URL(u,document.baseURI).href}catch(x){return u}}
function missed(url,how){if(!url||told[url])return;told[url]=1;post({workbenchMissed:{url:String(url),how:how}})}
document.addEventListener("securitypolicyviolation",function(e){if(e.blockedURI==="inline"||e.blockedURI==="eval")return;missed(e.blockedURI,"blocked:"+e.effectiveDirective)});
addEventListener("error",function(e){var t=e.target;if(!t||t===window||!t.tagName)return;var u=t.src||t.currentSrc||t.href;if(typeof u!=="string"||u===""||/^(data|blob):/.test(u))return;missed(whole(u),"failed")},true);
addEventListener("click",function(e){if(e.defaultPrevented||e.button!==0)return;var a=e.target&&e.target.closest?e.target.closest("a[href]"):null;if(!a)return;var raw=a.getAttribute("href")||"";if(/^\s*javascript:/i.test(raw))return;e.preventDefault();
if(raw.charAt(0)==="#"){var id=raw.slice(1);try{id=decodeURIComponent(id)}catch(x){}var to=id?document.getElementById(id)||document.getElementsByName(id)[0]:document.body;if(to)to.scrollIntoView();return}
var u;try{u=new URL(raw,document.baseURI).href}catch(x){return}
if(base&&u.indexOf(base)===0)post({workbenchOpen:u.slice(base.length).split("#")[0].split("?")[0]});else{delete told[u];missed(u,"link")}});
function esc(s){return String(s).replace(/&/g,"&amp;").replace(/</g,"&lt;").replace(/"/g,"&quot;")}
function cut(t,n){t=String(t);return t.length>n?"…"+t.slice(t.length-n+1):t}
function stand(img,name,why){var b=img.getBoundingClientRect(),w=b.width>=160?Math.round(b.width):320,v=b.height>=48?Math.round(b.height):64,n=Math.max(8,Math.floor((w-24)/7));
var s='<svg xmlns="http://www.w3.org/2000/svg" width="'+w+'" height="'+v+'"><rect x="0.5" y="0.5" width="'+(w-1)+'" height="'+(v-1)+'" rx="4" fill="#808080" fill-opacity="0.08" stroke="#808080" stroke-opacity="0.7" stroke-dasharray="4 3"/><text y="50%" font-family="system-ui,sans-serif" font-size="12" fill="#808080"><tspan x="12" dy="-0.3em">'+esc(cut(name,n))+'</tspan><tspan x="12" dy="1.4em" fill-opacity="0.85">'+esc(cut(String(why).split(/[,:]/)[0],n))+'</tspan></text></svg>';
img.removeAttribute("srcset");img.title=name+" "+why;img.src="data:image/svg+xml;charset=utf-8,"+encodeURIComponent(s)}
addEventListener("message",function(e){if(e.source!==host)return;var d=e.data&&e.data.workbenchWhy;if(!d)return;var all=document.images;for(var i=0;i<all.length;i++){var g=all[i];if((g.src===d.url||g.currentSrc===d.url)&&g.complete&&g.naturalWidth===0)stand(g,d.name,d.why)}});
})()`;

/** What goes in front of the page: the policy, the base its relative
    references resolve against, and the script. */
function prelude(base: string | null, anyhow: Anyhow | null): string {
  const policy = attribute(pagePolicy(base, anyhow));
  const at = base === null ? "" : `<base data-workbench href="${attribute(base)}">`;
  return (
    `<meta http-equiv="Content-Security-Policy" content="${policy}">` +
    `<meta http-equiv="x-dns-prefetch-control" content="off">` +
    at +
    `<script>${PRELUDE}</script>`
  );
}

/** The doctype and anything before it, which must stay first for the page
    to be laid out as it asks. */
const LEAD = /^(?:﻿)?\s*(?:<!--[\s\S]*?-->\s*)*<!doctype[^>]*>/i;

/** The page with the prelude put in front of it, after its doctype. */
export function pageDocument(html: string, base: string | null, anyhow: Anyhow | null = null): string {
  const lead = LEAD.exec(html)?.[0] ?? "";
  return lead + prelude(base, anyhow) + html.slice(lead.length);
}

/** The outer frame's document: the policy, and the page in a frame of its
    own inside. */
export function outerDocument(
  html: string,
  base: string | null,
  title: string,
  anyhow: Anyhow | null = null,
): string {
  return (
    `<!doctype html><html><head>` +
    `<meta http-equiv="Content-Security-Policy" content="${attribute(pagePolicy(base, anyhow))}">` +
    `<style>html,body{margin:0;height:100%;overflow:hidden}iframe{display:block;border:0;width:100%;height:100%}</style>` +
    `</head><body><iframe sandbox="allow-scripts" title="${attribute(title)}" srcdoc="${attribute(pageDocument(html, base, anyhow))}"></iframe></body></html>`
  );
}

/** What a page may name beside it and the window opens when a link to
    it is clicked. */
export type Opened = "image" | "video" | "audio";

export function openedKind(file: string): Opened | null {
  const extension = /\.([a-z0-9]+)$/i.exec(file)?.[1]?.toLowerCase() ?? "";
  if (["png", "jpg", "jpeg", "gif", "webp", "avif", "svg", "bmp", "ico"].includes(extension))
    return "image";
  if (["mp4", "m4v", "webm", "mov", "ogv"].includes(extension)) return "video";
  if (["mp3", "m4a", "wav", "ogg", "oga", "flac"].includes(extension)) return "audio";
  return null;
}

/** Why something the page named did not load, when the window can tell
    without asking where the files are. `url` is what the page reported,
    `how` how it went: `failed` to load, `link` clicked, or `blocked:` and
    the directive of the policy that stopped it. `base` is the page's base
    address. Null for a file in the page's folder that failed, which only
    the core can answer for. */
export function plainWhy(url: string, how: string, base: string | null): string | null {
  if (how === "blocked:connect-src")
    return "was asked for by a script, and a presented page's scripts reach nothing";
  if (how === "blocked:frame-src" || how === "blocked:child-src" || how === "blocked:object-src")
    return "is a frame, which a presented page does not open";
  if (how === "blocked:form-action") return "is where a form sends, which a presented page does not";
  if (how.startsWith("blocked:script-src"))
    return "is a script from a file, and a presented page runs only the scripts it carries";
  if (base !== null && url.startsWith(base)) return null;
  if (base !== null && url.startsWith(filesRoot(base))) return "is outside the page's folder";
  if (/^(?:https?:|wss?:|\/\/)/i.test(url)) {
    return how === "link"
      ? "is a link to the web, which a presented page does not open"
      : "is on the network, which a presented page does not reach";
  }
  return how === "link"
    ? "is a link out of the page's folder, which a presented page does not open"
    : "is outside the page's folder";
}

/** Where every page's files are served, above any one page's base: the
    base's scheme and host. */
function filesRoot(base: string): string {
  const host = base.indexOf("//");
  const path = host < 0 ? -1 : base.indexOf("/", host + 2);
  return path < 0 ? base : base.slice(0, path + 1);
}

/** How long a name in the window may be before its middle is cut. */
export const NAME_LENGTH = 60;

/** Text cut in the middle to `length`, with an ellipsis where it was cut. */
export function cutMiddle(text: string, length = NAME_LENGTH): string {
  if (text.length <= length) return text;
  const head = Math.ceil((length - 1) / 2);
  const tail = length - 1 - head;
  return `${text.slice(0, head)}…${text.slice(text.length - tail)}`;
}

/** What the window calls something a page named, from its address alone:
    the path in the page's folder as it stands in the address,
    percent-encoded (`shots/b%20c.png`), or above it on the files' own host
    (`../up.png`), so words a page puts in a path read as a path and never
    as a sentence; and for anywhere else only its scheme and host
    (`https://cdn.example.com`), which can carry no sentence. Cut in the
    middle past `NAME_LENGTH`. Null when the address does not parse, and
    the window then shows nothing of it. */
export function addressOf(url: string, base: string | null, top: string | null = null): string | null {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  const href = parsed.href;
  if (base !== null && href.startsWith(base)) return cutMiddle(pathAfter(href, base));
  if (base !== null && top !== null && base.startsWith(top) && href.startsWith(top))
    return cutMiddle(climbed(pathAfter(base, top), pathAfter(href, top)));
  if (base !== null && href.startsWith(filesRoot(base)))
    return cutMiddle(`../${pathAfter(href, filesRoot(base))}`);
  return cutMiddle(parsed.host === "" ? parsed.protocol : `${parsed.protocol}//${parsed.host}`);
}

/** A path under a drawing's token, `to`, as reached from the folder `from`
    under it: `..` for each folder climbed. Both as they stand in the
    address, `from` ending in `/`. */
function climbed(from: string, to: string): string {
  const folders = from.split("/").slice(0, -1);
  const names = to.split("/");
  let common = 0;
  while (common < folders.length && common < names.length - 1 && folders[common] === names[common])
    common += 1;
  return [...Array<string>(folders.length - common).fill(".."), ...names.slice(common)].join("/");
}

/** Where a drawing's token's addresses begin: the files' host and the
    first name after it. */
export function drawingTop(base: string): string {
  const root = filesRoot(base);
  const token = base.slice(root.length).split("/")[0];
  return `${root}${token}/`;
}

/** The address a file is asked for at, as the core writes one relative to
    the page's folder, `..` for each folder above, from the base address
    the page's references resolve against. */
export function fileAddress(file: string, base: string): string {
  const path = file
    .split("/")
    .map((name) => (name === ".." ? name : encodeURIComponent(name)))
    .join("/");
  return new URL(path, base).href;
}

/** An address with its escapes undone, to tell two ways of writing the
    same one apart from two different ones. */
function plain(url: string): string {
  try {
    return decodeURIComponent(url);
  } catch {
    return url;
  }
}

/** Whether an address a drawing at `base` did not load may be a file the
    page could load anyhow, by the address alone: one on the files' host
    above the page's folder, or a script file. */
export function mayLoadAnyhow(url: string, base: string): boolean {
  if (!url.startsWith(filesRoot(base))) return false;
  return !url.startsWith(base) || /\.m?js$/i.test(pathAfter(url, base));
}

/** Which of what did not load the page could load anyhow: each file the
    core says may be, at the address it was asked for at in the drawing at
    `base`, when that is among `missed`. */
export function loadableAnyhow(files: AnyhowFile[], missed: string[], base: string): string[] {
  const asked = new Set(missed.map(plain));
  return files
    .filter((one) => one.refused === null && asked.has(plain(fileAddress(one.file, base))))
    .map((one) => one.file);
}

/** What a drawing loaded anyhow is held to, from its base address and
    what the core said of each file: the script files' addresses it runs,
    and why each file still refused was, by its address. */
export function anyhowOf(
  base: string,
  files: AnyhowFile[],
): { anyhow: Anyhow; refused: Map<string, string> } {
  const scripts = files
    .filter((one) => one.refused === null && /\.m?js$/i.test(one.file))
    .map((one) => fileAddress(one.file, base));
  const refused = new Map(
    files.flatMap((one) =>
      one.refused === null ? [] : [[plain(fileAddress(one.file, base)), one.refused] as const],
    ),
  );
  return { anyhow: { top: drawingTop(base), scripts }, refused };
}

/** What the list calls each file the core wrote, by the address it is
    asked for at in the drawing at `base`: the path the page wrote, `..`
    and all, each name percent-encoded as `addressOf` has it. A path that
    climbs above the files' host is asked for at the host's top, and only
    the core's word says how far the page climbed. */
export function coreNames(files: AnyhowFile[], base: string): Map<string, string> {
  const names = new Map<string, string>();
  for (const one of files) {
    const at = plain(fileAddress(one.file, base));
    if (names.has(at)) continue;
    const path = one.file
      .split("/")
      .map((name) => (name === ".." ? name : encodeURIComponent(name)))
      .join("/");
    names.set(at, cutMiddle(path));
  }
  return names;
}

/** The name `names` gives an address, if any. */
export function coreName(url: string, names: Map<string, string>): string | undefined {
  return names.get(plain(url));
}

/** Why a file did not load in a drawing loaded anyhow, for the list
    alone, when the window can tell: the core's word for a file it refused, and for an address
    under the drawing's token that the page loads anyhow but did not name,
    that only what it names loads so. Null for the rest, which is told as
    in any drawing. */
export function anyhowWhy(
  url: string,
  how: string,
  base: string,
  refused: Map<string, string>,
): string | null {
  const said = refused.get(plain(url));
  if (said !== undefined) return said;
  if (how === "link") return null;
  const top = drawingTop(base);
  const above = url.startsWith(top) && !url.startsWith(base);
  if (above || how.startsWith("blocked:script-src"))
    return "is not named by the page, and only what a page names loads anyhow";
  return null;
}

/** The part of an address after the base, as it stands in the address,
    without its query or fragment. */
function pathAfter(url: string, base: string): string {
  return url.slice(base.length).split("#")[0].split("?")[0];
}

/** A file in the page's folder as the page named it, decoded, from the
    part of its address after the base. */
export function fileOf(url: string, base: string): string {
  const rest = pathAfter(url, base);
  try {
    return decodeURIComponent(rest);
  } catch {
    return rest;
  }
}
