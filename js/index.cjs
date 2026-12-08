"use strict";

const net = require("node:net");
const os = require("node:os");
const path = require("node:path");

const PROTOCOL_VERSION = 1;
const ENV_ENDPOINT = "AGENT_BUDDY_ENDPOINT";
const ENV_DISABLE = "AGENT_BUDDY_DISABLE";
const DEFAULT_YIELD_TIMEOUT_MS = 15;
const DEFAULT_YIELD_TTL_MS = 500;
const DEFAULT_ENDPOINT =
  process.platform === "win32"
    ? "\\\\.\\pipe\\agent-buddy-v1"
    : "~/.agent-buddy/buddy.sock";

const BuddyPhase = Object.freeze({
  STANDBY: "standby",
  OBSERVE: "observe",
  REFLECT: "reflect",
  ACT: "act",
  VERIFY: "verify",
});

const BuddyMood = Object.freeze({
  IDLE: "idle",
  CURIOUS: "curious",
  FOCUSED: "focused",
  SUCCESS: "success",
  WARNING: "warning",
  ERROR: "error",
});

function expandTilde(endpoint) {
  if (endpoint.startsWith("~/")) {
    return path.join(os.homedir(), endpoint.slice(2));
  }
  return endpoint;
}

function resolveEndpoint() {
  const raw = (process.env[ENV_ENDPOINT] || "").trim();
  const target = raw || DEFAULT_ENDPOINT;
  return expandTilde(target);
}

function isDisabledByEnv() {
  const val = (process.env[ENV_DISABLE] || "").trim().toLowerCase();
  return val === "1" || val === "true" || val === "yes";
}

function parseTcpEndpoint(endpoint) {
  if (!endpoint.toLowerCase().startsWith("tcp://")) {
    return null;
  }
  const rest = endpoint.slice(6);
  let host;
  let portStr;
  if (rest.startsWith("[")) {
    const closeIdx = rest.indexOf("]:");
    if (closeIdx === -1) {
      throw new Error(`Invalid TCP endpoint: ${endpoint}`);
    }
    host = rest.slice(1, closeIdx);
    portStr = rest.slice(closeIdx + 2);
  } else {
    const colonIdx = rest.lastIndexOf(":");
    if (colonIdx === -1) {
      throw new Error(`Invalid TCP endpoint: ${endpoint}`);
    }
    host = rest.slice(0, colonIdx);
    portStr = rest.slice(colonIdx + 1);
  }
  const port = Number.parseInt(portStr, 10);
  if (!host || !Number.isFinite(port) || port <= 0 || port > 65535) {
    throw new Error(`Invalid TCP endpoint: ${endpoint}`);
  }
  return { host, port };
}

function connectSocket(endpoint, connectTimeoutMs = 500) {
  return new Promise((resolve, reject) => {
    let sock;
    try {
      const tcp = parseTcpEndpoint(endpoint);
      sock = tcp
        ? net.createConnection({ host: tcp.host, port: tcp.port })
        : net.createConnection({ path: endpoint });
    } catch (err) {
      reject(err);
      return;
    }

    let settled = false;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        sock.destroy();
        reject(new Error("connect timeout"));
      }
    }, connectTimeoutMs);

    sock.once("connect", () => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        if (typeof sock.setNoDelay === "function") {
          sock.setNoDelay(true);
        }
        // Do not keep Node.js event loop alive solely for the visualization link.
        sock.unref();
        resolve(sock);
      }
    });

    sock.once("error", (err) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        sock.destroy();
        reject(err);
      }
    });
  });
}

function activityId(value) {
  return typeof value === "string" && value.length <= 128 && value.trim().length > 0 &&
    Buffer.byteLength(value, "utf8") <= 128;
}

function activityText(value, limit) {
  return value === undefined || (typeof value === "string" && value.length <= limit &&
    Buffer.byteLength(value, "utf8") <= limit);
}

