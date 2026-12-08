// Run from any directory: node --test docs/tests/voxy-persona-lab.test.cjs
'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync, statSync } = require('node:fs');
const { resolve } = require('node:path');
const vm = require('node:vm');

const dir = resolve(__dirname, '..');
const rigCode = readFileSync(resolve(dir, 'assets/persona/chibi-rig.js'), 'utf8');
const html = readFileSync(resolve(dir, 'agent-buddy-persona-lab.html'), 'utf8');

const env = vm.createContext({ Math, console, performance });
env.window = env;
vm.runInContext(rigCode, env);
const {
  PERSONAS,
  ChibiBuddy,
  SolidTactileVoxy,
  drawDetailedStudioDesk,
  drawDetailed3DSubject
} = env.window.ChibiPersonaEngine;

function makeValidatingCtx() {
  let depth = 0, draws = 0;
  const grad = { addColorStop(p) { assert(Number.isFinite(p) && p >= 0 && p <= 1); } };
  const base = { globalAlpha: 1, lineWidth: 1, lineDashOffset: 0 };
  const ctx = new Proxy(base, {
    get(o, k) {
      if (k in o) return o[k];
      return (...args) => {
        for (const a of args) if (typeof a === 'number') assert(Number.isFinite(a), `non-finite arg in ${String(k)}`);
        if (k === 'save') depth++;
        if (k === 'restore') { depth--; assert(depth >= 0, 'unbalanced restore'); }
        if (k === 'createLinearGradient' || k === 'createRadialGradient') return grad;
        if (k === 'measureText') return { width: String(args[0] || '').length * 7 };
        draws++;
      };
    }
  });
  return { ctx, getDepth: () => depth, getDraws: () => draws, resetDraws: () => { draws = 0; } };
}

test('IP-clean CG/VFX studio personas have unique silhouettes/tools and zero fantasy/idol/animal clichés', () => {
  const ids = Object.keys(PERSONAS);
  assert.deepEqual(ids, ['voxie', 'poly', 'rigi', 'lumi', 'keya', 'nody']);

  const bannedTokens = new Set([
    'crown', 'twintails', 'witch_prism', 'odango', 'catears',
    'whale', 'shark', 'wand', 'staff', 'rune', 'pleated_skirt'
  ]);
  const hairs = new Set(), headgears = new Set(), garments = new Set(), props = new Set();

  for (const [id, p] of Object.entries(PERSONAS)) {
    assert.equal(p.role === 'lead', id === 'voxie', `${id} lead role exclusivity`);
    assert.equal(p.headgear === 'loupe_visor', id === 'voxie', `${id} director loupe visor exclusivity`);
    for (const field of [p.hairStyle, p.headgear, p.garment, p.prop]) {
      assert(!bannedTokens.has(field), `banned cliché token "${field}" on ${id}`);
    }
    hairs.add(p.hairStyle);
    headgears.add(p.headgear);
    garments.add(p.garment);
    props.add(p.prop);
  }
  assert.equal(hairs.size, 6, '6 distinct studio hairstyles');
  assert.equal(headgears.size, 6, '6 distinct studio headgears');
  assert.equal(garments.size, 6, '6 distinct techwear garments');
  assert.equal(props.size, 6, '6 distinct CG production props');
});

