// The browser creates a new global for each document, including nested
// srcdoc and initial empty documents. Run before their first script.
if (window !== window.top) {
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel",
    "RTCIceTransport", "RTCDtlsTransport", "RTCSctpTransport", "WebTransport"]) {
    try { Object.defineProperty(window, name, {value:undefined, configurable:false}); } catch {}
  }
  for (const name of ["pushState", "replaceState", "go", "back", "forward"]) {
    Object.defineProperty(History.prototype, name, {value() {}, writable:false, configurable:false});
  }
}
