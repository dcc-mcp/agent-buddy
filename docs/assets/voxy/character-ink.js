/* Acting sheet for the existing Voxy rig. No second body, eyes, paws or timers.
   World-space API: pose → actor.update/draw → costume → accent. The little
   vector patterns are drawn in hundredths of one body radius. */
(() => {
  'use strict';
  const INK='#13243B', PAPER='#FFF8E8', CORAL='#FA927B', RED='#CE594C', BLUE='#276387', ICE='#BCEFFD', GOLD='#FFD579';
  const pi=Math.PI, clamp=x=>Math.max(0,Math.min(1,x)), lerp=(a,b,t)=>a+(b-a)*t;
  const ease=(p,a,b)=>{const t=clamp((p-a)/(b-a));return t*t*(3-2*t)};
  const hold=(p,a,b,c,d)=>ease(p,a,b)*(1-ease(p,c,d));

  // Small, purposeful holds. Gaze can arrive one exposure before the lean or hand.
  function readBeat(beat,opts){const key=beat?.key||'idle';return [key,key==='idle'?1:opts.reduced ? .56 : clamp(Number.isFinite(beat?.p)?beat.p:1)]}
  function pose(v,state={},beat={},seconds=0,opts={}){
    const face=v.theatreFace||(v.theatreFace={eye:{x:0,y:0},wink:0});
    face.wink=0;
    if(opts.desk){if(v.deskGaze===face.eye)v.deskGaze=null;v.hands='none';return} // the active key/mouse owns both pupils
    const [key,p]=readBeat(beat,opts), active=key!=='idle'&&p>0&&p<1;
    const {mood,task,period,weather}=state;
    const rest={expr:'open',mouth:'w',hands:'float',gx:.05,gy:0,lean:0,width:1,height:1,blush:.32,round:.54};
    if(task==='consult')Object.assign(rest,{hands:'think',gx:-.23,gy:-.15,lean:-.11});
    if(task==='chat')Object.assign(rest,{hands:'float',gx:.22,gy:-.09,lean:.09,blush:.52});
    if(task==='work')Object.assign(rest,{hands:'adjust',expr:'focus',gx:.31,gy:.36,lean:.09,round:.39});
    if(mood==='grumpy')Object.assign(rest,{expr:'focus',mouth:'flat',blush:.62,lean:rest.lean-.12});
    if(mood==='bright')Object.assign(rest,{blush:.70,height:1.025,width:.987});
    if(mood==='tired')Object.assign(rest,{expr:'flat',mouth:'rest',gy:.28,height:.95,width:1.026});
    if(period==='morning'&&mood!=='tired')rest.height+=.012;
    if(period==='night'&&task!=='work'){rest.height-=.024;rest.gy+=.08}
    if(weather==='wind')rest.lean-=.095;
    else if(weather==='snow'&&task!=='work')rest.gy-=.14;
    else if(weather==='rain'&&task==='routine')rest.gx-=.16;
    const a={...rest,eyeX:rest.gx,eyeY:rest.gy,hop:0,purr:0,press:0,wink:0},
      amt=active?hold(p,0,.105,.86,1):0,
      prep=hold(p,0,.12,.18,.34), hit=hold(p,.21,.34,.54,.80), settle=hold(p,.50,.67,.75,.95);
    let point=null,reach=1.15;
    if(active)switch(key){
      case 'listen': { // Arrest the hands. Eyes find the speaker first; the second tiny nod says 'go on'.
        const take=ease(p,.06,.16),nod=hold(p,.37,.47,.53,.68)+.46*hold(p,.69,.76,.80,.90);
        Object.assign(a,{hands:'inspect',expr:'open',mouth:'rest',eyeX:lerp(.04,-.90,take),eyeY:-.16,
          gx:-.43,gy:-.13+.43*nod,lean:-.36*ease(p,.14,.35),width:1+.044*nod,height:1.035-.095*nod,blush:.45});break}
      case 'ponder': { // A suspended chin-paw and a two-stop glance into the upper corner.
        const search=ease(p,.23,.28),decide=ease(p,.55,.61);
        Object.assign(a,{hands:'think',expr:p<.25?'flat':'up',mouth:'flat',eyeX:-.54+1.48*search-.24*decide,eyeY:-.94,
          gx:-.15+.66*ease(p,.31,.46),gy:-.42,lean:-.17+.34*ease(p,.34,.53),width:1.02,height:.972,round:.63,blush:.23});break}
      case 'eureka': { // Compression / eye-pop / arm dart / held little smile.
        Object.assign(a,{hands:p<.29?'think':'point',expr:p<.22?'squeeze':p<.71?'wide':'happy',mouth:p<.22?'flat':p<.59?'o':'w',
          gx:.63*ease(p,.23,.43),gy:-.67*ease(p,.19,.38),eyeX:p<.19?-.66:1,eyeY:-.96,
          lean:-.18*prep+.45*hit+.19*settle,width:1+.105*prep-.08*hit,height:1-.12*prep+.115*hit,
          hop:-.13*hold(p,.25,.39,.49,.65),blush:.74});point={x:1,y:-1};reach=1.36;break}
      case 'focus': { // Read it, measure it, then pin exactly one point on the imaginary work surface.
        const lock=ease(p,.21,.28),strike=hold(p,.48,.58,.69,.84);
        Object.assign(a,{hands:p<.44?'inspect':'press',expr:'focus',mouth:'flat',eyeX:-.62+1.59*lock,eyeY:.81,
          gx:-.18+.72*ease(p,.26,.47),gy:.44,lean:.16+.34*strike,width:1+.055*strike,height:.972-.032*strike,
          round:.31,press:strike,blush:.16});point={x:1,y:.82};reach=1.34;break}
      case 'cheer': { // Wind-up, spring off, land wide. Both paws rise on the same strong exposure.
        const land=hold(p,.57,.68,.71,.84);
        Object.assign(a,{hands:p<.21?'brace':'cheer',expr:p<.19?'squeeze':p<.30?'wide':'happy',mouth:p<.30?'o':'w',
          gx:0,gy:-.14,eyeX:0,eyeY:-.78,lean:-.22*prep+.24*hit-.07*land,width:1+.13*prep-.09*hit+.12*land,
          height:1-.14*prep+.12*hit-.11*land,hop:-.23*hold(p,.22,.38,.45,.65),blush:1,round:.67});break}
      case 'purr': { // Slow snuggle, small second knead, then hold the closed-eye drawing.
        const knead=hold(p,.20,.34,.38,.53)-.72*hold(p,.51,.63,.67,.79);
        Object.assign(a,{hands:'knead',expr:p<.17?'happy':'closed',mouth:'w',gx:-.08,gy:.18,eyeX:0,eyeY:.18,
          lean:-.22+.18*knead,width:1.055+.019*knead,height:.94-.013*knead,blush:1,purr:1,round:.76});break}
      case 'startle': { // An inked double-take: arrested stare, recoil away from its source, sheepish recovery.
        const recoil=hold(p,.15,.24,.48,.72),uncoil=hold(p,.52,.69,.75,.90);
        Object.assign(a,{hands:p<.18?'hold':p<.66?'up':'brace',expr:p<.66?'wide':'worried',mouth:'o',eyeX:p<.18?-.30:1,eyeY:-.72,
          gx:.59,gy:-.30,lean:-.57*recoil+.15*uncoil,width:1-.102*recoil+.077*uncoil,
          height:1+.13*recoil-.073*uncoil,hop:-.11*recoil,blush:.49,round:.40});break}
      case 'reassure': { // A soft bow and a single open, unhurried greeting.
        const bow=hold(p,.23,.40,.50,.72);
        Object.assign(a,{hands:p<.47?'hold':'wave',expr:p<.27?'worried':p<.63?'closed':'happy',mouth:'w',
          gx:-.14,gy:.43*bow,eyeX:-.20,eyeY:.16,lean:-.12-.22*bow,width:1+.06*bow,height:1-.083*bow,
          blush:.89,round:.65});break}
      case 'yawn': { // Melt into the yawn, take in a breath, then resettle heavier than before.
        const inhale=hold(p,.17,.43,.56,.77),drop=hold(p,.67,.76,.84,.94);
        Object.assign(a,{hands:p<.29?'dangle':'think',expr:p<.24?'flat':p<.75?'squeeze':'closed',mouth:p<.20?'rest':p<.77?'o':'rest',
          gx:-.09,gy:-.31*inhale+.20*drop,eyeX:-.33,eyeY:.40,lean:-.23-.21*inhale,
          width:1-.038*inhale+.062*drop,height:.966+.095*inhale-.064*drop,blush:.53,round:.68});break}
      case 'wink': { // Catch the viewer's eye before closing ONE lid. The far brow stays up.
        Object.assign(a,{hands:p<.32?'hold':'wave',expr:'up',mouth:'w',gx:.13,gy:-.08,eyeX:-.56+.76*ease(p,.10,.17),eyeY:-.10,
          lean:.13+.32*hit,width:1+.046*hit,height:1-.042*hit,blush:.92,wink:hold(p,.22,.33,.61,.77)});break}
    }
    const use=amt>.10, mix=k=>lerp(rest[k],a[k],amt);
    v.clearDent();v.alpha=1;v.badge=null;v.glow=0;v.shakeX=0;v.showProp=false;
    v.expr=use?a.expr:rest.expr;v.mouth=use?a.mouth:rest.mouth;v.hands=use?a.hands:rest.hands;
    v.look.x=mix('gx');v.look.y=mix('gy');v.tlean=mix('lean');v.tsx=mix('width');v.tsy=mix('height');
    v.tsubd=mix('round');v.blush=mix('blush');v.purr=opts.reduced?0:a.purr*amt;v.press=a.press*amt;
    v.pointAt=use?point:null;v.reach=use?reach:1.15;v.hop.x=(opts.reduced?0:a.hop*amt)*v.r;v.hop.v=0;
    v.actionTime=opts.reduced?1.18:Number.isFinite(seconds)?seconds:0;
    face.eye.x=lerp(rest.gx,a.eyeX,amt);face.eye.y=lerp(rest.gy,a.eyeY,amt);face.wink=use?a.wink:0;
    v.deskGaze=use?face.eye:null; // original renderer's independent pupil channel (no replacement pupils)
  }

  // Cache only the finite, author-drawn patterns below; nothing is loaded from a URL.
  const cuts=new Map();
  function path(d){let p=cuts.get(d);if(!p){p=new Path2D(d);cuts.set(d,p)}return p}
  function cel(c,d,fill,weight=3){const p=path(d);c.fillStyle=fill;c.fill(p);if(weight){c.strokeStyle=INK;c.lineWidth=weight;c.stroke(p)}}
  function line(c,d,col=INK,w=2){c.strokeStyle=col;c.lineWidth=w;c.stroke(path(d))}
  function dot(c,x,y,r,col){c.fillStyle=col;c.beginPath();c.arc(x,y,r,0,2*pi);c.fill()}
  function local(c,v){v.faceSpace(c);c.scale(.01,.01);c.lineCap='round';c.lineJoin='round'}
  function sparePaws(c,v){ // costume is called after native paws: exclude each paw's actual moving screen space
    const r=v.r;
    if(v.hands==='none')return;
    const frame=()=>{c.beginPath();c.rect(-4*r,-5*r,8*r,7*r)};
    for(let k=0;k<2;k++){
      const h=v.hp[k], [x,y]=v.tf(h.x*r,h.y*r),side=(v.pointAt?.x??1)>=0?1:0;
      const paw=r*(v.hands==='cover' ? .268 : .235),m=v.hpMotion[k];
      let pressed=v.hands==='press'&&side===k?v.press:0;
      if(v.hands==='type'||v.hands==='knead'){
        const period=v.hands==='type' ? .74 : 1.35, t=(v.actionTime??v.t)/period+k*.5;
        pressed=.85*hold(t-Math.floor(t),.28,.40,.54,.72);
      }
      const halfStroke=Math.max(.62,paw*.145)*.5+.15;
      const width=paw*(1+.14*pressed)+halfStroke,height=paw*(1-.19*pressed)+halfStroke;
      frame();c.moveTo(x+width,y);c.ellipse(x,y,width,height,0,0,2*pi);c.clip('evenodd');
      // Preserve the original trailing exposure too; fabric stays *behind* the single moving hand.
      const sweep=clamp(((m?.speed||0)-1.45)/4.8);
      if(sweep>.12&&!pressed&&paw>=3&&/^(type|knead|point|press|cheer|wave)$/.test(v.hands)){
        frame();c.save();c.translate(x,y);c.rotate(Math.atan2(m.dy,m.dx));c.scale(paw,paw);
        c.moveTo(.07,-.82);c.quadraticCurveTo(-.88,-1.02,-1-.85*sweep,-.74);
        c.quadraticCurveTo(-1.02,-.30,-1.06-.96*sweep,.05);c.quadraticCurveTo(-.98,.03,-.36,.72);c.closePath();
        c.restore();c.clip('evenodd');
      }
    }
  }
  // The clothing starts below the mouth. Each piece is one folded shape with a
  // shadow plane and a few legible textile marks rather than a full-body paintover.
  const garments={
    scarf(c){
      cel(c,'M-59 68 Q-67 79-63 94 L-59 101 L-54 97 L-50 102 L-46 98 L-42 101 Q-36 85-35 72 Z',RED);
      line(c,'M-58 90 L-43 94 M-56 85 L-42 89',GOLD,2.6);
      cel(c,'M-88 50 Q-42 65 12 64 Q50 63 79 51 L77 68 Q38 86-9 81 Q-55 81-89 66 Z',CORAL,3.6);
      cel(c,'M-87 62 Q-48 76-5 76 Q43 79 77 62 L77 68 Q36 86-9 81 Q-55 81-88 66 Z',RED,0);
      line(c,'M-79 57 L-80 64 M-72 59 L-73 66 M30 66 L27 75 M37 65 L34 74',PAPER,2.3);
      line(c,'M-32 70 Q-9 74 9 71',INK,1.6);
    },
    bow(c){
      c.translate(9,64);c.rotate(-.055);
      cel(c,'M-4 5 Q-5 14-14 23 L-19 17 L-26 18 Q-17 11-15 3 Z',RED,2.7);
      cel(c,'M-5-4 Q-18-18-31-15 Q-38-6-32 8 Q-22 15-6 5 Z',CORAL);
      cel(c,'M4-4 Q20-17 33-13 Q37-3 31 10 Q18 14 4 5 Z',CORAL);
      line(c,'M-25-8 Q-15-7-8-2 M9 2 Q19 0 26 4',RED,2.6);
      cel(c,'M-6-5 Q1-9 7-4 L6 6 Q0 9-7 5 Z',GOLD,2.6);
      dot(c,-24,4,1.5,PAPER);dot(c,-27,1,1.2,PAPER);dot(c,26,-8,1.35,PAPER);
    },
    satchel(c){
      cel(c,'M-85 46 Q-61 65 45 66 L56 72 L48 77 Q-54 76-86 53 Z','#D48F60',2.8);
      line(c,'M-72 56 Q-40 69 11 70','#FFE2A2',1.8);
      c.translate(56,73);c.rotate(-.12);
      cel(c,'M-20-9 Q-4-13 20-8 L23 9 Q23 16 16 17 L-13 18 Q-20 17-21 11 Z','#B86D46',3.1);
      cel(c,'M-22-11 Q-1-15 21-10 L19 0 Q5 8-17 5 Q-21 4-22-1 Z','#F5B66F',2.9);
      cel(c,'M-1-2 L6-2 L7 7 L0 8 Z',GOLD,1.8);line(c,'M-15 12 L-9 13 M10 13 L16 12','#FFE2A2',1.8);
    },
    pin(c){ // Five pressed enamel petals, not a second head or a floating companion.
      c.translate(-60,65);c.rotate(-.20);
      cel(c,'M0-9 C-11-23-21-11-13-3 C-27 1-19 16-9 12 C-8 27 7 24 9 12 C22 18 29 3 15-3 C22-16 9-23 0-9 Z',PAPER,2.9);
      cel(c,'M-6-1 Q-2-8 6-3 Q12 4 4 8 Q-3 11-6 4 Z',GOLD,2.1);
      line(c,'M-11-10 L-8-6 M14 8 L10 6',CORAL,2.7);dot(c,0,1,1.4,RED);
    },
    kerchief(c){
      cel(c,'M-78 52 Q-38 70 39 57 Q55 56 76 48 L66 61 Q28 73-9 91 Q-33 78-67 64 Z','#9DDFD4',3.2);
      cel(c,'M-64 59 Q-28 72 32 63 Q9 72-8 82 Q-32 70-64 59 Z',BLUE,0);
      line(c,'M-32 73 L-8 87 L7 79',PAPER,2.3);
      cel(c,'M55 55 Q58 40 73 38 Q76 49 66 56 Q79 53 89 58 Q80 68 64 62 Z','#9DDFD4',2.8);
      cel(c,'M56 54 L63 52 L69 58 L64 64 L56 61 Z',PAPER,2);
      dot(c,-47,62,1.4,PAPER);dot(c,-39,64,1.4,PAPER);dot(c,-31,66,1.4,PAPER);
    },
    leaf(c){ // A little fan-shaped ginkgo with a visible stem and engraved veins.
      c.translate(-60,67);c.rotate(-.48);
      line(c,'M-1 1 Q-4 11-10 18',INK,4);
      cel(c,'M-2 8 Q-18 3-24-9 Q-20-18-11-17 Q-8-25 0-22 L3-13 L6-23 Q14-25 19-17 Q26-16 26-9 Q17 3-2 8 Z',GOLD,2.9);
      line(c,'M-2 5 Q-14-4-15-10 M1 4 Q7-4 13-12 M0 5 L1-9','#AE653B',2.0);
    }
  };
  function costume(c,v,state={},opts={}){
    const auto=state.weather==='snow'?'scarf':({spring:'pin',summer:'kerchief',autumn:'leaf',winter:'scarf'})[state.season];
    const item=state.resolvedOutfit||(state.outfit==='auto'||!state.outfit?auto:state.outfit);
    if(!Object.hasOwn(garments,item)||v.r<14||v.alpha<=0)return;
    c.save();c.globalAlpha*=v.alpha;c.translate(v.x,v.y);if(!opts.desk)sparePaws(c,v);local(c,v);
    garments[item](c);c.restore();
  }

  function winkLid(c,v,t){ // Cover just the native near eye with its own cyan lid, leaving the far brow & eye unchanged.
    if(t<.01||v.r<18)return;
    c.save();c.translate((v.bevel*.50+v.lk.x*.26-.304)*100,(-.015+v.lk.y*.13-.012)*100);
    const top=lerp(-25,5,t),bot=lerp(25,2,t);
    c.fillStyle=v.hue;c.beginPath();c.moveTo(-23,-25);c.lineTo(23,-25);c.lineTo(23,top-4);c.quadraticCurveTo(0,top+4,-23,top);c.closePath();c.fill();
    c.beginPath();c.moveTo(-23,25);c.lineTo(23,25);c.lineTo(23,bot-4);c.quadraticCurveTo(0,bot+4,-23,bot);c.closePath();c.fill();
    if(t>.18){c.globalAlpha*=ease(t,.18,.66);c.strokeStyle=INK;c.lineWidth=lerp(2.1,5.4,t);
      c.beginPath();c.moveTo(-17,top-1);c.quadraticCurveTo(-3,top+4,17,top-4);c.stroke()}
    c.restore();
  }
  // One brush sign per beat; accents live off the crown, cheek and paw silhouettes.
  const signs={
    listen(c){line(c,'M-9-11 Q5-2-5 11 M-2-17 Q19-2 4 15',INK,3.4)},
    ponder(c){line(c,'M-14 8 C-22-9-1-18 10-10 C21-1 10 9 1 6 C-6 3-2-5 4-4',INK,3.6)},
    eureka(c){cel(c,'M0-20 Q1-4 15-3 Q2 1-1 17 Q-3 2-17 4 Q-3-3 0-20 Z',GOLD,3.3)},
    focus(c){line(c,'M-12 9 L-6-9 L11-12 M-5 8 L0 0 L10-3',INK,3.1)},
    cheer(c){cel(c,'M-14 7 L-7-11 L-2-4 L9-17 L7-3 L17-3 L0 10 L-1 3 Z',CORAL,3.1)},
    purr(c){cel(c,'M-1 12 C-18 1-21-9-12-12 C-8-14-4-13-1-8 C4-16 15-15 16-6 Q17 3-1 12 Z',CORAL,3)},
    startle(c){cel(c,'M-15-6 L-8-17 L-2-3 L6-14 L13 6 L6 0 L-2 11 L-7-3 Z',CORAL,2.9)},
    reassure(c){line(c,'M-13 5 Q-5 2-1 7 Q4-4 14-8',INK,4)},
    yawn(c){line(c,'M-15 6 C-4 10 0 1-2-3 C-6-10 3-15 13-9',INK,3.3)},
    wink(c){cel(c,'M-1-14 Q1-3 12-3 Q2 1 2 12 Q-2 2-13 2 Q-4-2-1-14 Z',CORAL,2.7)}
  };
  function accent(c,v,state={},beat={},seconds=0,opts={}){
    if(opts.desk||v.r<12||v.alpha<=0)return;
    const [key,p]=readBeat(beat,opts);if(!Object.hasOwn(signs,key))return;
    c.save();c.globalAlpha*=v.alpha;c.translate(v.x,v.y);sparePaws(c,v);local(c,v);
    if(key==='wink')winkLid(c,v,v.theatreFace?.wink||0);
    const opacity=hold(p,.24,.36,.67,.86);
    if(opacity>.001){const left=key==='listen'||key==='yawn'||key==='wink'||key==='reassure';
      const drift=opts.reduced?0:ease(p,.32,.86),pop=opts.reduced?1:.79+.30*ease(p,.24,.34)-.09*ease(p,.34,.46);
      c.globalAlpha*=opacity;c.translate(left?-122:123,-83-drift*6);c.scale(pop,pop);signs[key](c)}
    c.restore();
  }
  window.VoxyActing=Object.freeze({pose,costume,accent});
})();
