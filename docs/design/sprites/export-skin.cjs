#!/usr/bin/env node
'use strict';
// Offline pack writer. SVG geometry is owned exclusively by the catalog renderer.
const fs = require('node:fs');
const path = require('node:path');
const {spawnSync} = require('node:child_process');
const tokens = require('../voxy-family.v1.json');
const {renderSprite} = require('./draw-sprite.cjs');

const SIZE = 128, COLS = 4;
// The custom-grid contract has `review`, not `look`. Codex v2's directional
// look_a/look_b banks are not four-frame animations; do not advertise them here.
const ROWS = [['idle', 'idle'], ['look', 'review'], ['work', 'work'], ['happy', 'happy'], ['warn', 'warn']];
const PROFILES = Object.keys(tokens.profiles), ROLES = Object.keys(tokens.roles);
const HELP = `Export a Voxy pack (Node.js + ImageMagick 7 with SVG support):
  node docs/design/sprites/export-skin.cjs --profile fold --role model --out ./fold-model-pack

  --profile    ${PROFILES.join(' | ')}
  --role       ${ROLES.join(' | ')}
  --out        NEW local directory under an existing parent. No overwrite or activation.
  --help, -h   Show this help. No files written.

cua-skin.json: idle/look/work/happy/warn PNGs, each the first 128 px cel.
atlas.skin.json: atlas.png, four columns, rows idle/review(look)/work/happy/warn.
The two manifests are alternatives. Keep PNGs beside their manifest. No badges are baked in.
`;

function parse(args) {
  const flags = new Map();
  for (let i = 0; i < args.length; i += 2) {
    const flag = args[i], value = args[i + 1];
    if (!['--profile', '--role', '--out'].includes(flag) || flags.has(flag) || !value || value.startsWith('--'))
      throw Error(`Expected unique --profile, --role and --out options with values; see --help`);
    flags.set(flag, value);
  }
  const profile = flags.get('--profile'), role = flags.get('--role'), out = flags.get('--out');
  if (!PROFILES.includes(profile)) throw Error(`--profile must be one of: ${PROFILES.join(', ')}`);
  if (!ROLES.includes(role)) throw Error(`--role must be one of: ${ROLES.join(', ')}`);
  if (!out) throw Error('--out must name a new directory');
  return {profile, role, out};
}

