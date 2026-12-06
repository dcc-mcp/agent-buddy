#!/usr/bin/env node
'use strict';
// Deterministic source → loose SVG files + zero-JS crawlable index + offline workbench.
const fs=require('node:fs'),path=require('node:path');
const tokens=require('../voxy-family.v1.json');
const STATES=['idle','look','work','happy','warn'];
const STATE_NAMES={idle:'待机',look:'观察',work:'操作',happy:'喜悦',warn:'警觉'};
const SIZE=128, ROOT=__dirname;
function compile(){
 const library=require('./effects.v1.json'),{renderSprite,renderStrip}=require('./draw-sprite.cjs'),{renderEffect,validateEffects}=require('./draw-effect.cjs');
 const {renderWorkbench}=require('./workbench.cjs');validateEffects(library);
 const entries=[],media=Object.create(null);
 for(const profile of ['classic','fold'])for(const [role,r] of Object.entries(tokens.roles))for(const state of STATES){
   const id=`sprite.${profile}.${role}.${state}`,base=`assets/sprite/${profile}/${role}/${state}`,svg=base+'.svg',strip=base+'.strip.svg';
   media[svg]=renderSprite({profile,role,state,frame:0,size:SIZE});media[strip]=renderStrip({profile,role,state,size:SIZE});
   entries.push({id,kind:'sprite',label:`${profile==='fold'?r.shapeLabel:r.label} · ${STATE_NAMES[state]}`,profile,role,state,effect:null,frame:null,gate:'body-slot',anchor:[.5,.5],svg,strip,frames:4});
 }
 for(const fx of library.effects)for(let frame=0;frame<fx.frames.length;frame++){
   const id=`fx.${fx.id}.${frame}`,svg=`assets/fx/${fx.id}/${frame}.svg`;
   media[svg]=renderEffect({effect:fx.id,frame,role:'lead',size:SIZE},library);
   entries.push({id,kind:'fx',label:`${fx.label} · ${frame+1}/${fx.frames.length}`,description:fx.description,profile:null,role:null,state:null,effect:fx.id,frame,gate:fx.gate,anchor:fx.anchor,svg,strip:null,frames:1});
 }
 const index={schema:'voxy.asset-index.v1',version:'1.0.0',familyVersion:tokens.version,cellSize:SIZE,states:STATES,
   coordinates:'normalized top-left origin, +x right, +y down; strip cells are left-to-right, frame is zero-based',
   counts:{spriteSets:entries.filter(e=>e.kind==='sprite').length,spriteFrames:entries.filter(e=>e.kind==='sprite').length*4,effects:library.effects.length,fxFrames:entries.filter(e=>e.kind==='fx').length},
   previewRoleForFx:'lead',indexBase:'./',effectsFile:'effects.v1.json',familyTokens:'../voxy-family.v1.json',
   sample:{skin:'examples/fold-model/cua-skin.json',atlasSkin:'examples/fold-model/atlas.skin.json',atlas:'examples/fold-model/atlas.png'},entries};
 return {index,files:{...media,'index.v1.json':JSON.stringify(index,null,2)+'\n','index.html':renderWorkbench(index,media,tokens)}};
}
function normalize(s){return s.replace(/\r\n/g,'\n');}
function runBuild(check=false){
 const {index,files}=compile(),dir=path.join(ROOT,'assets');
 for(const [rel,text] of Object.entries(files)){
   if(!/^(index\.(html|v1\.json)|assets\/(sprite|fx)\/[a-z0-9./-]+\.svg)$/.test(rel)||rel.includes('..'))throw Error(`Unexpected generated path ${rel}`);
   const dest=path.join(ROOT,rel); const current=fs.existsSync(dest)?normalize(fs.readFileSync(dest,'utf8')):null;
   if(current===normalize(text))continue;
   if(check)throw Error(`Generated asset missing or stale: ${rel}. Run node docs/design/sprites/build-catalog.cjs`);
   fs.mkdirSync(path.dirname(dest),{recursive:true});fs.writeFileSync(dest,text,'utf8');
 }
 // Never recursively delete a user's work. Flag leftover generated files after a rename.
 function checkTree(d){for(const entry of fs.readdirSync(d,{withFileTypes:true})){const absolute=path.join(d,entry.name);if(entry.isDirectory())checkTree(absolute);else {const rel=path.relative(ROOT,absolute).split(path.sep).join('/');if(!Object.hasOwn(files,rel))throw Error(`Unindexed file ${rel}; move it out of the generated assets directory.`)}}}
 checkTree(dir);return {count:index.entries.length,frames:index.counts.spriteFrames+index.counts.fxFrames};
}
function list(args){const valid=['kind','role','profile','state','effect','gate','id'], opts={};for(let i=0;i<args.length;i+=2){const k=args[i].slice(2),v=args[i+1];if(!args[i].startsWith('--')||!valid.includes(k)||!v||v.startsWith('--')||Object.hasOwn(opts,k))throw Error('list expects unique --field value pairs: '+valid.join(', '));opts[k]=v;}const index=require('./index.v1.json');return index.entries.filter(e=>Object.entries(opts).every(([k,v])=>e[k]===v));}
function emit(args){const index=require('./index.v1.json');const e=index.entries.find(x=>x.id===args[0]);if(!e)throw Error('Unknown or missing asset ID. Use list first.');const o={};for(let i=1;i<args.length;i+=2){let k=args[i].slice(2),v=args[i+1];if(!args[i].startsWith('--')||!['frame','size','role','out'].includes(k)||!v||v.startsWith('--')||Object.hasOwn(o,k))throw Error('emit expects unique --frame/--size/--role/--out value pairs');o[k]=v;}
 const size=Number(o.size||SIZE),frame=Number(o.frame??e.frame??0);if(!Number.isInteger(size)||size<24||size>256)throw Error('size must be an integer 24..256');
 let art;
 if(e.kind==='sprite'){if(o.role)throw Error('Sprite role is already in the ID');art=require('./draw-sprite.cjs').renderSprite({profile:e.profile,role:e.role,state:e.state,frame,size});}
 else {if(frame!==e.frame)throw Error('FX frame is already in the ID');art=require('./draw-effect.cjs').renderEffect({effect:e.effect,frame,size,role:o.role||index.previewRoleForFx});}
 if(o.out){if(path.extname(o.out).toLowerCase()!=='.svg')throw Error('--out must end in .svg');fs.writeFileSync(o.out,art,{flag:'wx'});}
 else process.stdout.write(art);
}
const help=`Voxy asset catalog (repository-root examples)\n  node docs/design/sprites/build-catalog.cjs              Build loose SVGs, HTML and JSON\n  node docs/design/sprites/build-catalog.cjs --check      Verify without writing\n  node docs/design/sprites/build-catalog.cjs list --role model --profile fold\n  node docs/design/sprites/build-catalog.cjs emit sprite.fold.model.work --frame 2 --out new.svg\n  node docs/design/sprites/build-catalog.cjs emit fx.selection-corners.1 --role rig --size 256\n`;
if(require.main===module){try{const args=process.argv.slice(2);if(!args.length||args.length===1&&args[0]==='--check'){const summary=runBuild(!!args.length);console.log(`${args.length?'Verified':'Built'} ${summary.count} catalog entries / ${summary.frames} source frames`);}
 else if(args[0]==='list')console.log(JSON.stringify(list(args.slice(1)),null,2));else if(args[0]==='emit')emit(args.slice(1));else if(args.length===1&&['-h','--help'].includes(args[0]))process.stdout.write(help);else throw Error('Unknown command; use --help');}
 catch(err){console.error(`voxy-assets: ${err.message}`);process.exitCode=1;}}
module.exports={compile,runBuild,list};
