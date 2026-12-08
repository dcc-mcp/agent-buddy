// Build the static HyperFrames timeline from real v1 action envelopes + separate editorial cues.
// No event is executed. No network, model, desktop automation or native window is required.
import {readFileSync as read,writeFileSync as write,mkdirSync,copyFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {dirname,join} from 'node:path';
import assert from 'node:assert/strict';
import {W,H,point,travel,place} from './geometry.mjs';
import {esc,plate,sprite,tint} from './surface.mjs';
const dir=dirname(fileURLToPath(import.meta.url)), root=dirname(dir), assets=join(dir,'assets');
const rows=JSON.parse(read(join(dir,'cues.json'),'utf8')), packets=read(join(dir,'actions.jsonl'),'utf8').trim().split(/\r?\n/).map(x=>JSON.parse(x));
assert.equal(rows.length,packets.length);const ids=new Set();let length=0;
const acts=rows.map((b,i)=>{assert(!ids.has(b.id));ids.add(b.id);assert(/^[a-z-]+$/.test(b.id));assert(b.duration>0 && Number.isInteger(b.duration*24));
 const {cmd,protocol_version,event:e}=packets[i];assert.equal(cmd,'emit');assert.equal(protocol_version,1);assert.equal(e.type,'action');assert(e.agent_id);assert(['cua','cli','mcp'].includes(e.source));assert(['click','command','verify','scroll','tab_switch','tool_call','keyframe'].includes(e.kind));const p=point(e.target),act={...b,e,p,at:length};length+=b.duration;return act;});
const at=t=>[Math.floor(t/3600),Math.floor(t/60)%60,Math.floor(t)%60].map(n=>String(n).padStart(2,'0')).join(':')+'.'+String(Math.round(1000*(t%1))).padStart(3,'0');
const stamp=t=>`${Math.floor(t/60)}:${String(Math.floor(t)%60).padStart(2,'0')}`;
const modes={cua:'Computer use',cli:'Command line',mcp:'MCP tool'};
const obstacles={route:[{x:44,y:80,w:224,h:44},{x:289,y:80,w:224,h:44},{x:51,y:187,w:572,h:41},{x:53,y:246,w:480,h:30},{x:53,y:296,w:480,h:30}],command:[{x:51,y:130,w:610,h:45},...[0,1,2].map(i=>({x:54,y:209+50*i,w:566,h:31}))],tool:[{x:51,y:126,w:590,h:45},...[0,1,2].map(i=>({x:52,y:191+50*i,w:539,h:38}))],'browser-proof':[{x:50,y:222,w:568,h:35}],plate:[{x:153,y:13,w:332,h:351},{x:680,y:14,w:177,h:287}],turn:[{x:153,y:13,w:332,h:351},{x:680,y:14,w:177,h:287}]};
const accent=a=>tint(a.e.source);
const motion=(a,i)=>{const p=a.p, start=i?acts[i-1].p:{x:72,y:72};
 return Array.from({length:25},(_,j)=>{const q=travel(start,p,j/24),pet=place(q,obstacles[a.view],{w:85,h:34});
 return {t:j/24,x:q.x,y:q.y,px:pet.x,py:pet.y};});};
const clips=acts.map((a,i)=>{const e=a.e,col=accent(a),{pointer,buddy}=sprite(col,e.source), stage=a.view==='browser-proof'?`<img class="evidence" style="position:absolute;left:43px;top:166px;width:780px;height:171px" src="assets/${esc(a.image)}" alt="Screenshot crop of set_keyframe.py, showing rotation_euler listed in VALID_DATA_PATHS on line 11">`:a.image?`<img class="plate-img" src="assets/${esc(a.image)}" alt="${esc(a.caption)}">`:'';
 const tag=e.source==='cua'?(e.kind==='tab_switch'?'TAB':e.kind==='scroll'?'SCROLL':e.kind==='verify'?'CHECK':'GOTO'):e.source.toUpperCase();
 return `<section id="${a.id}" class="event clip" data-start="${a.at}" data-duration="${a.duration}" data-track-index="0" data-track-kind="graphics" data-beat="${esc(a.title)}" style="--role:${col}">
 <h2 class="head">${esc(a.title)}</h2><p class="part">${esc(a.chapter)}</p>
 <div class="surface">${stage}${plate(a,e)}</div>
 <div class="markerLayer" aria-hidden="true"><div id="ring-${a.id}" class="ring"></div><div id="ptr-${a.id}" class="pointer">${pointer}</div><div id="pet-${a.id}" class="pet">${buddy}<strong>${tag}</strong></div></div>
 <aside class="rail"><p class="rail-label">AGENT / SOURCE</p><p class="agent">${buddy}${esc(e.agent_id)}</p><div class="source">${esc(e.source.toUpperCase())} · ${esc(e.kind.replace('_',' '))}</div><p class="note">${esc(a.note)}</p><hr class="sep"><p class="rail-meta">${esc(a.receipt)}</p></aside>
 <p class="caption">${esc(a.caption)}</p><p class="foot">ACTION ${String(i+1).padStart(2,'0')} / ${String(acts.length).padStart(2,'0')} &nbsp;·&nbsp; ${esc(modes[e.source])}</p><p class="track">${stamp(a.at)} — ${stamp(a.at+a.duration)}</p></section>`;}).join('\n');
const movies=acts.filter(a=>a.movie).map(a=>`<video id="movie-${a.id}" class="turn-video clip" src="assets/${esc(a.movie)}" data-start="${a.at}" data-duration="${a.duration}" data-track-index="2" muted playsinline preload="auto"></video>`).join('');
mkdirSync(assets,{recursive:true});for(const a of acts){const n=a.movie??a.image;if(n){assert(/^[a-z0-9.-]+$/.test(n));copyFileSync(join(root,a.view==='browser-proof'?'browser':'blender',n),join(assets,n));}}
const paths=acts.map((a,i)=>({id:a.id,at:a.at,d:a.duration,p:a.p,steps:motion(a,i)}));
const css=read(join(dir,'layout.css'),'utf8');
write(join(dir,'index.html'),`<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Following an Action</title><meta name="viewport" content="width=1280,height=720"><script src="https://cdn.jsdelivr.net/npm/gsap@3.15.0/dist/gsap.min.js"></script><style>${css}</style></head><body>
<div id="root" data-composition-id="main" data-start="0" data-duration="${length}" data-width="1280" data-height="720"><div id="mast">Agent Buddy <span>FIELD NOTES / 01</span></div><div class="stamp">ILLUSTRATIVE REPLAY &nbsp;/&nbsp; OBSERVED RESULTS</div><div class="mast-rule"></div><div class="caption-rule"></div>${clips}${movies}<div id="progress" class="progress"></div></div>
<script>const tl=gsap.timeline({paused:true});const paths=${JSON.stringify(paths)};
for(const a of paths){const ptr='#ptr-'+a.id,pet='#pet-'+a.id,ring='#ring-'+a.id;for(const [i,s] of a.steps.entries()){
 const v={x:s.x-3,y:s.y-4},u={x:s.px,y:s.py};if(!i){tl.set(ptr,v,a.at);tl.set(pet,u,a.at);}else{tl.to(ptr,{...v,duration:1/24,ease:'none'},a.at+(i-1)/24);tl.to(pet,{...u,duration:1/24,ease:'none'},a.at+(i-1)/24);}}
 tl.set(ring,{x:a.p.x-12,y:a.p.y-12,opacity:0,scale:.5},a.at);tl.to(ring,{opacity:.9,scale:.8,duration:.1},a.at+1);tl.to(ring,{scale:1.65,opacity:0,duration:.52},a.at+1.1);}
 const player=paths.find(a=>a.id==='play');if(player){const f=document.querySelector('#play-frame'),z=document.querySelector('#play-angle');for(let n=0;n<96;n++){tl.set(f,{textContent:'F'+String(1+n).padStart(3,'0')},player.at+n/24);tl.set(z,{textContent:(n*3.75).toFixed(2)+'°'},player.at+n/24);}tl.fromTo('#play .sweep',{x:0},{x:582,duration:player.d,ease:'none'},player.at);}
 tl.fromTo('#progress',{scaleX:0},{scaleX:1,ease:'none',duration:${length}},0);window.__timelines=window.__timelines||{};window.__timelines['main']=tl;</script></body></html>`);
write(join(root,'operation-replay.vtt'),'WEBVTT\n\n'+acts.map((a,i)=>`${i+1}\n${at(a.at)} --> ${at(a.at+a.duration)}\n${a.caption}\n`).join('\n'));
write(join(root,'transcript.md'),`# Following an action — descriptive transcript\n\n[Watch the silent film](operation-replay.mp4) · [WebVTT captions](operation-replay.vtt) · [Action envelopes](film/actions.jsonl) · [Rebuild](film/README.md)\n\n${length} s. This is a trace-driven **illustrative replay**, not a screen recording or an operating-system overlay. Agent names, dwell times, progress rail and target positions are authored for legibility. The browser route was observed; only the source-code insert is a screenshot. Blender media and the separate filesystem example are actual outputs. The modeling brief is original. **The MCP file example did not create the Blender model.**\n\n| Time | Agent / source | What happens | Evidence / interpretation |\n| --- | --- | --- | --- |\n`+acts.map(a=>`| ${stamp(a.at)} | ${a.e.agent_id} · ${a.e.source.toUpperCase()} | ${a.caption} | ${a.receipt.replaceAll('|','\\|')} |`).join('\n')+`\n\nSources: [Blender animation skill](https://github.com/dcc-mcp/dcc-mcp-blender/tree/main/src/dcc_mcp_blender/skills/blender-animation), [keyframe script](https://github.com/dcc-mcp/dcc-mcp-blender/blob/main/src/dcc_mcp_blender/skills/blender-animation/scripts/set_keyframe.py), [browser evidence crop](browser/set-keyframe-source.png), [Blender build and verification](blender/README.md), [portable progress log](../../../examples/portable-progress/observed.json).\n`);
console.log(`Built ${acts.length} validated v1 actions, ${length} seconds at 24 fps.`);
