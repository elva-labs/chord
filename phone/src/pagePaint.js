// Runs before the presented document. The port carries only requests
// for files, swipe distances and numeric reading positions.
(() => {
  // A browser can ask this policy about a javascript: navigation too, by
  // the sink "Location href". Refused, none runs in a frame's empty document.
  if (window.trustedTypes && !trustedTypes.defaultPolicy) {
    trustedTypes.createPolicy("default", {createHTML:s=>s, createScript:(s,_,sink)=>sink === "Location href" ? null : s, createScriptURL:s=>s});
  }
  document.currentScript.previousElementSibling.remove();
  document.currentScript.remove();
  const readData = Function.call.bind(Object.getOwnPropertyDescriptor(MessageEvent.prototype, "data").get);
  const {port1,port2} = new MessageChannel();
  const send = port1.postMessage.bind(port1);
  top.postMessage("chord-page", "*", [port2]);
  function link(event) {
    if (event.defaultPrevented) return;
    const anchor = event.composedPath().find(el => el.matches?.("a[href],area[href],a[*|href]"));
    if (!anchor) return;
    event.preventDefault();
    const href = (anchor.getAttribute("href") ?? anchor.getAttribute("xlink:href") ?? "").trim();
    if (!href.startsWith("#")) return send({link:true});
    if (href === "#") return scrollTo(0,0);
    let id = href.slice(1);
    try { id = decodeURIComponent(id); } catch {}
    const target = document.getElementById(id) ?? document.getElementsByName(id)[0];
    if (target) target.scrollIntoView();
    else location.replace(location.href.split("#")[0]+href);
  }
  addEventListener("click", link);
  addEventListener("auxclick", link);
  const paths = new Map(), files = new Map();
  const failed = new Set();
  function label(words) {
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="136" height="48">
      <rect width="100%" height="100%" rx="8" fill="#828282" opacity=".12"/>
      <text x="50%" y="29" text-anchor="middle" font-family="system-ui,sans-serif" font-size="13" fill="#858585">${words}</text></svg>`;
    return "data:image/svg+xml," + encodeURIComponent(svg);
  }
  const loading = label("Loading…"), unavailable = label("Image unavailable");
  function picture(url) {
    if (/^(data:|blob:)/i.test(url)) return url;
    const file = asset(url);
    if (file?.mime.startsWith("image/")) return file.value;
    if (file) send({miss:true});
    const key = JSON.stringify([url,""]);
    return file || !paths.has(key) || failed.has(key) || failed.has(paths.get(key)) ? unavailable : loading;
  }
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
    if (/image-set\(\s*["']/i.test(source)) send({miss:true});
    return source.replace(/@import\s+(?:url\(\s*)?["']?([^"')\s;]+)["']?\s*\)?\s*([^;]*);|url\(\s*["']?([^"')]+)["']?\)/gi,
      (match, imported, condition, url) => {
        if (url && /^(#|data:|blob:)/i.test(url)) return match;
        const file = asset((imported || url).trim(),sheet);
        if (imported) {
          if (!file) return "";
          if (file.mime !== "text/css" || depth >= 5) { send({miss:true}); return ""; }
          let body = css(file.value,file.path,depth+1);
          const layer = condition.match(/^layer(?:\(([^)]*)\))?\s*/i);
          if (layer) condition = condition.slice(layer[0].length);
          const supports = condition.match(/^supports(\((?:[^()]|\([^()]*\))*\))\s*/i);
          if (supports) condition = condition.slice(supports[0].length);
          if (condition) body = "@media "+condition+"{"+body+"}";
          if (supports) body = "@supports "+supports[1]+"{"+body+"}";
          if (layer) body = "@layer "+(layer[1] || "")+"{"+body+"}";
          return body;
        }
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
        refresh();
      }
      return;
    }
    const attr = el.matches("img") ? "src" : el.matches("image") ? "href" : el.matches("video") ? "poster" : null;
    const old = refs.get(el) || {};
    const src = attr && el.getAttribute(attr);
    const set = el.matches("img,source") && el.getAttribute("srcset");
    const style = el.matches("style") ? el.textContent : el.getAttribute("style");
    let changed = false;
    if (src !== old.drawn) {
      old.url = src && !/^(data:|blob:|#)/i.test(src) ? src : null;
      old.drawn = src;
      if (old.url && attr === "src") {
        old.drawn = loading;
        el.setAttribute(attr,loading);
      }
      changed = true;
    }
    if (set !== old.candidates) {
      old.set = set;
      old.candidates = set;
      if (set) {
        old.candidates = loading;
        el.setAttribute("srcset",loading);
      }
      changed = true;
    }
    if (style !== old.painted && !old.sheet) {
      old.css = style && /url\(|@import|image-set\(/i.test(style) ? style : null;
      old.painted = style;
      changed ||= !!old.css;
    }
    if (old.sheet || old.css || old.url || old.set) {
      refs.set(el,{...old,attr});
      if (changed) refresh();
    } else refs.delete(el);
  }
  function candidates(source) {
    const result = [];
    // Commas inside a URL (especially data URLs) belong to the URL.
    let at = 0;
    while (at < source.length) {
      while (at < source.length && /[\s,]/.test(source[at])) at++;
      const start = at;
      while (at < source.length && !/\s/.test(source[at])) at++;
      let url = source.slice(start,at), descriptor = "";
      if (!url) break;
      if (url.endsWith(",")) url = url.replace(/,+$/, "");
      else {
        const end = source.indexOf(",",at);
        descriptor = source.slice(at,end < 0 ? source.length : end).trim();
        at = end < 0 ? source.length : end+1;
      }
      result.push(picture(url) + (descriptor ? " "+descriptor : ""));
    }
    return result.join(", ");
  }
  function apply() {
    expanded = 0;
    for (const [el,ref] of refs) {
      if (!el.isConnected) { refs.delete(el); continue; }
      if (ref.set) {
        ref.candidates = candidates(ref.set);
        if (el.getAttribute("srcset") !== ref.candidates) el.setAttribute("srcset",ref.candidates);
      }
      if (ref.url && ref.attr === "src") {
        ref.drawn = picture(ref.url);
        if (el.getAttribute("src") !== ref.drawn) el.setAttribute("src",ref.drawn);
      } else if (ref.url) {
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
  const selector = "img,image,video[poster],source[srcset],style,link[rel~=stylesheet],[style]";
  new MutationObserver(changes => {
    for (const {target,addedNodes,type} of changes) {
      if (target.nodeType === 1 && target !== document.documentElement && (type === "attributes" || target.matches("style"))) track(target);
      for (const node of addedNodes) if (node.nodeType === 1) {
        if (node.matches(selector)) track(node);
        for (const el of node.querySelectorAll(selector)) track(el);
      }
    }
  }).observe(document, {subtree:true, childList:true, attributes:true, attributeFilter:["style","src","href","rel","srcset","poster"]});
  port1.onmessage = event => {
    const data = readData(event);
    if (data.restore) {
      restore = data.restore;
      zoom = restore.scale;
      remeasure();
      return;
    }
    if (data.failed) {
      failed.add(data.path || JSON.stringify([data.url,data.sheet]));
    } else if (data.resolved) {
      paths.set(JSON.stringify([data.url,data.sheet]),data.resolved);
      if (!files.has(data.resolved)) return;
    } else if (data.path) files.set(data.path,data);
    else return;
    refresh();
    remeasure();
  };
  addEventListener("error", ({target}) => {
    if (!(target instanceof HTMLImageElement)) return;
    const source = target.currentSrc || target.src;
    if (!/^(data:|blob:)/i.test(source) || source === loading || source === unavailable) return;
    for (const file of files.values()) {
      if (file.value === source && file.mime.startsWith("image/")) {
        file.value = unavailable;
        refresh();
      }
    }
    send({miss:true});
  }, true);
  addEventListener("securitypolicyviolation", ({effectiveDirective,blockedURI}) => {
    // The first browser request for a local file can race the observer.
    if (!/^(img|font|style)-src/.test(effectiveDirective) ||
        !blockedURI.startsWith(location.ancestorOrigins?.[0] + "/") && !/^(chordpage:|http:\/\/chordpage\.localhost|about:)/.test(blockedURI)) send({miss:true});
  });
  addEventListener("DOMContentLoaded", remeasure);
  addEventListener("load", remeasure);
  let restore;
  let reporting = false;
  function tell() {
    if (!restore) send({position:{x:scrollX,y:scrollY,scale:zoom}});
  }
  // A frame's scroll and pinch events make one message.
  function report() {
    if (reporting) return;
    reporting = true;
    requestAnimationFrame(() => { reporting = false; tell(); });
  }
  document.addEventListener("visibilitychange", () => { if (document.hidden) tell(); });
  addEventListener("scroll", report);
  for (const event of ["pointerdown","touchstart","wheel","keydown"]) {
    addEventListener(event, () => { restore = null; }, {passive:true});
  }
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
    if (restore) {
      scrollTo(restore.x, restore.y);
      if (Math.abs(scrollX-restore.x) < 1 && Math.abs(scrollY-restore.y) < 1) restore = null;
    } else if (scrollX !== x || scrollY !== y) scrollTo(x,y);
  }
  let pending = false;
  function remeasure() {
    if (!pending) requestAnimationFrame(() => { pending = false; measure(); });
    pending = true;
  }
  document.fonts.addEventListener("loadingdone", remeasure);
  addEventListener("load", e => { if (e.target instanceof HTMLImageElement) remeasure(); },true);
  addEventListener("resize", () => { zoom = restore?.scale ?? 1; measure(); report(); });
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
  // A button or a link still takes a tap: the browser makes no click of a
  // touch that moves. A field keeps its drags, for a caret or a slider.
  addEventListener("touchstart", e => {
    cancel();
    const el = e.target;
    swipe = !e.defaultPrevented && e.isTrusted && zoom === 1 && e.touches.length === 1 && !el.closest("input,textarea,select") ? e.touches[0] : null;
    for (let p = el; swipe && p && p !== document.documentElement; p = p.parentElement) {
      const style = getComputedStyle(p);
      if (!/auto|manipulation|pan-x|pan-left|pan-right/.test(style.touchAction) ||
          (p.scrollWidth > p.clientWidth && /auto|scroll/.test(style.overflowX))) swipe = null;
    }
    pinch = e.touches.length === 2 ? pair(e.touches) : null;
  },{passive:true});
  addEventListener("touchmove", e => {
    if (swipe && e.defaultPrevented) return cancel();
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
    report();
    pinch = next;
  },{passive:false});
  addEventListener("touchcancel", cancel);
  addEventListener("touchend", e => {
    if (swipe && e.isTrusted) drag(e.changedTouches[0],true);
    if (pinch && zoom === 1) measure();
    swipe = pinch = null;
  });
})();
