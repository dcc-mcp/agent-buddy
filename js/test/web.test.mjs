import assert from 'node:assert/strict';
import { once } from 'node:events';
import http from 'node:http';
import test from 'node:test';
import WebBodyClient, { WebBodyClient as Named, WebBuddyClient } from 'agent-body/web';

test('web observer performs only the daemon GET requests', async t => {
  assert.equal(WebBodyClient, Named);
  assert.equal(WebBuddyClient, Named);
  assert.equal(new Named().baseUrl, 'http://127.0.0.1:9770');
  const seen = [];
  const snapshot = { protocol_version: 2, seq: 0, timestamp_ms: 1, yielded: false, aggregate_status: 'idle', sessions: [], recent_events: [] };
  const health = { ok: true, service: 'agent-body-daemon', version: '0.3.0', protocol_version: 2, pid: 1, http_addr: null };
  const server = http.createServer((req, res) => {
    seen.push([req.method, req.url]);
    res.setHeader('Content-Type', 'application/json');
    if (req.url === '/health') res.end(JSON.stringify(health));
    else if (req.url === '/v1/snapshot') res.end(JSON.stringify(snapshot));
    else res.writeHead(404).end();
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => new Promise(resolve => { server.close(resolve); server.closeIdleConnections?.(); }));
  const base = `http://127.0.0.1:${server.address().port}`;
  const web = new Named(base + '/');
  assert.deepEqual(await web.health(), health);
  assert.deepEqual(await web.snapshot(), snapshot);
  assert.equal(await new Named(base + '/missing').health(), null);
  assert.deepEqual(seen, [['GET', '/health'], ['GET', '/v1/snapshot'], ['GET', '/missing/health']]);
  for (const method of ['emit', 'emitStatus', 'emitPhase', 'yieldOverlay', 'restoreOverlay']) assert.equal(web[method], undefined);
});

test('SSE subscriptions select named frames, pass stamped data, and close', t => {
  const original = Object.getOwnPropertyDescriptor(globalThis, 'EventSource');
  const streams = [];
  class Source extends EventTarget {
    constructor(url) { super(); this.url = url; streams.push(this); }
    send(type, data) { this.dispatchEvent(Object.assign(new Event(type), { data })); }
    close() { this.closed = true; }
  }
  Object.defineProperty(globalThis, 'EventSource', { configurable: true, value: Source });
  t.after(() => { if (original) Object.defineProperty(globalThis, 'EventSource', original); else delete globalThis.EventSource; });
  const web = new Named();
  const events = [], snapshots = [], errors = [];
  const stopEvents = web.subscribe(e => events.push(e), e => errors.push(e.type));
  const stopSnapshots = web.subscribeSnapshots(s => snapshots.push(s));
  const event = { seq: 42, timestamp_ms: 100, event: { type: 'session_end', session: 'one' } };
  const snapshot = { seq: 42, aggregate_status: 'idle', sessions: [] };
  for (const source of streams) {
    assert.equal(source.url, 'http://127.0.0.1:9770/v1/events');
    source.send('message', '{}');
    source.send('buddy_event', 'bad json');
    source.send('snapshot', JSON.stringify(snapshot));
    source.send('buddy_event', JSON.stringify(event));
    source.send('error', undefined);
  }
  assert.deepEqual(events, [event]);
  assert.deepEqual(snapshots, [snapshot]);
  assert.deepEqual(errors, ['error']);
  stopEvents(); stopSnapshots();
  assert.ok(streams.every(source => source.closed));
});
