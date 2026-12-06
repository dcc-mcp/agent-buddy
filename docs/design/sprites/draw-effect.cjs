'use strict';

// Voxy design plates, not runtime effects or evidence of an input/scene edit.
// Render one cel only AFTER the caller has resolved the trusted behavior gate.
const { types: { isProxy } } = require('node:util');
const { palette, roles } = require('../voxy-family.v1.json');
const gateOf = new Map([
  ['paw-smear', 'reach'], ['key-impact', 'contact'], ['selection-corners', 'selection'],
  ['axis-ghost', 'unverified-transform'], ['joint-arc', 'rotate'], ['node-snap', 'graph'],
  ['verified-check', 'verified'], ['attention', 'mismatch'],
]);
const gates = new Set(gateOf.values());
const paints = new Set(['$primary', '$bevel', '$shell', '$ink', '$milk', '$paw', '$tab', '$success', '$warning']);
const arity = new Map([['M', 2], ['L', 2], ['Q', 4], ['C', 6], ['Z', 0]]);
const own = (obj, key) => Object.hasOwn(obj, key);
const fail = (where, reason) => { throw new TypeError(`${where}: ${reason}`); };

// Check descriptors before reading values. Recipes are passive JSON, not JS
// callbacks, accessors, class instances, proxies or decorated/sparse arrays.
function fields(o, required, optional, where) {
  if (!o || typeof o !== 'object' || isProxy(o) || ![Object.prototype, null].includes(Object.getPrototypeOf(o)))
    fail(where, 'expected a plain JSON object');
  for (const k of Reflect.ownKeys(o)) {
    if (!required.includes(k) && !optional.includes(k)) fail(where, 'unknown field');
    const d = Object.getOwnPropertyDescriptor(o, k);
    if (!d.enumerable || !own(d, 'value')) fail(where, 'expected ordinary JSON fields');
  }
  for (const k of required) if (!own(o, k)) fail(where, `missing ${k}`);
}
function list(a, min, max, where) {
  if (!a || isProxy(a) || !Array.isArray(a) || Object.getPrototypeOf(a) !== Array.prototype ||
      a.length < min || a.length > max || Reflect.ownKeys(a).length !== a.length + 1)
    fail(where, `expected dense JSON array, length ${min}..${max}`);
  for (let i = 0; i < a.length; i++) {
    const d = Object.getOwnPropertyDescriptor(a, i);
    if (!d || !d.enumerable || !own(d, 'value')) fail(where, 'invalid array element');
  }
}
function num(v, lo, hi, where, integer = false) {
  if (!Number.isFinite(v) || v < lo || v > hi || (integer && !Number.isInteger(v)))
    fail(where, `expected ${integer ? 'integer' : 'number'} in ${lo}..${hi}`);
}
function text(v, max, where) {
  if (typeof v !== 'string' || !v.trim() || v.length > max || /[<>\u0000-\u001f\u007f]/u.test(v))
    fail(where, 'expected bounded plain text');
}
function paint(v, gate, where) {
  if (!paints.has(v)) fail(where, 'unknown paint token');
  if ((v === '$success' && gate !== 'verified') || (v === '$warning' && gate !== 'mismatch'))
    fail(where, 'status paint requires its evidence gate');
}
function path(commands, where) {
  list(commands, 2, 48, where);
  let contour = false, drawn = false;
  for (const c of commands) {
    list(c, 1, 7, where);
    const [op, ...args] = c;
    if (!arity.has(op) || args.length !== arity.get(op)) fail(where, 'invalid absolute path command or arity');
    if (op === 'M') {
      if (contour && !drawn) fail(where, 'empty subpath');
      contour = true; drawn = false;
    } else {
      if (!contour || (op === 'Z' && !drawn)) fail(where, 'invalid subpath (begin with M)');
      if (op === 'Z') contour = false;
      drawn = true;
    }
    for (const n of args) num(n, 0, 128, where);
  }
  if (!drawn) fail(where, 'empty subpath');
}
function primitive(p, gate, where) {
  // Do not read p.kind until its own data descriptor has been checked.
  fields(p, ['kind'], ['fill','stroke','width','opacity','commands','cx','cy','r','x1','y1','x2','y2'], where);
  const style = ['fill','stroke','width','opacity'];
  switch (p.kind) {
    case 'path':
      fields(p, ['kind','commands'], style, where);
      path(p.commands, `${where}.commands`);
      break;
    case 'circle':
      fields(p, ['kind','cx','cy','r'], style, where);
      num(p.cx, 0, 128, where); num(p.cy, 0, 128, where); num(p.r, 0, 64, where);
      if (p.r <= 0 || p.r > Math.min(p.cx, p.cy, 128 - p.cx, 128 - p.cy)) fail(where, 'circle exceeds viewBox');
      break;
    case 'line':
      fields(p, ['kind','x1','y1','x2','y2','stroke','width'], ['opacity'], where);
      for (const k of ['x1','y1','x2','y2']) num(p[k], 0, 128, where);
      break;
    default: fail(where, 'unknown primitive');
  }
  if (!own(p,'fill') && !own(p,'stroke')) fail(where, 'missing paint');
  if (own(p,'stroke') !== own(p,'width')) fail(where, 'stroke and width must appear together');
  if (own(p,'width')) {
    num(p.width, 0, 12, where);
    if (!p.width) fail(where, 'width must be positive');
    paint(p.stroke, gate, where);
  }
  if (own(p,'fill')) paint(p.fill, gate, where);
  if (own(p,'opacity')) num(p.opacity, 0, 1, where);
}
function validateEffects(library) {
  fields(library, ['version','effects'], [], 'library');
  if (library.version !== 1) fail('library.version', 'expected 1');
  list(library.effects, 1, 64, 'library.effects');
  const ids = new Set();
  for (const [i, e] of library.effects.entries()) {
    const where = `effects[${i}]`;
    fields(e, ['id','label','description','gate','anchor','frames'], [], where);
    if (typeof e.id !== 'string' || e.id.length > 48 || !/^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/u.test(e.id) ||
        own(Object.prototype, e.id) || e.id === 'prototype' || ids.has(e.id)) fail(`${where}.id`, 'invalid or duplicate id');
    ids.add(e.id);
    text(e.label, 80, `${where}.label`); text(e.description, 400, `${where}.description`);
    if (!gates.has(e.gate) || (gateOf.has(e.id) && gateOf.get(e.id) !== e.gate)) fail(`${where}.gate`, 'unknown or mismatched gate');
    list(e.anchor, 2, 2, `${where}.anchor`);
    for (const n of e.anchor) num(n, 0, 1, `${where}.anchor`);
    list(e.frames, 3, 3, `${where}.frames`);
    for (const [f, frame] of e.frames.entries()) {
      list(frame, 1, 32, `${where}.frames[${f}]`);
      for (const [p, shape] of frame.entries()) primitive(shape, e.gate, `${where}.frames[${f}][${p}]`);
    }
  }
}

