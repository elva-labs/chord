// Wry runs document-start scripts in subframes on Android. Keep the
// invoke key inside the main document's closure, including for channel
// fetches which Tauri exempts from its ordinary command ACL.
if (window === window.top) {
  (() => {
    const key = __INVOKE_KEY__;
    Object.defineProperty(window.__TAURI_INTERNALS__, "postMessage", {
      value(message) {
        const options = { ...message.options, customProtocolIpcBlocked: true };
        window.ipc.postMessage(JSON.stringify(
          { ...message, options, __TAURI_INVOKE_KEY__: key },
          (_, value) => {
            if (value instanceof Map) return Object.fromEntries(value);
            if (value instanceof ArrayBuffer) return Array.from(new Uint8Array(value));
            if (value instanceof Uint8Array) return Array.from(value);
            return value?.__TAURI_TO_IPC_KEY__ instanceof Function ? value.__TAURI_TO_IPC_KEY__() : value;
          }
        ));
      }
    });
  })();
}
