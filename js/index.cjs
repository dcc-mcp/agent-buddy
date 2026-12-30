"use strict";

const net = require("node:net");
const os = require("node:os");

const PROTOCOL_VERSION = 2;
const MAX_FRAME_BYTES = 262144;
const DEFAULT_QUERY_TIMEOUT_MS = 200;
const DEFAULT_YIELD_TIMEOUT_MS = 15;
const DEFAULT_YIELD_TTL_MS = 500;
const ENV_ENDPOINT = "AGENT_BUDDY_ENDPOINT";
const ENV_DISABLE = "AGENT_BUDDY_DISABLE";
const DEFAULT_ENDPOINT = process.platform === "win32"
  ? "\\\\.\\pipe\\agent-buddy-v1" : "~/.dcc-mcp/buddy.sock";

function tags(...values) {
  return Object.freeze(Object.fromEntries(values.map(v => [v.toUpperCase(), v])));
}
const BuddyRole = tags("lead", "model", "rig", "skin", "anim", "param", "lookdev", "code");
const BuddyStatus = tags("idle", "capture", "search", "busy", "waiting", "connecting", "done", "failed");
const OravPhase = tags("observe", "reflect", "act", "verify");
const BuddyGesture = tags("wave", "nod", "shake", "jump", "spin", "bow", "cheer", "think", "love", "shrug", "sleep", "wake", "attention", "run", "dash", "brake", "search", "code", "click", "delete", "clean", "tweak", "keyframe", "build", "read", "oops", "stretch", "yawn", "takeover", "queue", "capture", "verify", "pause", "resume");
const SEMANTIC_ACTIONS = Object.freeze({
  "search": "search",
  "web_search": "search",
  "grep": "search",
  "find": "search",
  "lookup": "search",
  "browse": "read",
  "open_url": "read",
  "navigate": "read",
  "read": "read",
  "read_file": "read",
  "inspect": "read",
  "click": "click",
  "press": "click",
  "tap": "click",
  "select": "click",
  "type": "code",
  "edit": "code",
  "write": "code",
  "code": "code",
  "refactor": "code",
  "run": "run",
  "execute": "run",
  "run_script": "run",
  "launch": "run",
  "accelerate": "dash",
  "speed_up": "dash",
  "batch": "dash",
  "upload": "dash",
  "download": "dash",
  "handoff": "dash",
  "transfer": "dash",
  "takeover": "takeover",
  "human_takeover": "takeover",
  "human_control": "takeover",
  "queue": "queue",
  "queued": "queue",
  "capture": "capture",
  "screenshot": "capture",
  "verify": "verify",
  "readback": "verify",
  "pause": "pause",
  "paused": "pause",
  "resume_work": "resume",
  "slow_down": "brake",
  "settle": "brake",
  "wait": "brake",
  "delete": "delete",
  "remove": "delete",
  "uninstall": "delete",
  "discard": "delete",
  "clean": "clean",
  "cleanup": "clean",
  "prune": "clean",
  "tidy": "clean",
  "format": "clean",
  "lint": "clean",
  "tweak": "tweak",
  "set_param": "tweak",
  "adjust": "tweak",
  "tune": "tweak",
  "keyframe": "keyframe",
  "set_key": "keyframe",
  "animate": "keyframe",
  "build": "build",
  "compile": "build",
  "bake": "build",
  "render": "build",
  "simulate": "build",
  "install": "build",
  "think": "think",
  "plan": "think",
  "reason": "think",
  "error": "oops",
  "fail": "oops",
  "retry": "oops",
  "oops": "oops",
  "success": "cheer",
  "done": "cheer",
  "complete": "cheer",
  "rest": "sleep",
  "sleep": "sleep",
  "wake": "wake",
  "resume": "resume",
  "stretch": "stretch",
  "warmup": "stretch",
  "yawn": "yawn",
  "break": "yawn",
  "greet": "wave",
  "hello": "wave",
  "confirm": "nod",
  "approve": "nod",
  "reject": "shake",
  "deny": "shake",
  "unsure": "shrug",
  "ask": "shrug",
  "thank": "bow",
  "notify": "attention",
  "need_input": "attention",
  "like": "love",
});

const eventTypes = new Set(["session_start", "session_end", "status", "interaction", "orav", "focus", "spotlight", "express"]);

function setting(name) {
  const suffix = name.slice("AGENT_BUDDY_".length);
  return process.env[name]?.trim() || process.env[`DCC_BUDDY_${suffix}`]?.trim();
}

