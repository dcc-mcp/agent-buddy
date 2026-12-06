'use strict';

/**
 * resolveVoxy(input = {}) → a new JSON paint plan for ONE Voxy, for ONE frame.
 * Local visual-design reference, not a skin schema, runtime or host protocol.
 * No clock, randomness, drawing, input injection, state retention or host I/O.
 * Use `const { resolveVoxy } = require('./resolve-voxy.cjs')`.
 *
 * Omit profile/role/route for classic/lead/perch. Flags capture, human, dock
 * (corner dock) and reducedMotion default false. radiusPt > 0 defaults to the
 * role's token. An explicit task (routine/work/consult/chat) takes P3; when no
 * task is cued the routine baseline rests at P4. Optional handoff split/merge
 * is a P3 staging cue, not proof of dispatch or completion. A producer gives
 * each attempt a fresh, non-blank operation id (no recycling for retries).
 *
 * tool: null or {kind, id, ageMs, target:{x,y}, held?}; see TOOLS for routes.
 * x/y are finite route-local logical points (+x right, +y down; origin at
 * drawing-surface top left), not normalized vectors, device pixels or world
 * coordinates. Supply the actual key, row or control anchor; do not flatten y.
 * ageMs >= 0 is caller-supplied elapsed milliseconds since this intent began.
 * Without held the four poses illustrate one tap, not a physical button state.
 * Optional mouse-only `held` samples the actual button: true = contact now,
 * false = already released. A held mouse tracks the supplied target even
 * after the tap window; releasing alone is not successful verification.
 * `phase` can report an immediate matched settle/warn while actual contact
 * remains down: use `mouseHeld` and paws for the physical pose.
 * readback: null or {id, status:'pending'|'ok'|'mismatch'}; only the current
 * tool's id is evidence. Duration boundaries select [start,end) phases;
 * matched ok/mismatch preempts immediately, even at age 0. Timers alone
 * never confirm. Set tool=null to dismiss an operation; no badge is latched.
 * context accepts only the explicit time/weather/mood choices in CONTEXT; a
 * P4 detail alone can never claim ownership of the pupils or active paws.
 *
 * Output: `layers` names visible paint groups, back to front; `draw:false`
 * and [] mean zero painting, including badges and host-external decoration.
 * `appearance` is identity metadata, NOT permission to paint it. `budgetMs`
 * is a design upper bound, never a sleep or permission to start a capture.
 * `tick` reports matched verification, not a scene-write count. `markColor`
 * uses only a semantic verification/warning swatch, never a role color.
 * `appearance.face` is separate from a Fold specialist shell; `form` may
 * expand the Fold seed into a consulting artisan without changing its role.
 * `ghost` is the pre-transform origin marker, not P1's translucent body. `pawTarget`
 * is a desk destination for the designated active paw, never a host click.
 * Viewport bodies/paws stay outside by standoffPt; only the marker addresses
 * the exact target. `sceneEffect` describes intent only, `sceneMutations:0`
 * denotes read-only camera navigation; null means no mutation count asserted.
 * Return values never refer to input objects; a renderer replaces the whole
 * prior plan, not just its non-null fields. The passive overlay is click-through.
 * Unknown fields, enums, invalid types and active tool/route conflicts throw
 * TypeError. On invalid input, withhold painting; never retain a prior plan.
 */
const family = require('./voxy-family.v1.json');
const { motion, palette, roles } = family;

