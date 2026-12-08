import assert from "node:assert/strict";
import net from "node:net";
import test from "node:test";

import {
  BuddyClient,
  BuddyMood,
  BuddyPhase,
  DEFAULT_ENDPOINT,
  ENV_DISABLE,
} from "../index.mjs";

test("default endpoint matches current OS", () => {
  if (process.platform === "win32") {
    assert.equal(DEFAULT_ENDPOINT, "\\\\.\\pipe\\agent-buddy-v1");
  } else {
    assert.equal(DEFAULT_ENDPOINT, "~/.agent-buddy/buddy.sock");
  }
});

test("noop client is headless safe", async () => {
  const client = BuddyClient.noop();
  assert.equal(client.isConnected, false);
  assert.equal(client.emitProgress("noop", "batch", 0, "running"), false);
  assert.equal(client.endpoint, null);
  assert.equal(
    client.emitPhase(BuddyPhase.OBSERVE, { mood: BuddyMood.CURIOUS, summary: "test" }),
    false
  );
  assert.equal(client.emitCursorMove("a1", 10, 20), false);
  assert.equal(client.emitSpotlight(true, { focusWindowId: 1 }), false);
  assert.equal(await client.ping(), false);

  const ack = await client.yieldOverlay({ windowId: 0x1234 });
  assert.deepEqual(ack, { token: 1, yielded: true, elapsedMs: 0 });
});

test("AGENT_BUDDY_DISABLE=1 forces noop", async () => {
  const prev = process.env[ENV_DISABLE];
  process.env[ENV_DISABLE] = "1";
  try {
    const client = await BuddyClient.tryConnect("tcp://127.0.0.1:1");
    assert.equal(client.isConnected, false);
  } finally {
    if (prev === undefined) {
      delete process.env[ENV_DISABLE];
    } else {
      process.env[ENV_DISABLE] = prev;
    }
  }
});

test("tcp loopback end-to-end emit, ping, yieldOverlay, restoreOverlay", async () => {
  const received = [];
  const server = net.createServer((socket) => {
    let buf = "";
    socket.on("data", (chunk) => {
      buf += chunk.toString("utf8");
      let nl;
      while ((nl = buf.indexOf("\n")) !== -1) {
        const line = buf.slice(0, nl);
        buf = buf.slice(nl + 1);
        const msg = JSON.parse(line);
        received.push(msg);
        if (msg.cmd === "ping") {
          socket.write(JSON.stringify({ pong: msg.token, version: "test" }) + "\n");
        } else if (msg.cmd === "yield_overlay") {
          socket.write(
            JSON.stringify({ token: msg.token, yielded: true, elapsed_ms: 2 }) + "\n"
          );
        }
      }
    });
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();

  try {
    const client = await BuddyClient.tryConnect(`tcp://127.0.0.1:${port}`);
    assert.equal(client.isConnected, true);
    assert.equal(await client.ping(500), true);

    assert.equal(
      client.emitPhase(BuddyPhase.ACT, {
        mood: BuddyMood.FOCUSED,
        agentId: "js-agent-1",
        appType: "chrome",
        windowId: 42,
        toolName: "click",
        summary: "Clicking submit",
      }),
      true
    );
    assert.equal(
      client.emitCursorMove("js-agent-1", 640, 360, {
        paramOrigin: { x: 100, y: 50 },
        label: "submit",
      }),
      true
    );
    assert.equal(
      client.emitSpotlight(true, { focusWindowId: 42, blurWindowIds: [101, 102] }),
      true
    );

    assert.equal(client.emitAction("rig", "mcp", "keyframe", { label: "Frame 12" }), true);
    assert.equal(client.emitAction("rig", "mcp", "keyframe", { target: { x: 10, y: 2 } }), false);
    assert.equal(client.emitAction(" ", "cli", "command"), false);
    assert.equal(client.emitAction("agent", "cli", "command", { label: "é".repeat(129) }), false);
    assert.equal(client.emitProgress("agent", "é".repeat(65), 2, "running"), false);
    assert.equal(client.emitProgress("agent", "task", 0, "running", { unit: "é".repeat(33) }), false);
    assert.equal(client.emitProgress("rig", "bake", 2, "failed", { total: 3, unit: "frames" }), true);
    assert.equal(client.emitProgress("rig", "bake", 2, "succeeded", { total: 3 }), false);
    const ack = await client.yieldOverlay({ windowId: 42, timeoutMs: 500 });
    assert.equal(ack.yielded, true);
    assert.equal(ack.elapsedMs, 2);
    assert.equal(client.restoreOverlay(ack.token), true);

    // Wait briefly for server to receive async emit frames
    const deadline = Date.now() + 1000;
    while (received.length < 8 && Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 15));
    }

    const emitPhaseMsg = received.find(
      (m) => m.cmd === "emit" && m.event?.type === "phase"
    );
    assert.ok(emitPhaseMsg);
    assert.equal(emitPhaseMsg.event.app_type, "chrome");
    assert.equal(emitPhaseMsg.event.window_id, 42);

    const cursorMsg = received.find(
      (m) => m.cmd === "emit" && m.event?.type === "cursor_move"
    );
    assert.ok(cursorMsg);
    assert.deepEqual(cursorMsg.event.target, { x: 640, y: 360 });

    assert.deepEqual(received.find((m) => m.event?.type === "action"), {
      cmd: "emit", protocol_version: 1,
      event: { type: "action", agent_id: "rig", source: "mcp", kind: "keyframe", label: "Frame 12" },
    });
    assert.deepEqual(received.find((m) => m.event?.type === "progress")?.event, {
      type: "progress", agent_id: "rig", task_id: "bake", completed: 2, total: 3, status: "failed", unit: "frames",
    });
    const restoreMsg = received.find((m) => m.cmd === "restore_overlay");
    assert.ok(restoreMsg);
    assert.equal(restoreMsg.token, ack.token);

    client.close();
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});