// Keep the *bytes* identical to Rust expand_tilde(); path.normalize()/join()
// would silently change the fallback digest for paths containing '..' or '//'.
function resolveEndpoint(endpoint) {
  let value = endpoint?.trim() || setting(ENV_ENDPOINT) || DEFAULT_ENDPOINT;
  const tmp = os.tmpdir().replace(/[/\\]+$/, "");
  if (value.startsWith("~/")) {
    const base = ["HOME", "USERPROFILE", "XDG_RUNTIME_DIR"]
      .map(key => process.env[key]?.trim().replace(/[/\\]+$/, "")).find(Boolean);
    const rest = value.slice(2);
    value = base ? `${base}/${rest}` : `${tmp}/${rest.replace(/^\.+/, "")}`;
  }
  if (process.platform !== "win32" && !value.startsWith("\\\\.\\pipe\\") && Buffer.byteLength(value) > 103) {
    let hash = 0xcbf29ce484222325n;
    for (const byte of Buffer.from(value)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 0x100000001b3n);
    const name = `agent-buddy-${hash.toString(16).padStart(16, "0")}.sock`;
    const candidate = `${tmp}/${name}`;
    return Buffer.byteLength(candidate) <= 103 ? candidate : `/tmp/${name}`;
  }
  return value;
}

function connect(endpoint) {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection({ path: endpoint });
    const timer = setTimeout(() => socket.destroy(new Error("IPC connection timed out")), 500);
    socket.once("error", reject);
    socket.once("close", () => clearTimeout(timer));
    socket.once("connect", () => {
      clearTimeout(timer);
      const client = new BuddyClient(endpoint, socket);
      socket.removeListener("error", reject);
      socket.unref(); // Optional telemetry must not keep a CLI process alive.
      resolve(client);
    });
  });
}

const isTag = (table, value) => typeof value === "string" && table[value.toUpperCase()] === value;
const uint = value => Number.isSafeInteger(value) && value >= 0;

class BuddyClient {
  constructor(endpoint = null, socket = null) {
    this._endpoint = endpoint;
    this._socket = socket;
    this._nextToken = 1;
    this._pending = new Map();
    this._buffer = "";
    if (socket) {
      socket.setEncoding("utf8"); // preserves multi-byte characters split across chunks
      socket.on("data", data => this._read(data));
      socket.on("error", () => socket.destroy());
      socket.once("close", () => this._disconnect());
    }
  }

  static noop() { return new BuddyClient(); }