// [presentation route, paint primitive, scene-effect class]. Key/mouse and
// selection do not imply a document write. Camera must never borrow edit FX.
const TOOLS = {
  key:      ['desk', 'Keycap', 'none'],
  mouse:    ['desk', 'MouseButton', 'none'],
  select:   ['viewport', 'SelectionReticle', 'none'],
  marquee:  ['viewport', 'MarqueeRegion', 'none'],
  move:     ['viewport', 'GizmoTransform', 'edit-intent'],
  rotate:   ['viewport', 'GizmoTransform', 'edit-intent'],
  scale:    ['viewport', 'GizmoTransform', 'edit-intent'],
  reparent: ['viewport', 'HierarchyDrop', 'edit-intent'],
  graph:    ['viewport', 'GraphWire', 'edit-intent'],
  timeline: ['viewport', 'TimelineKey', 'edit-intent'],
  camera:   ['viewport', 'CameraNav', 'view-only'],
};
const TASKS = {
  routine: ['ready', 'perched'], work: ['focus', 'brace'],
  consult: ['consider', 'chin'], chat: ['listen', 'cheek'],
};
const CONTEXT = {
  time: ['day', 'morning', 'dusk', 'night'],
  weather: ['clear', 'rain', 'snow', 'wind'],
  mood: ['calm', 'bright', 'tired', 'grumpy'],
};
const has = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
function fail(path, hint) { throw new TypeError(`${path}: ${hint}`); }
function fields(value, allowed, path) {
  if (value == null || typeof value !== 'object' ||
      ![Object.prototype, null].includes(Object.getPrototypeOf(value))) fail(path, 'expected a JSON object');
  for (const k of Object.keys(value)) if (!allowed.includes(k)) fail(`${path}.${k}`, 'unknown field');
  return value;
}
function choice(value, options, path) {
  if (!options.includes(value)) fail(path, `expected one of: ${options.join(', ')}`);
  return value;
}
function option(o, k, fallback) { return has(o, k) ? o[k] : fallback; }
function bool(o, k) {
  const value = option(o, k, false);
  if (typeof value !== 'boolean') fail(k, 'expected true or false');
  return value;
}
function number(value, path) {
  if (!Number.isFinite(value)) fail(path, 'expected a finite number');
  return value === 0 ? 0 : value;
}
function opId(value, path) {
  if (typeof value !== 'string' || !value.trim()) fail(path, 'expected a non-blank string');
  return value; // exact match, not trimmed/normalized for comparisons
}
function normalize(input) {
  fields(input, ['profile','role','route','radiusPt','capture','human','dock','reducedMotion',
    'task','tool','readback','context','handoff'], 'input');
  const profile = choice(option(input, 'profile', family.defaultProfile), ['classic','fold'], 'profile');
  const role = choice(option(input, 'role', 'lead'), Object.keys(roles), 'role');
  const radiusPt = number(option(input, 'radiusPt', roles[role].radiusPt), 'radiusPt');
  if (radiusPt <= 0 || !Number.isFinite(radiusPt * motion.standoffR)) fail('radiusPt', 'expected positive finite geometry');
  const route = choice(option(input, 'route', 'perch'), ['perch','desk','viewport'], 'route');
  let tool = option(input, 'tool', null);
  if (tool !== null) {
    fields(tool, ['kind','id','target','ageMs','held'], 'tool');
    const kind = choice(tool.kind, Object.keys(TOOLS), 'tool.kind');
    const id = opId(tool.id, 'tool.id');
    const ageMs = number(tool.ageMs, 'tool.ageMs');
    if (ageMs < 0) fail('tool.ageMs', 'expected nonnegative milliseconds');
    const p = fields(tool.target, ['x','y'], 'tool.target');
    let held = null;
    if (has(tool, 'held')) {
      if (kind !== 'mouse' || typeof tool.held !== 'boolean') fail('tool.held', 'expected a mouse button boolean');
      held = tool.held;
    }
    tool = {kind, id, ageMs, held, target:{x:number(p.x, 'tool.target.x'), y:number(p.y, 'tool.target.y')}};
  }
  let readback = option(input, 'readback', null);
  if (readback !== null) {
    fields(readback, ['id','status'], 'readback');
    readback = {id:opId(readback.id, 'readback.id'),
      status:choice(readback.status, ['pending','ok','mismatch'], 'readback.status')};
  }
  const ctx = fields(option(input, 'context', {}), Object.keys(CONTEXT), 'context');
  const context = {};
  for (const [k, choices] of Object.entries(CONTEXT)) context[k] = choice(option(ctx, k, choices[0]), choices, `context.${k}`);
  return {profile, role, route, radiusPt, context, tool, readback,
    capture:bool(input, 'capture'), human:bool(input, 'human'), dock:bool(input, 'dock'),
    reducedMotion:bool(input, 'reducedMotion'), hasTask:has(input, 'task'),
    task:choice(option(input, 'task', 'routine'), Object.keys(TASKS), 'task'),
    handoff:choice(option(input, 'handoff', 'none'), ['none','split','merge'], 'handoff')};
}