class BuddyClient {
  constructor({ endpoint = null, emitSocket = null, syncSocket = null } = {}) {
    this._endpoint = endpoint;
    this._emitSocket = emitSocket;
    this._syncSocket = syncSocket;
    this._connected = Boolean(emitSocket && syncSocket);
    this._nextToken = 1;
    this._syncBuffer = "";
    this._pendingWaiter = null;

    if (this._emitSocket) {
      this._emitSocket.on("error", () => {
        this._connected = false;
      });
      this._emitSocket.on("close", () => {
        this._connected = false;
      });
    }

    if (this._syncSocket) {
      this._syncSocket.on("data", (chunk) => {
        this._syncBuffer += chunk.toString("utf8");
        const nl = this._syncBuffer.indexOf("\n");
        if (nl !== -1 && this._pendingWaiter) {
          const line = this._syncBuffer.slice(0, nl);
          this._syncBuffer = this._syncBuffer.slice(nl + 1);
          const waiter = this._pendingWaiter;
          this._pendingWaiter = null;
          waiter.resolve(line);
        }
      });
      this._syncSocket.on("error", () => {
        this._connected = false;
        if (this._pendingWaiter) {
          const waiter = this._pendingWaiter;
          this._pendingWaiter = null;
          waiter.reject(new Error("socket error"));
        }
      });
      this._syncSocket.on("close", () => {
        this._connected = false;
        if (this._pendingWaiter) {
          const waiter = this._pendingWaiter;
          this._pendingWaiter = null;
          waiter.reject(new Error("socket closed"));
        }
      });
    }
  }

  static noop() {
    return new BuddyClient();
  }

  static async tryConnect(endpoint) {
    if (isDisabledByEnv()) {
      return BuddyClient.noop();
    }
    const target = endpoint !== undefined ? expandTilde(endpoint) : resolveEndpoint();
    try {
      const [emitSocket, syncSocket] = await Promise.all([
        connectSocket(target),
        connectSocket(target),
      ]);
      return new BuddyClient({ endpoint: target, emitSocket, syncSocket });
    } catch {
      return BuddyClient.noop();
    }
  }

  get isConnected() {
    return this._connected;
  }

  get endpoint() {
    return this._endpoint;
  }

  close() {
    this._connected = false;
    if (this._emitSocket) {
      this._emitSocket.destroy();
      this._emitSocket = null;
    }
    if (this._syncSocket) {
      this._syncSocket.destroy();
      this._syncSocket = null;
    }
  }

  _allocateToken() {
    const token = this._nextToken;
    this._nextToken += 1;
    return token;
  }

  emit(event) {
    if (!this._connected || !this._emitSocket || this._emitSocket.destroyed) {
      return false;
    }
    const frame =
      JSON.stringify({
        cmd: "emit",
        protocol_version: PROTOCOL_VERSION,
        event,
      }) + "\n";
    try {
      return this._emitSocket.write(frame);
    } catch {
      this._connected = false;
      return false;
    }
  }

  emitPhase(phase, options = {}) {
    if (!this._connected) {
      return false;
    }
    const event = { type: "phase", phase };
    if (options.mood !== undefined) event.mood = options.mood;
    if (options.agentId !== undefined) event.agent_id = options.agentId;
    if (options.appType !== undefined) event.app_type = options.appType;
    if (options.windowId !== undefined) event.window_id = options.windowId;
    if (options.toolName !== undefined) event.tool_name = options.toolName;
    if (options.summary !== undefined) event.summary = options.summary;
    return this.emit(event);
  }

  emitAction(agentId, source, kind, { label, target } = {}) {
    if (!this._connected || !activityId(agentId) || !activityText(label, 256)) return false;
    if (target !== undefined && !(target && Number.isFinite(target.x) && Number.isFinite(target.y) &&
        target.x >= 0 && target.x <= 1 && target.y >= 0 && target.y <= 1)) return false;
    return this.emit({ type: "action", agent_id: agentId, source, kind, label, target });
  }

  emitProgress(agentId, taskId, completed, status, { total, unit } = {}) {
    if (!this._connected || !activityId(agentId) || !activityId(taskId) || !activityText(unit, 64)) return false;
    if (!Number.isSafeInteger(completed) || completed < 0) return false;
    if (!["running", "succeeded", "failed", "cancelled"].includes(status)) return false;
    if (total !== undefined && (!Number.isSafeInteger(total) || total < completed ||
        (status === "succeeded" && completed !== total))) return false;
    return this.emit({ type: "progress", agent_id: agentId, task_id: taskId, completed, status, total, unit });
  }

  emitLidarScan(options = {}) {
    if (!this._connected) {
      return false;
    }
    const event = { type: "lidar_scan" };
    if (options.windowId !== undefined) event.window_id = options.windowId;
    if (options.agentId !== undefined) event.agent_id = options.agentId;
    if (options.label !== undefined) event.label = options.label;
    return this.emit(event);
  }

