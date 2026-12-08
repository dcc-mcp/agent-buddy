#!/usr/bin/env node
'use strict';
// A reference drawing, not a renderer: the paths, anchors and role colors come
// from the same normalized construction contract a renderer should consume.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const tokens = require('./voxy-family.v1.json');
const {roles, palette: p, geometry: {classic: c, fold: f}} = tokens;
const ids = ['lead', 'model', 'rig', 'skin', 'anim', 'param', 'lookdev', 'code'];
const signatures = {
  lead:    ['commander_crown', '指挥冠', 'seed'],
  model:   ['wireframe_cube', '线框方块', 'topology_cube'],
  rig:     ['joint_diamond', '关节菱体', 'joint_bean'],
  skin:    ['weight_brush', '权重刷', 'brush_drop'],
  anim:    ['keyframe_halo', '关键帧', 'frame_diamond'],
  param:   ['param_dial', '刻度盘', 'detent_wheel'],
  lookdev: ['rim_light_orb', '补光球', 'light_drop'],
  code:    ['code_brackets', '代码括号', 'folded_strip'],
};
const esc = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const fmt = n => String(+n.toFixed(4));
const pairText = v => `(${v.map(fmt).join(', ')})`;
const nonempty = v => typeof v === 'string' && v.trim().length > 0;
const hex = v => /^#[0-9a-f]{6}$/i.test(v);
const positive = n => Number.isFinite(n) && n > 0;
const pair = v => Array.isArray(v) && v.length === 2 && v.every(Number.isFinite);
const radii = v => pair(v) && v.every(positive);