function identity({profile, role}, lod) {
  const r = roles[role];
  const classic = profile === 'classic';
  return {form:classic ? 'classic' : (role === 'lead' ? 'seed' : 'specialist'),
    silhouette:classic ? family.profiles.classic.body : r.silhouette, primary:r.primary,
    body:classic ? r.primary : (role === 'lead' ? palette.milk : r.shell),
    face:classic ? r.primary : palette.milk,
    bevel:!classic && role === 'lead' ? palette[family.paint.fold.seedDepth] : r.bevel,
    eye:classic ? palette.classicEye : palette.ink, pupil:classic ? palette.classicPupil : palette.ink,
    paw:palette.paw, accessory:classic ? r.accessory : null, crown:classic && role === 'lead',
    tab:classic ? null : palette.tab, tack:classic ? null : palette.tack, detail:lod};
}
function beat(ageMs) {
  let end = 0;
  for (const [name, duration] of [['acquire',motion.acquireMs], ['reach',motion.reachMs],
    ['contact',motion.contactMs], ['release',motion.releaseMs]]) {
    end += duration;
    if (ageMs < end) return name;
  }
  return 'await-readback';
}
function toolPlan(s, v) {
  const {tool, readback, radiusPt, route} = s;
  const [toolRoute, primitive, sceneEffect] = TOOLS[tool.kind];
  if (route !== toolRoute) fail('route', `${tool.kind} requires ${toolRoute} while drawing a tool`);
  const evidence = !readback ? 'none' : readback.id !== tool.id ? 'stale' : readback.status;
  const camera = tool.kind === 'camera';
  const ok = evidence === 'ok', warning = evidence === 'mismatch';
  const physical = tool.held === true ? 'contact' : tool.held === false ? 'await-readback' : beat(tool.ageMs);
  const phase = warning ? 'warn' : ok ? 'settle' : physical;
  const desk = route === 'desk';
  const ghost = primitive === 'GizmoTransform' && !ok;
  const tick = ok && !camera;
  const smear = phase === 'reach' && !s.reducedMotion && v.lod !== 'micro';
  const atDeskTarget = desk && (tool.held === true || phase === 'contact' || (phase === 'reach' && !s.reducedMotion));
  const paw = tool.held === true ? 'contact' : {acquire:'poise', reach:s.reducedMotion ? 'poise' : 'reach',
    contact:desk ? 'contact' : 'point-outside', release:s.reducedMotion ? 'hover' : 'release',
    'await-readback':'hover', settle:'rest', warn:'hold'}[phase];
  const layers = [...(ghost ? ['origin-ghost'] : []), 'body','identity','eyes',
    ...(smear ? ['paw-smear'] : []), 'paws','tool-mark', ...(warning ? ['warning'] : tick ? ['verified'] : [])];
  return {...v, priority:'P2', mode:'tool', layers,
    pose:warning ? 'check-again' : ok ? (camera ? 'observe' : 'settled') : 'focus',
    gaze:{mode:'target', target:{...tool.target}}, paws:paw,
    pawTarget:atDeskTarget ? {...tool.target} : null, mouseHeld:tool.held, smear, primitive, phase,
    operationId:tool.id, toolKind:tool.kind, readback:evidence, tick, warning, ghost,
    markColor:warning ? palette.warning : tick ? palette.success : null, sceneEffect,
    sceneMutations:camera ? 0 : null, standoffPt:desk ? null : radiusPt * motion.standoffR};
}
function taskPlan(s, v) {
  if (s.handoff !== 'none') {
    const split = s.handoff === 'split', lead = s.role === 'lead';
    // A recall is not a success cue. An independently verified tool is P2.
    const pose = lead ? (split ? 'anchor-dispatch' : 'anchor-receive') : (split ? 'depart' : 'return');
    return {...v, priority:'P3', mode:'task', pose, paws:lead ? 'perched' : 'tuck',
      handoff:s.handoff, dispatchStaggerMs:split ? motion.dispatchStaggerMs : null};
  }
  const [pose, paws] = TASKS[s.task];
  const artisan = s.profile === 'fold' && s.role === 'lead' && s.route === 'perch' &&
    v.lod !== 'micro' && family.profiles.fold.forms.pocket_artisan.use.includes(s.task);
  return {...v, priority:'P3', mode:'task', pose, paws,
    appearance:artisan ? {...v.appearance, form:'pocket_artisan'} : v.appearance};
}
function ambientPlan(s, v) {
  if (v.lod === 'micro') return v;
  const {weather, time, mood} = s.context;
  // One small, below-mouth item, not a new palette/hat/face per context.
  const collar = {rain:'kerchief', snow:'scarf', wind:'kerchief'}[weather] ||
    ({night:'scarf', morning:'pin', dusk:'leaf'}[time]) ||
    ({bright:'bow', tired:'scarf', grumpy:'satchel'}[mood]) || null;
  if (!collar) return v;
  return {...v, layers:['body','collar','identity','eyes','paws'],
    ambient:{time, weather, mood, collar, minYR:family.geometry.common.collarMinYR}};
}

