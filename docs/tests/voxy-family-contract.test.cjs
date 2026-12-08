'use strict';
// Pure conformance checks; not measurements of a native compositor or DCC.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {execFileSync}=require('node:child_process');
const {createRequire}=require('node:module');
const {compileFunction}=require('node:vm');
const root=path.resolve(__dirname,'../..'),dir=path.join(root,'docs/design');
const spec=require(path.join(dir,'voxy-family.v1.json'));
const {resolveVoxy}=require(path.join(dir,'resolve-voxy.cjs'));
const vectors=require(path.join(dir,'voxy-cases.v1.json'));
const guide=fs.readFileSync(path.join(dir,'README.md'),'utf8');
const ids=['lead','model','rig','skin','anim','param','lookdev','code'];
const ops=['key','mouse','select','marquee','move','rotate','scale','reparent','graph','timeline','camera'];
function subset(value,expected,context){
  if(expected!==null && typeof expected==='object' && !Array.isArray(expected)){
    assert.ok(value && typeof value==='object',context);
    for(const [k,v] of Object.entries(expected)){assert.ok(Object.hasOwn(value,k),`${context}.${k} missing`);subset(value[k],v,`${context}.${k}`);}
  } else assert.deepEqual(value,expected,context);
}
function lum(hex){const [r,g,b]=hex.slice(1).match(/../g).map(s=>parseInt(s,16)/255).map(v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4);return .2126*r+.7152*g+.0722*b;}
const ratio=(a,b)=>{const v=[lum(a),lum(b)].sort((x,y)=>y-x);return (v[0]+.05)/(v[1]+.05)};

test('Visual roster mirrors the actual eight Rust role records including accessory & radius',()=>{
 const rust=fs.readFileSync(path.join(root,'crates/agent-buddy-protocol/src/roster.rs'),'utf8');
 assert.equal(spec.id,'voxy.design.family');assert.match(spec.version,/^1\.\d+\.\d+$/);assert.equal(spec.defaultProfile,'classic');
 assert.deepEqual(Object.keys(spec.roles).sort(),[...ids].sort());
 const blocks=[...rust.matchAll(/Self::(\w+)\s*=>\s*BuddyRoleSpec\s*\{([^}]+)\}/g)];assert.equal(blocks.length,ids.length);
 for(const [,variant,body] of blocks){const id=variant.toLowerCase(),t=spec.roles[id];
   assert.equal(t.primary,body.match(/primary_hex:\s*"([^"]+)"/)[1]);assert.equal(t.runtimeBevel,body.match(/bevel_hex:\s*"([^"]+)"/)[1]);
   const prop=body.match(/accessory:\s*BuddyAccessory::(\w+)/)[1].replace(/([a-z0-9])([A-Z])/g,'$1_$2').toLowerCase();assert.equal(t.accessory,prop);
   assert.equal(t.radiusPt,+body.match(/default_radius_pt:\s*(\d+)/)[1]);assert.ok(spec.geometry.fold.silhouettes[t.silhouette]);
   assert.ok(guide.includes(`\`${id}\` | \`${t.primary}\` / \`${t.bevel}\``),`handbook color drift for ${id}`);
   assert.equal(t.accessory==='commander_crown',id==='lead');
 }
 assert.equal(new Set(ids.map(id=>spec.roles[id].silhouette)).size,8);
});
test('Style swatches are opaque sRGB; face/pupil contrast and critical motion thresholds stay legible',()=>{
 for(const v of [...Object.values(spec.palette),...Object.values(spec.roles).flatMap(r=>[r.primary,r.shell,r.bevel])])assert.match(v,/^#[A-F0-9]{6}$/);
 const p=spec.palette;assert.ok(ratio(p.milk,p.ink)>=3);assert.ok(ratio(p.classicEye,p.classicPupil)>=3);
 const m=spec.motion;assert.equal(m.microBelowPt,14);assert.equal(m.standoffR,1.4);assert.equal(m.dispatchStaggerMs,220);
 assert.deepEqual([m.acquireMs,m.reachMs,m.contactMs,m.releaseMs],[92,60,92,156]);assert.equal(m.captureMaxMs,16);assert.equal(m.yieldMaxMs,120);
});
for (const v of vectors) test(`Portable frame: ${v.name}`,()=>{
 const before=JSON.stringify(v.input);const actual=resolveVoxy(v.input);subset(actual,v.expect,v.name);
 assert.deepEqual(resolveVoxy(v.input),actual,'not deterministic');assert.equal(JSON.stringify(v.input),before,'modified caller input');
});
test('Both profiles keep identical tool semantics for every role, tool and competing guard',()=>{
 for(const role of ids)for(const kind of ops){const route=['key','mouse'].includes(kind)?'desk':'viewport';
  for(const gates of [{},{human:true},{capture:true},{human:true,capture:true}]){
   const s={role,route,tool:{kind,id:'a',ageMs:160,target:{x:62,y:93}},readback:{id:'a',status:'ok'},...gates};
   const classic=resolveVoxy({...s,profile:'classic'}),fold=resolveVoxy({...s,profile:'fold'});
   for(const k of ['priority','phase','draw','alpha','clickThrough','gaze','paws','pawTarget','tick','warning','ghost','sceneEffect','sceneMutations','standoffPt','readback'])assert.deepEqual(fold[k],classic[k],`${role}/${kind}: ${k}`);
   if(gates.capture){assert.equal(fold.priority,'P0');assert.equal(fold.draw,false);assert.deepEqual(fold.layers,[]);assert.equal(fold.tick,false);assert.equal(fold.gaze.target,null);}
   else if(gates.human){assert.equal(fold.priority,'P1');assert.equal(fold.tick,false);assert.equal(fold.paws,'released');}
   else if(kind==='camera'){assert.equal(fold.tick,false);assert.equal(fold.sceneMutations,0);}
  }
 }
});
test('Documented example is executable; links, role colors and generated plate cannot silently drift',()=>{
 const code=guide.match(/```js\r?\n([\s\S]*?)\r?\n```/)[1];const out=[];
 compileFunction(code,['require','console'])(createRequire(path.join(root,'_docs_example.cjs')),{log(...v){out.push(v)}});assert.equal(out.length,2);assert.notEqual(out[0][1],out[1][1]);
 for(const [,url] of guide.matchAll(/\[[^\]]*\]\(([^)\s]+)\)/g)){
  if(/^[a-z]+:/i.test(url))continue;const [file,anchor]=url.split('#');const f=path.resolve(dir,file||'README.md');assert.ok(fs.existsSync(f),url);
  if(anchor && f.endsWith('.html'))assert.ok(fs.readFileSync(f,'utf8').includes(`id="${anchor}"`),url);
 }
 execFileSync(process.execPath,[path.join(dir,'build-voxy-plates.cjs'),'--check'],{cwd:root,stdio:'pipe'});
});

