'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),zlib=require('node:zlib');
const {execFileSync}=require('node:child_process');
const base=path.resolve(__dirname,'../design/sprites'),join=(...p)=>path.join(base,...p),read=(...p)=>fs.readFileSync(join(...p),'utf8');
const tokens=require('../design/voxy-family.v1.json'),fx=require('../design/sprites/effects.v1.json'),catalog=require('../design/sprites/index.v1.json');
const {validateEffects,renderEffect}=require('../design/sprites/draw-effect.cjs'),{renderSprite,renderStrip}=require('../design/sprites/draw-sprite.cjs');
const {selectAssets}=require('../design/sprites/select-assets.cjs');
const root=path.resolve(base,'../../..'),cli=join('build-catalog.cjs');
const invoke=(...args)=>execFileSync(process.execPath,[cli,...args],{encoding:'utf8',stdio:['ignore','pipe','pipe']});
const plan=(kind,extra={},opts={})=>({profile:'fold',role:'model',route:['key','mouse'].includes(kind)?'desk':'viewport',tool:{id:'op',kind,ageMs:156,target:{x:400,y:230},...opts},...extra});
function inspectSvg(s){assert.match(s,/<svg\b/);assert.match(s,/viewBox=["']0 0 (?:128|512) 128["']/);assert.doesNotMatch(s,/<(?:script|image|foreignObject)\b|\bon[a-z]+\s*=|\b(?:href|src)\s*=\s*["'](?:https?:|\/\/|file:)|\b(?:NaN|Infinity)\b/i);}