function resolveVoxy(input = {}) {
  const s = normalize(input);
  const {profile, role, route, radiusPt, reducedMotion} = s;
  const lod = radiusPt < motion.microBelowPt ? 'micro' : 'standard';
  const v = {profile, role, route, radiusPt, lod, appearance:identity(s, lod),
    priority:'P4', mode:'ambient', draw:true, layers:['body','identity','eyes','paws'],
    alpha:1, clickThrough:true, budgetMs:null, reducedMotion,
    pose:'rest', gaze:{mode:'rest',target:null}, paws:'perched', pawTarget:null, mouseHeld:null, smear:false,
    toolKind:null, operationId:null, primitive:null, phase:'none', readback:'none',
    tick:false, warning:false, ghost:false, markColor:null, sceneEffect:'none', sceneMutations:null, standoffPt:null,
    ambient:null, handoff:'none', dispatchStaggerMs:null};
  if (s.capture || s.human) {
    const hide = s.capture;
    return {...v, priority:hide ? 'P0' : 'P1', mode:hide ? 'capture' : 'yield', draw:!hide,
      layers:hide ? [] : ['body','identity','eyes'], alpha:hide ? 0 : (s.dock ? motion.dockYieldAlpha : motion.yieldAlpha),
      budgetMs:hide ? motion.captureMaxMs : motion.yieldMaxMs, pose:hide ? 'hidden' : 'yield',
      gaze:{mode:'released',target:null}, paws:'released'};
  }
  if (s.tool) return toolPlan(s, v);
  if (s.handoff !== 'none' || s.hasTask) return taskPlan(s, v);
  return ambientPlan(s, v);
}

module.exports = { resolveVoxy };

if (require.main === module) {
  try {
    const argv = process.argv.slice(2);
    if (argv.length > 1) throw new TypeError('expected at most one JSON object argument');
    const example = {profile:'fold', role:'model', route:'viewport',
      tool:{kind:'select', id:'pick-7', target:{x:120, y:48}, ageMs:18}};
    const result = argv.length ? resolveVoxy(JSON.parse(argv[0])) : {input:example, output:resolveVoxy(example)};
    process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
  } catch (err) {
    process.stderr.write(`resolve-voxy: ${err.message}\n`);
    process.exitCode = 1;
  }
}
