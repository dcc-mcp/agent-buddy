/**
 * Zero-dependency Web / Browser / Fetch + SSE client for agent-buddy.
 *
 * Works in Browsers, Chrome MV3 Extensions, Electron renderers, Deno, Bun,
 * and Node.js >= 18 without requiring Node's `node:net` module.
 *
 * Connects to `agent-buddy-daemon --http 127.0.0.1:9877`. For a page served
 * elsewhere, add its exact trusted origin, e.g. `--allow-origin http://localhost:5173`.
 * That origin may read and publish telemetry; do not allow untrusted pages.
 */

export const BuddyPhase = Object.freeze({
  STANDBY: "standby",
  OBSERVE: "observe",
  REFLECT: "reflect",
  ACT: "act",
  VERIFY: "verify",
});

export const BuddyMood = Object.freeze({
  IDLE: "idle",
  CURIOUS: "curious",
  FOCUSED: "focused",
  SUCCESS: "success",
  WARNING: "warning",
  ERROR: "error",
});

const encoder = new TextEncoder();

function activityId(value) {
  return typeof value === "string" && value.length <= 128 && value.trim().length > 0 &&
    encoder.encode(value).length <= 128;
}

function activityText(value, limit) {
  return value === undefined || (typeof value === "string" && value.length <= limit &&
    encoder.encode(value).length <= limit);
}

export class WebBuddyClient {
  constructor(baseUrl = "http://127.0.0.1:9877") {
    this.baseUrl = baseUrl.replace(/\/+$/, "");
    this._nextToken = 1;
  }

  async health() {
    try {
      const res = await fetch(`${this.baseUrl}/v1/health`);
      if (!res.ok) return null;
      return await res.json();
    } catch {
      return null;
    }
  }

  async emit(event) {
    try {
      const res = await fetch(`${this.baseUrl}/v1/emit`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(event),
      });
      return res.ok;
    } catch {
      return false;
    }
  }

  emitPhase(phase, options = {}) {
    const event = { type: "phase", phase };
    if (options.mood !== undefined) event.mood = options.mood;
    if (options.agentId !== undefined) event.agent_id = options.agentId;
    if (options.appType !== undefined) event.app_type = options.appType;
    if (options.windowId !== undefined) event.window_id = options.windowId;
    if (options.toolName !== undefined) event.tool_name = options.toolName;
    if (options.summary !== undefined) event.summary = options.summary;
    return this.emit(event);
  }

  async emitAction(agentId, source, kind, { label, target } = {}) {
    if (!activityId(agentId) || !activityText(label, 256)) return false;
    if (target !== undefined && !(target && Number.isFinite(target.x) && Number.isFinite(target.y) &&
        target.x >= 0 && target.x <= 1 && target.y >= 0 && target.y <= 1)) return false;
    return this.emit({ type: "action", agent_id: agentId, source, kind, label, target });
  }

  async emitProgress(agentId, taskId, completed, status, { total, unit } = {}) {
    if (!activityId(agentId) || !activityId(taskId) || !activityText(unit, 64)) return false;
    if (!Number.isSafeInteger(completed) || completed < 0) return false;
    if (!["running", "succeeded", "failed", "cancelled"].includes(status)) return false;
    if (total !== undefined && (!Number.isSafeInteger(total) || total < completed ||
        (status === "succeeded" && completed !== total))) return false;
    return this.emit({ type: "progress", agent_id: agentId, task_id: taskId, completed, status, total, unit });
  }

  emitLidarScan(options = {}) {
    const event = { type: "lidar_scan" };
    if (options.windowId !== undefined) event.window_id = options.windowId;
    if (options.agentId !== undefined) event.agent_id = options.agentId;
    if (options.label !== undefined) event.label = options.label;
    return this.emit(event);
  }

  emitCursorMove(agentId, x, y, options = {}) {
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
    const event = { type: "spotlight", active: Boolean(active) };
    if (options.focusWindowId !== undefined) {
      event.focus_window_id = options.focusWindowId;
    }
    if (Array.isArray(options.blurWindowIds) && options.blurWindowIds.length > 0) {
      event.blur_window_ids = options.blurWindowIds;
    }
    return this.emit(event);
  }

  async yieldOverlay(options = {}) {
    const token = this._nextToken++;
    const payload = {
      token,
      ttl_ms: options.ttlMs ?? 500,
    };
    if (options.windowId !== undefined) payload.window_id = options.windowId;
    try {
      const res = await fetch(`${this.baseUrl}/v1/yield`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      if (!res.ok) return { token, yielded: false, elapsedMs: 0 };
      const data = await res.json();
      return {
        token: data.token ?? token,
        yielded: Boolean(data.yielded),
        elapsedMs: data.elapsed_ms ?? 0,
      };
    } catch {
      return { token, yielded: true, elapsedMs: 0 };
    }
  }

  async restoreOverlay(token) {
    try {
      const res = await fetch(`${this.baseUrl}/v1/restore`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ token }),
      });
      return res.ok;
    } catch {
      return false;
    }
  }

  /**
   * Subscribe to live daemon events via Server-Sent Events (`GET /v1/events`).
   * Returns an unsubscribe function.
   */
  subscribe(onEvent, onError) {
    if (typeof EventSource === "undefined") {
      throw new Error("EventSource is not available in this runtime");
    }
    const es = new EventSource(`${this.baseUrl}/v1/events`);
    es.onmessage = (msg) => {
      try {
        onEvent(JSON.parse(msg.data));
      } catch {
        // Ignore malformed frames
      }
    };
    if (onError) {
      es.onerror = onError;
    }
    return () => es.close();
  }
}

export default WebBuddyClient;