test('Every P2 input kind is typed; malformed targets and unknown roles never silently become Lead',()=>{
 for(const bad of [{role:'artist'}, {profile:'archived'}, {radiusPt:0}, {radiusPt:Infinity}, {human:'false'},
   {route:'desk',tool:{id:'a',kind:'move',target:{x:0,y:0},ageMs:5}},
   {route:'viewport',tool:{id:'',kind:'select',target:{x:1,y:2},ageMs:5}},
   {route:'viewport',tool:{id:'a',kind:'select',target:{x:NaN,y:2},ageMs:5}}]) assert.throws(()=>resolveVoxy(bad),TypeError);
});
test('The registered draw style actually agrees with the palette and geometry lookup in each skin',()=>{
 const p=spec.palette;
 for(const role of ids){const r=spec.roles[role],classic=resolveVoxy({role,profile:'classic'}).appearance,fold=resolveVoxy({role,profile:'fold'}).appearance;
  subset(classic,{body:r.primary,bevel:r.bevel,accessory:r.accessory,crown:role==='lead',tab:null,silhouette:'subd_cube',form:'classic'},role);
  subset(fold,{primary:r.primary,body:role==='lead'?p.milk:r.shell,bevel:role==='lead'?p.ink:r.bevel,face:p.milk,tab:p.tab,crown:false,silhouette:r.silhouette,form:role==='lead'?'seed':'specialist'},role);
 }
 assert.equal(resolveVoxy({profile:'fold',task:'consult'}).appearance.form,'pocket_artisan');
 assert.equal(resolveVoxy({profile:'fold',task:'consult',radiusPt:13.99}).appearance.form,'seed');
 assert.equal(resolveVoxy({role:'model',profile:'fold',task:'consult'}).appearance.form,'specialist');
});
