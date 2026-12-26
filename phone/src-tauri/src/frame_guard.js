// Android skips the initial empty document. The presented page requires
// Trusted Types to prevent javascript: code from running there.
if (window !== window.top) {
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel",
    "RTCIceTransport", "RTCDtlsTransport", "RTCSctpTransport", "WebTransport"]) {
    try { Object.defineProperty(window, name, {value:undefined, configurable:false}); } catch {}
  }
  for (const name of ["pushState", "replaceState", "go", "back", "forward"]) {
    Object.defineProperty(History.prototype, name, {value() {}, writable:false, configurable:false});
  }
  // Only actual srcdoc documents get a default policy. Initial empty
  // documents must reject javascript: navigations, which a browser can
  // ask this policy about by the sink "Location href".
  if (location.protocol === "about:" && location.pathname === "srcdoc" && !window.trustedTypes?.defaultPolicy) {
    window.trustedTypes?.createPolicy("default", {createHTML:s=>s, createScript:(s,_,sink)=>sink === "Location href" ? null : s, createScriptURL:s=>s});
  }
}
