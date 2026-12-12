// Read-only. Validate a local candidate or an exact Git tree without fetching.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'

const root = fileURLToPath(new URL('../', import.meta.url))
const { values } = parseArgs({ options: {
  artwork: { type: 'string' }, candidate: { type: 'boolean' }
} })
const read = path => readFileSync(join(root, path))
const lock = JSON.parse(read('artwork.lock.json'))
const brand = JSON.parse(read('brand/studio-manifest.json'))
const motion = JSON.parse(read('crates/agent-buddy-daemon/studio/portraits/motion/manifest.json'))
const sha = data => createHash('sha256').update(data).digest('hex')
function canonical(path, data) {
  return /\.(svg|json|md|css|ts)$/.test(path)
    ? Buffer.from(data.toString('utf8').replaceAll('\r\n', '\n')) : data
}

assert.equal(lock.source, 'dcc-mcp/artwork')
assert.equal(brand.source, lock.source)
assert.equal(brand.version, lock.version)
assert.equal(motion.parent, lock.version)
if (values.candidate) {
  assert.ok(values.artwork, 'Supply --artwork <local candidate>')
  assert.equal(lock.revision, null, 'Use normal verification for a pinned revision')
} else {
  assert.match(lock.revision ?? '', /^[0-9a-f]{40}$/, 'Missing full Artwork revision')
}
const sources = new Set(Object.keys(brand.inputs))
const prefix = 'studio/portraits/motion/'
sources.add(prefix + 'manifest.json')
for (const [actor, clips] of Object.entries(motion.actors)) {
  for (const [clip, entry] of Object.entries(clips)) {
    const name = prefix + actor + '/' + clip + '.webp'
    sources.add(name)
    assert.equal(lock.sha256[name], entry.sha256, name)
  }
}
for (const [name, digest] of Object.entries(brand.inputs)) assert.equal(lock.sha256[name], digest, name)
for (const [name, digest] of Object.entries(brand.outputs)) assert.equal(sha(canonical(name, read(name))), digest, name)
for (const name of sources) {
  if (/^studio\/(pets|portraits)\//.test(name) || name === 'studio/system.json') {
    assert.equal(lock.copies['crates/agent-buddy-daemon/' + name], name, name)
  }
}
for (const [name, source] of Object.entries(lock.copies)) {
  assert.equal(sha(canonical(name, read(name))), lock.sha256[source], name)
}

if (values.artwork) {
  // Compare the actual commit, including unmirrored source files. Do not rely
  // on a clean worktree, a floating ref, replace objects, or lazy network fetches.
  let tree
  if (!values.candidate) {
    const ls = execFileSync('git', ['--no-optional-locks', '--no-replace-objects',
      '-C', values.artwork, 'ls-tree', '-r', '-z', lock.revision + '^{commit}', '--', 'studio/'],
    { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024, env: { ...process.env, GIT_NO_LAZY_FETCH: '1' } })
    tree = new Map(ls.split('\0').filter(line => /^100(644|755) blob /.test(line)).map(line => {
      const [meta, path] = line.split('\t')
      return [path, meta.split(' ')[2]]
    }))
  }
  for (const [name, digest] of Object.entries(lock.sha256)) {
    assert.match(name, /^studio\/[a-zA-Z0-9._/-]+$/)
    assert.ok(!name.includes('..'))
    const bytes = canonical(name, readFileSync(join(values.artwork, name)))
    assert.equal(sha(bytes), digest, name)
    if (tree) {
      const blob = createHash('sha1').update('blob ' + bytes.length + '\0').update(bytes).digest('hex')
      assert.equal(tree.get(name), blob, 'Artwork revision mismatch: ' + name)
    }
  }
}
console.log(JSON.stringify({ revision: lock.revision, mode: values.candidate ? 'candidate' :
  values.artwork ? 'checkout-and-commit' : 'mirrors-only',
  sources: Object.keys(lock.sha256).length, mirrors: Object.keys(lock.copies).length,
  brandInputs: Object.keys(brand.inputs).length, brandOutputs: Object.keys(brand.outputs).length }))
