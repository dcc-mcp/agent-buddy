import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { isAbsolute } from 'node:path';
import test from 'node:test';
import { connectReporter } from './reporter.mjs';

const session = 'batch-01'; // Opaque job ID, not a user, project or path.
const busy = { type: 'status', status: 'busy', progress: 0.5 };
const verify = { type: 'orav', phase: 'verify', ok: true };
const done = { type: 'status', status: 'done', progress: 1 };

function capture(env = {}) {
  const lines = [];
  const report = connectReporter({ session, env, writeLine: line => { lines.push(line); } });
  return { lines, report };
}

test('missing sink, disabled host or invalid session does nothing', async () => {
  assert.equal(await connectReporter()(busy), false);
  for (const env of [
    { AGENT_BUDDY_DISABLE: ' 1 ' }, { DCC_BUDDY_DISABLE: 'yes' },
    { AGENT_BUDDY_DISABLE: ' \t', DCC_BUDDY_DISABLE: ' oN ' },
  ]) {
    const disabled = capture(env);
    assert.equal(await disabled.report(busy), false);
    assert.equal(disabled.lines.length, 0);
  }
  assert.equal(await capture({ AGENT_BUDDY_DISABLE: ' 0 ', DCC_BUDDY_DISABLE: '1' }).report(busy), true);
  let calls = 0;
  const badSession = connectReporter({ writeLine: () => calls++, session: 'private/path' });
  assert.equal(await badSession(busy), false);
  assert.equal(calls, 0);
});

test('emits only allowlisted v2 fields on its own private writer', async () => {
  const { lines, report } = capture();
  for (const bad of [null, { type: 'progress' }, { ...busy, status: 'bogus' },
    { ...busy, progress: NaN }, { ...busy, progress: 1.3 }, { ...verify, ok: 'true' }]) {
    assert.equal(await report(bad), false);
  }
  assert.equal(lines.length, 0);
  for (const update of [busy, verify, done]) {
    assert.equal(await report({ ...update, rawArgs: 'PRIVATE', session: 'other' }), true);
  }
  assert.deepEqual(lines.map(line => {
    assert.match(line, /^[^\r\n]+\n$/);
    return JSON.parse(line);
  }), [busy, verify, done].map(update => ({
    cmd: 'emit', protocol_version: 2, event: { ...update, session },
  })));
});

for (const [reason, write] of [
  ['exception', () => { throw Error('closed'); }],
  ['rejection', async () => { throw Error('closed'); }],
  ['stalled write', () => new Promise(() => {})],
]) {
  test(`stop on ${reason}; no retry`, { timeout: 2500 }, async () => {
    let calls = 0;
    const report = connectReporter({ session, env: {}, writeLine: () => { calls++; return write(); } });
    assert.equal(await report(busy), false);
    assert.equal(await report(done), false);
    assert.equal(calls, 1);
  });
}

const daemon = process.env.AGENT_BUDDY_TEST_DAEMON;
test('private daemon reduces status and verify frames', { skip: !daemon }, async () => {
  assert.ok(isAbsolute(daemon), 'supply an absolute executable path');
  const { lines, report } = capture();
  for (const event of [busy, verify, done]) assert.ok(await report(event));
  lines.push(JSON.stringify({ cmd: 'query', protocol_version: 2, token: 7, session }) + '\n');
  const result = spawnSync(daemon, ['--stdio', '--headless'], {
    input: lines.join(''), encoding: 'utf8', timeout: 5000, windowsHide: true,
  });
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stderr);
  const { token, snapshot } = JSON.parse(result.stdout);
  assert.equal(token, 7);
  assert.equal(snapshot.protocol_version, 2);
  assert.deepEqual(snapshot.recent_events.map(({ event }) => event), lines.slice(0, -1).map(l => JSON.parse(l).event));
  assert.equal(snapshot.sessions[0].session, session);
  assert.equal(snapshot.sessions[0].status, 'done');
  assert.equal(snapshot.sessions[0].progress, 1);
  assert.equal(snapshot.sessions[0].orav_ok, true);
});
