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
  // Chromium paints a broken icon even without src when alt has text.
  // Its image fallback supports generated content. WebKit draws alt alone.
  const fallback = document.createElement("style");
  fallback.textContent = `
    img[data-chord-waiting] { background-color: rgba(128,128,128,.14) }
    img[data-chord-alt] { visibility: hidden }
    img[data-chord-alt]::before {
      content: attr(alt); position: absolute; top: 0; left: 0; visibility: visible;
      max-width: 100%; max-height: 100%; overflow: hidden;
    }
    img[data-chord-alt][data-chord-waiting]::before {
      width: 100%; height: 100%; background-color: rgba(128,128,128,.14)
    }
    img[data-chord-static] { position: relative }`;
  document.head.append(fallback);
  const chromium = CSS.supports("-webkit-app-region: drag");
  const failed = new Set();
  function pendingFile(url) {
    const key = JSON.stringify([url,""]);
    const path = paths.get(key);
    return paths.has(key) && !files.has(path) && !failed.has(path) && !failed.has(key);
  }
  function mark(el,waiting) {
    const absent = !el.hasAttribute("src") && !el.hasAttribute("srcset") &&
      !(el.parentElement?.matches("picture") && el.parentElement.querySelector("source[srcset]"));
    const alt = absent && chromium;
    el.toggleAttribute("data-chord-alt",alt);
    if (alt && !el.hasAttribute("data-chord-static") && getComputedStyle(el).position === "static")
      el.setAttribute("data-chord-static","");
    if (!alt) el.removeAttribute("data-chord-static");
    el.toggleAttribute("data-chord-waiting", absent && waiting && el.getAttribute("alt") !== "" &&
      el.offsetWidth >= 48 && el.offsetHeight >= 32);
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
    if (src !== old.drawn && src !== old.url) {
      old.url = src && !/^(data:|blob:|#)/i.test(src) ? src : null;
      old.drawn = src;
      if (old.url && attr === "src") {
        el.removeAttribute(attr);
        old.drawn = null;
      }
      changed = true;
    }
    if (set !== old.candidates && set !== old.set) {
      old.set = set;
      old.candidates = set;
      if (set) {
        el.removeAttribute("srcset");
        old.candidates = null;
      }
      changed = true;
    }
    if (style !== old.painted && !old.sheet) {
      old.css = style && /url\(|@import|image-set\(/i.test(style) ? style : null;
      old.painted = style;
      changed ||= !!old.css;
    }
    if (old.sheet || old.css || old.url || old.set) {
      if (attr === "src" && changed) mark(el,false);
      refs.set(el,{...old,attr});
      if (changed) refresh();
    } else {
      if (old.attr === "src") mark(el,false);
      refs.delete(el);
    }
  }
  function candidates(source,ref) {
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
      const file = /^(data:|blob:)/i.test(url) ? {mime:"image/",value:url} : asset(url);
      if (!file) { ref.waiting ||= pendingFile(url); continue; }
      if (!file.mime.startsWith("image/")) { send({miss:true}); continue; }
      result.push(file.value + (descriptor ? " "+descriptor : ""));
    }
    return result.join(", ");
  }
  function apply() {
    expanded = 0;
    for (const [el,ref] of refs) {
      if (!el.isConnected) { refs.delete(el); continue; }
      if (ref.set) {
        ref.waiting = false;
        ref.candidates = candidates(ref.set,ref) || null;
        if (el.getAttribute("srcset") !== ref.candidates) {
          if (ref.candidates) el.setAttribute("srcset",ref.candidates);
          else el.removeAttribute("srcset");
        }
      }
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
      if (ref.attr === "src") mark(el,ref.waiting || ref.url && pendingFile(ref.url));
      if (ref.set && el.matches("picture > source")) {
        const img = el.parentElement.querySelector("img");
        if (img && !refs.has(img)) mark(img,ref.waiting);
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
  // Keep the author's player, poster, event handlers and place in the page.
  // The temporary control sits over it until the native controls can play.
  const players = new Map(), pendingPlayers = new Map();
  const native = HTMLMediaElement.prototype;
  const {play, load, pause} = native;
  const revoke = URL.revokeObjectURL.bind(URL);
  const objectURL = URL.createObjectURL.bind(URL);
  // Android WebView draws its own large play graphic as the default
  // poster. Use the browser's default video dimensions while waiting.
  const blankPoster = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='300' height='150'/%3E";
  function waiting(state,on) {
    const {el} = state;
    el.toggleAttribute("data-chord-player",on);
    if (!on && state.placeholder && el.getAttribute("poster") === blankPoster)
      el.removeAttribute("poster");
    if (on && /Android/.test(navigator.userAgent) && el.matches("video:not([poster])") && !refs.get(el)?.url) {
      state.placeholder = true;
      el.setAttribute("poster",blankPoster);
    }
  }
  let nextPlayer = 0;
  fallback.textContent += `
    [data-chord-player]::-webkit-media-controls { visibility:hidden }
    audio[data-chord-player], video[data-chord-player]:not([poster]),
    video[data-chord-player][poster="${blankPoster}"] {
      box-shadow:inset 0 0 0 100vmax rgba(128,128,128,.14)!important;
      object-position:-100000px -100000px!important;
    }
    [data-chord-control] {
      all:initial!important; pointer-events:none!important; position:absolute!important; z-index:2147483647!important;
      width:max-content!important; overflow-wrap:anywhere!important; box-sizing:border-box!important; transform:translate(-50%,-50%)!important;
      font:13px/18px system-ui,sans-serif!important; font-variant-numeric:tabular-nums!important;
      background:#fafafa!important; color:#373737!important; text-align:center!important;
      border-radius:12px!important; padding:5px 12px!important; box-shadow:0 1px 5px #0003!important;
    }
    [data-chord-control=dark] { color:#eee!important; background:#282828!important }
    button[data-chord-control] {
      pointer-events:auto!important; background:#17191de6!important; color:white!important; cursor:pointer!important;
      width:46px!important; height:46px!important; border-radius:50%!important;
    }
    [data-chord-control=dark] { box-shadow:0 0 0 1px #fff6,0 2px 6px #0006!important }
    button[data-chord-control]::after {
      content:""; display:block; margin:auto; width:0; border:9px solid transparent;
      border-left:15px solid white; transform:translateX(6px);
    }
    button[data-chord-control]:focus-visible { outline:2px solid currentColor!important }
  `;
  // A modal makes controls outside it inert. Keep each fixed layer in
  // the same top-layer subtree as its players.
  const layers = new WeakMap();
  const containers = CSS.supports("selector(:popover-open)") ? "dialog[open],:popover-open" : "dialog[open]";
  function layerFor(el) {
    const host = el.closest(containers) || document.documentElement;
    let layer = layers.get(host);
    if (!layer) {
      layer = document.createElement("div");
      layer.style.cssText = "all:initial!important;position:fixed!important;inset:0!important;overflow:hidden!important;pointer-events:none!important;contain:strict!important;z-index:2147483647!important";
      const status = document.createElement("span");
      status.setAttribute("role","status");
      status.style.cssText = "position:absolute!important;width:1px!important;height:1px!important;overflow:hidden!important;clip-path:inset(50%)!important";
      layer.append(status);
      layers.set(host,layer);
    }
    if (layer.parentElement !== host) host.append(layer);
    return layer;
  }
  function announce(el,words) {
    if (el.isConnected) layerFor(el).firstChild.textContent = words;
  }
  // An author control shares a close-fitting wrapper with the media.
  // A menu elsewhere in the page hides both our button and our words.
  function ownOverlay(el,top,rect) {
    for (let box=el.parentElement; box && box!==document.body; box=box.parentElement) {
      if (!box.contains(top)) continue;
      const bounds = box.getBoundingClientRect();
      return ["left","right","top","bottom"].every(edge=>Math.abs(bounds[edge]-rect[edge]) <= 16);
    }
    return false;
  }
  const controls = new Set();
  let framePending = false, stable = 0, slow;
  function schedulePlayers() {
    if (framePending || !controls.size) return;
    clearTimeout(slow);
    framePending = true;
    requestAnimationFrame(()=>{
      framePending = false;
      placePlayers();
    });
  }
  function placePlayers() {
    if (!controls.size) return;
    let moved = false;
    for (const state of controls) {
      const {el,control} = state;
      const layer = layerFor(el);
      if (control.parentElement !== layer) layer.append(control);
      const rect = el.getBoundingClientRect();
      const x = rect.left + rect.width/2, y = rect.top + rect.height/2;
      const hits = document.elementsFromPoint(x,y).filter(node=>!node.hasAttribute("data-chord-control"));
      const custom = hits[0] !== el && control.matches("span") && hits.includes(el) && ownOverlay(el,hits[0],rect);
      const show = rect.width && rect.height && (hits[0] === el || custom) && !hidden(el);
      const origin = layer.getBoundingClientRect();
      const scale = fit * zoom;
      const left = (x-origin.left)/scale;
      const middle = custom ? y - Math.min(42*scale,rect.height/4) : y;
      const top = (middle-origin.top)/scale;
      const position = show ? [left,top,rect.width/scale].join(",") : "hidden";
      if (state.position === position) continue;
      state.position = position;
      moved = true;
      const style = control.style;
      style.setProperty("display",show ? "block":"none","important");
      if (!show) continue;
      style.setProperty("left",left+"px","important");
      style.setProperty("top",top+"px","important");
      style.setProperty("max-width",rect.width/scale+"px","important");
    }
    stable = moved ? 0 : stable+1;
    clearTimeout(slow);
    if (stable < 3 || document.getAnimations?.().some(a=>a.playState==="running")) schedulePlayers();
    else slow = setTimeout(schedulePlayers,250);
  }
  const sizes = new ResizeObserver(schedulePlayers);
  const intersections = new IntersectionObserver(schedulePlayers,{threshold:[0,0.5,1]});
  for (const event of ["scroll","transitionrun","transitionend","animationstart","animationend",
      "click","input","change","toggle","keyup"]) addEventListener(event,schedulePlayers,true);
  const layout = new MutationObserver(schedulePlayers);
  function removeControl(state) {
    if (!controls.delete(state)) return;
    state.control.remove();
    state.control = null;
    state.position = null;
    if (!controls.size) {
      clearTimeout(slow);
      layout.disconnect();
    }
  }
  let dark = matchMedia("(prefers-color-scheme: dark)").matches;
  function label(el) {
    const ids = el.getAttribute("aria-labelledby")?.split(/\s+/) ?? [];
    return ids.map(id=>document.getElementById(id)?.textContent).join(" ").trim() ||
      el.getAttribute("aria-label") || el.title || (el.matches("video") ? "film" : "sound");
  }
  function control(state, words) {
    const {el} = state;
    removeControl(state);
    waiting(state,!state.blob);
    if (!el.isConnected || (!words && (!el.controls || state.blob))) return;
    const node = document.createElement(words ? "span" : "button");
    node.setAttribute("data-chord-control",dark ? "dark" : "light");
    if (words) {
      node.textContent = words;
    } else {
      node.type = "button";
      node.setAttribute("aria-label","Play "+label(el));
      node.onclick = () => {
        el.focus({preventScroll:true});
        el.play().catch(()=>{});
      };
    }
    state.control = node;
    if (!controls.size) layout.observe(document,{subtree:true,childList:true,attributes:true});
    controls.add(state);
    placePlayers();
  }
  function release(state) {
    const {el,blob,id} = state;
    players.delete(el);
    state.watch?.disconnect();
    el.removeEventListener("error",mediaError,true);
    sizes.unobserve(el);
    intersections.unobserve(el);
    removeControl(state);
    waiting(state,false);
    if (pendingPlayers.delete(id)) send({player:id,cancel:true});
    state.reject?.(new DOMException("Source changed","AbortError"));
    if (blob) {
      revoke(state.objectURL);
      send({player:id,cancel:true});
      if (el.getAttribute("src") === blob) {
        pause.call(el);
        if (state.direct) el.setAttribute("src",state.url);
        else el.removeAttribute("src");
      }
    }
  }
  // Only take over relative names the app can resolve as player files.
  // The app and computer independently enforce the path and kind checks.
  function localMedia(url) {
    if (!url || url.length > 3072) return false;
    const parts = [];
    for (const raw of url.trim().split(/[?#]/,1)[0].split("/")) {
      if (raw === ".") continue;
      if (raw === "..") {
        if (!parts.pop()) return false;
        continue;
      }
      let name;
      try { name = decodeURIComponent(raw); } catch { return false; }
      if (!name || name.startsWith(".") || /[:/%\\\0]/.test(name)) return false;
      parts.push(name);
    }
    const path = parts.join("/");
    return /\.(mp4|m4v|webm|mov|ogv|mp3|m4a|wav|ogg|oga|flac)$/i.test(path) &&
      new TextEncoder().encode(path).length <= 1024;
  }
  // An Audio constructed with a source starts selection before play().
  // Its first error never passes through the document while detached.
  window.Audio = new Proxy(Audio,{
    construct(target,args,constructor) {
      const audio = Reflect.construct(target,args,constructor);
      if (localMedia(audio.getAttribute("src"))) {
        audio.addEventListener("error",event=>{
          if (event.isTrusted && !audio.isConnected && localMedia(audio.getAttribute("src")))
            event.stopImmediatePropagation();
        },{capture:true,once:true});
      }
      return audio;
    }
  });
  function player(el) {
    const old = players.get(el);
    const src = el.getAttribute("src");
    const installed = old?.blob && src === old.blob;
    const direct = installed ? old.direct : src !== null;
    const source = direct ? el : [...el.children].find(s=>s.matches("source[src]") && (!s.type || el.canPlayType(s.type)));
    const url = installed && direct ? old.url : source?.getAttribute("src");
    if (old) {
      if (!el.srcObject && source === old.source && url === old.url && direct === old.direct && (!old.blob || src === old.blob)) return old;
      release(old);
    }
    if (el.srcObject || !localMedia(url)) return;
    const state = {el,url,direct,source,connected:el.isConnected};
    players.set(el,state);
    // Detached Audio instances have neither a document observer nor a
    // window in their error event path.
    if (!state.connected) {
      el.addEventListener("error",mediaError,true);
      state.watch = new MutationObserver(()=>player(el));
      state.watch.observe(el,{attributes:true,attributeFilter:["src"]});
    }
    sizes.observe(el);
    intersections.observe(el);
    control(state);
    return state;
  }
  function requestPlayer(state, start) {
    if (state.error) return Promise.reject(state.error);
    if (start && !state.start) {
      // Let the browser register the gesture on this very element now.
      // Its local URL cannot load under the frame's policy.
      if (navigator.userActivation?.isActive) play.call(state.el).catch(()=>{});
      state.start = new Promise((resolve,reject)=>Object.assign(state,{resolve,reject}));
    }
    if (!state.id) {
      state.id = ++nextPlayer;
      pendingPlayers.set(state.id,state);
      control(state,"Loading…");
      announce(state.el,"Loading "+label(state.el));
      // Give the first paint and its local references a turn before autoplay.
      requestAnimationFrame(()=>requestAnimationFrame(()=>{
        if (!pendingPlayers.has(state.id)) return;
        if (state.id > 64 || state.url.length > 3072)
          return playerReply({player:state.id,error:"This file couldn’t be loaded."});
        send({player:state.id,url:state.url.trim()});
      }));
    }
    return state.start;
  }
  function playerReply({player:id,bytes,mime,progress,error}) {
    const state = pendingPlayers.get(id);
    if (!state) return;
    if (progress) {
      if (state.control) state.control.textContent = progress;
      return;
    }
    pendingPlayers.delete(id);
    if (error) {
      failure(state,error);
      state.error = new DOMException(error,"NotSupportedError");
      state.reject?.(state.error);
      state.source.dispatchEvent(new Event("error"));
      return;
    }
    const {el} = state;
    state.objectURL = objectURL(new Blob([bytes],{type:mime}));
    state.blob = state.objectURL + (state.url.match(/#t=[0-9.,:]+$/)?.[0] ?? "");
    if (state.paused) el.autoplay = false;
    announce(el,"Loaded "+label(el));
    el.src = state.blob;
    control(state);
    load.call(el);
    if (state.start) play.call(el).then(state.resolve,state.reject);
  }
  native.play = function() {
    const state = player(this);
    if (state) state.paused = false;
    return state && !state.blob ? requestPlayer(state,true) : play.call(this);
  };
  native.load = function() {
    const state = player(this);
    if (state && !state.blob && !state.error) requestPlayer(state,false);
    else load.call(this);
  };
  native.pause = function() {
    const state = player(this);
    if (state && !state.blob) state.paused = true;
    if (state && !state.blob && state.start) {
      state.reject(new DOMException("Paused","AbortError"));
      state.start = null;
    }
    pause.call(this);
  };
  function hidden(el) {
    return el.checkVisibility ? !el.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})
      : getComputedStyle(el).visibility !== "visible" || getComputedStyle(el).opacity === "0";
  }
  function failure(state,words) {
    const {el} = state;
    control(state,words);
    if (!state.control || state.control.style.display === "none") send({miss:true});
    announce(el,label(el)+". "+words);
  }
  // The browser attempts the original relative URL before the port
  // supplies the bytes. Only the result of the replacement reaches authors.
  function mediaError(event) {
    const target = event.target;
    const el = target instanceof HTMLSourceElement ? target.parentElement : target;
    if (!(el instanceof HTMLMediaElement)) return;
    const state = player(el);
    if (!event.isTrusted) return;
    if (!state || (target !== el && !localMedia(target.getAttribute("src")))) {
      const url = target.getAttribute("src");
      if (url && !/^\s*(data:|blob:|#)/i.test(url)) send({miss:true});
      return;
    }
    if (!state.blob || target !== el || !el.error) event.stopImmediatePropagation();
    else failure(state,"This file couldn’t be loaded.");
  }
  addEventListener("error",mediaError,true);
  new MutationObserver(changes=>{
    const changed = new Set();
    if (changes.some(change=>change.removedNodes.length)) {
      for (const state of players.values()) if (state.connected && !state.el.isConnected) release(state);
    }
    for (const {target,addedNodes,attributeName} of changes) {
      if (target instanceof HTMLMediaElement) changed.add(target);
      if (target instanceof HTMLSourceElement && target.parentElement instanceof HTMLMediaElement) changed.add(target.parentElement);
      for (const node of addedNodes) if (node.nodeType === 1) {
        if (node instanceof HTMLMediaElement) changed.add(node);
        for (const el of node.querySelectorAll("video,audio")) changed.add(el);
      }
      if (attributeName === "controls") {
        const state = players.get(target);
        if (state && !state.id) control(state);
      }
    }
    for (const el of changed) {
      if (!el.isConnected) continue;
      const state = player(el);
      if (state && !state.connected) {
        state.connected = true;
        state.watch?.disconnect();
        el.removeEventListener("error",mediaError,true);
        control(state,state.error?.message ?? (pendingPlayers.has(state.id) ? "Loading…" : null));
      }
      if (state && !state.blob && el.autoplay) requestPlayer(state,!state.paused)?.catch(()=>{});
    }
  }).observe(document,{subtree:true,childList:true,attributes:true,attributeFilter:["src","type","controls","autoplay"]});
  port1.onmessage = event => {
    const data = readData(event);
    if (typeof data.dark === "boolean") {
      dark = data.dark;
      for (const {control} of players.values()) control?.setAttribute("data-chord-control",dark ? "dark" : "light");
      return;
    }
    if (data.player) return playerReply(data);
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
    if (target instanceof HTMLImageElement && /^(data:|blob:)/i.test(target.src)) send({miss:true});
  }, true);
  addEventListener("securitypolicyviolation", ({effectiveDirective,blockedURI}) => {
    if (effectiveDirective === "media-src") return;
    // The first browser request for a local file can race the observer.
    if (!/^(img|font|style)-src/.test(effectiveDirective) ||
        !blockedURI.startsWith(location.ancestorOrigins?.[0] + "/") && !/^(chordpage:|http:\/\/chordpage\.localhost|about:)/.test(blockedURI)) send({miss:true});
  });
  addEventListener("DOMContentLoaded", remeasure);
  // Tells once what the page holds is on screen: fitted to the width, with
  // its embedded typefaces and the embedded pictures in view. One that takes
  // too long to read holds up nothing.
  addEventListener("DOMContentLoaded", async () => {
    const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
    const held = src => /^(data|blob):/i.test(src);
    await frame();
    const inView = [...document.querySelectorAll("img,video[poster]")].filter(el => {
      const box = el.getBoundingClientRect();
      return box.bottom > 0 && box.top < innerHeight && held(el.matches("img") ? el.src : el.poster);
    }).map(el => {
      if (el.matches("img")) return el.decode();
      const poster = new Image();
      poster.src = el.poster;
      return poster.decode();
    });
    await Promise.race([Promise.allSettled([document.fonts.ready, ...inView]), new Promise(resolve => setTimeout(resolve, 2000))]);
    await frame();
    await frame();
    send({drawn:true});
  });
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
    placePlayers();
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
