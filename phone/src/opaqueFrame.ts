/** Only bundled scripts receive the nonce. Content arrives after load as data. */
export function opaqueFrame(frame: HTMLIFrameElement, scripts: string[]) {
  frame.setAttribute("sandbox", "allow-scripts");
  frame.referrerPolicy = "no-referrer";
  const nonce = btoa(String.fromCharCode(...crypto.getRandomValues(new Uint8Array(16))));
  const policy = `default-src 'none'; script-src 'nonce-${nonce}'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'; worker-src 'none'; connect-src 'none'`;
  frame.srcdoc = `<!doctype html><meta http-equiv="Content-Security-Policy" content="${policy}"><meta http-equiv="x-dns-prefetch-control" content="off">` +
    scripts.map(url => `<script nonce="${nonce}" src="${url}"></script>`).join("");
}
