// Shared helper for the sandboxed OpenIDEA web-view frames.
// The frame has no direct filesystem, process, network, or IDE API access.
// It can only exchange messages with the WASM plugin through openidea.postMessage.
window.embeddedUi = {
  send(op, payload = {}) {
    window.openidea?.postMessage(JSON.stringify({ op, ...payload }));
  },
  onMessage(handler) {
    window.openidea?.onMessage((raw) => {
      try { handler(JSON.parse(raw)); } catch (error) { console.error(error); }
    });
  }
};
