import { Parser } from "htmlparser2";
import { SvelteMap } from "svelte/reactivity";

export const appFrames = Symbol("MCP app frames");

/** Rows with a live sandbox stay mounted. Releasing a slot never starts
    another app, even if the old row comes back into view. */
export class AppFrames {
  private running = new Set<() => void>();

  thread() {
    const rows = new SvelteMap<() => void, string>();
    return {
      rows: () => new Set(rows.values()),
      keep: (row: string, close: () => void, automatic = false) => {
        if (this.running.size >= 3) {
          if (automatic) return undefined;
          this.running.values().next().value?.();
        }
        this.running.add(close);
        rows.set(close, row);
        return () => {
          this.running.delete(close);
          rows.delete(close);
        };
      },
    };
  }
}

export const windowFrames = new AppFrames();
export const appVisible = Symbol("MCP app visibility");
export const appSession = Symbol("MCP app session");
export interface View {
  title?: string | null;
  html: string;
  input: unknown;
  result: unknown;
  tools: string[];
}

/** Display only: routing always uses the original identifier. */
export function appServerName(name: string, limit = 80): string {
  let out = "";
  for (const char of name) {
    const shown = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]/u.test(char)
      ? `⟨U+${char.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}⟩` : char;
    if (out.length + shown.length > limit) return out + "…";
    out += shown;
  }
  return out;
}

type Id = string | number;
export interface Pending {
  id: Id;
  name: string;
  arguments: object;
}

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && Object.getPrototypeOf(value) === Object.prototype;
}

// Structured clone can carry cycles, shared subtrees and non-JSON values.
// Bound the walk before stringifying anything for the approval prompt.
function bounded(value: unknown): boolean {
  let left = 16000;
  const seen = new Set<object>();
  function visit(item: unknown, depth: number): boolean {
    if (--left < 0 || depth > 32) return false;
    if (typeof item === "string") return (left -= item.length) >= 0;
    if (item === null || typeof item === "boolean" || Number.isFinite(item)) return true;
    if (!record(item) && !Array.isArray(item)) return false;
    if (seen.has(item) || (Array.isArray(item) && item.length > left)) return false;
    seen.add(item);
    for (const key in item) {
      if ((left -= key.length) < 0 || !visit((item as Record<string, unknown>)[key], depth + 1)) return false;
    }
    return true;
  }
  return visit(value, 0);
}

/** Runs inside the relay too, before a child payload is copied to the window. */
export function appMessage(data: unknown): boolean {
  let left = 16000;
  const seen = new Set<object>();
  const object = (v: unknown): v is Record<string, unknown> =>
    v !== null && typeof v === "object" && Object.getPrototypeOf(v) === Object.prototype;
  function visit(v: unknown, depth: number): boolean {
    if (--left < 0 || depth > 32) return false;
    if (typeof v === "string") return (left -= v.length * 3) >= 0;
    if (v === null || typeof v === "boolean" || typeof v === "number" && Number.isFinite(v)) return true;
    if (!object(v) && !Array.isArray(v)) return false;
    if (seen.has(v) || (Array.isArray(v) && v.length > left)) return false;
    seen.add(v);
    for (const key in v) {
      if ((left -= key.length * 3) < 0 || !visit((v as Record<string, unknown>)[key], depth + 1)) return false;
    }
    return true;
  }
  if (!object(data) || !visit(data, 0) || data.jsonrpc !== "2.0") return false;
  if (data.id === "close" && data.method === undefined) return object(data.result);
  if (data.id !== undefined && !(typeof data.id === "string" && data.id.length <= 128 ||
    typeof data.id === "number" && Number.isSafeInteger(data.id))) return false;
  const params = data.params;
  switch (data.method) {
    case "ui/initialize": return data.id !== undefined && object(params) &&
      typeof params.protocolVersion === "string" && object(params.appInfo) &&
      typeof params.appInfo.name === "string" && typeof params.appInfo.version === "string" && object(params.appCapabilities);
    case "ui/notifications/initialized": return data.id === undefined;
    case "ui/notifications/size-changed": return data.id === undefined && object(params) &&
      typeof params.height === "number" && Number.isFinite(params.height);
    case "tools/call": return data.id !== undefined && object(params) && typeof params.name === "string" &&
      /^[A-Za-z0-9_.-]{1,128}$/.test(params.name) && (params.arguments === undefined || object(params.arguments));
    default: return false;
  }
}

