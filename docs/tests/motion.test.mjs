import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { bundled, deploy } from '../../scripts/deploy-motion.mjs'

test('the default offline source pins all 3,600 frames and preserves WebP bytes', async t => {
  const root = await mkdtemp(join(tmpdir(), 'dcc-buddy-motion-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  const target = join(root, 'pack')
  const manifest = await deploy(bundled, target)
  const entries = Object.values(manifest.actors).flatMap(poses => Object.values(poses))
  assert.equal(entries.length, 30)
  assert.equal(entries.reduce((sum, entry) => sum + entry.unique, 0), 3600)
  assert.deepEqual(await deploy(bundled, target, true), manifest)
  await assert.rejects(deploy(bundled, target), /new output directory/)
  const file = join(target, 'chick/cua.webp')
  const bytes = await readFile(file)
  bytes[80] ^= 1
  await writeFile(file, bytes)
  await assert.rejects(deploy(bundled, target, true), /chick\/cua/)
  await assert.rejects(deploy(target, join(root, 'damaged')), /chick\/cua/)
  const changed = structuredClone(manifest)
  changed.actors.chick.cua.sha256 = createHash('sha256').update(bytes).digest('hex')
  await writeFile(join(target, 'manifest.json'), JSON.stringify(changed))
  await assert.rejects(deploy(target, join(root, 'rehashed')), /Artwork lock/)
  const invalid = { ...manifest, fps: 30 }
  await writeFile(join(target, 'manifest.json'), JSON.stringify(invalid))
  await assert.rejects(deploy(target, join(root, 'invalid')), /fps/)
})
