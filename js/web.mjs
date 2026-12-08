/** Read-only HTTP/SSE observer. No Node imports; usable directly as browser ESM. */
export class WebBodyClient {
  constructor(baseUrl = "http://127.0.0.1:9770") {
    this.baseUrl = baseUrl.replace(/\/+$/, "");
  }

  async _get(path) {
    try {
      const response = await fetch(this.baseUrl + path);
      return response.ok ? await response.json() : null;
    } catch { return null; }
  }

  health() { return this._get("/health"); }
  snapshot() { return this._get("/v1/snapshot"); }

  _listen(name, callback, onError) {
    if (typeof EventSource === "undefined") throw new Error("EventSource is not available in this runtime");
    const source = new EventSource(this.baseUrl + "/v1/events");
    source.addEventListener(name, message => {
      let value;
      try { value = JSON.parse(message.data); } catch { return; }
      callback(value);
    });
    if (onError) source.addEventListener("error", onError);
    return () => source.close();
  }

  subscribe(onEvent, onError) { return this._listen("buddy_event", onEvent, onError); }
  subscribeSnapshots(onSnapshot, onError) { return this._listen("snapshot", onSnapshot, onError); }
}

export { WebBodyClient as WebBuddyClient, WebBodyClient as default };
