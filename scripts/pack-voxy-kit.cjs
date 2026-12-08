#!/usr/bin/env node
'use strict';
// Dependency-free, reproducible cross-platform ZIP packager for the Voxy portable kit.
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');

const REPO_ROOT = path.resolve(__dirname, '..');
const HELP = `Build a self-contained, reproducible Voxy portable kit ZIP (Node.js only):
  node scripts/pack-voxy-kit.cjs --out ./voxy-portable-kit.zip

  --out <path.zip>  NEW .zip file under an existing parent directory (no overwrite).
  --help, -h        Show this help without writing any files.
`;

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) c = (c & 1) ? (0xEDB88320 ^ (c >>> 1)) : (c >>> 1);
    t[i] = c >>> 0;
  }
  return t;
})();

function crc32(buf) {
  let c = 0xFFFFFFFF;
  for (let i = 0; i < buf.length; i++) c = CRC_TABLE[(c ^ buf[i]) & 0xFF] ^ (c >>> 8);
  return (c ^ 0xFFFFFFFF) >>> 0;
}

function walkFiles(rootDir, relDir, out) {
  const abs = path.join(rootDir, relDir);
  if (!fs.existsSync(abs)) return;
  const items = fs.readdirSync(abs, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name));
  for (const item of items) {
    if (item.isSymbolicLink()) throw new Error(`Refusing to archive symlink: ${path.join(relDir, item.name)}`);
    const nextRel = relDir ? `${relDir}/${item.name}` : item.name;
    if (item.isDirectory()) walkFiles(rootDir, nextRel, out);
    else if (item.isFile()) out.push(nextRel);
  }
}

function buildKitReadme() {
  return Buffer.from(`# Agent Buddy / Voxy Portable Kit

This self-contained bundle lets humans and AI agents reuse Voxy visual tokens, 344 transparent sprite/FX frames, the offline HTML workbench, executable behavior contracts, and portable Agent Skills without installing DCC plugins or running a daemon.

## Start Here

- **Offline Sprite & FX Workbench (Browser only)**: [\`docs/design/sprites/index.html\`](docs/design/sprites/index.html)
- **Standalone & Cross-Platform Guide**: [\`docs/PORTABILITY.md\`](docs/PORTABILITY.md)
- **Agent Implementation Handbook**: [\`docs/design/README.md\`](docs/design/README.md) · [\`voxy-family.v1.json\`](docs/design/voxy-family.v1.json) · [\`resolve-voxy.cjs\`](docs/design/resolve-voxy.cjs)
- **Portable Agent Skills**: [\`skills/README.md\`](skills/README.md) (\`voxy-asset-kit\`, \`voxy-behavior-port\`)
- **Zero-DCC Examples**: [\`examples/portable/atlas-viewer.html\`](examples/portable/atlas-viewer.html) · [\`examples/portable/voxy_assets.py\`](examples/portable/voxy_assets.py)

## Verify After Extracting (Node.js 22+)

\`\`\`bash
node docs/design/sprites/build-catalog.cjs --check
node --test docs/tests/voxy-sprite-library.test.cjs docs/tests/voxy-portable-use.test.cjs
\`\`\`

This bundle does not include native OS overlay binaries or auto-install any global skin configuration.
`, 'utf8');
}

function buildKitEntries(root = REPO_ROOT) {
  const requiredFiles = [
    'LICENSE',
    'docs/PORTABILITY.md',
    'docs/DESIGN-SPEC-voxy-family.md',
    'docs/RFC-0001-agent-buddy-architecture.md',
    'skills/README.md',
    'skills/voxy-asset-kit/SKILL.md',
    'skills/voxy-behavior-port/SKILL.md',
    'examples/portable/atlas-viewer.html',
    'examples/portable/voxy_assets.py',
    'scripts/pack-voxy-kit.cjs',
    'docs/tests/voxy-sprite-library.test.cjs',
    'docs/tests/voxy-portable-use.test.cjs',
    'docs/tests/voxy-portable-pack.test.cjs',
  ];
  const rels = [...requiredFiles];
  walkFiles(root, 'docs/design', rels);
  const unique = [...new Set(rels)].sort();
  const entries = [{ name: 'README.md', data: buildKitReadme() }];
  for (const rel of unique) {
    if (rel.includes('..') || path.isAbsolute(rel)) throw new Error(`Invalid archive path: ${rel}`);
    const full = path.join(root, rel);
    const st = fs.lstatSync(full);
    if (st.isSymbolicLink() || !st.isFile()) throw new Error(`Expected regular file: ${rel}`);
    entries.push({ name: rel, data: fs.readFileSync(full) });
  }
  entries.sort((a, b) => a.name.localeCompare(b.name));
  return entries;
}

