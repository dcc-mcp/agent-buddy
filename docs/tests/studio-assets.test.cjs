'use strict';
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const test = require('node:test');
const root = join(__dirname, '..', '..');
const studio = 'crates/agent-buddy-daemon/studio/';
const json = name => JSON.parse(readFileSync(join(root, name)));
const manifest = json('brand/studio-manifest.json');
const system = json(studio + 'system.json');

test('DCC Buddy local mirrors have stable hashes without an Artwork checkout', () => {
  assert.equal(manifest.schema, 'dcc-buddy.studio-assets.v1');
  assert.equal(manifest.product, 'DCC Buddy');
  assert.equal(manifest.version, system.version);
  assert.equal(manifest.design, 'dcc-buddy-artisans-r2');
  assert.match(manifest.inputs['studio/specialists/review.json'], /^[a-f0-9]{64}$/);
  for (const [file, digest] of Object.entries(manifest.outputs)) {
    assert.match(file, /^(?:brand|docs\/assets\/voxy|crates\/agent-buddy-daemon\/studio)\/[A-Za-z0-9./_-]+$/);
    assert.ok(!file.includes('..'));
    const data = readFileSync(join(root, file));
    const bytes = /\.(svg|json)$/.test(file) ? data.toString('utf8').replaceAll('\r\n', '\n') : data;
    assert.equal(createHash('sha256').update(bytes).digest('hex'), digest, file);
  }
  assert.equal(manifest.outputs['docs/assets/voxy/specialists-r2.png'], manifest.inputs['studio/specialists/states.png']);
  assert.equal(manifest.outputs[studio + 'system.json'], manifest.inputs['studio/system.json']);
});

test('three portrait sets, ten pet packs and seven independent R2 roles match the registry', () => {
  assert.deepEqual(manifest.leads, ['classic', 'fold', 'chick']);
  assert.deepEqual(manifest.specialists, ['model', 'rig', 'skin', 'anim', 'param', 'lookdev', 'code']);
  assert.deepEqual(manifest.poses, ['idle', 'look', 'work', 'happy', 'warn']);
  const images = new Set();
  const frame = path => {
    const digest = manifest.outputs[studio + path];
    assert.equal(digest, manifest.inputs['studio/' + path], path);
    assert.ok(digest && !images.has(digest), 'missing or repeated ' + path);
    images.add(digest);
  };
  for (const id of [...manifest.leads, ...manifest.specialists]) {
    const profile = system.profiles[id];
    const pack = json(studio + profile.skin);
    assert.equal(pack.id, 'dcc-mcp.' + profile.id);
    assert.equal(pack.brand.hud_title.toLowerCase(), 'dcc buddy');
    assert.equal(pack.sprites.flip_with_gaze, false);
    for (const pose of manifest.poses) frame('pets/' + id + '/' + pack.sprites[pose]);
    if (manifest.specialists.includes(id)) {
      assert.equal(profile.role, id);
      assert.equal(pack.id, 'dcc-mcp.voxy.team.' + id);
    } else {
      for (const suffix of ['', '-thinking', '-searching', '-executing', '-waiting',
        '-success', '-failed', '-speaking', '-blink']) frame('portraits/' + id + suffix + '.png');
    }
  }
  assert.equal(images.size, 77);
});
