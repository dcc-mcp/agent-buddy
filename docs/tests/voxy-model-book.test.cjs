// Run from any directory: node --test docs/tests/voxy-model-book.test.cjs
// Geometry / state tests use the published classic scripts. Browser pixel QA is separate.
'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');
const vm = require('node:vm');
const dir = resolve(__dirname, '..');
const html = readFileSync(resolve(dir, 'agent-buddy-spec.html'), 'utf8');
const [core,stage] = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map(m => m[1]);
const doc = {body:{}, getElementById:()=>null, querySelectorAll:()=>[]};
const env = vm.createContext({document:doc, getComputedStyle:()=>({getPropertyValue:()=> 'sans-serif'}), performance, console});
env.window = env; env.matchMedia = ()=>({matches:false});
vm.runInContext(core.slice(core.indexOf('const TAU'), core.indexOf('/* ---------- canvas helpers'))+'\nglobalThis.Actor=Voxy;',env);
vm.runInContext(stage.slice(0,stage.lastIndexOf('})();'))+'globalThis.desk={deskLayout,hitDesk,shellPoint,drawDeskVignette};})();',env);
const {deskLayout, hitDesk, shellPoint, drawDeskVignette} = env.desk;
const paint={addColorStop(){}};
const c = new Proxy({globalAlpha:1, measureText:s=>({width:String(s).length*7}), createLinearGradient:()=>paint, createRadialGradient:()=>paint}, {
  get(o,k){return k in o ? o[k] : (...args)=>{for (const x of args) if(typeof x==='number')assert(Number.isFinite(x),String(k));};}
});
const equalPoint=(actual,expected)=>{assert(actual);assert(Math.abs(actual.x-expected.x)<1e-6);assert(Math.abs(actual.y-expected.y)<1e-6)};
test('Operator-facing keyboard and mouse agree with hit testing at four scales',()=>{
  for(const r of [12,24,55,110]){
    const d=deskLayout(250,150,r), key=id=>d.byId.get(id);
    assert(d.mouse.x<Math.min(...d.quad.map(p=>p[0])));
    assert(key('Space').y<key('5').y);assert(key('Esc').x>key('Back').x);assert(key('A').x>key('L').x);
    assert(shellPoint(d,.02,-.23).y>shellPoint(d,-.055,.16).y);
    for(const k of d.keys){assert(Math.cos(k.angle)<-.96);assert.equal(hitDesk(d,{x:k.x,y:k.y-r*(r<22?.011:.031)}).id,k.id);}
  }
});
test('Eyes acquire a key before contact, distinguish rows, follow a dragged mouse, then release',()=>{
  const v=new env.Actor({r:75,crown:true,hands:'none'});
  const pose=(mode,id,p,o={})=>drawDeskVignette(c,v,300,200,75,mode,1,1/60,{event:{id,label:id,age:p*.4,period:.4,n:0},...o});
  for(const id of ['Q','P','Esc','Space']){
    const pre=pose('type',id,.10);equalPoint(pre.eyeTarget,pre.byId.get(id));assert(!pre.contact);
    const down=pose('type',id,.47);assert(down.pressed.includes(id));assert.equal(down.points[down.actionSide].x,down.byId.get(id).x);
  }
  let d=pose('chord','S',.08);equalPoint(d.eyeTarget,d.byId.get('CtrlR'));d=pose('chord','S',.46);equalPoint(d.eyeTarget,d.byId.get('S'));assert(d.points[0].x<d.points[1].x);
  const a=pose('mouse','',.5,{held:true,drag:{x:-.2,y:-.1}}), b=pose('mouse','',.5,{held:true,drag:{x:.2,y:.1}});
  assert(b.eyeTarget.x>a.eyeTarget.x+20&&b.eyeTarget.y>a.eyeTarget.y+10);equalPoint(b.eyeTarget,shellPoint(b,-.13,-.24,true));assert.equal(b.actionSide,0);
  for(let i=0;i<25;i++)pose('type','Esc',.1);const far=v.deskGaze.y;for(let i=0;i<25;i++)pose('type','Space',.1);assert(v.deskGaze.y<far-.28);
  assert.equal(pose('yield','',0,{hover:{id:'Q'}}).eyeTarget,null);for(let i=0;i<65;i++)pose('idle','',0);assert(Math.abs(v.deskGaze.x)<.003);
});
test('Contextual clothing can never replace an active desk gaze or add another pair of hands',()=>{
  env.Path2D=class {constructor(d){assert(!/NaN|Infinity/.test(d))}};
  vm.runInContext(readFileSync(resolve(dir,'assets/voxy/character-ink.js'),'utf8'),env);
  let costume='bow';env.VoxyTheatre={deskState:()=>({task:'chat',outfit:costume,resolvedOutfit:costume,period:'night',weather:'snow',season:'winter',mood:'tired'})};
  const v=new env.Actor({r:55,crown:true,hands:'none'});
  for(const item of ['none','pin','leaf','scarf','kerchief','satchel','bow']){
    costume=item;const d=drawDeskVignette(c,v,250,150,55,'type',.2,1/60,{event:{id:'A',label:'a',age:.2,period:.42,n:0}});
    equalPoint(d.eyeTarget,d.byId.get('A'));assert.equal(v.hands,'none');assert.equal(v.expr,'focus');
  }
  delete env.VoxyTheatre;
});
test('DCC viewport operations enforce P0 capture 0px, P1 yield, P2 target gaze, read-only camera, and collar safety',()=>{
  env.Path2D=env.Path2D||class {constructor(d){assert(!/NaN|Infinity/.test(d))}};
  if(!env.VoxyActing)vm.runInContext(readFileSync(resolve(dir,'assets/voxy/character-ink.js'),'utf8'),env);
  vm.runInContext(readFileSync(resolve(dir,'assets/voxy/dcc-ops.js'),'utf8'),env);
  const {dccStageLayout,hitDccStage,renderDccStage,SUB_OPTIONS}=env.window.VoxyDccOps;
  const actors={lead:new env.Actor({r:12,crown:true,hands:'none'}),worker:new env.Actor({r:24,crown:false,hands:'none'})};

  for(const [w,h] of [[340,260],[720,420],[1120,520]]){
    const L=dccStageLayout(w,h);
    assert.equal(hitDccStage(L,{x:L.objs.mesh.cx,y:L.objs.mesh.cy}).id,'mesh');
    assert.equal(hitDccStage(L,{x:L.objs.rig.cx,y:L.objs.rig.cy}).id,'rig');
    assert.equal(hitDccStage(L,{x:L.frameToX(42),y:L.tlTrack.y}).zone,'timeline');
    for(const [op,subs] of Object.entries(SUB_OPTIONS)){
      for(const [sub] of subs){
        const rNorm=renderDccStage(c,actors,w,h,{op,sub,guard:'normal',theatreState:{task:'chat',outfit:'scarf',resolvedOutfit:'scarf',period:'night',weather:'snow',season:'winter',mood:'tired'}},2.5,1/60);
        assert.equal(rNorm.priority,'P2_ACTIVE_TOOL_LOCK');
        assert(rNorm.eyeTarget&&Number.isFinite(rNorm.eyeTarget.x)&&Number.isFinite(rNorm.eyeTarget.y));
        assert.equal(rNorm.mutatesScene,op!=='camera');
        assert.equal(actors.worker.hands,'none');
      }
    }
    const p0=renderDccStage(c,actors,w,h,{op:'gizmo',sub:'translate',guard:'capture'},1.2,1/60);
    assert.equal(p0.priority,'P0_CAPTURE_0PX');assert.equal(p0.overlayCount,0);assert.equal(p0.eyeTarget,null);
    const p1=renderDccStage(c,actors,w,h,{op:'gizmo',sub:'rotate',guard:'yield'},1.2,1/60);
    assert.equal(p1.priority,'P1_HUMAN_YIELD');assert.equal(p1.eyeTarget,null);assert.equal(actors.worker.hands,'cover');
  }
});
test('Document structure, 12 chapter links, and unique IDs stay intact',()=>{
  const dom=html.split('<script>')[0];
  const sections=[...dom.matchAll(/<section\b[^>]*\bid="([^"]+)"/g)].map(m=>m[1]);
  assert.equal(sections.length,12);
  const ids=[...dom.matchAll(/\bid="([^" ]+)"/g)].map(m=>m[1]);
  assert.equal(ids.length,new Set(ids).size);
  for(const m of dom.matchAll(/href="#([^" ]+)"/g))assert(ids.includes(m[1]),'broken href #'+m[1]);
  for(const rel of ['assets/voxy/character-ink.js','assets/voxy/character-theatre.js','assets/voxy/dcc-ops.js']){
    new vm.Script(readFileSync(resolve(dir,rel),'utf8'),{filename:rel});
  }
});
