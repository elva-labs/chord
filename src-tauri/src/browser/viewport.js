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
// This state lives in WebKit’s isolated client world. A new document
// gets a new global, and a same-document navigation changes the route.
if (globalThis.chordCrop?.route !== location.href)
  globalThis.chordCrop = {route: location.href, failures: 0};
const crop = globalThis.chordCrop;
if (typeof extended !== "undefined" && extended) {
  if (!safe || geometry !== crop.baseline) {
    crop.failures++;
    safe = false;
  }
} else if (typeof probing === "undefined" || probing) {
  crop.baseline = geometry;
}
safe = safe && crop.failures < 2;
return JSON.stringify({top, safe, areas, geometry, address:location.host,
  title:document.title.slice(0,200), room:limit-top>=innerHeight, bottom:top>=limit-1});