// Permit only the closed, normalized absolute paths used in this contract.
// Check arity as well as characters so bad input fails before a plate is written.
function closedPath(d) {
  if (!nonempty(d) || !/^M/.test(d) || !/Z$/.test(d.trim())) return false;
  const re = /[MLQCZ]|[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi;
  if (d.replace(re, '').replace(/[\s,]/g, '')) return false;
  const words = d.match(re), counts = {M:2,L:2,Q:4,C:6,Z:0};
  for (let i = 0; i < words.length;) {
    const op = words[i++]; if (!Object.hasOwn(counts, op)) return false;
    const start = i;
    while (i < words.length && !Object.hasOwn(counts, words[i])) {
      if (!Number.isFinite(Number(words[i++]))) return false;
    }
    const n = i - start, k = counts[op]; if (k ? n < k || n % k : n) return false;
  }
  return true;
}
function validate() {
  assert.equal(tokens.defaultProfile, 'classic');
  assert.match(tokens.version, /^1\.\d+\.\d+$/, 'Unsupported token version');
  assert.deepEqual(tokens.profiles.classic.crownRoles, ['lead']);
  assert.deepEqual(tokens.profiles.fold.crownRoles, []);
  assert.equal(tokens.paint.fold.seedDepth,'ink');
  assert.deepEqual(Object.keys(roles).sort(), [...ids].sort(), 'Unexpected role roster');
  for (const name of ['milk','ink','cheek','tab','tabBack','tack','classicEye','classicPupil','crown','crownLight','paw','catchlight','paper','stage']) {
    assert.ok(hex(p[name]), `Invalid palette.${name}`);
  }
  for (const [obj, keys] of [[c, ['bevelOffsetR','eyeOffsetR','crownAnchorR','crownBaseOffsetR','pawHomeR','accessoryAnchorR']],
    [f, ['eyeOffsetR','mouthOffsetR','cheekOffsetR','tabAnchorR','tackCenterR','pawHomeR','depthOffsetR','catchlightOffsetR']]]) {
    keys.forEach(k => assert.ok(pair(obj[k]), `Invalid coordinate ${k}`));
  }
  [c.eyeSizeR,c.pupilSizeR,f.eyeRadiiR,f.cheekRadiiR,f.mouthSizeR].forEach(v => assert.ok(radii(v), 'Invalid facial axes'));
  for (const n of [c.bodyHalfExtentR,c.cornerDefaultR,c.catchlightRadiusR,c.crownWidthR,c.accessoryMaxSizeR,c.pawRadiusR,
    f.outlineWidthR,f.tackSideR,f.pawRadiusR,f.catchlightRadiusR]) assert.ok(positive(n), 'Invalid normalized dimension');
  assert.ok(Number.isFinite(f.tackRotationDeg));
  for (const d of [c.crownPath,f.tabFront,f.tabBack]) assert.ok(closedPath(d), 'Invalid crown or tab path');
  for (const id of ids) {
    const r = roles[id], [prop,, shape] = signatures[id];
    assert.ok([r.label,r.labelEn,r.shapeLabel,r.shapeLabelEn].every(nonempty) && positive(r.radiusPt), `Invalid label or radius: ${id}`);
    assert.ok([r.primary,r.bevel,r.shell].every(hex), `Invalid role palette: ${id}`);
    assert.equal(r.accessory, prop); assert.equal(r.silhouette, shape);
    const s = f.silhouettes[shape]; assert.ok(s && closedPath(s.outline), `Invalid outline: ${shape}`);
    assert.ok(pair(s.faceCenterR) && radii(s.faceRadiiR), `Invalid face anchor: ${shape}`);
    if (s.tabAnchorR !== undefined) assert.ok(pair(s.tabAnchorR), `Invalid tab anchor: ${shape}`);
  }
}

// Short SVG emitters keep all coordinates local. The ink width in character
// definitions is in R; scaling an entire drawing scales its linework too.
const outline = (color, width) => width ? ` stroke="${color}" stroke-width="${fmt(width)}"` : '';
const cut = (d, fill='none', stroke='none', w=0, attr='') => `<path d="${d}" fill="${fill}"${outline(stroke,w)}${attr}/>`;
const rule = (d, color, w=1, attr='') => cut(d,'none',color,w,attr);
const rect = (x,y,w,h,fill,rx=0,stroke='none',sw=0) => `<rect x="${fmt(x)}" y="${fmt(y)}" width="${fmt(w)}" height="${fmt(h)}"${rx ? ` rx="${fmt(rx)}"` : ''} fill="${fill}"${outline(stroke,sw)}/>`;
const oval = (x,y,rx,ry,fill,stroke='none',sw=0) => `<ellipse cx="${fmt(x)}" cy="${fmt(y)}" rx="${fmt(rx)}" ry="${fmt(ry)}" fill="${fill}"${outline(stroke,sw)}/>`;
const dot = (x,y,r,fill,stroke='none',sw=0) => `<circle cx="${fmt(x)}" cy="${fmt(y)}" r="${fmt(r)}" fill="${fill}"${outline(stroke,sw)}/>`;
const group = (attr, inner) => `<g${attr ? ' '+attr : ''}>${inner}</g>`;
const at = (x,y,s,inner) => group(`transform="translate(${fmt(x)} ${fmt(y)}) scale(${fmt(s)})"`, inner);
const use = (name,x=0,y=0,s=1) => `<use xlink:href="#${name}" transform="translate(${fmt(x)} ${fmt(y)}) scale(${fmt(s)})"/>`;
const text = (x,y,cls,s,end=false) => `<text x="${x}" y="${y}" class="${cls}"${end ? ' text-anchor="end"' : ''}>${esc(s)}</text>`;
const center = (x,y,cls,s) => group('text-anchor="middle"',text(x,y,cls,s));
const ink = p.ink, guide = '#B3ACA3', mute = '#675D61', teal = '#315F65', guideLight = '#D8D0C4';
const mirrored = draw => [-1,1].map(draw).join('');

// Prop masters are unit-wide. At the shoulder they reduce to a micro-prop;
// the middle column repeats the SAME artwork enlarged for recognition.
function propMaster(id) {
  const r = roles[id], t = (d,w=.07,col=ink) => rule(d,col,w);
  const face = d => cut(d,p.milk,ink,.065), solid = d => cut(d,r.primary,ink,.055);
  const [crownDx,crownDy] = c.crownBaseOffsetR;
  const art = {
    lead: () => at(0,0,1/c.crownWidthR,cut(c.crownPath,p.crown,ink,.026) + at(crownDx,crownDy,1,rule('M-.18 -.061 H.18',p.crownLight,.033))),
    model: () => face('M0 -.49 L.44 -.26 V.24 L0 .49 L-.44 .24 V-.26 Z') + t('M-.44 -.26 L0 -.02 L.44 -.26 M0 -.02 V.49') + dot(0,-.02,.07,r.primary),
    rig: () => face('M-.4 .29 L-.23 -.08 L.4 -.32 L.22 .07 Z') + dot(-.4,.29,.12,r.primary,ink,.06) + dot(.4,-.32,.12,p.milk,ink,.06),
    skin: () => face('M-.02 .04 L.32 -.44 Q.39 -.53 .49 -.43 L.46 -.34 L.15 .13 Z') + solid('M.13 .12 Q.2 .36 -.46 .48 Q-.31 .35 -.31 .19 Q-.31 -.01 -.1 -.07 Z') + t('M-.14 .12 Q-.17 .29 -.32 .37',.035),
    anim: () => solid('M0 -.49 L.47 0 L0 .49 L-.47 0 Z') + face('M0 -.23 L.22 0 L0 .23 L-.22 0 Z'),
    param: () => dot(0,0,.44,p.milk,ink,.065) + t('M-.33 -.05 L-.25 -.05 M-.18 -.27 L-.15 -.21 M.12 -.3 L.11 -.24') + t('M-.03 .08 L.27 -.19',.09,r.bevel) + dot(-.03,.08,.075,ink),
    lookdev: () => dot(0,0,.45,p.milk,ink,.065) + solid('M-.42 .09 Q-.14 .34 .13 .14 Q.42 -.02 .38 -.23 C.68 .38 -.17 .77 -.42 .09 Z') + oval(-.14,-.17,.12,.07,p.classicEye),
    code: () => t('M-.2 -.28 L-.47 0 L-.2 .28 M.2 -.28 L.47 0 L.2 .28',.12) + t('M.1 -.37 L-.1 .37',.065,r.bevel),
  };
  return group(`id="prop-${r.accessory}"`, art[id]());
}
function paws(home,radius,width) {
  return group('data-part="paws"',mirrored(sign => dot(sign*home[0],home[1],radius,p.paw,ink,width)));
}
function classic(id) {
  const r = roles[id], h = c.bodyHalfExtentR, corner = c.cornerDefaultR;
  const [bx,by] = c.bevelOffsetR, [ex,ey] = c.eyeOffsetR, [ew,eh] = c.eyeSizeR, [pw,ph] = c.pupilSizeR;
  const face = mirrored(sign => rect(sign*ex-ew/2,ey-eh/2,ew,eh,p.classicEye,ew*.28) +
    rect(sign*ex-pw/2,ey-ph/2,pw,ph,p.classicPupil,pw*.32) + dot(sign*ex+pw*.13,ey-ph*.22,c.catchlightRadiusR,p.catchlight));
  const mark = id==='lead' ? use('prop-commander_crown',...c.crownAnchorR,c.crownWidthR)
    : use(`prop-${r.accessory}`,...c.accessoryAnchorR,c.accessoryMaxSizeR);
  return group(`id="classic-${id}" data-profile="classic"`,
    rect(-h+bx,-h+by,2*h,2*h,r.bevel,corner,ink,.034) + rect(-h,-h,2*h,2*h,r.primary,corner,ink,.034) +
    face + mark + paws(c.pawHomeR,c.pawRadiusR,.037));
}

// Fine secondary construction marks. Nothing here changes an outer silhouette,
// moves a face, or adds costume parts. At micro size, omit these secondary lines.
function shellMarks(id,r) {
  const l = d => rule(d,r.bevel,.022,' opacity=".72"');
  const byRole = {
    lead: '', model: l('M-.65 -1 Q-.45 -.56 -.57 1 M-.99 -.54 Q-.57 -.33 .05 -.46 T1 -.54 M-1 .55 Q-.65 .72 -.51 .69'),
    rig: l('M-.15 .62 Q-.01 .74 .17 .63'),
    skin: l('M-.24 .57 Q-.22 .78 .03 .94 M.05 .48 Q.03 .86 .24 .97'),
    anim: l('M-.91 -.12 L-.66 -.04 M-.03 .87 L.1 .70'),
    param: l(Array.from({length:8},(_,i)=>{const a=i*Math.PI/4;return `M${fmt(Math.cos(a)*.81)} ${fmt(Math.sin(a)*.81)} l${fmt(Math.cos(a)*.09)} ${fmt(Math.sin(a)*.09)}`;}).join(' ')),
    lookdev: l('M-.77 .32 Q-.78 -.16 -.42 -.46 M-.72 .51 Q-.69 .61 -.61 .67'),
    code: l('M-.57 -.54 L-.59 .75 M-.22 -.78 L-.23 .96 M.46 -.83 L.52 .85'),
  };
  return byRole[id] ? group(`clip-path="url(#clip-${r.silhouette})"`,byRole[id]) : '';
}
function fold(id) {
  const r = roles[id], s = f.silhouettes[r.silhouette], [cx,cy] = s.faceCenterR;
  const [ex,ey] = f.eyeOffsetR, [rx,ry] = f.eyeRadiiR, [mx,my] = f.mouthOffsetR;
  const [hx,hy] = f.cheekOffsetR, [hrx,hry] = f.cheekRadiiR, w = f.outlineWidthR;
  const [lx,ly] = f.catchlightOffsetR, [mw,mh] = f.mouthSizeR;
  const face = at(cx,cy,1,mirrored(sign => oval(sign*hx,hy,hrx,hry,p.cheek) +
    oval(sign*ex,ey,rx,ry,ink) + dot(sign*ex+lx,ey+ly,f.catchlightRadiusR,p.catchlight)) +
    at(mx,my,1,rule(`M${fmt(-mw/2)} ${fmt(-mh/2)} Q0 ${fmt(mh*1.5)} ${fmt(mw/2)} ${fmt(-mh/2)}`,ink,w*.72)));
  const [tx,ty] = s.tabAnchorR || f.tabAnchorR, [kx,ky] = f.tackCenterR, k = f.tackSideR;
  const tack = group(`transform="rotate(${f.tackRotationDeg} ${kx} ${ky})"`,rect(kx-k/2,ky-k/2,k,k,p.tack,0,ink,w*.58));
  const tab = at(tx,ty,1,cut(f.tabBack,p.tabBack,ink,w*.77) + cut(f.tabFront,p.tab,ink,w*.77) + tack);
  return group(`id="fold-${id}" data-profile="fold" data-silhouette="${r.silhouette}"`,
    at(...f.depthOffsetR,1,cut(s.outline,id==='lead' ? p[tokens.paint.fold.seedDepth] : r.bevel,ink,w)) +
    cut(s.outline,id==='lead' ? p.milk : r.shell,ink,w) +
    (id==='lead' ? '' : group(`clip-path="url(#clip-${r.silhouette})"`,rule(s.outline,r.primary,w*1.35))) + shellMarks(id,r) +
    (id==='lead' ? '' : oval(cx,cy,...s.faceRadiiR,p.milk,ink,w*.72)) + face + tab + paws(f.pawHomeR,f.pawRadiusR,w));
}

// Board furniture is separate from character artwork. All groups have a
// fixed drawing area; the same master can be examined against paper or stage.
const W = 1520, H = 1724, margin = 64, cellW = 674, rowH = 228;
const CSS = `
text{font-family:'Segoe UI','Microsoft YaHei','Noto Sans CJK SC',sans-serif;fill:${ink}}
.eyebrow,.metric,.sw,.small,.rev,.ref{font-family:Consolas,'Microsoft YaHei',monospace}
.eyebrow{font-size:14px;letter-spacing:1.35px;font-weight:700;fill:${teal}}
.atlas{font-family:Georgia,'Times New Roman',serif;font-size:55px;font-weight:700;letter-spacing:-1.6px}
.cntitle{font-size:28px;font-weight:650}.sub,.note{font-size:17px;fill:${mute}}
.sec{font-size:20px;font-weight:700}.family{font-size:21px;font-weight:700;fill:${p.paper}}
.invert{font-size:14px;fill:${p.paper}}.legend{font-size:14px;fill:${mute}}
.role{font-size:26px;font-weight:700}.roleEn{font-size:18px;font-weight:600;fill:${teal}}
.caption{font-size:16px;font-weight:600}.propName{font-size:15px;font-weight:600}
.metric{font-size:14px;fill:${teal}}.small{font-size:13px;fill:${mute}}
.sw{font-size:14px;fill:${ink}}.swname{font-size:14px;fill:${mute}}
.rev{font-size:15px;fill:${teal}}.ref{font-size:14px;fill:${mute}}
`;
const ticked = (x1,x2,y,color) => rule(`M${x1} ${y} H${x2} M${x1} ${y-4} v8 M${x2} ${y-4} v8`,color,1);
const dashed = (d,col=guide) => rule(d,col,1,' stroke-dasharray="3 5"');
function header() {
  return [text(margin,40,'eyebrow','AGENT BUDDY     /     CHARACTER ENGINEERING'), text(W-margin,40,'rev',`REFERENCE SERIES  01     /     v${tokens.version}`,true),
    rule('M64 55 H1456',ink,1.6), text(62,117,'atlas','Voxy family atlas'), text(550,115,'cntitle','造型标准板'),
    text(64,151,'sub','同一工种，两种画法。方糖靠工具识别，折角团把工具的形状长成身体。'),
    text(W-margin,151,'ref','08 ROLES   /   02 PROFILES',true),rule('M64 175 H1456',ink,1.2)].join('\n');
}
function construction() {
  const s = f.silhouettes.seed, [tx,ty] = s.tabAnchorR;
  // Enlarged controls use the exact masters below, not approximation glyphs.
  const cy0 = 284, ccx = 917, fcx = 252, z = 56;
  return [rect(margin,195,1392,180,'#F0EBE1'),
    text(84,221,'eyebrow','FIG. 01    /    FAMILY MARKS'),
    dashed(`M159 ${cy0} H345 M${fcx} 229 V345`),use('fold-lead',fcx,cy0,z),
    dashed(`M829 ${cy0} H1005 M${ccx} 229 V345`),use('classic-lead',ccx,cy0,z),
    // Leaders stop just outside the marks rather than cutting through a face.
    rule(`M${fmt(fcx+(tx+.29)*z)} ${fmt(cy0+(ty-.12)*z)} l18 -14 H367`,teal,1.2),
    text(382,250,'sec','折角不是皇冠'),text(382,275,'legend','Fold Tab · family mark on all eight'),
    text(382,307,'metric',`tab ${pairText([tx,ty])}r`),
    text(382,333,'metric',`eyes ±${fmt(f.eyeOffsetR[0])}r from face center`),
    rule(`M${fmt(ccx+(c.crownAnchorR[0]+c.crownWidthR/2+.04)*z)} ${fmt(cy0+(c.crownAnchorR[1]+c.crownBaseOffsetR[1]-.14)*z)} l22 -9 H1038`,teal,1.2),
    text(1054,250,'sec','仅经典主控佩冠'),text(1054,275,'legend','Classic · three points on Lead only'),
    text(1054,307,'metric',`anchor ${pairText(c.crownAnchorR)}r`),
    text(1054,333,'metric',`span ${fmt(c.crownWidthR)}r · corner ${fmt(c.cornerDefaultR)}r`),
    ticked(fcx,fcx+z,354,guide),center(fcx+z/2,370,'small','1r'),
    ticked(ccx,ccx+z,354,guide),center(ccx+z/2,370,'small','1r'),
    rule('M759 219 V350',guide,1)].join('\n');
}
function rosterIntro() {
  return [text(margin,416,'sec','工种对照  /  Role index'),
    text(W-margin,416,'legend','同倍率正面图 · Front elevation, normalized scale | 半径标签为部署值 (pt)',true),
    rect(margin,435,1392,38,p.stage),
    ...[margin,782].map(x => at(x,435,1,
      text(14,25,'invert','A  经典 / Classic') + center(304,25,'invert','工具放大 / Prop detail') + text(440,25,'invert','B  折角团 / Fold Tab')))].join('\n');
}
function colorChip(x,y,name,col) {
  return rect(x,y-10,13,13,col,1,ink,.65)+text(x+20,y,'swname',name)+text(x+20,y+17,'sw',col);
}
function cell(id,i) {
  const r = roles[id], index = String(i+1).padStart(2,'0');
  const col = i%2, row = Math.floor(i/2), x = col ? 782 : margin, y = 483 + row*rowH;
  const ax = 119, px = 300, fx = 517, base = 102, z = 42;
  const lead = id==='lead', caption = lead ? '奶白原团' : r.shapeLabel;
  const detailY = base+(lead ? -26*(c.crownBaseOffsetR[1]-.15)/c.crownWidthR : 0);
  const smallname = r.accessory.replace(/_/g,' ');
  return group(`id="role-${id}" role="group" aria-labelledby="title-${id}" data-role="${id}" transform="translate(${x} ${y})"`,
    [`<title id="title-${id}">${esc(r.labelEn+' / '+r.label+' — '+r.accessory+' → '+r.silhouette)}</title>`,
    text(2,28,'metric',index),text(40,28,'role',r.label),text(52+28*Array.from(r.label).length,28,'roleEn',r.labelEn),
    text(cellW-2,27,'metric',`r = ${r.radiusPt} pt`,true),
    rule(`M0 42 H${cellW}`,guide,1),
    dashed(`M${ax-75} ${base} H${ax+75} M${fx-83} ${base} H${fx+83}`,guideLight),
    use(`classic-${id}`,ax,base,z),use(`fold-${id}`,fx,base,z),
    rule(`M203 ${base} H263 M338 ${base} H412 l-6 -4 M412 ${base} l-6 4`,guide,1.3),
    dot(px,base,24,'none',guideLight,1),use(`prop-${r.accessory}`,px,detailY,26),
    center(ax,166,'caption','SubD 方糖'), center(px,160,'propName',signatures[id][1]),center(px,178,'small',smallname),
    center(fx,166,'caption',caption+' / '+r.shapeLabelEn),
    colorChip(31,199,'主色 / Primary',r.primary),colorChip(247,199,'暗面 / Bevel',r.bevel),
    colorChip(465,199,lead ? '原团 / Milk' : '浅壳 / Shell',lead ? p.milk : r.shell),
    rule(`M0 ${rowH-1} H${cellW}`,ink,1)].join('\n'));
}
function footer() {
  const y = 1434, chips = [['奶白 / Milk',p.milk],['墨 / Ink',p.ink],['腮 / Cheek',p.cheek],
    ['折带 / Tab',p.tab],['反折 / Back',p.tabBack],['方扣 / Tack',p.tack],['球手 / Paw',p.paw]];
  return [text(margin,y,'eyebrow','FIG. 02    /    MATERIAL KEY'),
    text(margin,y+37,'sec','家族色板'),text(170,y+37,'legend','Fold materials  ·  身份色与状态色分开使用。'),
    ...chips.map(([name,col],i) => {const x=margin+i*201;return rect(x,y+55,183,19,col,0,guide,1)+text(x,y+96,'caption',name)+text(x,y+117,'sw',col);}),
    rule('M64 1578 H1456',guide,1),
    text(margin,1610,'sec','读取方式 / Reading the plate'),
    text(margin,1640,'note','原点在身体中心；+x 向观者右，+y 向下。图中 1r 是身体半径，不是像素尺寸。'),
    text(margin,1666,'legend','Source: voxy-family.v1.json  ·  Every comparison uses the same drawing radius; the pt label is the role’s nominal deployment radius.'),
    rule('M64 1686 H1456',ink,1),text(margin,1710,'ref','AGENT BUDDY   /   DESIGN REFERENCE   ·   NOT A RUNTIME CAPTURE'),text(W-margin,1710,'ref','VOXY / 01',true)].join('\n');
}
function render() {
  validate();
  const defs = ids.map(id=>{const r=roles[id],s=f.silhouettes[r.silhouette];return `<clipPath id="clip-${r.silhouette}"><path d="${s.outline}"/></clipPath>`+'\n'+propMaster(id)+'\n'+classic(id)+'\n'+fold(id);});
  return ['<?xml version="1.0" encoding="UTF-8"?>','<!-- Generated by build-voxy-plates.cjs. Edit the tokens or generator, not this plate. -->',
    `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-labelledby="atlas-title atlas-desc" stroke-linecap="round" stroke-linejoin="round">`,
    '<title id="atlas-title">Voxy family atlas / Voxy 造型标准板</title>',
    '<desc id="atlas-desc">Eight Classic and Fold characters at equal nominal scale, with enlarged role props and sRGB swatches. Only Classic Lead wears a gold crown; every Fold character has a cyan tab and an amber square on the viewer’s right. 八组正面对照、主控锚点与色板；技术设定图，非宿主截图。</desc>',
    `<style>${CSS}</style>`,'<defs>',...defs,'</defs>',rect(0,0,W,H,p.paper),header(),construction(),rosterIntro(),...ids.map(cell),footer(),'</svg>',''].join('\n');
}
function main(args) {
  if (args.length && !(args.length===1 && args[0]==='--check')) throw new Error('Usage: node build-voxy-plates.cjs [--check]');
  const bytes = render(), dest = path.join(__dirname,'voxy-family-plates.svg');
  if (!args.length) { fs.writeFileSync(dest,bytes,'utf8'); console.log('Generated voxy-family-plates.svg'); return; }
  // Git can materialize a tracked text file with CRLF. Apart from that single
  // working-tree normalization, compare every byte including the terminal LF.
  const existing = fs.readFileSync(dest,'utf8').replace(/\r\n/g,'\n');
  if (existing!==bytes) throw new Error('Stale voxy-family-plates.svg; run node docs/design/build-voxy-plates.cjs');
  console.log('voxy-family-plates.svg is current.');
}
if (require.main===module) {
  try { main(process.argv.slice(2)); } catch (e) { console.error(e.message); process.exitCode=1; }
}