test('All generated loose SVGs, strips, embedded index and crawlable entries match the manifest',()=>{
 const html=read('index.html');const match=html.match(/<script\b(?=[^>]*\bid=["']voxy-asset-index["'])(?=[^>]*\btype=["']application\/json["'])[^>]*>([\s\S]*?)<\/script>/);assert.ok(match);assert.deepEqual(JSON.parse(match[1]),catalog);
 const rows=[...html.replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi,'').matchAll(/\bdata-asset-id=["']([^"']+)["']/g)].map(m=>m[1]);const ids=catalog.entries.map(e=>e.id);
 assert.equal(new Set(ids).size,ids.length);assert.deepEqual([...new Set(rows)].sort(),[...ids].sort());assert.equal(catalog.counts.spriteSets,2*8*5);assert.equal(catalog.counts.spriteFrames,320);assert.equal(catalog.counts.effects,fx.effects.length);assert.equal(catalog.counts.fxFrames,fx.effects.length*3);
 for(const e of catalog.entries){assert.match(e.svg,/^assets\/(sprite|fx)\/[a-z0-9/.-]+\.svg$/);assert.ok(!e.svg.includes('..'));assert.ok(e.anchor.every(v=>Number.isFinite(v)&&v>=0&&v<=1));const raw=read(e.svg);inspectSvg(raw);
  if(e.kind==='sprite'){const k={profile:e.profile,role:e.role,state:e.state,size:128};assert.equal(raw.replace(/\r\n/g,'\n'),renderSprite(k));const strip=read(e.strip).replace(/\r\n/g,'\n');inspectSvg(strip);assert.equal(strip,renderStrip(k));
    const bodies=Array.from({length:4},(_,frame)=>{const src=renderSprite({...k,frame});inspectSvg(src);return src.replace(/<title>.*?<\/title>/g,'').replace(/data-frame="[0-3]"/g,'')});assert.equal(new Set(bodies).size,4,e.id);
  }else assert.equal(raw.replace(/\r\n/g,'\n'),renderEffect({effect:e.effect,frame:e.frame,role:'lead',size:128},fx));
 }
 assert.match(invoke('--check'),/Verified/);
});
test('Machine caller can select and emit individual cels without running HTML',()=>{
 const list=JSON.parse(invoke('list','--profile','fold','--role','rig','--state','happy'));assert.equal(list.length,1);assert.equal(list[0].id,'sprite.fold.rig.happy');
 const frame=invoke('emit',list[0].id,'--frame','2','--size','96');assert.match(frame,/width="96"/);assert.equal(frame,renderSprite({profile:'fold',role:'rig',state:'happy',frame:2,size:96}));
 const a=invoke('emit','fx.selection-corners.1','--role','model'),b=invoke('emit','fx.selection-corners.1','--role','rig');assert.notEqual(a,b);assert.throws(()=>invoke('emit','sprite.fold.missing.happy'));
});
test('Additional declarative FX needs no HTML edit, and unsupported fields or gates are rejected',()=>{
 const custom=require('../design/sprites/examples/double-tap.fx.json');const lib={version:1,effects:[...fx.effects,...custom.effects]};validateEffects(lib);
 inspectSvg(renderEffect({effect:'double-tap',frame:1,role:'anim'},lib));
 for(const mutation of [x=>x.effects.push(x.effects[0]),x=>{x.effects[0].gate='whenever'},x=>{x.effects[0].frames[0][0].onclick='bad'},x=>{x.effects[0].anchor=[-1,2]},x=>{x.effects[0].frames=[]}]){const c=structuredClone(lib);mutation(c);assert.throws(()=>validateEffects(c));}
});
test('Projection chooses legal exposure gates; capture and human preemption remove even held/verified art',()=>{
 const effect=(s,id)=>s.effects.some(e=>e.id.startsWith(`fx.${id}.`));
 for(const gate of [{capture:true},{human:true},{capture:true,human:true}]){const s=selectAssets(plan('key',{...gate,readback:{id:'op',status:'ok'}}));assert.equal(s.body,null);assert.deepEqual(s.effects,[]);}
 const key=selectAssets(plan('key'));assert.equal(key.body.cell,2);assert.ok(effect(key,'key-impact'));assert.ok(!effect(key,'verified-check'));
 const stale=selectAssets(plan('rotate',{readback:{id:'old',status:'ok'}}));assert.ok(effect(stale,'axis-ghost'));assert.ok(!effect(stale,'verified-check'));
 const done=selectAssets(plan('rotate',{readback:{id:'op',status:'ok'}}));assert.ok(!effect(done,'axis-ghost'));assert.ok(effect(done,'verified-check'));
 const held=selectAssets(plan('mouse',{readback:{id:'op',status:'ok'}},{held:true}));assert.equal(held.body.id,'sprite.fold.model.work');assert.equal(held.body.cell,2);assert.ok(effect(held,'verified-check'));
 const camera=selectAssets(plan('camera',{readback:{id:'op',status:'ok'}}));assert.equal(camera.effects.length,0);assert.equal(camera.body.id,'sprite.fold.model.look');
 const warning=selectAssets(plan('move',{readback:{id:'op',status:'mismatch'}}));assert.ok(effect(warning,'attention'));assert.ok(!effect(warning,'verified-check'));
 const quiet=selectAssets(plan('key',{reducedMotion:true},{ageMs:120}));assert.ok(!effect(quiet,'paw-smear'));assert.equal(selectAssets({profile:'fold',task:'consult'}).fallback,'pocket_artisan_to_seed');
 for(const e of [key,stale,done,camera,warning,quiet])for(const id of [e.body.id,...e.effects.map(f=>f.id)])assert.ok(catalog.entries.some(x=>x.id===id));
});
// Decode the committed PNG32 artifacts independently (no native dependency in tests).
function rgba(name,w,h){const b=fs.readFileSync(join('examples','fold-model',name));assert.deepEqual([...b.subarray(0,8)],[137,80,78,71,13,10,26,10]);assert.equal(b.readUInt32BE(16),w);assert.equal(b.readUInt32BE(20),h);assert.equal(b[24],8);assert.equal(b[25],6);assert.equal(b[28],0);const chunks=[];for(let i=8;i<b.length;){const len=b.readUInt32BE(i);if(b.toString('ascii',i+4,i+8)==='IDAT')chunks.push(b.subarray(i+8,i+8+len));i+=12+len;}
 const raw=zlib.inflateSync(Buffer.concat(chunks));const pitch=w*4,bytes=Buffer.alloc(w*h*4);assert.equal(raw.length,h*(pitch+1));const paeth=(a,b,c)=>{const p=a+b-c,da=Math.abs(p-a),db=Math.abs(p-b),dc=Math.abs(p-c);return da<=db&&da<=dc?a:db<=dc?b:c;};
 for(let y=0;y<h;y++){const filter=raw[(pitch+1)*y];assert.ok(filter<=4);for(let x=0;x<pitch;x++){const i=y*pitch+x,a=x>=4?bytes[i-4]:0,d=y?bytes[i-pitch]:0,c=y&&x>=4?bytes[i-pitch-4]:0;bytes[i]=(raw[(pitch+1)*y+1+x]+[0,a,d,(a+d)>>1,paeth(a,d,c)][filter])&255;}}
 return bytes;
}
test('Portable sample: 5 transparent PNG32 poses, 20 distinct atlas cells and local skin manifests',()=>{
 const sample=join('examples/fold-model'),skin=require(path.join(sample,'cua-skin.json')),anim=require(path.join(sample,'atlas.skin.json'));
 assert.equal(skin.schema,'dcc-cua.skin.v1');assert.equal(skin.body_shape,'custom_sprite');assert.equal(skin.sprites.flip_with_gaze,false);assert.equal(skin.geometry.zero_halo,true);assert.equal(skin.palette.primary,tokens.roles.model.primary);
 assert.equal(anim.body_shape,'sprite_atlas');const desc=anim.sprite_atlas;assert.equal(desc.format,'custom_grid');assert.equal(desc.rows,5);assert.equal(desc.cols,4);assert.equal(desc.image,'atlas.png');
 const atlas=rgba('atlas.png',512,640),seen=new Set(),hash=b=>require('node:crypto').createHash('sha256').update(b).digest('hex');
 for(const state of catalog.states){const name=skin.sprites[state];assert.equal(name,state+'.png');const single=rgba(name,128,128);const row=desc.states[state==='look'?'review':state];assert.equal(row.frames,4);assert.ok(row.row>=0 && row.row<5);assert.ok(single.some((x,i)=>i%4===3&&x>128));for(const i of [3,127*4+3,127*128*4+3,single.length-1])assert.equal(single[i],0);
  for(let f=0;f<4;f++){const cell=Buffer.alloc(single.length);for(let y=0;y<128;y++){const i=((row.row*128+y)*512+f*128)*4;atlas.copy(cell,y*512,i,i+512);}if(!f){for(let i=0;i<cell.length;i+=4){assert.equal(cell[i+3],single[i+3]);if(cell[i+3])assert.ok(cell.subarray(i,i+3).equals(single.subarray(i,i+3)));}}seen.add(hash(cell));}
 }
 assert.equal(seen.size,20);
});