export function bridge(view: View, send: (message: object) => void, ready: () => void,
  resize: (height: number) => void, ask: (request: Pending) => void) {
  let phase: "new" | "initializing" | "ready" | "closed" = "new";
  let waiting: Pending | null = null;
  const reply = (id: Id, result: unknown) => send({ jsonrpc: "2.0", id, result });
  const reject = (id: Id, code = -32601) =>
    send({ jsonrpc: "2.0", id, error: { code, message: "Request refused" } });
  const notify = (name: string, params: unknown) =>
    send({ jsonrpc: "2.0", method: "ui/notifications/" + name, params });
  return {
    receive(data: unknown) {
      if (!appMessage(data) || !record(data) || data.jsonrpc !== "2.0" || phase === "closed") return;
      const { id, method, params } = data;
      if (typeof method !== "string") return;
      if (id === undefined) {
        if (phase === "initializing" && method === "ui/notifications/initialized") {
          phase = "ready";
          notify("tool-input", { arguments: view.input });
          notify("tool-result", view.result);
          ready();
        } else if (phase === "ready" && method === "ui/notifications/size-changed" &&
          record(params) && typeof params.height === "number" && Number.isFinite(params.height))
          resize(Math.min(600, Math.max(120, Math.ceil(params.height))));
        return;
      }
      if (!(typeof id === "string" && id.length <= 128 || typeof id === "number" && Number.isSafeInteger(id))) return;
      if (phase === "new" && method === "ui/initialize" && record(params) &&
        typeof params.protocolVersion === "string" && record(params.appInfo) &&
        typeof params.appInfo.name === "string" && typeof params.appInfo.version === "string" &&
        record(params.appCapabilities) && (params.appCapabilities.availableDisplayModes === undefined ||
          Array.isArray(params.appCapabilities.availableDisplayModes) &&
          params.appCapabilities.availableDisplayModes.includes("inline"))) {
        phase = "initializing";
        reply(id, { protocolVersion: "2026-01-26", hostInfo: { name: "Chord", version: "1" },
          hostCapabilities: view.tools.length ? { serverTools: {} } : {},
          hostContext: { displayMode: "inline", availableDisplayModes: ["inline"],
            theme: document.documentElement.dataset.theme ?? (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light") } });
      } else if (phase === "ready" && method === "tools/call" && !waiting && record(params) &&
        typeof params.name === "string" && view.tools.includes(params.name) &&
        (params.arguments === undefined || record(params.arguments))) {
        try {
          const args = params.arguments ?? {};
          if (!bounded(args)) return reject(id, -32602);
          const raw = JSON.stringify(args);
          if (new TextEncoder().encode(raw).length > 16000 || /[\u202a-\u202e\u2066-\u2069]/u.test(raw))
            return reject(id, -32602);
          waiting = { id, name: params.name, arguments: JSON.parse(raw) };
          ask(waiting);
        } catch { reject(id, -32602); }
      } else reject(id);
    },
    finish(result?: unknown) {
      if (!waiting || phase !== "ready") return;
      if (result === undefined) reject(waiting.id, -32000);
      else reply(waiting.id, result);
      waiting = null;
    },
    close() {
      if (phase !== "ready") return;
      send({ jsonrpc: "2.0", method: "ui/resource-teardown", id: "close", params: {} });
      phase = "closed";
    },
  };
}

// frame-src does not prevent scripts running in nested srcdoc documents.
// The inherited policy admits only the bootstrap and exact script bodies
// that check it ran in this realm. A nonce in the app DOM could be copied.
async function guardedScripts(html: string, bootstrap: string) {
  const sources = [bootstrap];
  const parts: string[] = [];
  let from = 0;
  let start = -1;
  const parser = new Parser({
    onopentag(tag, attrs) {
      if (tag === "script" && !("src" in attrs) &&
        (!attrs.type || /^(module|(?:text|application)\/(?:java|ecma)script)$/i.test(attrs.type.trim())))
        start = parser.endIndex + 1;
    },
    onclosetag(tag) {
      if (tag !== "script" || start < 0) return;
      const script = "if(window.__chordSandbox!==true)throw 0;\n" + html.slice(start, parser.startIndex);
      parts.push(html.slice(from, start), script);
      sources.push(script);
      from = parser.startIndex;
      start = -1;
    },
  });
  parser.end(html);
  parts.push(html.slice(from));
  const hashes = await Promise.all(sources.map(async source => {
    const bytes = new TextEncoder().encode(source.replace(/\r\n?/g, "\n"));
    const hash = await crypto.subtle.digest("SHA-256", bytes);
    return `'sha256-${btoa(String.fromCharCode(...new Uint8Array(hash)))}'`;
  }));
  return `<meta http-equiv="Content-Security-Policy" content="script-src ${hashes.join(" ")}">` +
    `<script>${bootstrap}</script>` + parts.join("");
}

/** Only the trusted outer document forwards messages from its own app.
    Both layers enforce the same policy, even for a complete HTML document. */
export async function appDocument(html: string, name = "MCP app"): Promise<string> {
  const policy = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; " +
    "img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; " +
    "webrtc 'block'; frame-src 'none'; worker-src 'none'; base-uri 'none'; form-action 'none'";
  const attribute = (text: string) => text.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
  const head = `<meta http-equiv="x-dns-prefetch-control" content="off"><meta name="color-scheme" content="light dark"><meta http-equiv="Content-Security-Policy" content="${attribute(policy)}"><meta name="referrer" content="no-referrer">`;
  // Keep scripted focus inside an already focused app. Chromium also
  // scrolls every ancestor by default, including the thread.
  const controls = `(()=>{
    if (window.parent.parent !== window.top) return;
    for (const key of ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel",
      "RTCDataChannelEvent", "RTCDtlsTransport", "RTCIceTransport", "RTCSctpTransport",
      "RTCRtpTransport", "RTCQuicTransport", "RTCTransport"]) {
      Object.defineProperty(window, key, {value: undefined, writable: false, configurable: false});
    }
    // Only this first script holds the sending port. Bind the native methods
    // before page code can change them. Events never bubble across frames.
    const {port1, port2} = new MessageChannel();
    const send = port1.postMessage.bind(port1);
    const stamp = Object.getOwnPropertyDescriptor(Event.prototype, "timeStamp").get;
    const time = Function.prototype.call.bind(stamp);
    const origin = performance.timeOrigin;
    let pressed = 0;
    const press = event => {
      if (event.isTrusted) pressed = origin + time(event);
    };
    let check = 0;
    port1.onmessage = () => send({check: ++check, pressed});
    addEventListener("pointerdown", press, true);
    addEventListener("mousedown", press, true);
    parent.postMessage("app-input", "*", [port2]);
    // The app communicates with the relay only through postMessage.
    // Keep source === parent for bridge clients, without giving focus
    // to the relay even for the duration of a round trip.
    const relay = parent;
    const host = Object.freeze({postMessage: relay.postMessage.bind(relay), focus() {}});
    const define = Object.defineProperty;
    addEventListener("message", event => {
      if (event.source === relay) define(event, "source", {value: host});
    }, true);
    define(window, "parent", {value: host, configurable: false, writable: false});
    window.focus = () => {};
    const focused = document.hasFocus.bind(document);
    for (const type of [HTMLElement, SVGElement, window.MathMLElement]) {
      const focus = type?.prototype.focus;
      if (focus) type.prototype.focus = function(options) {
        if (focused()) focus.call(this, {...options, preventScroll: true});
      };
    }
    // A native focusing step can receive keys before the window can
    // restore focus across processes. Show dialogs without that step.
    for (const method of ["show", "showModal"]) {
      const show = HTMLDialogElement.prototype[method];
      HTMLDialogElement.prototype[method] = function() {
        if (focused() || this.inert) return show.call(this);
        this.inert = true;
        try { return show.call(this); }
        finally { this.inert = false; }
      };
    }
    const cancel = Function.prototype.call.bind(Event.prototype.preventDefault);
    const closest = Function.prototype.call.bind(Element.prototype.closest);
    addEventListener("click", event => {
      if (!event.isTrusted && !focused() && event.target instanceof Element && closest(event.target, "label"))
        cancel(event);
    }, true);
    // Native select() can take focus without calling HTMLElement.focus.
    for (const prototype of [HTMLInputElement.prototype, HTMLTextAreaElement.prototype]) {
      const select = prototype.select;
      prototype.select = function() {
        if (focused()) select.call(this);
      };
    }
    const scroll = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = function(options) {
      const align = typeof options === "boolean" ? {block: options ? "start" : "end"} : options;
      scroll.call(this, {...align, container: "nearest"});
    };
    if (Element.prototype.scrollIntoViewIfNeeded) {
      Element.prototype.scrollIntoViewIfNeeded = function(center = true) {
        const box = this.getBoundingClientRect();
        const block = center && (box.top < 0 || box.bottom > innerHeight) ? "center" : "nearest";
        const inline = center && (box.left < 0 || box.right > innerWidth) ? "center" : "nearest";
        scroll.call(this, {block, inline, container: "nearest"});
      };
    }
    Object.defineProperty(window, "__chordSandbox", {value: true});
  })();`;
  const content = await guardedScripts(html, controls);
  const relay = `const valid = ${appMessage.toString()};
  addEventListener("securitypolicyviolation", e=>{
    if(e.effectiveDirective==="frame-src")parent.postMessage("navigation-blocked","*");
  });
  let connected = false;
  addEventListener("message",e=>{
    const child=document.querySelector("iframe")?.contentWindow;
    if(!child)return;
    if(e.source===parent)child.postMessage(e.data,"*");
    else if(e.source===child && e.origin==="null"){
      if(!connected && e.data==="app-input" && e.ports.length===1){
        connected=true;
        parent.postMessage("app-input","*",[e.ports[0]]);
      } else if(valid(e.data))parent.postMessage(e.data,"*");
    }
  });`;
  return `<!doctype html>${head}<style>body{margin:0}iframe{display:block;width:100%;height:100vh;border:0}</style><script>${relay}</script><iframe sandbox="allow-scripts" allow="focus-without-user-activation 'none'" title="${attribute(name)}" srcdoc="${attribute("<!doctype html>"+head+content)}"></iframe>`;
}
