import { withPagePrelude } from "$lib/pagePrelude";
import paint from "./pagePaint.js?raw";
import policy from "../src-tauri/src/page-policy.txt?raw";
import type { Swipe } from "./presentations";

// Wry maps this scheme to a loopback-shaped host on Android. No
// presentation data is ever in the request or the response.
export function shellUrl() {
  const apple = location.protocol === "tauri:" || (window.__TAURI_INTERNALS__ && window.ChordSystem?.system === "iphone");
  return apple ? "chordpage://localhost/frame" : "http://chordpage.localhost/frame";
}

export function canRunPages() {
  if (window.ChordSystem?.pageScripts === false) return false;
  return window.ChordSystem?.system === "iphone" || window.ChordSystem?.pageScripts === true ||
    (import.meta.env.DEV && !!window.__CHORD_PHONE__ && !window.__TAURI_INTERNALS__);
}

export function pageProtection() {
  if (window.ChordSystem?.system === "iphone" && window.__TAURI_INTERNALS__) return window.__CHORD_PAGE_READY__;
  if (window.ChordSystem?.pageScripts && !window.ChordSystem.proxyReady) return undefined;
  return true;
}

const ACTIVE = "chord.running-page";

// Write before delivery. A renderer killed or stuck in page code cannot
// clear the marker. Only a presentation id and ordinal are persisted.
export function markPage(identity: string, retry: boolean) {
  try {
    if (!retry && localStorage.getItem(ACTIVE) === identity) return null;
    const clear = () => {
      if (localStorage.getItem(ACTIVE) === identity) localStorage.removeItem(ACTIVE);
    };
    const sync = () => document.hidden ? clear() : localStorage.setItem(ACTIVE, identity);
    sync();
    document.addEventListener("visibilitychange", sync);
    return () => {
      document.removeEventListener("visibilitychange", sync);
      clear();
    };
  } catch { return null; }
}

function inertPage(html: string, preview = false) {
  // Parse in inert template content. Even a scriptless document can issue
  // hints while parsing, including from nested srcdoc documents.
  const template = document.createElement("template");
  // An html context preserves the body's classes and inline colours.
  const container = preview ? template.content.ownerDocument.createElement("html") : template;
  container.innerHTML = html;
  const root = preview ? container : template.content;
  for (const node of root.querySelectorAll("link,iframe,frame,noscript,template")) node.remove();
  return container;
}

export function pageThumbnail(html: string) {
  const root = inertPage(html, true);
  const scripted = !!root.querySelector("script,canvas");
  for (const node of root.querySelectorAll("script,title,meta,base,object,embed,audio,source,[hidden]")) node.remove();
  for (const node of root.querySelectorAll("[autofocus],[srcset]")) {
    node.removeAttribute("autofocus");
    node.removeAttribute("srcset");
  }
  const embedded = (src: string | null) => src && /^data:image\//i.test(src.trim()) ? src : null;
  for (const img of root.querySelectorAll("img")) {
    if (!embedded(img.getAttribute("src"))) img.remove();
    else img.removeAttribute("loading");
  }
  const videos = root.querySelectorAll("video");
  const poster = embedded(videos[0]?.getAttribute("poster"));
  for (const video of videos) video.remove();
  // Ignore styles when deciding whether scripts supply all the content.
  const source = root.innerHTML;
  for (const style of root.querySelectorAll("style")) style.remove();
  const text = root.textContent?.trim() ?? "";
  const picture = root.querySelector("img,svg");
  if (poster && videos.length === 1 && !picture && text.length < 160) return { poster };
  if (!text && !picture && (scripted || !/background(-image)?\s*:/i.test(source))) return null;
  return { frame: lockedPage(source) };
}

export function staticPage(html: string) {
  return lockedPage(inertPage(html).innerHTML);
}

function lockedPage(html: string) {
  const locked = policy.trim().replace(/script-src [^;]+/, "script-src 'none'");
  return withPagePrelude("<!doctype html>" + html, `<meta http-equiv="Content-Security-Policy" content="${locked}"><meta http-equiv="x-dns-prefetch-control" content="off">`);
}

type Assets = { ask(url: string, sheet: string): void };

/** No page message is a command. The only possible file reads go through
    the current presentation's resource budget. Layout stays in the page. */
export function pageMessages(assets: Assets, swipe: Swipe, miss: () => void, link: () => void = () => {}, moved?: (place: { x: number; y: number; scale: number }) => void) {
  let at = performance.now(), available = 240, requests = 0;
  return ({data}: MessageEvent) => {
    // A place is no request, so scrolling takes nothing from the allowance.
    if (moved && data?.position) {
      const { x, y, scale } = data.position;
      if (Number.isFinite(x) && Number.isFinite(y) && Math.abs(x) <= 1e8 && Math.abs(y) <= 1e8 &&
          Number.isFinite(scale) && scale >= 1 && scale <= 8) moved({ x: Math.round(x), y: Math.round(y), scale });
      return;
    }
    const now = performance.now();
    available = Math.min(240, available + (now-at)*0.12);
    at = now;
    if (available < 1 || !data || typeof data !== "object") return;
    available--;
    if (data.link === true) return link();
    if (data.miss === true) return miss();
    if (typeof data.url === "string" && typeof data.sheet === "string") {
      if (data.url.length > 3072 || data.sheet.length > 1024 || ++requests > 128) return miss();
      return assets.ask(data.url, data.sheet);
    }
    const {dx,dy,end} = data;
    if (Number.isFinite(dx) && Number.isFinite(dy) && typeof end === "boolean" &&
        Math.abs(dx) <= screen.width * 2 && Math.abs(dy) <= screen.height * 2) swipe(dx,dy,end);
  };
}

export function startPage(frame: HTMLIFrameElement, html: string, connect: (port: MessagePort) => void) {
  const ready = (event: MessageEvent) => {
    if (!frame.contentWindow || event.source !== frame.contentWindow[0] ||
        event.origin !== "null" || event.data !== "chord-page" || event.ports.length !== 1) return;
    window.removeEventListener("message",ready);
    connect(event.ports[0]);
  };
  window.addEventListener("message",ready);
  frame.onload = () => {
    frame.onload = null;
    // A javascript: navigation runs in a frame's initial empty document,
    // where Android omits document-start scripts. Require Trusted Types
    // there too, but keep the shell free to assign srcdoc.
    const source = withPagePrelude(html, `<meta http-equiv="Content-Security-Policy" content="require-trusted-types-for 'script'"><script>${paint}</script>`);
    frame.contentWindow?.postMessage({html: source, scripts: true},"*");
  };
  frame.sandbox.add("allow-scripts");
  frame.src = shellUrl();
  return () => {
    frame.onload = null;
    window.removeEventListener("message",ready);
  };
}
