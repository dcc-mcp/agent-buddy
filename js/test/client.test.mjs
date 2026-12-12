import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { BuddyClient, BuddyGesture, BuddyRole, BuddyStatus, OravPhase, DEFAULT_ENDPOINT, resolveEndpoint } from 'agent-buddy';

function env(t, values) {
  for (const [key, value] of Object.entries(values)) {
    const old = process.env[key];
    if (value === undefined) delete process.env[key]; else process.env[key] = value;
    t.after(() => { if (old === undefined) delete process.env[key]; else process.env[key] = old; });
  }
}
const endpoint = () => process.platform === 'win32' ? `\\\\.\\pipe\\agent-buddy-${randomUUID()}` : path.join(os.tmpdir(), `ab-${randomUUID()}.sock`);
async function serve(t, onFrame) {
  const address = endpoint();
  const sockets = new Set();
  const server = net.createServer(socket => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
    let buffer = '';
    socket.setEncoding('utf8').on('data', chunk => {
      buffer += chunk;
      let end;
      while ((end = buffer.indexOf('\n')) !== -1) {
        const frame = buffer.slice(0, end);
        buffer = buffer.slice(end + 1);
        onFrame(JSON.parse(frame), socket);
      }
    });
  });
  server.listen(address);
  await once(server, 'listening');
  t.after(async () => {
    for (const socket of sockets) socket.destroy();
    await new Promise(resolve => server.close(resolve));
  });
  return address;
}

test('wire endpoint, explicit overrides and rootless tilde expansion', t => {
  assert.equal(DEFAULT_ENDPOINT, process.platform === 'win32' ? '\\\\.\\pipe\\agent-buddy-v1' : '~/.dcc-mcp/buddy.sock');
  env(t, { AGENT_BUDDY_ENDPOINT: ' canonical ', DCC_BUDDY_ENDPOINT: 'legacy', HOME: ' /home/one// ', USERPROFILE: '/users/two', XDG_RUNTIME_DIR: '/run/user/123' });
  assert.equal(resolveEndpoint('explicit'), 'explicit');
  assert.equal(resolveEndpoint(), 'canonical');
  process.env.AGENT_BUDDY_ENDPOINT = '   ';
  assert.equal(resolveEndpoint(), 'legacy');
  const sock = '~/.dcc-mcp/buddy.sock';
  assert.equal(resolveEndpoint(sock), '/home/one/.dcc-mcp/buddy.sock');
  delete process.env.HOME;
  assert.equal(resolveEndpoint(sock), '/users/two/.dcc-mcp/buddy.sock');
  delete process.env.USERPROFILE;
  assert.equal(resolveEndpoint(sock), '/run/user/123/.dcc-mcp/buddy.sock');
  delete process.env.XDG_RUNTIME_DIR;
  assert.equal(resolveEndpoint(sock), `${os.tmpdir().replace(/[/\\]+$/, '')}/dcc-mcp/buddy.sock`);
});

test('long Unix socket hashes exact UTF-8 paths, without normalization', { skip: process.platform === 'win32' }, t => {
  env(t, { TMPDIR: '/tmp' });
  const limit = '/' + 'a'.repeat(102);
  assert.equal(resolveEndpoint(limit), limit);
  // 109 UTF-8 bytes, with a deliberately redundant slash and non-ASCII payload.
  assert.equal(resolveEndpoint('/case//' + 'é'.repeat(51)), '/tmp/agent-buddy-f57e9e31dc2f27c8.sock');
  process.env.TMPDIR = '/tmp/' + 'a'.repeat(100);
  assert.equal(resolveEndpoint('/case//' + 'é'.repeat(51)), '/tmp/agent-buddy-f57e9e31dc2f27c8.sock');
});

