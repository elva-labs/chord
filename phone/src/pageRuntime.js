// Evaluated as source inside QuickJS. No host functions enter this realm.
const Intl = { NumberFormat: class { format(n) { return String(n); } } };
function atob(input) {
  let bits = 0, count = 0, out = "";
  for (const c of input.replace(/\s|=/g, "")) {
    bits = bits << 6 | "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".indexOf(c);
    count += 6;
    if (count >= 8) out += String.fromCharCode(bits >> (count -= 8) & 255);
  }
  return out;
}

function start(parseHTML, html, width, height) {
  const {document, Event, CustomEvent, HTMLElement, Node} = parseHTML(
    /<html[\s>]/i.test(html) ? html : /<body[\s>]/i.test(html) ? "<html>"+html+"</html>" : "<html><body>"+html+"</body></html>"
  );
  const timers = new Map();
  let next = 0;
  Object.assign(globalThis, {
    document, Event, CustomEvent, HTMLElement, Node, window: globalThis, self: globalThis,
    origin: "null", innerWidth: width, innerHeight: height,
    console: {log(){},warn(){},error(){}},
    addEventListener: document.addEventListener.bind(document),
    removeEventListener: document.removeEventListener.bind(document),
    setTimeout(fn, delay = 0, ...args) {
      timers.set(++next, {fn, args, when: Date.now()+Number(delay)});
      return next;
    },
    clearTimeout(id) { timers.delete(id); },
    requestAnimationFrame(fn) { return setTimeout(fn,16,Date.now()); }
  });
  const ids = new WeakMap();
  let nodes = new Map(), serial = 0, changed = true;
  new document.defaultView.MutationObserver(() => changed = true)
    .observe(document, {subtree:true,childList:true,attributes:true,characterData:true});
  function tree(node, depth) {
    if (depth > 96 || nodes.size >= 6000) throw Error();
    if (node.nodeType === 3) return node.textContent;
    if (node.nodeType !== 1 || node.localName === "script") return null;
    if (!ids.has(node)) ids.set(node, ++serial);
    const id = ids.get(node);
    nodes.set(id,node);
    return [node.localName, id, Array.from(node.attributes, a => [a.name,a.value]),
      Array.from(node.childNodes, child => tree(child,depth+1))];
  }
  return {
    snapshot() {
      if (!changed) return "";
      changed = false;
      nodes = new Map();
      return JSON.stringify(tree(document.documentElement,0));
    },
    run() {
      for (const el of document.querySelectorAll("script:not([src])")) {
        if (!el.type || /^(module|text\/javascript|application\/javascript)$/.test(el.type)) {
          try { (0,eval)(el.textContent); } catch {}
        }
      }
      document.dispatchEvent(new Event("DOMContentLoaded"));
      document.dispatchEvent(new Event("load"));
      changed = true;
    },
    tick() {
      for (const [id,t] of Array.from(timers)) if (t.when <= Date.now()) {
        timers.delete(id);
        t.fn(...t.args);
        changed = true;
      }
    },
    event(id,type,value,checked) {
      const node = nodes.get(id);
      if (!node) return;
      if (value !== undefined) node.value = value;
      if (checked !== undefined) node.checked = checked;
      const event = new Event(type,{bubbles:true});
      node.dispatchEvent(event);
      for (let el=node; el; el=el.parentElement) {
        const code = el.getAttribute("on"+type);
        if (code) Function("event",code).call(el,event);
      }
    }
  };
}
