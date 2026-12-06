'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync, spawnSync } = require('node:child_process');

const root = path.resolve(__dirname, '../..');
const packerPath = path.join(root, 'scripts/pack-voxy-kit.cjs');
const { readZipEntries } = require(packerPath);

test('Portable kit packager produces deterministic ZIP, refuses overwrite, and runs standalone after extract', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'voxy-kit-test-'));
  try {
    const zipA = path.join(tmp, 'kit-a.zip');
    const zipB = path.join(tmp, 'kit-b.zip');
    execFileSync(process.execPath, [packerPath, '--out', zipA], { cwd: root, encoding: 'utf8' });
    execFileSync(process.execPath, [packerPath, '--out', zipB], { cwd: root, encoding: 'utf8' });

    const bufA = fs.readFileSync(zipA);
    const bufB = fs.readFileSync(zipB);
    assert.ok(bufA.equals(bufB), 'two packs of the same tree must be byte-for-byte identical');

    // Refuses to overwrite existing file
    const clobber = spawnSync(process.execPath, [packerPath, '--out', zipA], { cwd: root, encoding: 'utf8' });
    assert.notEqual(clobber.status, 0);

    const entries = readZipEntries(bufA);
    for (const required of [
      'README.md',
      'LICENSE',
      'docs/PORTABILITY.md',
      'skills/README.md',
      'skills/voxy-asset-kit/SKILL.md',
      'skills/voxy-behavior-port/SKILL.md',
      'examples/portable/atlas-viewer.html',
      'examples/portable/voxy_assets.py',
      'docs/design/README.md',
      'docs/design/voxy-family.v1.json',
      'docs/design/resolve-voxy.cjs',
      'docs/design/voxy-cases.v1.json',
      'docs/design/sprites/index.html',
      'docs/design/sprites/index.v1.json',
      'docs/design/sprites/examples/fold-model/atlas.png',
    ]) {
      assert.ok(entries.has(required), `ZIP missing ${required}`);
    }

    // Extract to an isolated directory and run --check + list + emit independently
    const extracted = path.join(tmp, 'unpacked');
    for (const [rel, data] of entries) {
      const dest = path.join(extracted, rel);
      fs.mkdirSync(path.dirname(dest), { recursive: true });
      fs.writeFileSync(dest, data);
    }
    const checkOut = execFileSync(process.execPath, ['docs/design/sprites/build-catalog.cjs', '--check'], { cwd: extracted, encoding: 'utf8' });
    assert.match(checkOut, /Verified/);

    const emitOut = execFileSync(process.execPath, ['docs/design/sprites/build-catalog.cjs', 'emit', 'sprite.fold.model.work', '--frame', '2'], { cwd: extracted, encoding: 'utf8' });
    assert.match(emitOut, /^<svg\b/);

    const childEnv = { ...process.env };
    delete childEnv.NODE_TEST_CONTEXT;
    const testOut = execFileSync(
      process.execPath,
      ['--test', '--test-reporter=spec', 'docs/tests/voxy-sprite-library.test.cjs', 'docs/tests/voxy-portable-use.test.cjs'],
      { cwd: extracted, env: childEnv, encoding: 'utf8' }
    );
    assert.match(testOut, /fail 0/);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