function assertAbsent(dest) {
  if (fs.lstatSync(dest, {throwIfNoEntry: false})) throw Error('--out already exists; choose a NEW directory');
}
function outputDir(out) {
  const drive = process.platform === 'win32' && /^[a-z]:[\\/]/i.test(out);
  if (!out.trim() || /^(?:[\\/]{2}|[a-z]+:\/\/)/i.test(out) || /[\x00-\x1f\x7f<>:"|?*]/.test(drive ? out.slice(2) : out))
    throw Error('--out must be a local directory path');
  const parts = (drive ? out.slice(2) : out).split(/[\\/]/).filter(Boolean);
  if (!parts.length || parts.at(-1) === '.' || parts.some(p => p !== '.' && (/[. ]$/.test(p) || /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i.test(p))))
    throw Error('--out must name a new directory; parent traversal, reserved names and trailing dots/spaces are not supported');
  const requested = path.resolve(out);
  // Never create a drop-in configuration, even if the caller points through a symlink.
  const dest = path.join(fs.realpathSync(path.dirname(requested)), path.basename(requested));
  if ([requested, dest].some(p => p.split(/[\\/]/).some(s => /^\.(?:dcc-mcp|dcc-cua)$/i.test(s))))
    throw Error('Use a separate export directory, not a live DCC configuration folder');
  if (!fs.statSync(path.dirname(dest)).isDirectory()) throw Error('--out parent must be an existing directory');
  assertAbsent(dest);
  return dest;
}

function magick(cwd, args) {
  // All image arguments are generated basenames in a private stage, never user paths.
  const r = spawnSync('magick', ['-limit', 'thread', '1', ...args],
    {cwd, timeout: 20_000, maxBuffer: 512 * 1024, windowsHide: true, shell: false, encoding: 'utf8'});
  if (r.error?.code === 'ENOENT') throw Error('ImageMagick 7 (magick) with SVG support is required to export PNGs');
  if (r.error) throw r.error;
  if (r.status !== 0) throw Error(`ImageMagick failed: ${(r.stderr || r.signal || r.status).toString().trim().slice(0, 500)}`);
}
const PNG_OPTS = ['-alpha', 'on', '-depth', '8', '-strip', '-define', 'png:exclude-chunks=all'];

function skinManifests(profile, role) {
  const r = tokens.roles[role], p = tokens.palette;
  const roleColors = Object.fromEntries(ROLES.map(k => [k, tokens.roles[k].primary]));
  const base = {
    schema: 'dcc-cua.skin.v1', id: `voxy.${profile}.${role}`, name: `${tokens.profiles[profile].labelEn} / ${r.labelEn}`,
    palette: {primary: r.primary, secondary: r.bevel, accent: r.primary, eye: profile === 'classic' ? p.classicEye : p.ink,
      ...(profile === 'classic' ? {pupil: p.classicPupil} : {}), tab: p.tab, success: p.success, warn: p.warning,
      role_colors: roleColors, swarm_palette: Object.values(roleColors)},
    geometry: {zero_halo: true}, particles: {kind: 'none', count: 0},
    // These packs carry body poses only: input effects and verified feedback are separate caller-owned layers.
    motion: {idle_animation: 'still', celebrate_animation: 'none', gaze_ticks: false, blink_interval_secs: 0},
    effects: {click_burst: 'none', celebrate_count: 0, done_badge: 'none', aura_style: 'none'},
  };
  return {
    'cua-skin.json': {...base, body_shape: 'custom_sprite', sprites: {
      ...Object.fromEntries(ROWS.map(([state]) => [state, `${state}.png`])), flip_with_gaze: false, accent_ring: false, scale: 1,
    }},
    'atlas.skin.json': {...base, id: base.id + '.atlas', name: base.name + ' Atlas', body_shape: 'sprite_atlas', sprite_atlas: {
      format: 'custom_grid', image: 'atlas.png', cols: COLS, rows: ROWS.length, fps: 8, scale: 1, accent_ring: false,
      states: Object.fromEntries(ROWS.map(([, selector], row) => [selector, {row, frames: COLS}])),
    }},
  };
}

function checkPng(file, width, height, encodedLimit) {
  const b = fs.readFileSync(file);
  if (b.length < 45 || b.subarray(0, 8).toString('hex') !== '89504e470d0a1a0a' ||
      b.readUInt32BE(8) !== 13 || b.toString('ascii', 12, 16) !== 'IHDR' || b.readUInt32BE(16) !== width || b.readUInt32BE(20) !== height ||
      b[24] !== 8 || b[25] !== 6 || 22 + 4 * Math.ceil(b.length / 3) > encodedLimit)
    throw Error(`Expected bounded ${width}×${height} RGBA8 PNG: ${path.basename(file)}`);
}
function cell(raw, fullWidth, x, y) {
  const tile = Buffer.alloc(SIZE * SIZE * 4);
  for (let j = 0; j < SIZE; j++) {
    const offset = 4 * ((y * SIZE + j) * fullWidth + x * SIZE);
    raw.copy(tile, j * SIZE * 4, offset, offset + SIZE * 4);
  }
  return tile;
}
function checkCell(tile, label) {
  let opaque = false;
  for (let y = 0; y < SIZE; y++) for (let x = 0; x < SIZE; x++) {
    const a = tile[(y * SIZE + x) * 4 + 3];
    if ((x === 0 || x === SIZE-1 || y === 0 || y === SIZE-1) && a !== 0) throw Error(`Artwork touches a cell edge: ${label}`);
    if (a === 255) opaque = true;
  }
  if (!opaque) throw Error(`Empty or unintentionally translucent cel: ${label}`);
}
function renderPack(stage, profile, role) {
  const work = path.join(stage, 'work');
  fs.mkdirSync(work);
  const rows = [], moods = [];
  for (const [row, [state]] of ROWS.entries()) {
    const sources = [];
    for (let frame = 0; frame < COLS; frame++) {
      const file = `cel-${frame}.svg`;
      fs.writeFileSync(path.join(work, file), renderSprite({profile, role, state, frame, size: SIZE}));
      sources.push(`svg:${file}`);
    }
    const name = `row-${row}.png`;
    magick(work, ['-background', 'none', ...sources, '+append', ...PNG_OPTS, `PNG32:${name}`]);
    rows.push(name);
    magick(work, [name, '-crop', `${SIZE}x${SIZE}+0+0`, '+repage', ...PNG_OPTS, `PNG32:${state}.png`]);
    moods.push(`${state}.png`);
  }
  magick(work, [...rows, '-append', ...PNG_OPTS, 'PNG32:atlas.png']);
  checkPng(path.join(work, 'atlas.png'), SIZE*COLS, SIZE*ROWS.length, 4*1024*1024);
  for (const name of moods) checkPng(path.join(work, name), SIZE, SIZE, 256*1024);
  // Re-open the actual deliverables. Test uncompressed pixels, not PNG file hashes.
  magick(work, ['atlas.png', '-depth', '8', 'RGBA:atlas.rgba']);
  magick(work, [...moods, '-append', '-depth', '8', 'RGBA:first.rgba']);
  const raw = fs.readFileSync(path.join(work, 'atlas.rgba')), first = fs.readFileSync(path.join(work, 'first.rgba'));
  if (raw.length !== COLS*ROWS.length*SIZE*SIZE*4 || first.length !== ROWS.length*SIZE*SIZE*4) throw Error('Could not decode all PNG pixels');
  const posters = [];
  for (let y = 0; y < ROWS.length; y++) {
    const distinct = [];
    for (let x = 0; x < COLS; x++) {
      const tile = cell(raw, SIZE*COLS, x, y);
      checkCell(tile, `${ROWS[y][0]} frame ${x}`);
      if (distinct.some(prior => prior.equals(tile))) throw Error(`Repeated animation cel in ${ROWS[y][0]}`);
      distinct.push(tile);
    }
    if (!distinct[0].equals(cell(first, SIZE, 0, y))) throw Error(`Frame-zero PNG does not match atlas row ${y}`);
    if (posters.some(prior => prior.equals(distinct[0]))) throw Error(`Duplicate mood PNG in ${ROWS[y][0]}`);
    posters.push(distinct[0]);
  }
  for (const name of [...moods, 'atlas.png']) fs.renameSync(path.join(work, name), path.join(stage, name));
  fs.rmSync(work, {recursive: true});
  for (const [name, json] of Object.entries(skinManifests(profile, role)))
    fs.writeFileSync(path.join(stage, name), JSON.stringify(json, null, 2) + '\n', {flag: 'wx'});
}

function publish(stage, dest) {
  assertAbsent(dest);
  if (process.platform === 'win32') {
    // Win32 cannot replace a directory with a directory in MoveFileEx.
    fs.renameSync(stage, dest);
  } else {
    // POSIX rename could replace an unrelated *empty* directory. Acquire the
    // name exclusively, then rename over our own empty reservation only.
    fs.mkdirSync(dest, {mode: 0o700});
    try { fs.renameSync(stage, dest); }
    catch (e) { fs.rmdirSync(dest); throw e; }
  }
}
function main(args) {
  if (args.length === 1 && ['-h', '--help'].includes(args[0])) {process.stdout.write(HELP); return;}
  const {profile, role, out} = parse(args), dest = outputDir(out);
  const stage = fs.mkdtempSync(path.join(path.dirname(dest), '.voxy-export-'));
  try { renderPack(stage, profile, role); publish(stage, dest); }
  finally { fs.rmSync(stage, {recursive: true, force: true}); }
  console.log(`Exported ${profile}/${role}: five RGBA PNGs, a 4×5 atlas and two skin manifests to ${out}`);
}
module.exports = {skinManifests};
if (require.main === module) {
  try { main(process.argv.slice(2)); }
  catch (e) { console.error('voxy-export: ' + e.message); process.exitCode = 1; }
}
