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

test('standalone copy and stock MCP server return identical verified files without Buddy', async () => {
  const result = await runDemo({ scratch });
  assert.equal(result.mode, 'headless');
  checkResults(result);
});

test('actual daemon broadcasts byte ticks, MCP actions, and verified terminal results', {
  skip: !exe && 'set AGENT_BUDDY_TEST_DAEMON to the built executable',
}, async () => {
  const result = await runDemo({ daemon: resolve(exe), scratch });
  checkResults(result);
  const expected = [];
  const progress = (task_id, unit, completed, total, status = 'running') =>
    expected.push({ type: 'progress', agent_id: 'copy-worker', task_id, unit, completed, total, status });
  for (const n of [0, 65_536, 131_072, 196_608, 200_000]) progress('plain-copy', 'bytes', n, 200_000);
  progress('plain-copy', 'bytes', 200_000, 200_000, 'succeeded');
  progress('mcp-copy', 'calls', 0, 3);
  names.forEach((label, i) => {
    expected.push({ type: 'action', source: 'mcp', kind: 'tool_call', agent_id: 'copy-worker', label });
    progress('mcp-copy', 'calls', i + 1, 3);
  });
  progress('mcp-copy', 'calls', 3, 3, 'succeeded');
  assert.deepEqual(result.observed, expected); // fail on missing, extra, out-of-order, or sensitive fields
});

test('file-open failures do not overwrite an existing output or report success', async () => {
  const root = await mkdtemp(join(scratch, 'portable-progress-'));
  try {
    const src = join(root, 'src'), dst = join(root, 'dst');
    await writeFile(src, 'source'); await writeFile(dst, 'untouched');
    const events = [];
    await assert.rejects(plainCopy({ emitProgress: (_agent, _task, completed, status) => events.push({ completed, status }) }, src, dst), { code: 'EEXIST' });
    assert.deepEqual(events.map(e => [e.completed, e.status]), [[0, 'running'], [0, 'failed']]);
    assert.equal(await readFile(dst, 'utf8'), 'untouched');
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('a failed stock MCP read leaves the destination absent and reports zero completed calls', async () => {
  const { mcpCopy } = await import('./mcp-copy.mjs');
  const root = await mkdtemp(join(scratch, 'portable-progress-'));
  try {
    const events = [];
    const buddy = { emitProgress: (_agent, _task, completed, status) => events.push([completed, status]) };
    await assert.rejects(mcpCopy(buddy, root), /read_text_file returned a tool error/);
    assert.deepEqual(events, [[0, 'running'], [0, 'failed']]);
    await assert.rejects(readFile(join(root, 'mcp-copy.txt')), { code: 'ENOENT' });
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('terminal failure retains last completed count and never swallows original error', async () => {
  const events = [], fault = new Error('local verification failed');
  await assert.rejects(tracked({ emitProgress: (_agent, _task, completed, status) => events.push({ completed, status }) }, 'sample', 5, 'files', async advance => {
    advance(2); throw fault;
  }), error => error === fault);
  assert.deepEqual(events.map(e => [e.completed, e.status]), [[0, 'running'], [2, 'running'], [2, 'failed']]);
});
