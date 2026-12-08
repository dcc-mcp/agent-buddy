import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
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
  const dir = mkdtempSync(join(tmpdir(), 'agent-body-consumer-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const [pack] = JSON.parse(npm(['pack', '--ignore-scripts', '--json', '--pack-destination', dir], root));
  assert.equal(pack.name, 'agent-body');
  assert.equal(pack.version, '0.3.0');
  for (const name of ['LICENSE', 'index.cjs', 'index.mjs', 'index.d.ts', 'index.d.cts', 'web.mjs', 'web.d.ts']) {
    assert.ok(pack.files.some(file => file.path === name), `missing ${name} in tarball`);
  }
  writeFileSync(join(dir, 'package.json'), '{"name":"consumer","private":true}');
  npm(['install', '--offline', '--ignore-scripts', '--no-audit', '--no-fund', '--no-package-lock', './' + pack.filename], dir);
  writeFileSync(join(dir, 'consumer.cjs'), `
    const assert = require('node:assert/strict');
    const { BodyClient, BuddyClient } = require('agent-body');
    assert.equal(BuddyClient, BodyClient);
    assert.equal(BodyClient.noop().isConnected, false);
    module.exports = BodyClient;
  `);
  writeFileSync(join(dir, 'consumer.mjs'), `
    import assert from 'node:assert/strict';
    import api, { BodyClient, BodyRole, BodyStatus, OravPhase } from 'agent-body';
    import { WebBodyClient } from 'agent-body/web';
    import CommonJSClient from './consumer.cjs';
    assert.equal(CommonJSClient, BodyClient);
    assert.equal(api.PROTOCOL_VERSION, 2);
    const client = BodyClient.noop();
    assert.equal(client.sessionStart('s', BodyRole.CODE, 'Code'), false);
    assert.equal(client.emitStatus('s', BodyStatus.BUSY), false);
    assert.equal(client.emitOrav('s', OravPhase.ACT), false);
    assert.equal(client.sessionEnd('s'), false);
    assert.equal(new WebBodyClient().baseUrl, 'http://127.0.0.1:9770');
  `);
  execFileSync(process.execPath, ['consumer.mjs'], { cwd: dir });
});
