// The main webview hosts the app above sandboxed documents. Each nested
// document gets its own globals, including frames created by a page.
if (window !== window.top) {
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "mozRTCPeerConnection",
    "RTCDataChannel", "RTCIceTransport", "RTCDtlsTransport", "RTCSctpTransport", "WebTransport"]) {
    try {
      Object.defineProperty(window, name, { value: undefined, writable: false, configurable: false });
    } catch {}
  }
  // Served documents and srcdoc pages can build markup and run scripts.
  // An initial empty document must reject javascript: even when the
  // webview skips its document-start script.
  if ((location.protocol !== "about:" || location.pathname === "srcdoc") &&
      window.trustedTypes && !window.trustedTypes.defaultPolicy) {
    window.trustedTypes.createPolicy("default", {
      createHTML: value => value,
      createScript: (value, _, sink) => sink === "Location href" ? null : value,
      createScriptURL: value => value,
    });
  }
}
