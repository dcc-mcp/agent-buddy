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

test('both Xiao C silhouettes share one male profile, two forward cups and the same skin', () => {
  const c = system.profiles.chick;
  assert.deepEqual([c.id, c.person, c.pet, c.gender], ['voxy.c', '小C', '小C', 'male']);
  assert.deepEqual([c.anchor, c.sockets, c.earOpening], ['headset', ['headset.R', 'headset.L'], 'forward']);
  assert.deepEqual([c.bodyDefault, c.bodyVariants], ['classic', ['classic', 'active']]);
  assert.equal(json(studio + c.skin).id, 'dcc-mcp.voxy.c');
  assert.equal(Object.keys(system.profiles).length, 10);
  assert.equal(Object.keys(system.roles).length, 8);
  assert.ok(!('chick' in system.roles));
  const lock = json('artwork.lock.json');
  for (const [input, digest] of Object.entries(manifest.inputs)) assert.equal(lock.sha256[input], digest, input);
  for (const [path, input] of Object.entries(lock.copies)) {
    const bytes = readFileSync(join(root, path));
    const data = /\.(svg|json)$/.test(path) ? bytes.toString('utf8').replaceAll('\r\n', '\n') : bytes;
    assert.equal(createHash('sha256').update(data).digest('hex'), lock.sha256[input], path);
  }
});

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
