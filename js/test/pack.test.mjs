import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
function npm(args, cwd) {
  // npm supplies its JS entry point on all three CI platforms (`npm test`).
  // Direct `node --test` invocations use the normal npm command on PATH.
  const cli = process.env.npm_execpath;
  if (cli) return execFileSync(process.execPath, [cli, ...args], { cwd, encoding: 'utf8' });
  const win = process.platform === 'win32';
  return execFileSync(win ? 'npm.cmd' : 'npm', args, { cwd, shell: win, encoding: 'utf8' });
}

test('a clean consumer imports the installed npm tarball via CJS, ESM and /web', t => {
  const dir = mkdtempSync(join(tmpdir(), 'agent-buddy-consumer-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const expectedVersion = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')).version;
  const [pack] = JSON.parse(npm(['pack', '--ignore-scripts', '--json', '--pack-destination', dir], root));
  assert.equal(pack.name, 'agent-buddy');
  assert.equal(pack.version, expectedVersion);
  for (const name of ['LICENSE', 'index.cjs', 'index.mjs', 'index.d.ts', 'index.d.cts', 'web.mjs', 'web.d.ts']) {
    assert.ok(pack.files.some(file => file.path === name), `missing ${name} in tarball`);
  }
  writeFileSync(join(dir, 'package.json'), '{"name":"consumer","private":true}');
  npm(['install', '--offline', '--ignore-scripts', '--no-audit', '--no-fund', '--no-package-lock', './' + pack.filename], dir);
  writeFileSync(join(dir, 'consumer.cjs'), `
    const assert = require('node:assert/strict');
    const { BuddyClient, BuddyRole, BuddyStatus } = require('agent-buddy');
    assert.equal(BuddyRole.CODE, 'code');
    assert.equal(BuddyStatus.BUSY, 'busy');
    assert.equal(BuddyClient.noop().isConnected, false);
    module.exports = BuddyClient;
  `);
  writeFileSync(join(dir, 'consumer.mjs'), `
    import assert from 'node:assert/strict';
    import api, { BuddyClient, BuddyRole, BuddyStatus, OravPhase } from 'agent-buddy';
    import { WebBuddyClient } from 'agent-buddy/web';
    import CommonJSClient from './consumer.cjs';
    assert.equal(CommonJSClient, BuddyClient);
    assert.equal(api.PROTOCOL_VERSION, 2);
    const client = BuddyClient.noop();
    assert.equal(client.sessionStart('s', BuddyRole.CODE, 'Code'), false);
    assert.equal(client.emitStatus('s', BuddyStatus.BUSY), false);
    assert.equal(client.emitOrav('s', OravPhase.ACT), false);
    assert.equal(client.sessionEnd('s'), false);
    assert.equal(new WebBuddyClient().baseUrl, 'http://127.0.0.1:9770');
  `);
  execFileSync(process.execPath, ['consumer.mjs'], { cwd: dir });
});