// Snapshot once so a caller extending its require(JSON) result cannot mutate
// the prevalidated catalog. Reject exotic properties before cloning any data.
const source = require('./effects.v1.json');
validateEffects(source);
const defaultLibrary = structuredClone(source);

function renderEffect(options, library = defaultLibrary) {
  fields(options, ['effect'], ['frame','size','role'], 'options');
  const { effect } = options;
  const frame = own(options,'frame') ? options.frame : 0;
  const size = own(options,'size') ? options.size : 128;
  const role = own(options,'role') ? options.role : 'lead';
  num(frame, 0, 2, 'frame', true); num(size, 1, 2048, 'size', true);
  if (typeof role !== 'string' || !own(roles, role)) fail('role', 'unknown roster id');
  if (library !== defaultLibrary) validateEffects(library);
  const recipe = library.effects.find(e => e.id === effect);
  if (!recipe) fail('effect', 'unknown effect id');
  function color(token) {
    const key = token.slice(1);
    const v = ['primary','bevel','shell'].includes(key) ? roles[role][key] : palette[key];
    if (!/^#[0-9a-f]{6}$/iu.test(v)) fail('palette', 'expected a six-digit family color');
    return v;
  }
  function svg(p) {
    const attrs = [`fill="${own(p,'fill') ? color(p.fill) : 'none'}"`];
    if (own(p,'stroke')) attrs.push(`stroke="${color(p.stroke)}"`, `stroke-width="${p.width}"`);
    if (own(p,'opacity')) attrs.push(`opacity="${p.opacity}"`);
    let geometry;
    if (p.kind === 'path') geometry = `d="${p.commands.map(c => c.join(' ')).join(' ')}"`;
    else geometry = (p.kind === 'circle' ? ['cx','cy','r'] : ['x1','y1','x2','y2']).map(k => `${k}="${p[k]}"`).join(' ');
    return `<${p.kind} ${geometry} ${attrs.join(' ')}/>`;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 128 128" stroke-linecap="round" stroke-linejoin="round">${recipe.frames[frame].map(svg).join('')}</svg>`;
}
module.exports = { renderEffect, validateEffects };
