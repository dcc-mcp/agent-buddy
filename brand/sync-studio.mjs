// Offline maintainer tool. The binaries never access an Artwork checkout.
import { readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'

const root = fileURLToPath(new URL('../', import.meta.url))
const [checkout, mode] = process.argv.slice(2)
if (!checkout || (mode && !['--check', '--manifest-only'].includes(mode))) throw Error('node brand/sync-studio.mjs <artwork checkout> [--check|--manifest-only]')
const artwork = resolve(checkout)
const require = createRequire(join(artwork, 'package.json'))
const { Resvg } = require('@resvg/resvg-js')
const sha256 = data => createHash('sha256').update(data).digest('hex')
const canonical = (path, data) => /\.(?:svg|json)$/.test(path)
  ? Buffer.from(data.toString('utf8').replaceAll('\r\n', '\n')) : data
const inputs = new Map()
function source(name) {
  const data = canonical(name, readFileSync(join(artwork, 'studio', name)))
  inputs.set('studio/' + name, sha256(data))
  return data
}
const buddy = name => source('brand/buddy/' + name)
const studio = 'crates/agent-buddy-daemon/studio/'
const system = JSON.parse(source('system.json'))
assert.equal(system.products.buddy, 'DCC Buddy')
const review = JSON.parse(source('specialists/review.json'))
const roles = ['model', 'rig', 'skin', 'anim', 'param', 'lookdev', 'code']
const leads = ['classic', 'fold', 'chick']
const poses = ['idle', 'look', 'work', 'happy', 'warn']
assert.equal(review.design, 'dcc-buddy-artisans-r2')
assert.equal(review.parentVersion, system.version)
assert.equal(review.product, system.products.buddy)
assert.deepEqual(review.states, poses)
assert.deepEqual(review.profiles.map(p => p.role), roles)
assert.deepEqual(Object.keys(system.profiles).sort(), [...leads, ...roles].sort())
assert.deepEqual(Object.keys(system.roles).sort(), ['lead', ...roles].sort())
for (const {role, id, name, parent, sku} of review.profiles) {
  const profile = system.profiles[role]
  assert.deepEqual([profile.role, 'dcc-mcp.' + profile.id, profile.pet, profile.skin, profile.sku],
    [role, id, name, parent, sku])
  for (const file of [role + '.skin.json', ...poses.map(p => p + '.png')]) {
    const ref = role + '/' + file
    assert.equal(sha256(source('pets/' + ref)), review.sha256[ref], 'R2 digest mismatch: ' + ref)
  }
}
const files = new Map()
function mirror(path, data) {
  files.set(path, Buffer.from(data))
}
function raster(name, svg, width) {
  const image = new Resvg(svg, { fitTo: { mode: 'width', value: width } }).render()
  mirror('brand/png/agent-buddy-' + name + '.png', image.asPng())
}

mirror(studio + 'system.json', source('system.json'))
mirror('docs/assets/voxy/specialists-r2.png', source('specialists/states.png'))
mirror('docs/assets/voxy/studio-cast.webp', source('art/cast.webp'))
for (const [key, {skin, id}] of Object.entries(system.profiles)) {
  assert.match(skin, /^pets\/[a-z]+\/[a-z]+\.skin\.json$/)
  assert.equal(skin, 'pets/' + key + '/' + key + '.skin.json')
  const pack = JSON.parse(source(skin))
  assert.equal(pack.schema, 'agent-buddy.skin.v1')
  assert.equal(pack.version, system.version)
  assert.equal(pack.id, 'dcc-mcp.' + id)
  assert.equal(pack.brand.hud_title.toLowerCase(), system.products.buddy.toLowerCase())
  assert.equal(pack.sprites.flip_with_gaze, false)
  assert.equal(pack.sprites.scale, 1)
  for (const pose of poses) assert.equal(pack.sprites[pose], pose + '.png')
  mirror(studio + skin, source(skin))
}
for (const theme of ['light', 'dark', 'mono']) {
  const lockup = buddy('lockup-' + theme + '.svg')
  assert.match(lockup.toString(), /<title>DCC Buddy<\/title>/)
  mirror('brand/lockup-' + theme + '.svg', lockup)
  mirror('brand/mark-' + theme + '.svg', buddy('mark-' + theme + '.svg'))
  if (theme !== 'mono') {
    mirror('brand/agent-buddy-lockup-' + theme + '.svg', lockup)
    raster('lockup-' + theme, lockup, 1263)
  }
}
const tile = buddy('app.svg')
const mark = buddy('mark-light.svg')
mirror('brand/agent-buddy-app-icon.svg', tile)
mirror('brand/agent-buddy-favicon.svg', tile)
mirror('brand/agent-buddy-mark.svg', mark)
raster('mark-512', mark, 512)
for (const size of [16, 24, 32, 48, 64, 128, 256, 512, 1024]) {
  mirror('brand/png/agent-buddy-' + size + '.png', buddy('app-' + size + '.png'))
}
for (const file of [studio + 'brand/app.ico', 'brand/ico/agent-buddy.ico', 'brand/ico/favicon.ico']) {
  mirror(file, buddy('app.ico'))
}

// Retain the existing bright and template filenames with the current silhouette.
const {ink, ivory} = system.color
const bright = tile.toString().replace(ink, ivory).replace('fill="' + ivory + '" fill-rule', 'fill="' + ink + '" fill-rule')
mirror('brand/agent-buddy-app-icon-bright.svg', bright)
raster('bright-512', bright, 512)
for (const [variant, color] of [['template', '#000000'], ['light', '#FFFFFF']]) {
  const tray = buddy('mark-mono.svg').toString().replaceAll(ink, color)
  mirror('brand/agent-buddy-tray-' + variant + '.svg', tray)
  for (const size of [16, 32, 64]) raster('tray-' + variant + '-' + size, tray, size)
}

// The artist owns these sources. Validate, never overwrite, the delivered sprites.
const outputs = new Map()
function checkImage(path) {
  const expected = source(path)
  assert(readFileSync(join(root, studio, path)).equals(expected), path)
  assert.equal(expected.readUInt32BE(16), 256, path)
  assert.equal(expected.readUInt32BE(20), 256, path)
  assert.equal(expected[25], 6, path + ' must be RGBA')
  outputs.set(studio + path, sha256(expected))
}
for (const key of Object.keys(system.profiles)) {
  for (const pose of poses) checkImage('pets/' + key + '/' + pose + '.png')
}
for (const id of leads) {
  for (const pose of ['', '-thinking', '-searching', '-executing', '-waiting', '-success', '-failed', '-speaking', '-blink']) {
    checkImage('portraits/' + id + pose + '.png')
  }
}
for (const [path, data] of files) {
  const target = join(root, path)
  if (mode) {
    assert(canonical(path, readFileSync(target)).equals(data), path)
  } else {
    writeFileSync(target, data)
  }
  outputs.set(path, sha256(data))
}
const manifest = {
  schema: 'dcc-buddy.studio-assets.v1', product: system.products.buddy, source: 'dcc-mcp/artwork',
  version: system.version, design: review.design, leads, specialists: roles, poses,
  digest: 'SHA-256, LF for JSON/SVG, exact bytes otherwise',
  inputs: Object.fromEntries([...inputs].sort()), outputs: Object.fromEntries([...outputs].sort()),
}
const path = join(root, 'brand/studio-manifest.json')
if (mode === '--check') assert.deepEqual(JSON.parse(readFileSync(path)), manifest, 'Studio manifest drift')
else writeFileSync(path, JSON.stringify(manifest, null, 2) + '\n')
console.log('DCC Buddy · ' + files.size + ' mirrors, 27 portraits, 15 lead poses, 35 R2 specialist poses')
