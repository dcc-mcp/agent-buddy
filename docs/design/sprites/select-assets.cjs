'use strict';
// Map ONE trusted snapshot to reusable art IDs; never inject input or draw host pixels.
// Replaces the *entire* previous selection. Positions are deliberately distinct:
// actor/paw/target/origin/badge never default to the same coordinate.
const {resolveVoxy}=require('../resolve-voxy.cjs');
function eligible(plan, gate){
 if(!plan || !plan.draw || plan.priority!=='P2')return false;
 switch(gate){
 case 'reach': return plan.smear;
 case 'contact': return plan.toolKind==='key' && plan.phase==='contact';
 case 'selection': return plan.primitive==='SelectionReticle' && !plan.warning;
 case 'unverified-transform': return plan.ghost;
 case 'rotate': return plan.toolKind==='rotate' && !plan.tick && !plan.warning;
 case 'graph': return plan.toolKind==='graph' && plan.tick;
 case 'verified': return plan.tick && plan.readback==='ok' && plan.sceneEffect!=='view-only';
 case 'mismatch': return plan.warning && plan.readback==='mismatch';
 default: return false; // Future gates require explicit adapter support.
 }
}
const where={reach:'paw',contact:'key',selection:'target','unverified-transform':'origin',rotate:'target',graph:'target',verified:'badge',mismatch:'badge'};
function selectAssets(input={},exposure=0,catalog=require('./index.v1.json')){
 if(!Number.isSafeInteger(exposure)||exposure<0)throw new TypeError('exposure must be a nonnegative integer');
 const p=resolveVoxy(input);const out={priority:p.priority,alpha:p.alpha,body:null,effects:[],fallback:null,reason:null};
 if(!p.draw)return {...out,reason:'capture-clear-all'};
 // Flat sprites cannot retract only the two baked-in paws. Do not paint them on yield.
 if(p.priority==='P1')return {...out,reason:'human-yield-no-baked-paws'};
 // If the physical button is still down, its contact cel wins over expressive
 // body swaps. A concurrent read-back/mismatch is shown on the separate FX layer.
 const state=p.mouseHeld===true?'work':p.warning?'warn':p.tick?'happy':p.toolKind==='camera'?'look':p.mode==='tool'?'work':p.pose==='consider'||p.pose==='listen'?'look':'idle';
 const id=`sprite.${p.profile}.${p.role}.${state}`;
 const entry=catalog.entries.find(e=>e.id===id);
 if(!entry)throw new Error(`Catalog missing ${id}`);
 const workCell={acquire:0,reach:1,contact:2,release:3,'await-readback':3,settle:3,warn:3};
 let cell=state==='work'?workCell[p.phase]:(exposure%entry.frames);
 if(p.mouseHeld===true && state==='work')cell=2;
 if(p.reducedMotion)cell=state==='work'?(p.paws==='contact'||p.paws==='point-outside'?2:0):0;
 out.body={id,cell,at:'actor'};
 if(p.appearance.form==='pocket_artisan')out.fallback='pocket_artisan_to_seed';
 const families=new Map();for(const e of catalog.entries){if(e.kind!=='fx'||!eligible(p,e.gate))continue;if(!families.has(e.effect))families.set(e.effect,[]);families.get(e.effect).push(e);}
 for(const rows of families.values()){
   const gate=rows[0].gate;
   if(p.reducedMotion&&['reach','contact','rotate','graph'].includes(gate))continue;
   rows.sort((a,b)=>a.frame-b.frame);const chosen=rows[p.reducedMotion?rows.length-1:exposure%rows.length];
   out.effects.push({id:chosen.id,at:where[gate],anchor:[...chosen.anchor]});
 }
 return out;
}
module.exports={eligible,selectAssets};
if(require.main===module){try{if(process.argv.length>4)throw Error('Usage: node select-assets.cjs [snapshot-json [exposure]]');const s=process.argv[2]?JSON.parse(process.argv[2]):{profile:'fold',role:'model',route:'viewport',tool:{kind:'select',id:'pick-a',ageMs:24,target:{x:200,y:140}}};console.log(JSON.stringify(selectAssets(s,Number(process.argv[3]||0)),null,2));}catch(e){console.error(`select-assets: ${e.message}`);process.exitCode=1;}}
