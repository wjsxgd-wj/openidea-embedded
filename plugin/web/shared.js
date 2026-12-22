// Shared helper for the sandboxed OpenIDEA web-view frames.
// The frame has no direct filesystem, process, network, or IDE API access.
// It can only exchange messages with the WASM plugin through openidea.postMessage.
window.embeddedUi = {
  send(op, payload = {}) {
    if (!window.openidea) {
      console.error("openidea bridge is unavailable in this frame");
      return false;
    }
    window.openidea.postMessage(JSON.stringify({ op, ...payload }));
    return true;
  },
  onMessage(handler) {
    window.openidea?.onMessage((raw) => {
      try { handler(JSON.parse(raw)); } catch (error) { console.error(error); }
    });
  }
};