test('24-layer ChibiBuddy renders 8 actions, X-ray springs, touch physics, and P0 0-pixel gate cleanly', () => {
  const { ctx, getDepth, getDraws, resetDraws } = makeValidatingCtx();
  const actions = ['idle', 'holo', 'desk', 'cast', 'eureka', 'tea', 'sleep', 'victory'];

  for (const id of Object.keys(PERSONAS)) {
    const b = new ChibiBuddy(id, { x: 240, y: 300, R: 68 });
    b.pointer = { active: true, x: 0.65, y: -0.35 };
    for (const act of actions) {
      b.action = act;
      b.xray = act === 'holo';
      if (act === 'idle') b.pat();
      if (act === 'tea') b.poke();
      for (let step = 0; step < 6; step++) b.update(1 / 60, false);
      const res = b.draw(ctx, { targetWorld: { x: 420, y: 180 } });
      assert.equal(res.rendered, true);
      assert.equal(res.layers, 24);
      assert.equal(getDepth(), 0);
    }
    // P0 Capture Gate: zero canvas draws!
    b.guard = 'capture';
    resetDraws();
    const p0 = b.draw(ctx);
    assert.equal(p0.priority, 'P0_CAPTURE_0PX');
    assert.equal(p0.layers, 0);
    assert.equal(getDraws(), 0);

    // P1 Human Yield: reduced opacity, safe pose
    b.guard = 'yield';
    const p1 = b.draw(ctx);
    assert.equal(p1.priority, 'P1_HUMAN_YIELD');
    assert.equal(getDepth(), 0);
  }
});

test('SolidTactileVoxy, CNC Studio Desk, and 3D SubD Viewport Subject render all modes with finite coordinates', () => {
  const { ctx, getDepth, getDraws, resetDraws } = makeValidatingCtx();
  const modes = ['idle', 'holo', 'desk', 'cast', 'eureka', 'tea', 'sleep', 'victory', 'inspect', 'yield'];

  for (const id of Object.keys(PERSONAS)) {
    const s = new SolidTactileVoxy(id, { x: 260, y: 310, r: 72 });
    s.pointer = { active: true, x: -0.45, y: 0.35 };
    for (const m of modes) {
      s.mode = m;
      s.xray = m === 'holo';
      if (m === 'idle') s.pat();
      if (m === 'tea') s.poke();
      s.update(1 / 60, false);
      const res = s.draw(ctx, { targetWorld: { x: 430, y: 190 } });
      assert.equal(res.rendered, true);
      assert.equal(res.priority, m === 'yield' ? 'P1_HUMAN_YIELD' : 'P2_SOLID_TACTILE');
      assert.equal(getDepth(), 0);
    }
    s.update(1 / 60, true);
    s.mode = 'capture';
    resetDraws();
    const p0 = s.draw(ctx);
    assert.equal(p0.rendered, false);
    assert.equal(p0.priority, 'P0_CAPTURE_0PX');
    assert.equal(getDraws(), 0);
  }

  drawDetailedStudioDesk(ctx, 64, PERSONAS.voxie, 1.4, {});
  assert.equal(getDepth(), 0);

  for (const opts of [{}, { ghost: true }, { lookdev: true, showGizmo: true, rot: 0.35, hue: '#F97316' }]) {
    drawDetailed3DSubject(ctx, 320, 200, 48, opts);
    assert.equal(getDepth(), 0);
  }
});

test('Persona Lab HTML links, dual-form switches, unique IDs, inline script syntax, and WebP assets resolve cleanly', () => {
  const dom = html.split('<script')[0];
  const ids = [...dom.matchAll(/\bid="([^" ]+)"/g)].map(m => m[1]);
  assert.equal(ids.length, new Set(ids).size, 'unique element IDs');
  for (const m of dom.matchAll(/href="#([^" ]+)"/g)) {
    assert(ids.includes(m[1]), `missing anchor #${m[1]}`);
  }
  assert(dom.includes('data-form="chibi"') && dom.includes('data-form="solid"'), 'dual chibi/solid form toggles present');
  assert(!html.includes('♛'), 'zero crown glyph in HTML');
  assert(ids.includes('ip-firewall'), 'IP originality firewall section present');

  for (const rel of ['assets/persona/voxie-lead-sheet.webp', 'assets/persona/specialist-squad-sheet.webp', 'assets/persona/chibi-rig.js']) {
    assert(statSync(resolve(dir, rel)).size > 1000, rel);
  }
  const inline = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map(m => m[1]);
  assert.equal(inline.length, 1);
  new vm.Script(inline[0], { filename: 'agent-buddy-persona-lab.html' });
});
