import library from "mermaid/dist/mermaid.min.js?url";
import boot from "./diagram.js?url&no-inline";

/** Only the two bundled scripts carry the nonce. The opaque frame cannot
    reach the app or load a diagram's external resources. Its output is
    an image, so SVG markup never enters the phone's document. */
export function diagrams(node: HTMLElement, dark: boolean, ready?: (image: HTMLImageElement) => void) {
  const blocks = [...node.querySelectorAll<HTMLElement>("pre > code.language-mermaid")].slice(0, 64);
  if (!blocks.length) return;
  const frame = document.createElement("iframe");
  frame.setAttribute("aria-hidden", "true");
  frame.tabIndex = -1;
  frame.sandbox.add("allow-scripts");
  frame.style.cssText = "position:fixed;left:-10000px;top:0;width:1200px;height:800px;visibility:hidden";
  const nonce = btoa(String.fromCharCode(...crypto.getRandomValues(new Uint8Array(16))));
  const policy = `default-src 'none'; script-src 'nonce-${nonce}'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'`;
  frame.srcdoc = `<!doctype html><meta http-equiv="Content-Security-Policy" content="${policy}"><meta http-equiv="x-dns-prefetch-control" content="off">` +
    [library, boot].map(url => `<script nonce="${nonce}" src="${url}"></script>`).join("");
  frame.onload = () => frame.contentWindow?.postMessage({ dark, blocks: blocks.map(code => code.textContent) }, "*");
  function receive(event: MessageEvent) {
    if (!frame.contentWindow || event.source !== frame.contentWindow || !Array.isArray(event.data?.results)) return;
    blocks.forEach((code, index) => {
      const svg = event.data.results[index];
      if (!code.isConnected) return;
      if (typeof svg !== "string") { code.dataset.failed = ""; return; }
      const image = new Image();
      image.alt = code.textContent?.trim().slice(0, 200) || "Diagram";
      image.dataset.testid = "presented-diagram";
      image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
      if (ready) ready(image);
      else {
        image.tabIndex = 0;
        image.setAttribute("role", "button");
        code.parentElement?.replaceWith(image);
      }
    });
    destroy();
  }
  function destroy() {
    window.removeEventListener("message", receive);
    frame.remove();
  }
  window.addEventListener("message", receive);
  document.body.append(frame);
  return destroy;
}
