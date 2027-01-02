const top = Math.round(scrollY);
const limit = Math.max(0, document.scrollingElement?.scrollHeight - innerHeight);
const address = location.host + (location.pathname === "/" ? "" : location.pathname) + location.search + location.hash;
const sensitive = /(?:\d|\.)(?:[dsl]?vh|vmin|vmax)\b/i;
const nodes = document.querySelectorAll("*");
let safe = nodes.length < 2000 && document.scrollingElement?.scrollHeight > innerHeight;
try {
  for (const sheet of [...document.styleSheets, ...document.adoptedStyleSheets]) {
    if (!safe || [...sheet.cssRules].some(rule => sensitive.test(rule.cssText) || /^@(?:import|media)/i.test(rule.cssText))) {
      safe = false;
      break;
    }
  }
} catch { safe = false; }
for (let i = 0; safe && i < nodes.length; i++) {
  const node = nodes[i];
  const style = getComputedStyle(node);
  safe = !sensitive.test(node.getAttribute("style")) && !node.shadowRoot && node.tagName !== "IFRAME" &&
    !["fixed", "sticky"].includes(style.position) &&
    !(node !== document.scrollingElement && /^(auto|scroll)$/.test(style.overflowY) &&
      node.scrollHeight > node.clientHeight);
}
return JSON.stringify({top, safe, address, room: limit - top >= innerHeight, bottom: top >= limit - 1});