  static async tryConnect(endpoint) {
    if (/^(1|true|yes|on)$/i.test(setting(ENV_DISABLE) || "")) return BuddyClient.noop();
    const raw = endpoint?.trim() || setting(ENV_ENDPOINT) || DEFAULT_ENDPOINT;
    if (/^[a-z][a-z\d+.-]*:\/\//i.test(raw)) return BuddyClient.noop();
    const target = resolveEndpoint(raw);
    if (process.platform === "win32" && !/^\\\\\.\\pipe\\.+/i.test(target)) return BuddyClient.noop();
    try { return await connect(target); } catch { return BuddyClient.noop(); }
  }

  get endpoint() { return this._endpoint; }
  get isConnected() { return Boolean(this._socket?.writable && !this._socket.destroyed); }

  close() {
    // Flush already accepted frames; the peer closes its half on EOF.
    this._socket?.end();
    this._disconnect();
  }

  _disconnect() {
    this._socket = null;
    this._buffer = "";
    for (const pending of this._pending.values()) pending.finish(null);
  }

  _read(chunk) {
    this._buffer += chunk;
    let end;
    while ((end = this._buffer.indexOf("\n")) !== -1) {
      const line = this._buffer.slice(0, end);
      this._buffer = this._buffer.slice(end + 1);
      if (Buffer.byteLength(line) + 1 > MAX_FRAME_BYTES) return this._socket?.destroy();
      let ack;
      try { ack = JSON.parse(line); } catch { continue; }
      const pending = this._pending.get(ack?.pong ?? ack?.token);
      // Ignore unsolicited and stale ACKs, including late replies after a timeout.
      if (pending && ack[pending.key] === pending.token) pending.finish(ack);
    }
    if (Buffer.byteLength(this._buffer) >= MAX_FRAME_BYTES) this._socket?.destroy();
  }

  _write(command) {
    if (!this.isConnected || this._socket.writableNeedDrain) return false;
    try {
      const frame = JSON.stringify(command) + "\n";
      if (Buffer.byteLength(frame) > MAX_FRAME_BYTES) return false;
      this._socket.write(frame); // even a false return means this frame was queued
      return true;
    } catch { return false; }
  }

  _request(command, key, timeoutMs) {
    if (!this.isConnected || !uint(timeoutMs)) return Promise.resolve(null);
    return new Promise(resolve => {
      const token = command.token;
      const finish = ack => {
        clearTimeout(timer);
        this._pending.delete(token);
        resolve(ack);
      };
      const timer = setTimeout(() => finish(null), Math.min(timeoutMs, 0x7fffffff));
      this._pending.set(token, { token, key, finish });
      if (!this._write(command)) finish(null);
    });
  }

  emit(event) {
    if (!this.isConnected || !eventTypes.has(event?.type)) return false;
    return this._write({ cmd: "emit", protocol_version: PROTOCOL_VERSION, event });
  }

  sessionStart(session, role = BuddyRole.LEAD, label = session, { parent, dccType, target } = {}) {
    if (typeof session !== "string" || !isTag(BuddyRole, role) || typeof label !== "string") return false;
    return this.emit({ type: "session_start", session, role, label, parent, dcc_type: dccType, target });
  }

  sessionEnd(session) { return typeof session === "string" && this.emit({ type: "session_end", session }); }

  emitStatus(session, status, options = {}) {
    const { detail, progress, target } = options;
    if (typeof session !== "string" || !isTag(BuddyStatus, status) || (progress !== undefined && !Number.isFinite(progress))) return false;
    const event = { type: "status", session, status, detail, progress, target };
    const kind = Object.hasOwn(options, "toolKind") ? options.toolKind : undefined;
    if (kind === undefined) return this.emit(event);
    if (!this.isConnected || !session.trim() || (kind !== "mcp" && kind !== "cua") ||
        (status !== BuddyStatus.BUSY && status !== BuddyStatus.SEARCH)) return false;
    return this._write({ cmd: "emit", protocol_version: PROTOCOL_VERSION, event, tool_kind: kind });
  }

  emitOrav(session, phase, { ok, detail, target } = {}) {
    if (typeof session !== "string" || !isTag(OravPhase, phase)) return false;
    return this.emit({ type: "orav", session, phase, ok, detail, target });
  }

  /** One-shot companion gesture and/or speech bubble. Presentation only. */
  express(session, gesture = BuddyGesture.WAVE, { text, ttlMs, target } = {}) {
    if (typeof session !== "string" || !isTag(BuddyGesture, gesture)) return false;
    if (text !== undefined && typeof text !== "string") return false;
    if (ttlMs !== undefined && !uint(ttlMs)) return false;
    if (target !== undefined && (target === null || typeof target !== "object")) return false;
    return this.emit({ type: "express", session, gesture, text, ttl_ms: ttlMs, target });
  }

  /** Speech-bubble-only convenience wrapper over `express`. */
  say(session, text, { ttlMs } = {}) {
    if (typeof text !== "string" || !text) return false;
    return this.express(session, BuddyGesture.WAVE, { text, ttlMs });
  }

  /** Agent-attributed UI interaction (click / drag / type / scrub / gizmo / ...). */
  emitInteraction(session, kind, target = {}, phase = "begin") {
    if (typeof session !== "string" || !kind || typeof kind !== "object") return false;
    if (!["begin", "update", "end", "cancel"].includes(phase)) return false;
    return this.emit({ type: "interaction", session, kind, target, phase });
  }

  /** Declare the window / element an agent is focusing. */
  focus(session, target = {}) {
    if (typeof session !== "string") return false;
    return this.emit({ type: "focus", session, target });
  }

  /** Privacy spotlight: keep `focusHwnd` clear and blur the listed windows. */
  spotlight(active, { focusHwnd, blurHwnds } = {}) {
    if (typeof active !== "boolean") return false;
    return this.emit({ type: "spotlight", active, focus_hwnd: focusHwnd, blur_hwnds: blurHwnds });
  }

  /** Body language for a semantic work verb (`search`, `delete`, `keyframe`, ...). */
  act(session, verb, { text, ttlMs, target } = {}) {
    if (typeof verb !== "string") return false;
    const key = verb.trim().toLowerCase().replace(/[-\s]+/g, "_");
    const gesture = SEMANTIC_ACTIONS[key] || (isTag(BuddyGesture, key) ? key : undefined);
    return gesture ? this.express(session, gesture, { text, ttlMs, target }) : false;
  }

  async ping(timeoutMs = DEFAULT_QUERY_TIMEOUT_MS) {
    const ack = await this._request({ cmd: "ping", token: this._nextToken++ }, "pong", timeoutMs);
    return ack?.protocol_version === PROTOCOL_VERSION;
  }

  async query(session, timeoutMs = DEFAULT_QUERY_TIMEOUT_MS) {
    const ack = await this._request({ cmd: "query", protocol_version: PROTOCOL_VERSION,
      token: this._nextToken++, session }, "token", timeoutMs);
    return ack?.snapshot ?? null;
  }

  async yieldOverlay({ hwnd, timeoutMs = DEFAULT_YIELD_TIMEOUT_MS, ttlMs = DEFAULT_YIELD_TTL_MS } = {}) {
    const token = this._nextToken++;
    if (!this.isConnected) return { token, yielded: true, elapsedMs: 0 }; // nothing to hide
    const start = Date.now();
    const ack = await this._request({ cmd: "yield_overlay", protocol_version: PROTOCOL_VERSION,
      token, hwnd, ttl_ms: ttlMs, timeout_ms: timeoutMs }, "token", timeoutMs);
    return { token, yielded: ack?.yielded === true, elapsedMs: ack?.elapsed_ms ?? Date.now() - start };
  }

  restoreOverlay(token) {
    return uint(token) && this._write({ cmd: "restore_overlay", protocol_version: PROTOCOL_VERSION, token });
  }
}

module.exports = {
  BuddyClient, BuddyRole, BuddyStatus, OravPhase, BuddyGesture, SEMANTIC_ACTIONS, DEFAULT_ENDPOINT,
  DEFAULT_QUERY_TIMEOUT_MS, DEFAULT_YIELD_TIMEOUT_MS, DEFAULT_YIELD_TTL_MS, ENV_DISABLE,
  ENV_ENDPOINT, PROTOCOL_VERSION, resolveEndpoint,
};
