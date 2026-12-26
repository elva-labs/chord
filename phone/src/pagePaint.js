// Runs before the presented document. The port carries only requests
// for files and swipe distances. The phone validates both independently.
(() => {
  document.currentScript.remove();
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel",
    "RTCIceTransport", "RTCDtlsTransport", "RTCSctpTransport", "WebTransport"]) {
    try { Object.defineProperty(window, name, {value:undefined, configurable:false}); } catch {}
  }
  const {port1,port2} = new MessageChannel();
  const send = port1.postMessage.bind(port1);
  top.postMessage("chord-page", "*", [port2]);
  const paths = new Map(), files = new Map();
  let expanded = 0, overLimit = false;
  function asset(url, sheet = "") {
    const key = JSON.stringify([url,sheet]);
    if (!paths.has(key)) {
      if (paths.size >= 128 || url.length > 3072) {
        if (!overLimit) send({miss:true});
        overLimit = true;
        return;
      }
      paths.set(key, null);
      send({url,sheet});
    }
    const file = files.get(paths.get(key));
    if (file && (expanded += file.value.length) > 25000000) throw Error();
    return file;
  }
  // URL substitution is for local files. CSP denies external requests
  // independently of CSS syntax, escaping or future CSS features.
  function css(source, sheet = "", depth = 0) {
    return source.replace(/@import\s+(?:url\(\s*)?["']?([^"')\s;]+)["']?\s*\)?\s*;|url\(\s*["']?([^"')]+)["']?\)/gi,
      (match, imported, url) => {
        if (url && /^(#|data:|blob:)/i.test(url)) return match;
        const file = asset((imported || url).trim(),sheet);
        if (imported) return file?.mime === "text/css" && depth < 5 ? css(file.value,file.path,depth+1) : "";
        return file && file.mime !== "text/css" ? 'url("'+file.value+'")' : "none";
      });
  }

  // Keep the browser's nodes, listeners, focus and scroll offsets intact.
  // Remember each original reference while its data URL is in the DOM.
  const refs = new Map();
  function track(el) {
    if (el.matches("link[rel~=stylesheet][href]")) {
      const url = el.getAttribute("href");
      if (!/^(data:|blob:)/i.test(url)) {
        const style = document.createElement("style");
        style.media = el.media;
        el.replaceWith(style);
        refs.set(style,{sheet:url});
      }
      return;
    }
    const attr = el.matches("img") ? "src" : el.matches("image") ? "href" : null;
    const old = refs.get(el) || {};
    const src = attr && el.getAttribute(attr);
    if (src !== old.drawn) old.url = src && !/^(data:|blob:|#)/i.test(src) ? src : null;
    const style = el.matches("style") ? el.textContent : el.getAttribute("style");
    if (style !== old.painted && !old.sheet) old.css = style && /url\(|@import/i.test(style) ? style : null;
    if (old.sheet || old.css || old.url) refs.set(el,{...old,attr});
    else refs.delete(el);
  }
  function apply() {
    expanded = 0;
    for (const [el,ref] of refs) {
      if (!el.isConnected) { refs.delete(el); continue; }
      if (ref.url) {
        const file = asset(ref.url);
        if (file && !file.mime.startsWith("image/")) send({miss:true});
        const data = file?.mime.startsWith("image/") ? file.value : null;
        ref.drawn = data;
        if (data !== el.getAttribute(ref.attr)) {
          if (data) el.setAttribute(ref.attr,data);
          else el.removeAttribute(ref.attr);
        }
      }
      if (ref.sheet || ref.css) {
        const sheet = ref.sheet && asset(ref.sheet);
        if (sheet && sheet.mime !== "text/css") send({miss:true});
        const text = ref.sheet ? (sheet?.mime === "text/css" ? css(sheet.value,sheet.path) : "") : css(ref.css);
        ref.painted = text;
        if (el.matches("style")) {
          if (el.textContent !== text) el.textContent = text;
        } else if (el.getAttribute("style") !== text) el.setAttribute("style",text);
      }
    }
    remeasure();
  }
  let scheduled = false;
  function refresh() {
    if (scheduled) return;
    scheduled = true;
    requestAnimationFrame(() => {
      scheduled = false;
      try { apply(); } catch { send({miss:true}); }
    });
  }
  const selector = "img,image,style,link[rel~=stylesheet],[style]";
  new MutationObserver(changes => {
    for (const {target,addedNodes,type} of changes) {
      if (target.nodeType === 1 && target !== document.documentElement && (type === "attributes" || target.matches("style"))) track(target);
      for (const node of addedNodes) if (node.nodeType === 1) {
        if (node.matches(selector)) track(node);
        for (const el of node.querySelectorAll(selector)) track(el);
      }
    }
    if (refs.size && changes.some(c => c.target !== document.documentElement || c.type !== "attributes")) refresh();
  }).observe(document, {subtree:true, childList:true, attributes:true, attributeFilter:["style","src","href","rel"]});
  port1.onmessage = ({data}) => {
    if (data.resolved) {
      paths.set(JSON.stringify([data.url,data.sheet]),data.resolved);
      if (!files.has(data.resolved)) return;
    } else if (data.path) files.set(data.path,data);
    else return;
    refresh();
  };
  addEventListener("error", ({target}) => {
    if (target instanceof HTMLImageElement && /^(data:|blob:)/i.test(target.src)) send({miss:true});
  }, true);
  addEventListener("securitypolicyviolation", ({effectiveDirective,blockedURI}) => {
    // The first browser request for a local file can race the observer.
    if (!/^(img|font|style)-src/.test(effectiveDirective) ||
        !blockedURI.startsWith(location.ancestorOrigins?.[0] + "/") && !/^(chordpage:|http:\/\/chordpage\.localhost|about:)/.test(blockedURI)) send({miss:true});
  });
  addEventListener("DOMContentLoaded", remeasure);
  addEventListener("load", remeasure);
  let fit = 1, zoom = 1, width, offset = 0;
  function measure() {
    if (!document.body || !innerWidth) return;
    const root = document.documentElement;
    const x = scrollX, y = scrollY;
    root.style.translate = "";
    root.style.zoom = "1";
    root.style.width = "";
    width = Math.min(16384,Math.max(innerWidth,root.scrollWidth,document.body.scrollWidth));
    fit = innerWidth/width;
    if (fit < 1 || zoom > 1) root.style.width = width+"px";
    root.style.zoom = String(fit*zoom);
    const room = innerHeight - document.body.getBoundingClientRect().height;
    offset = zoom === 1 && fit < 1 ? Math.max(0,room * 0.45) : 0;
    if (offset) root.style.translate = "0 "+offset/fit+"px";
    root.style.touchAction = zoom > 1 ? "pan-x pan-y" : "pan-y";
    if (x || y) scrollTo(x,y);
  }
  let pending = false;
  function remeasure() {
    if (!pending) requestAnimationFrame(() => { pending = false; measure(); });
    pending = true;
  }
  document.fonts.addEventListener("loadingdone", remeasure);
  addEventListener("load", e => { if (e.target instanceof HTMLImageElement) remeasure(); },true);
  addEventListener("resize", () => { zoom = 1; measure(); });
  let swipe, pinch;
  // The frame itself moves during a drag, so client coordinates would
  // count its movement a second time.
  function drag(touch, end) {
    const dx = (touch.screenX ?? touch.clientX) - (swipe.screenX ?? swipe.clientX);
    const dy = (touch.screenY ?? touch.clientY) - (swipe.screenY ?? swipe.clientY);
    send({dx,dy,end});
  }
  function cancel() {
    if (swipe) send({dx:0,dy:0,end:true});
    swipe = pinch = null;
  }
  function pair([a,b]) {
    return {x:(a.clientX+b.clientX)/2,y:(a.clientY+b.clientY)/2,d:Math.max(1,Math.hypot(a.clientX-b.clientX,a.clientY-b.clientY))};
  }
  addEventListener("touchstart", e => {
    cancel();
    const el = e.target;
    swipe = e.isTrusted && zoom === 1 && e.touches.length === 1 && !el.closest("button,input,textarea,select,a") ? e.touches[0] : null;
    for (let p = el; swipe && p && p !== document.body; p = p.parentElement)
      if (p.scrollWidth > p.clientWidth && /auto|scroll/.test(getComputedStyle(p).overflowX)) swipe = null;
    pinch = e.touches.length === 2 ? pair(e.touches) : null;
  },{passive:true});
  addEventListener("touchmove", e => {
    if (swipe && e.isTrusted && e.touches.length === 1) return drag(e.touches[0],false);
    if (!pinch || e.touches.length !== 2) return;
    e.preventDefault();
    const next = pair(e.touches);
    const before = zoom;
    zoom = Math.min(8,Math.max(1,zoom*next.d/pinch.d));
    const x = (scrollX+pinch.x)*zoom/before-next.x;
    const y = (scrollY+pinch.y-offset)*zoom/before-next.y;
    offset = 0;
    document.documentElement.style.translate = "";
    document.documentElement.style.width = width+"px";
    document.documentElement.style.zoom = String(fit*zoom);
    document.documentElement.style.touchAction = zoom > 1 ? "pan-x pan-y" : "pan-y";
    scrollTo(x,y);
    pinch = next;
  },{passive:false});
  addEventListener("touchcancel", cancel);
  addEventListener("touchend", e => {
    if (swipe && e.isTrusted) drag(e.changedTouches[0],true);
    if (pinch && zoom === 1) measure();
    swipe = pinch = null;
  });
})();