  emitCursorMove(agentId, x, y, options = {}) {
    if (!this._connected) {
      return false;
    }
    const event = {
      type: "cursor_move",
      agent_id: agentId,
      target: { x: Number(x), y: Number(y) },
    };
    if (options.paramOrigin !== undefined) {
      event.param_origin = {
        x: Number(options.paramOrigin.x),
        y: Number(options.paramOrigin.y),
      };
    }
    if (options.label !== undefined) event.label = options.label;
    return this.emit(event);
  }

  emitSpotlight(active, options = {}) {
    if (!this._connected) {
      return false;
    }
    const event = { type: "spotlight", active: Boolean(active) };
    if (options.focusWindowId !== undefined) {
      event.focus_window_id = options.focusWindowId;
    }
    if (Array.isArray(options.blurWindowIds) && options.blurWindowIds.length > 0) {
      event.blur_window_ids = options.blurWindowIds;
    }
    return this.emit(event);
  }

  _readSyncLine(timeoutMs) {
    const nl = this._syncBuffer.indexOf("\n");
    if (nl !== -1) {
      const line = this._syncBuffer.slice(0, nl);
      this._syncBuffer = this._syncBuffer.slice(nl + 1);
      return Promise.resolve(line);
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this._pendingWaiter) {
          this._pendingWaiter = null;
          resolve(null);
        }
      }, timeoutMs);
      this._pendingWaiter = {
        resolve: (line) => {
          clearTimeout(timer);
          resolve(line);
        },
        reject: (err) => {
          clearTimeout(timer);
          reject(err);
        },
      };
    });
  }

  async yieldOverlay(options = {}) {
    const token = this._allocateToken();
    const timeoutMs =
      options.timeoutMs !== undefined ? options.timeoutMs : DEFAULT_YIELD_TIMEOUT_MS;
    const ttlMs = options.ttlMs !== undefined ? options.ttlMs : DEFAULT_YIELD_TTL_MS;

    if (!this._connected || !this._syncSocket || this._syncSocket.destroyed) {
      return { token, yielded: true, elapsedMs: 0 };
    }

    const start = Date.now();
    const cmd = {
      cmd: "yield_overlay",
      protocol_version: PROTOCOL_VERSION,
      token,
      ttl_ms: ttlMs,
    };
    if (options.windowId !== undefined) {
      cmd.window_id = options.windowId;
    }

    try {
      this._syncSocket.write(JSON.stringify(cmd) + "\n");
      const raw = await this._readSyncLine(timeoutMs);
      const elapsedMs = Date.now() - start;
      if (!raw) {
        return { token, yielded: false, elapsedMs };
      }
      const data = JSON.parse(raw.trim());
      if (data.token !== token) {
        return { token, yielded: false, elapsedMs };
      }
      return {
        token,
        yielded: Boolean(data.yielded),
        elapsedMs:
          typeof data.elapsed_ms === "number" ? data.elapsed_ms : elapsedMs,
      };
    } catch {
      this._connected = false;
      return { token, yielded: true, elapsedMs: Date.now() - start };
    }
  }

  restoreOverlay(token) {
    if (!this._connected || !this._emitSocket || this._emitSocket.destroyed) {
      return false;
    }
    const frame =
      JSON.stringify({
        cmd: "restore_overlay",
        protocol_version: PROTOCOL_VERSION,
        token,
      }) + "\n";
    try {
      return this._emitSocket.write(frame);
    } catch {
      this._connected = false;
      return false;
    }
  }

  async ping(timeoutMs = 200) {
    if (!this._connected || !this._syncSocket || this._syncSocket.destroyed) {
      return false;
    }
    const token = this._allocateToken();
    try {
      this._syncSocket.write(JSON.stringify({ cmd: "ping", token }) + "\n");
      const raw = await this._readSyncLine(timeoutMs);
      if (!raw) return false;
      const data = JSON.parse(raw.trim());
      return data.pong === token;
    } catch {
      this._connected = false;
      return false;
    }
  }
}

module.exports = {
  BuddyClient,
  BuddyMood,
  BuddyPhase,
  DEFAULT_ENDPOINT,
  DEFAULT_YIELD_TIMEOUT_MS,
  DEFAULT_YIELD_TTL_MS,
  ENV_DISABLE,
  ENV_ENDPOINT,
  PROTOCOL_VERSION,
  resolveEndpoint,
};