test('missing, disabled and nonnative endpoints remain headless-safe', async t => {
  env(t, { AGENT_BUDDY_DISABLE: '0', DCC_BUDDY_DISABLE: 'yes' });
  const client = await BuddyClient.tryConnect(endpoint());
  assert.equal(client.isConnected, false);
  assert.equal(client.sessionStart('test', BuddyRole.LEAD, 'Lead'), false);
  assert.equal(client.emitStatus('test', BuddyStatus.IDLE), false);
  assert.equal(client.emitOrav('test', OravPhase.OBSERVE), false);
  assert.equal(client.sessionEnd('test'), false);
  assert.equal(await client.ping(), false);
  assert.equal(await client.query(), null);
  assert.equal((await client.yieldOverlay()).yielded, true);
  assert.equal(client.restoreOverlay(1), false);
  assert.equal((await BuddyClient.tryConnect('tcp://127.0.0.1:9')).isConnected, false);
  client.close();
  const live = await serve(t, () => {});
  process.env.AGENT_BUDDY_DISABLE = ' ';
  assert.equal((await BuddyClient.tryConnect(live)).isConnected, false);
  process.env.AGENT_BUDDY_DISABLE = 'On';
  assert.equal((await BuddyClient.tryConnect(live)).isConnected, false);
  process.env.AGENT_BUDDY_DISABLE = '0';
  const enabled = await BuddyClient.tryConnect(live);
  assert.equal(enabled.isConnected, true);
  enabled.close();
});

test('v2 lifecycle, raw event, query and capture handoff over native IPC', async t => {
  const frames = [];
  const snapshot = { protocol_version: 2, seq: 4, timestamp_ms: 10, yielded: false, aggregate_status: 'busy', sessions: [], recent_events: [] };
  const address = await serve(t, (f, socket) => {
    frames.push(f);
    if (f.cmd === 'ping') socket.write(JSON.stringify({ pong: f.token, version: '0.3.0', protocol_version: 2, pid: 1 }) + '\n');
    if (f.cmd === 'query') socket.write(JSON.stringify({ token: f.token, snapshot }) + '\n');
    if (f.cmd === 'yield_overlay') socket.write(JSON.stringify({ token: f.token, yielded: true, elapsed_ms: 3 }) + '\n');
  });
  env(t, { AGENT_BUDDY_DISABLE: '0', AGENT_BUDDY_ENDPOINT: '', DCC_BUDDY_ENDPOINT: address });
  const client = await BuddyClient.tryConnect();
  t.after(() => client.close());
  assert.equal(client.endpoint, address);
  assert.ok(client.sessionStart('root'));
  assert.equal(client.sessionStart('bad', 'bogus'), false);
  assert.equal(client.emitStatus('bad', 'working'), false);
  assert.equal(client.emitOrav('bad', 'standby'), false);
  assert.ok(client.sessionStart('code-1', BuddyRole.CODE, 'Café', { parent: 'root', dccType: 'editor' }));
  assert.ok(client.emitStatus('code-1', BuddyStatus.BUSY, { detail: 'Checking imports', progress: 0.5 }));
  assert.ok(client.emitOrav('code-1', OravPhase.ACT, { ok: false }));
  assert.ok(client.emit({ type: 'focus', session: 'code-1', target: { hwnd: 42 } }));
  assert.equal(client.emit({ type: 'progress' }), false);
  assert.equal(client.emitStatus('code-1', BuddyStatus.BUSY, { detail: 'é'.repeat(131072) }), false);
  assert.deepEqual(await client.query('code-1', 1000), snapshot);
  const ack = await client.yieldOverlay({ hwnd: 42, timeoutMs: 1000, ttlMs: 600 });
  assert.deepEqual(ack, { token: 2, yielded: true, elapsedMs: 3 });
  assert.ok(client.restoreOverlay(ack.token));
  assert.ok(client.sessionEnd('code-1'));
  assert.equal(await client.ping(1000), true); // ordered after prior writes
  const emit = event => ({ cmd: 'emit', protocol_version: 2, event });
  assert.deepEqual(frames, [
    emit({ type: 'session_start', session: 'root', role: 'lead', label: 'root' }),
    emit({ type: 'session_start', session: 'code-1', role: 'code', label: 'Café', parent: 'root', dcc_type: 'editor' }),
    emit({ type: 'status', session: 'code-1', status: 'busy', detail: 'Checking imports', progress: 0.5 }),
    emit({ type: 'orav', session: 'code-1', phase: 'act', ok: false }),
    emit({ type: 'focus', session: 'code-1', target: { hwnd: 42 } }),
    { cmd: 'query', protocol_version: 2, token: 1, session: 'code-1' },
    { cmd: 'yield_overlay', protocol_version: 2, token: 2, hwnd: 42, timeout_ms: 1000, ttl_ms: 600 },
    { cmd: 'restore_overlay', protocol_version: 2, token: 2 },
    emit({ type: 'session_end', session: 'code-1' }),
    { cmd: 'ping', token: 3 },
  ]);
});

