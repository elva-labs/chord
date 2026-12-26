// The only script in the opaque frame. Even a completely forged virtual
// document gets only these elements and attributes, never browser HTML.
(() => {
  const tags = new Set(("div span p h1 h2 h3 h4 h5 h6 nav section article header footer main aside " +
    "b strong em i u s small sub sup br hr blockquote pre code ul ol li dl dt dd figure figcaption " +
    "table caption thead tbody tr th td tfoot details summary label input textarea select option " +
    "button output progress meter img style a time mark address fieldset legend").split(" "));
  const attrs = new Set(("id class title alt hidden disabled checked selected placeholder value min max step " +
    "width height colspan rowspan for role dir lang open rows cols").split(" "));
  const send = data => parent.postMessage(data, "*");
  const paths = new Map(), files = new Map(), ids = new WeakMap();
  let snapshot, scheduled = false, expanded, overLimit = false;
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
        if (url && /^(#|data:)/i.test(url)) return match;
        const file = asset((imported || url).trim(),sheet);
        if (imported) return file?.mime === "text/css" && depth < 5 ? css(file.value,file.path,depth+1) : "";
        return file && file.mime !== "text/css" ? 'url("'+file.value+'")' : "none";
      });
  }
  let remaining;
  function draw(parentNode, node, depth = 0) {
    if (--remaining < 0 || depth > 96) throw Error();
    if (typeof node === "string") return parentNode.append(node);
    if (!Array.isArray(node)) return;
    const [tag,id,attributes,children] = node;
    if (!Number.isSafeInteger(id) || !Array.isArray(attributes) || !Array.isArray(children)) return;
    const values = new Map(attributes.filter(a => Array.isArray(a) && typeof a[0] === "string" && typeof a[1] === "string"));
    if (tag === "link" && values.get("rel") === "stylesheet") {
      const file = asset(values.get("href") || "");
      if (file?.mime === "text/css") {
        const style = document.createElement("style");
        style.textContent = css(file.value,file.path);
        parentNode.append(style);
      }
      return;
    }
    if (tag === "html" || tag === "head") {
      if (tag === "html") {
        for (const [name,value] of values) {
          if (attrs.has(name)) document.documentElement.setAttribute(name,value);
          if (name === "style") document.documentElement.setAttribute(name,css(value));
        }
      }
      for (const child of children) draw(parentNode,child,depth+1);
      return;
    }
    if (!tags.has(tag) && tag !== "body" && tag !== "form") return;
    const element = tag === "body" ? document.body : document.createElement(tag === "form" ? "div" : tag);
    ids.set(element,id);
    for (const [name,value] of values) {
      if (attrs.has(name) || /^(aria|data)-[a-z0-9-]+$/.test(name)) element.setAttribute(name,value);
      if (name === "style") element.setAttribute(name,css(value));
      if (name === "type" && tag === "input" && /^(text|number|checkbox|radio|range|button)$/.test(value)) element.type = value;
      if (name === "src" && tag === "img") {
        const src = /^data:image\//i.test(value) ? {mime:"image/",value} : asset(value);
        if (src?.mime.startsWith("image/")) element.src = src.value;
      }
    }
    if (tag === "style") element.textContent = css(children.filter(c => typeof c === "string").join(""));
    else for (const child of children) draw(element,child,depth+1);
    if (element !== document.body) parentNode.append(element);
  }

  let fit = 1, zoom = 1, width, offset = 0;
  function measure() {
    const root = document.documentElement;
    root.style.translate = "";
    root.style.zoom = "1";
    root.style.width = innerWidth+"px";
    width = Math.min(16384,Math.max(innerWidth,root.scrollWidth,document.body.scrollWidth));
    fit = innerWidth/width;
    root.style.width = width+"px";
    root.style.zoom = String(fit*zoom);
    const room = innerHeight - document.body.getBoundingClientRect().height;
    offset = zoom === 1 && fit < 1 ? Math.max(0,room * 0.45) : 0;
    if (offset) root.style.translate = "0 "+offset/fit+"px";
    root.style.touchAction = zoom > 1 ? "pan-x pan-y" : "pan-y";
  }
  function paint() {
    scheduled = false;
    const focus = ids.get(document.activeElement);
    const previous = [scrollX,scrollY];
    const scrolls = new Map();
    for (const el of document.body.querySelectorAll("*")) {
      if (el.scrollLeft || el.scrollTop) scrolls.set(ids.get(el),[el.scrollLeft,el.scrollTop]);
    }
    remaining = 12000;
    expanded = 0;
    document.body.replaceChildren();
    for (const el of [document.documentElement, document.body]) {
      for (const a of [...el.attributes]) el.removeAttribute(a.name);
    }
    try { draw(document.body,snapshot); } catch { send({miss:true}); }
    measure();
    if (focus || scrolls.size) for (const el of document.body.querySelectorAll("*")) {
      const position = scrolls.get(ids.get(el));
      if (position) el.scrollTo(...position);
      if (focus && ids.get(el) === focus) el.focus({preventScroll:true});
    }
    scrollTo(...previous);
  }
  addEventListener("message", ({source,data}) => {
    if (source !== parent) return;
    if (data.snapshot) {
      try { snapshot = JSON.parse(data.snapshot); }
      catch { return send({miss:true}); }
    }
    else if (data.resolved) {
      paths.set(JSON.stringify([data.url,data.sheet]),data.resolved);
      if (!files.has(data.resolved)) return;
    } else if (data.path) files.set(data.path,data);
    else return;
    if (!scheduled) requestAnimationFrame(paint);
    scheduled = true;
  });
  for (const type of ["click","input","change"]) addEventListener(type, ({target}) => {
    const id = ids.get(target);
    if (id) send({event:[id,type,target.value,target.checked]});
  }, true);
  addEventListener("securitypolicyviolation", () => send({miss:true}));
  addEventListener("error", e => { if (e.target instanceof HTMLImageElement) send({miss:true}); },true);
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
    swipe = zoom === 1 && e.touches.length === 1 && !el.closest("button,input,textarea,select,a") ? e.touches[0] : null;
    for (let p = el; swipe && p && p !== document.body; p = p.parentElement)
      if (p.scrollWidth > p.clientWidth && /auto|scroll/.test(getComputedStyle(p).overflowX)) swipe = null;
    pinch = e.touches.length === 2 ? pair(e.touches) : null;
  },{passive:true});
  addEventListener("touchmove", e => {
    if (swipe && e.touches.length === 1) return drag(e.touches[0],false);
    if (!pinch || e.touches.length !== 2) return;
    e.preventDefault();
    const next = pair(e.touches);
    const before = zoom;
    zoom = Math.min(8,Math.max(1,zoom*next.d/pinch.d));
    const x = (scrollX+pinch.x)*zoom/before-next.x;
    const y = (scrollY+pinch.y-offset)*zoom/before-next.y;
    offset = 0;
    document.documentElement.style.translate = "";
    document.documentElement.style.zoom = String(fit*zoom);
    document.documentElement.style.touchAction = zoom > 1 ? "pan-x pan-y" : "pan-y";
    scrollTo(x,y);
    pinch = next;
  },{passive:false});
  addEventListener("touchcancel", cancel);
  addEventListener("touchend", e => {
    if (swipe) drag(e.changedTouches[0],true);
    if (pinch && zoom === 1) measure();
    swipe = pinch = null;
  });
})();
