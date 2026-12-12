// Offline deployment. Copy the reviewed WebPs byte-for-byte, never fetch art.
import { createHash } from 'node:crypto'
import { existsSync } from 'node:fs'
import { mkdir, mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import assert from 'node:assert/strict'

const repo = fileURLToPath(new URL('../', import.meta.url))
const pin = JSON.parse(await readFile(join(repo, 'brand/studio-manifest.json')))
const lock = JSON.parse(await readFile(join(repo, 'artwork.lock.json')))
const source = 'studio/portraits/motion'
export const bundled = join(repo, 'crates/agent-buddy-daemon', source)
const clips = ['idle', 'thinking', 'searching', 'executing', 'waiting', 'success', 'failed', 'speaking', 'mcp', 'cua']
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex')

export async function deploy(input, output, check = false) {
  const target = resolve(output)
  const text = (await readFile(join(input, 'manifest.json'), 'utf8')).replaceAll('\r\n', '\n')
  const manifest = JSON.parse(text)
  const spec = {
    product: 'DCC Buddy', parent: pin.version, format: 'webp', cell: 128,
    columns: 12, rows: 10, frames: 120, fps: 60, durationMs: 2000,
    layout: 'row-major', oneShot: ['success', 'failed'], dispatch: ['mcp', 'cua']
  }
  for (const [key, value] of Object.entries(spec)) assert.deepEqual(manifest[key], value, key)
  assert.deepEqual(Object.keys(manifest.actors).sort(), ['chick', 'classic', 'fold'])
  assert.equal(lock.source, pin.source)
  assert.equal(lock.version, pin.version)
  assert.equal(sha256(text), lock.sha256[source + '/manifest.json'], 'Artwork lock: manifest.json')
  let staging
  if (check) {
    assert.equal((await readFile(join(target, 'manifest.json'), 'utf8')).replaceAll('\r\n', '\n'), text)
  } else {
    if (existsSync(target)) throw Error('Choose a new output directory or use --check')
    await mkdir(dirname(target), { recursive: true })
    staging = await mkdtemp(target + '.tmp-')
  }
  try {
    for (const [profile, poses] of Object.entries(manifest.actors)) {
      assert.deepEqual(Object.keys(poses).sort(), [...clips].sort())
      if (staging) await mkdir(join(staging, profile))
      for (const clip of clips) {
        const name = profile + '/' + clip + '.webp'
        const entry = poses[clip]
        assert.equal(entry.sha256, lock.sha256[source + '/' + name], 'Artwork lock: ' + name)
        assert.equal(entry.unique, spec.frames, name)
        const data = await readFile(join(input, name))
        assert.ok(data.length <= 3 * 1024 * 1024, name)
        assert.equal(data.length, entry.bytes, name)
        assert.equal(sha256(data), entry.sha256, name)
        if (staging) await writeFile(join(staging, name), data)
        else if (resolve(input) !== target) {
          assert.equal(sha256(await readFile(join(target, name))), entry.sha256, name)
        }
      }
    }
    if (staging) {
      await writeFile(join(staging, 'manifest.json'), text)
      await rename(staging, target)
      staging = undefined
    }
  } finally {
    if (staging) await rm(staging, { recursive: true, force: true })
  }
  return manifest
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({ options: {
    artwork: { type: 'string' }, out: { type: 'string' }, check: { type: 'boolean' }
  } })
  const input = values.artwork ? resolve(values.artwork, source) : bundled
  const target = values.out || (values.artwork || values.check ? bundled :
    process.env.DCC_BUDDY_MOTION_DIR || join(process.env.CARGO_TARGET_DIR || join(repo, 'target'), 'release', 'dcc-buddy-motion'))
  await deploy(input, target, values.check)
  console.log((values.check ? 'Verified ' : 'Prepared ') + resolve(target))
}