test('only explicit live tool updates add envelope metadata', async t => {
  env(t, { AGENT_BUDDY_DISABLE: '0' });
  const seen = [];
  const address = await serve(t, (frame, socket) => {
    if (frame.cmd === 'ping') socket.write(JSON.stringify({pong: frame.token, protocol_version: 2}) + '\n');
    else seen.push(frame);
  });
  const client = await BuddyClient.tryConnect(address);
  t.after(() => client.close());
  assert.ok(client.emitStatus('s', 'busy', {detail: 'mcp__tool__name'}));
  assert.ok(client.emitStatus('s', 'busy', Object.create({toolKind: 'cua'})));
  assert.ok(client.emitStatus('s', 'busy', {toolKind: 'mcp'}));
  assert.ok(client.emitStatus('s', 'search', {toolKind: 'cua'}));
  assert.equal(client.emitStatus('s', 'failed', {toolKind: 'cua'}), false);
  assert.equal(client.emitStatus('s', 'busy', {toolKind: 'unknown'}), false);
  assert.equal(client.emitStatus(' ', 'busy', {toolKind: 'mcp'}), false);
  assert.ok(await client.ping(1000));
  assert.deepEqual(seen.map(f => f.tool_kind), [undefined, undefined, 'mcp', 'cua']);
  assert.ok(seen.every(f => f.protocol_version === 2 && !('tool_kind' in f.event) && !('toolKind' in f.event)));
});

test('match concurrent and late replies by token across JSONL chunk boundaries', async t => {
  env(t, { AGENT_BUDDY_DISABLE: '0' });
  const address = await serve(t, (f, socket) => {
    if (f.cmd !== 'ping') return;
    // Token 1 has already timed out. Answer concurrent requests in reverse order.
    const line = JSON.stringify({ token: f.token - 1, snapshot: { label: 'Café' } }) + '\n';
    const data = Buffer.from(`{"token":1,"snapshot":{}}\n{"pong":${f.token},"protocol_version":2}\n${line}`);
    const boundary = data.indexOf(Buffer.from('é')) + 1;
    socket.write(data.subarray(0, boundary), () => socket.write(data.subarray(boundary)));
  });
  const client = await BuddyClient.tryConnect(address);
  t.after(() => client.close());
  assert.equal(await client.query('timeout', 20), null);
  assert.deepEqual(await Promise.all([client.query('ready', 1000), client.ping(1000)]), [{ label: 'Café' }, true]);
});

test('express, say and presentation helpers emit the documented frames', async t => {
  const frames = [];
  const address = await serve(t, (f, socket) => {
    frames.push(f);
    if (f.cmd === 'ping') socket.write(JSON.stringify({ pong: f.token, version: '0.3.0', protocol_version: 2, pid: 1 }) + '\n');
  });
  env(t, { AGENT_BUDDY_DISABLE: '0', AGENT_BUDDY_ENDPOINT: address });
  const client = await BuddyClient.tryConnect();
  t.after(() => client.close());
  assert.ok(client.express('s', BuddyGesture.CHEER, { text: 'Done!', ttlMs: 3000 }));
  assert.ok(client.say('s', 'hello'));
  assert.ok(client.express('s'));
  assert.equal(client.express('s', 'moonwalk'), false);
  assert.equal(client.express('s', BuddyGesture.WAVE, { ttlMs: -1 }), false);
  assert.equal(client.say('s', ''), false);
  assert.ok(client.focus('s', { hwnd: 7 }));
  assert.ok(client.spotlight(true, { focusHwnd: 7, blurHwnds: [8] }));
  assert.equal(client.spotlight('yes'), false);
  assert.ok(client.emitInteraction('s', { type: 'click' }, { hwnd: 7 }, 'begin'));
  assert.equal(client.emitInteraction('s', { type: 'click' }, {}, 'nope'), false);
  assert.equal(await client.ping(1000), true);
  const events = frames.filter(f => f.cmd === 'emit').map(f => f.event);
  assert.deepEqual(events.slice(0, 3), [
    { type: 'express', session: 's', gesture: 'cheer', text: 'Done!', ttl_ms: 3000 },
    { type: 'express', session: 's', gesture: 'wave', text: 'hello' },
    { type: 'express', session: 's', gesture: 'wave' },
  ]);
  assert.deepEqual(events.map(e => e.type), ['express', 'express', 'express', 'focus', 'spotlight', 'interaction']);
});
