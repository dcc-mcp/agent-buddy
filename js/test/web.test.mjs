import assert from "node:assert/strict";
import http from "node:http";
import test from "node:test";

import { BuddyMood, BuddyPhase, WebBuddyClient } from "../web.mjs";

test("WebBuddyClient emits, yields, restores, and checks health over HTTP", async () => {
  const seen = [];
  const server = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => {
      raw += chunk;
    });
    req.on("end", () => {
      const body = raw ? JSON.parse(raw) : null;
      seen.push({ method: req.method, url: req.url, body });
      res.setHeader("Content-Type", "application/json");
      if (req.url === "/v1/health") {
        res.end(JSON.stringify({ ok: true, version: "0.1.0", phase: "act", events_processed: 1 }));
      } else if (req.url === "/v1/yield") {
        res.end(JSON.stringify({ token: body.token, yielded: true, elapsed_ms: 2 }));
      } else {
        res.end(JSON.stringify({ ok: true }));
      }
    });
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();

  try {
    const client = new WebBuddyClient(`http://127.0.0.1:${port}`);
    assert.equal(
      await client.emitPhase(BuddyPhase.ACT, {
        mood: BuddyMood.FOCUSED,
        agentId: "web-1",
        appType: "browser",
        summary: "Filling checkout",
      }),
      true
    );
    const target = { x: 0.25, y: 0.75 };
    assert.equal(await client.emitAction("web-1", "cua", "scroll", { target }), true);
    assert.deepEqual(seen[1], {
      method: "POST", url: "/v1/emit",
      body: { type: "action", agent_id: "web-1", source: "cua", kind: "scroll", target },
    });
    assert.equal(await client.emitAction("web-1", "cua", "scroll", { target: { x: NaN, y: 0 } }), false);
    assert.equal(await client.emitProgress("web-1", "pages", 2, "running"), true);
    assert.deepEqual(seen[2].body, {
      type: "progress", agent_id: "web-1", task_id: "pages", completed: 2, status: "running",
    });
    assert.equal(await client.emitProgress("web-1", "pages", -1, "running"), false);
    assert.equal(await client.emitAction("é".repeat(65), "cua", "click"), false);
    assert.equal(await client.emitAction("web", "cua", "click", { label: "é".repeat(129) }), false);
    assert.equal(await client.emitProgress("web", " ", 1, "running"), false);
    assert.equal(await client.emitProgress("web", "task", 1, "running", { unit: "é".repeat(33) }), false);
    const health = await client.health();
    assert.equal(health.ok, true);
    assert.equal(health.phase, "act");

    const ack = await client.yieldOverlay({ windowId: 10 });
    assert.equal(ack.yielded, true);
    assert.equal(await client.restoreOverlay(ack.token), true);
    assert.equal(seen.length, 6);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});
