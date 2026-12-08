import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile, readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { plainCopy, tracked } from './copy.mjs';
import { runDemo } from './demo.mjs';

const digest = 'd04b6a6dbc9aa3feac5833f0cbabc5102bee61c1908e13a505ff0a60130f843a';
const names = ['read_text_file', 'write_file', 'get_file_info'];
const scratch = process.env.PORTABLE_PROGRESS_SCRATCH || tmpdir();
const exe = process.env.AGENT_BUDDY_TEST_DAEMON;

function checkResults({ plain, mcp }) {
  assert.deepEqual(plain, { bytes: 200_000, sha256: digest });
  assert.equal(mcp.bytes, plain.bytes);
  assert.equal(mcp.sha256, digest);
  assert.deepEqual(mcp.timeline.map(row => row.method), ['server/discover', 'tools/list', 'tools/call', 'tools/call', 'tools/call']);
  assert.equal(mcp.timeline[0].protocol, '2026-07-28');
  assert.ok(mcp.timeline[1].found >= names.length);
  assert.deepEqual(mcp.timeline.slice(2).map(row => row.tool), names);
}

test('standalone copy and stock MCP server return identical verified files without an observer', async () => {
  const result = await runDemo({ scratch });
  assert.equal(result.mode, 'headless');
  checkResults(result);
});

test('real v2 stdio query returns byte ticks, tool names and terminal results', {
  skip: !exe && 'set AGENT_BUDDY_TEST_DAEMON to the built executable',
}, async () => {
  const result = await runDemo({ daemon: resolve(exe), scratch });
  checkResults(result);
  assert.equal(result.mode, 'live', 'check the executable and AGENT_BUDDY_DISABLE');
  assert.equal(result.protocol_version, 2);
  const expected = [];
  const start = session => expected.push({ type: 'session_start', session, label: session, role: 'code' });
  const progress = (session, unit, n, total, status = 'busy') => expected.push({
    type: 'status', session, status, detail: `${n}/${total} ${unit}`, progress: n / total,
  });
  start('plain-copy');
  for (const n of [0, 65_536, 131_072, 196_608, 200_000]) progress('plain-copy', 'bytes', n, 200_000);
  progress('plain-copy', 'bytes', 200_000, 200_000, 'done');
  start('mcp-copy');
  progress('mcp-copy', 'calls', 0, 3);
  names.forEach((name, i) => {
    expected.push({ type: 'orav', session: 'mcp-copy', phase: 'act', ok: true, detail: name });
    progress('mcp-copy', 'calls', i + 1, 3);
  });
  progress('mcp-copy', 'calls', 3, 3, 'done');
  // The protocol uses f32; compare at the daemon's precision. All other event
  // fields must match exactly, including the absence of paths and contents.
  const atWirePrecision = e => 'progress' in e ? { ...e, progress: Math.fround(e.progress) } : e;
  assert.deepEqual(result.observed.map(atWirePrecision), expected.map(atWirePrecision));
});

test('a missing witness does not change either verified copy', async () => {
  const root = await mkdtemp(join(scratch, 'without-daemon-'));
  try {
    const result = await runDemo({ daemon: join(root, 'missing-executable'), scratch });
    assert.ok(['unwitnessed', 'headless'].includes(result.mode));
    checkResults(result);
  } finally { await rm(root, { recursive: true, force: true }); }
});

function statuses(events) {
  return events.filter(e => e.type === 'status').map(e => [e.detail, e.status]);
}

test('file-open failures do not overwrite an existing output or report success', async () => {
  const root = await mkdtemp(join(scratch, 'portable-progress-'));
  try {
    const src = join(root, 'src'), dst = join(root, 'dst');
    await writeFile(src, 'source'); await writeFile(dst, 'untouched');
    const events = [];
    await assert.rejects(plainCopy(e => events.push(e), src, dst), { code: 'EEXIST' });
    assert.deepEqual(statuses(events), [['0/6 bytes', 'busy'], ['0/6 bytes', 'failed']]);
    assert.equal(await readFile(dst, 'utf8'), 'untouched');
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('a failed stock MCP read leaves the destination absent and reports zero completed calls', async () => {
  const { mcpCopy } = await import('./mcp-copy.mjs');
  const root = await mkdtemp(join(scratch, 'portable-progress-'));
  try {
    const events = [];
    await assert.rejects(mcpCopy(e => events.push(e), root), /read_text_file returned a tool error/);
    assert.deepEqual(statuses(events), [['0/3 calls', 'busy'], ['0/3 calls', 'failed']]);
    await assert.rejects(readFile(join(root, 'mcp-copy.txt')), { code: 'ENOENT' });
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('terminal failure retains last completed count and never swallows original error', async () => {
  const events = [], fault = new Error('local verification failed');
  await assert.rejects(tracked(e => events.push(e), 'sample', 5, 'files', async advance => {
    advance(2); throw fault;
  }), error => error === fault);
  assert.deepEqual(statuses(events), [['0/5 files', 'busy'], ['2/5 files', 'busy'], ['2/5 files', 'failed']]);
});