function encodeZip(entries) {
  const locals = [], centrals = [];
  let offset = 0;
  // Fixed DOS timestamp (1980-01-01 00:00:00) ensures byte-for-byte determinism.
  const dosTime = 0, dosDate = 0x0021;
  for (const { name, data } of entries) {
    const nameBuf = Buffer.from(name, 'utf8');
    const crc = crc32(data);
    const compressed = zlib.deflateRawSync(data, { level: 9 });
    const useDeflate = compressed.length < data.length;
    const body = useDeflate ? compressed : data;
    const method = useDeflate ? 8 : 0;

    const local = Buffer.alloc(30 + nameBuf.length);
    local.writeUInt32LE(0x04034B50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0x0800, 6); // UTF-8 filename flag
    local.writeUInt16LE(method, 8);
    local.writeUInt16LE(dosTime, 10);
    local.writeUInt16LE(dosDate, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(body.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBuf.length, 26);
    local.writeUInt16LE(0, 28);
    nameBuf.copy(local, 30);

    const central = Buffer.alloc(46 + nameBuf.length);
    central.writeUInt32LE(0x02014B50, 0);
    central.writeUInt16LE(20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(0x0800, 8);
    central.writeUInt16LE(method, 10);
    central.writeUInt16LE(dosTime, 12);
    central.writeUInt16LE(dosDate, 14);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(body.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(nameBuf.length, 28);
    central.writeUInt16LE(0, 30);
    central.writeUInt16LE(0, 32);
    central.writeUInt16LE(0, 34);
    central.writeUInt16LE(0, 36);
    central.writeUInt32LE(0, 38);
    central.writeUInt32LE(offset, 42);
    nameBuf.copy(central, 46);

    locals.push(local, body);
    centrals.push(central);
    offset += local.length + body.length;
  }
  const cdBuf = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054B50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cdBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);
  return Buffer.concat([...locals, cdBuf, eocd]);
}

function readZipEntries(zipBuf) {
  let eocdOff = -1;
  for (let i = zipBuf.length - 22; i >= Math.max(0, zipBuf.length - 65557); i--) {
    if (zipBuf.readUInt32LE(i) === 0x06054B50) { eocdOff = i; break; }
  }
  if (eocdOff < 0) throw new Error('Invalid ZIP: missing EOCD');
  const count = zipBuf.readUInt16LE(eocdOff + 10);
  let pos = zipBuf.readUInt32LE(eocdOff + 16);
  const out = new Map();
  for (let i = 0; i < count; i++) {
    if (zipBuf.readUInt32LE(pos) !== 0x02014B50) throw new Error('Invalid ZIP central directory');
    const method = zipBuf.readUInt16LE(pos + 10);
    const expectedCrc = zipBuf.readUInt32LE(pos + 16);
    const compSize = zipBuf.readUInt32LE(pos + 20);
    const uncompSize = zipBuf.readUInt32LE(pos + 24);
    const nameLen = zipBuf.readUInt16LE(pos + 28);
    const extraLen = zipBuf.readUInt16LE(pos + 30);
    const commentLen = zipBuf.readUInt16LE(pos + 32);
    const localOff = zipBuf.readUInt32LE(pos + 42);
    const name = zipBuf.subarray(pos + 46, pos + 46 + nameLen).toString('utf8');
    pos += 46 + nameLen + extraLen + commentLen;

    if (zipBuf.readUInt32LE(localOff) !== 0x04034B50) throw new Error(`Invalid local header for ${name}`);
    const lNameLen = zipBuf.readUInt16LE(localOff + 26);
    const lExtraLen = zipBuf.readUInt16LE(localOff + 28);
    const dataStart = localOff + 30 + lNameLen + lExtraLen;
    const raw = zipBuf.subarray(dataStart, dataStart + compSize);
    const data = method === 8 ? zlib.inflateRawSync(raw) : method === 0 ? Buffer.from(raw) : (() => { throw new Error(`Unsupported method ${method}`); })();
    if (data.length !== uncompSize || crc32(data) !== expectedCrc) throw new Error(`CRC/size mismatch for ${name}`);
    out.set(name, data);
  }
  return out;
}

function resolveOut(outArg) {
  if (!outArg || !outArg.trim()) throw new Error('--out must specify a new .zip path');
  if (path.extname(outArg).toLowerCase() !== '.zip') throw new Error('--out must end with .zip');
  const resolved = path.resolve(outArg);
  if (resolved.split(/[\\/]/).some(s => /^\.(?:dcc-mcp|dcc-cua)$/i.test(s))) {
    throw new Error('Refusing to write inside a live DCC configuration directory');
  }
  const parent = path.dirname(resolved);
  if (!fs.existsSync(parent) || !fs.statSync(parent).isDirectory()) {
    throw new Error(`Parent directory does not exist: ${parent}`);
  }
  if (fs.lstatSync(resolved, { throwIfNoEntry: false })) {
    throw new Error(`Refusing to overwrite existing file: ${resolved}`);
  }
  return resolved;
}

function packKit(outPath, root = REPO_ROOT) {
  const dest = resolveOut(outPath);
  const entries = buildKitEntries(root);
  const zipBuf = encodeZip(entries);
  const tmp = path.join(path.dirname(dest), `.voxy-kit-${process.pid}-${Date.now()}.tmp`);
  try {
    fs.writeFileSync(tmp, zipBuf, { flag: 'wx' });
    fs.renameSync(tmp, dest);
  } catch (err) {
    fs.rmSync(tmp, { force: true });
    throw err;
  }
  return { dest, count: entries.length, bytes: zipBuf.length };
}

if (require.main === module) {
  try {
    const args = process.argv.slice(2);
    if (args.length === 1 && ['-h', '--help'].includes(args[0])) {
      process.stdout.write(HELP);
    } else if (args.length === 2 && args[0] === '--out') {
      const res = packKit(args[1]);
      console.log(`Packed ${res.count} files (${res.bytes} bytes) -> ${res.dest}`);
    } else {
      throw new Error('Expected --out <new.zip> or --help');
    }
  } catch (err) {
    console.error(`pack-voxy-kit: ${err.message}`);
    process.exitCode = 1;
  }
}

module.exports = { buildKitEntries, encodeZip, readZipEntries, packKit };
