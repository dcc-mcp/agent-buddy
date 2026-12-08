// The tasks themselves do not need Node. This test harness drives them as a host.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { isAbsolute } from 'node:path';
import test from 'node:test';

const cwd = new URL('.', import.meta.url);
const env = { ...process.env, AGENT_BUDDY_DISABLE: '', DCC_BUDDY_DISABLE: '' };
const result = 'checked=4 valid=3 invalid=1';
const daemon = process.env.AGENT_BUDDY_TEST_DAEMON;
const sh = process.env.AGENT_BUDDY_TEST_SH || 'sh';
const pwsh = 'pwsh';
function run(program, args, options = {}) {
  return spawnSync(program, args, { cwd, env, encoding: 'utf8', timeout: 10000, windowsHide: true, ...options });
}
const shells = [
  { name: 'sh', program: sh, sample: [], args: ['-c'], task: 'sh ./checksums.sh',
    enabled: 'sh ./checksums.sh --report-fd3 3>&2', broken: 'sh ./checksums.sh --report-fd3 3>&-',
    missing: 'sh ./checksums.sh --report-fd3 ./does-not-exist 3>&2' },
  { name: 'pwsh', program: pwsh, sample: ['-NoProfile', '-Command', 'exit 0'], args: ['-NoProfile', '-Command'],
    task: '& ./checksums.ps1', enabled: '& ./checksums.ps1 -WriteFrame { param($line) [Console]::Error.WriteLine($line) }',
    broken: "& ./checksums.ps1 -WriteFrame { throw 'unavailable' }",
    missing: '& ./checksums.ps1 -InputFile ./does-not-exist -WriteFrame { param($line) [Console]::Error.WriteLine($line) }' },
];

for (const shell of shells) {
  const unavailable = run(shell.program, shell.sample, { input: '' }).error?.code === 'ENOENT';
  test(`${shell.name}: unchanged result, private v2 checkpoints, missing/disabled/failing sink`, { skip: unavailable }, () => {
    const check = (cmd, overrides = {}) => {
      const task = run(shell.program, [...shell.args, cmd], { env: { ...env, ...overrides } });
      assert.ifError(task.error);
      assert.equal(task.status, 0, task.stderr);
      assert.equal(task.stdout.trim(), result);
      return task.stderr.trim();
    };
    assert.equal(check(shell.task), '');
    assert.equal(check(shell.enabled, { AGENT_BUDDY_DISABLE: '  YES ' }), '');
    assert.equal(check(shell.enabled, { AGENT_BUDDY_DISABLE: ' \t', DCC_BUDDY_DISABLE: ' oN ' }), '');
    assert.equal(check(shell.broken), '');
    const lines = check(shell.enabled, { AGENT_BUDDY_DISABLE: ' 0 ', DCC_BUDDY_DISABLE: '1' });
    const frames = lines.split(/\r?\n/).map(l => JSON.parse(l));
    const event = { type: 'status', session: 'ean13' };
    assert.deepEqual(frames, [
      { cmd: 'emit', protocol_version: 2, event: { ...event, status: 'busy', detail: '2 records checked' } },
      { cmd: 'emit', protocol_version: 2, event: { ...event, status: 'done', progress: 1, detail: '4 records checked' } },
    ]);
    if (daemon) {
      assert.ok(isAbsolute(daemon));
      const query = { cmd: 'query', protocol_version: 2, token: 7, session: 'ean13' };
      const child = run(daemon, ['--stdio', '--headless'], { input: `${lines}\n${JSON.stringify(query)}\n` });
      assert.ifError(child.error);
      assert.equal(child.status, 0, child.stderr);
      const { token, snapshot } = JSON.parse(child.stdout);
      assert.equal(token, 7);
      assert.equal(snapshot.protocol_version, 2);
      assert.deepEqual(snapshot.recent_events.map(({ event }) => event), frames.map(({ event }) => event));
      assert.equal(snapshot.sessions[0].status, 'done');
    }
    const missing = run(shell.program, [...shell.args, shell.missing]);
    assert.ifError(missing.error);
    assert.notEqual(missing.status, 0);
    assert.equal(missing.stdout, '');
    const failure = JSON.parse(missing.stderr.trimStart().split(/\r?\n/)[0]);
    assert.deepEqual(failure.event, { ...event, status: 'failed', detail: '0 records checked' });
  });
}
