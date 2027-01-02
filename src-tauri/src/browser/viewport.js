const root = document.scrollingElement;
const top = Math.round(scrollY);
const limit = Math.max(0, root.scrollHeight - innerHeight);
const areas = [];
let safe = limit > 0;
let geometry = root.scrollHeight;
const walker = document.createTreeWalker(document, NodeFilter.SHOW_ELEMENT);
let visited = 0;
for (let node = walker.nextNode(); node; node = walker.nextNode()) {
  if (++visited > 2048) {
    safe = false;
    break;
  }
  if (node === root || !node.getClientRects().length) continue;
  const rect = node.getBoundingClientRect();
  if (!rect.width || !rect.height) continue;
  const style = getComputedStyle(node);
  if (style.visibility === "hidden") continue;
  if (style.position === "sticky" || style.position === "fixed") safe = false;
  // Compare rendered boxes before and after extending the viewport.
  for (const n of [rect.height, rect.width, rect.top + scrollY])
    geometry = (Math.imul(geometry,31) + Math.round(n)) | 0;
  if (/^(auto|scroll)$/.test(style.overflowY) && node.scrollHeight > node.clientHeight) {
    safe = false;
    if (rect.bottom > 0 && rect.top < innerHeight && areas.length < 48)
      areas.push({left:rect.left/innerWidth,right:rect.right/innerWidth,
        start:rect.top/innerWidth,end:rect.bottom/innerWidth,up:node.scrollTop>0,
        down:node.scrollTop+node.clientHeight<node.scrollHeight-1});
  }
}
// Scroll-driven history updates stay on the same layout. A new document
// has its own isolated global, even when it has the same address.
globalThis.followScroll?.();
const previous = globalThis.chordCrop;
if (!previous || (previous.route !== location.href && previous.top === top))
  globalThis.chordCrop = { failures: 0 };
const crop = globalThis.chordCrop;
crop.top = top;
crop.route = location.href;
const loaded = document.readyState === "complete";
if (typeof extended !== "undefined" && extended) {
  if (!safe || geometry !== crop.baseline) {
    if (loaded && crop.loaded) crop.failures++;
    safe = false;
  }
} else if (typeof probing === "undefined" || probing) {
  crop.loaded = loaded;
  crop.baseline = geometry;
}
safe = safe && loaded && crop.failures < 2;
return JSON.stringify({top, safe, areas, geometry, address:location.host,
  title:document.title.slice(0,200), room:limit-top>=innerHeight, bottom:top>=limit-1});
