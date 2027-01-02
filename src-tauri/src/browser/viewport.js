await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
const nodes = document.querySelectorAll("*");
let safe = nodes.length < 2000 && document.scrollingElement?.scrollHeight > innerHeight;
for (let i = 0; safe && i < nodes.length; i++) {
  const node = nodes[i];
  const style = getComputedStyle(node);
  safe = !node.shadowRoot && node.tagName !== "IFRAME" &&
    !["fixed", "sticky"].includes(style.position) &&
    !(node !== document.scrollingElement && /^(auto|scroll)$/.test(style.overflowY) &&
      node.scrollHeight > node.clientHeight);
}
return JSON.stringify({top: Math.round(scrollY), safe});
