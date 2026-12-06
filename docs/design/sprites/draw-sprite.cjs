'use strict';
// Pure, seekable cel renderer. No CSS, symbol IDs, timestamps, external assets or
// moving frame rectangles: a caller can concatenate its drawings without collisions.
const tokens = require('../voxy-family.v1.json');
const {palette:P, geometry:{classic:C, fold:F}, roles} = tokens;
const PROFILES = ['classic','fold'];
const ROLES = ['lead','model','rig','skin','anim','param','lookdev','code'];
const STATES = ['idle','look','work','happy','warn'];
const CELL = 128, R = 35; // Fit the longest contact paw without touching a cell edge.
const n = x => String(+x.toFixed(4));
const paint = (fill,stroke,w) => `fill="${fill}"${w ? ` stroke="${stroke}" stroke-width="${n(w)}"` : ''}`;
const path = (d,fill,stroke=P.ink,w=0) => `<path d="${d}" ${paint(fill,stroke,w)}/>`;
const line = (d,w=.035,color=P.ink) => path(d,'none',color,w);
const rect = (x,y,w,h,rad,fill,stroke=P.ink,sw=0) => `<rect x="${n(x)}" y="${n(y)}" width="${n(w)}" height="${n(h)}" rx="${n(rad)}" ${paint(fill,stroke,sw)}/>`;
const ell = (x,y,rx,ry,fill,stroke=P.ink,sw=0) => `<ellipse cx="${n(x)}" cy="${n(y)}" rx="${n(rx)}" ry="${n(ry)}" ${paint(fill,stroke,sw)}/>`;
const circle = (x,y,r,color) => `<circle cx="${n(x)}" cy="${n(y)}" r="${n(r)}" fill="${color}"/>`;
const group = (attrs,inner) => `<g ${attrs}>${inner}</g>`;
const xf = (transform,inner) => group(`transform="${transform}"`,inner);
const mv = (x,y,inner) => xf(`translate(${n(x)} ${n(y)})`,inner);
const scale = (x,y,inner) => xf(`scale(${n(x)} ${n(y)})`,inner);
const mirror = fn => fn(-1)+fn(1);
const part = (name,inner) => group(`data-part="${name}"`,inner);

// An exposure describes a single drawing, not a timer. Body pivot stays put;
// shear tilts the face, the reciprocal squash keeps its area, and paws follow
// independent arcs. Paw corrections are offsets from each profile's own homes.
const pose = (width,lean,gaze,opening,face,left,right) => ({width,lean,gaze,opening,face,left,right});
const acting = {
  idle: [ // Rest, inhale, hover at the top, breathe out. No mandatory blink loop.
    pose(1,     0,[ .08, .06],1,   'soft',    [ .02, .02],[ .01, .02]),
    pose(.975, -2,[ .15,-.12],1.06,'soft',    [-.03,-.07],[ .02,-.04]),
    pose(.960, -3,[ .12,-.16],.82, 'soft',    [-.06,-.13],[ .04,-.08]),
    pose(1.027, 1,[ .02, .17],.76, 'soft',    [ .02, .08],[-.02, .08]),
  ],
  look: [ // Eyes lead a rightward search; one paw hovers, the other frames the chin.
    pose(.987,  3,[-.84,-.32],1.03,'listen',  [ .04,-.24],[-.06,-.11]),
    pose(.973,  0,[ .78,-.88],1.13,'listen',  [ .01,-.14],[-.17,-.62]),
    pose(.955, -7,[ .96,-.76],1.18,'listen',  [-.04,-.05],[-.17,-1.05]),
    pose(.984, -4,[ .85,-.43],.96, 'listen',  [ .03,-.10],[-.13,-.78]),
  ],
  work: [ // Acquire → reach along an arc → compressed contact → spring back.
    pose(1.035,  3,[ .94, .70],.82,'focus',   [ .00, .06],[-.15,-.15]),
    pose(.982,  -5,[ .99, .81],.78,'focus',   [-.04, .09],[ .10,-.28]),
    pose(1.105, -8,[1.00, .89],.72,'focus',   [ .02, .15],[ .21, .33]),
    pose(1.007, -2,[ .88, .63],.90,'focus',   [-.02, .02],[ .02, .00]),
  ],
  happy: [ // Grin and gather, stretch arms on the way up, peak, squash on landing.
    pose(1.108,  2,[ .06,-.14],.68,'grin',    [-.04,-.56],[ .05,-.61]),
    pose(.927,  -4,[ .15,-.65],1.1,'lift',    [ .03,-1.17],[-.02,-1.24]),
    pose(.951,  -6,[ .22,-.68],1.0,'crescent',[ .15,-1.47],[-.13,-1.53]),
    pose(1.137,  3,[ .12,-.11],.85,'crescent',[-.10,-.54],[ .07,-.64]),
  ],
  warn: [ // Interrupt the reach. The eyes catch it before the body recoils.
    pose(1.013,  3,[ .71,-.40],1.13,'uneasy',  [ .09,-.48],[-.07,-.71]),
    pose(.922,   9,[ .99,-.65],1.25,'startle', [ .02,-1.13],[ .15,-1.04]),
    pose(1.077, 10,[ .97,-.44],1.16,'startle', [ .13,-.94],[ .07,-.74]),
    pose(1.026,  5,[ .74,-.29],.91, 'uneasy',  [ .19,-.57],[-.09,-.61]),
  ],
};

function validate(o,strip) {
  if (!o || typeof o!=='object' || Array.isArray(o)) throw new TypeError('Expected sprite options');
  const allowed = strip ? ['profile','role','state','size'] : ['profile','role','state','frame','size'];
  if (Object.keys(o).some(k=>!allowed.includes(k))) throw new TypeError('Unknown sprite option');
  const {profile,role,state,frame=0,size=128} = o;
  for (const [name,val,values] of [['profile',profile,PROFILES],['role',role,ROLES],['state',state,STATES]]) {
    if (!values.includes(val)) throw new RangeError(`Invalid ${name}; expected ${values.join('|')}`);
  }
  if (!Number.isInteger(size) || size<24 || size>256) throw new RangeError('size must be an integer from 24 to 256');
  if (!Number.isInteger(frame) || frame<0 || frame>3) throw new RangeError('frame must be an integer from 0 to 3');
  return {profile,role,state,frame,size};
}

// A tiny light reserve on the dark eyes makes the gaze intelligible at ordinary
// sprite size. The token anchor remains fixed; only gaze, lids and brows act.
function eye(profile,a,side,micro) {
  const classic = profile==='classic', [gx,gy]=a.gaze, m=a.face;
  const [rw,rh] = classic ? C.eyeSizeR.map(x=>x/2) : F.eyeRadiiR;
  const [px,py] = classic ? C.eyeOffsetR : F.eyeOffsetR;
  let open = a.opening;
  if (m==='listen' && side===-1) open*=.83;
  if (m==='focus' && side===-1) open*=.85;
  const x = side*px + gx*(classic ? .046 : .055), y = py + gy*.033;
  const ink = classic ? P.classicPupil : P.ink;
  if (m==='crescent' || m==='grin') {
    const rise = m==='grin' ? rh*.51 : rh*.85;
    return mv(x,y,line(`M${n(-rw*.96)} ${n(rh*.1)} Q0 ${n(-rise*2)} ${n(rw*.98)} ${n(rh*.06)}`,classic ? .056 : .060,ink));
  }
  const height = rh*open;
  let art;
  if (classic) {
    // Clamp pupil travel to the lit socket rather than moving it outside its mask.
    const [pw,ph]=C.pupilSizeR, hp=ph*Math.min(1.11,open), ox=gx*(rw-pw/2-.005), oy=gy*(height-hp/2-.008);
    art=rect(-rw,-height,rw*2,height*2,.048,P.classicEye) + rect(ox-pw/2,oy-hp/2,pw,hp,.028,ink) +
      circle(ox+pw*.1,oy-hp*.2,Math.min(C.catchlightRadiusR,hp*.23),P.catchlight);
  } else {
    const thin=m==='startle'?.033:.016;
    art = ell(0,0,rw+thin,height+thin,P.milk,ink,.018) + ell(gx*thin*.80,gy*thin*.68,rw,height,ink) +
      circle(gx*thin*.8+F.catchlightOffsetR[0],gy*thin*.68+F.catchlightOffsetR[1]*open,F.catchlightRadiusR,P.catchlight);
  }
  if (m==='focus' || m==='uneasy' || m==='startle' || (m==='listen' && side===1)) {
    const base=-height-(classic?.055:.068), width=rw*1.12;
    let near=base,outer=base-.052,mid=base-.018;
    if (m==='uneasy' || m==='startle') {near=base-.063;outer=base+.012;mid=base-.097;}
    if (m==='listen') {near=base+.01;outer=base-.026;mid=base-.077;}
    art+=line(`M${n(-side*width*.73)} ${n(near)} Q${n(side*width*.15)} ${n(mid)} ${n(side*width)} ${n(outer)}`,micro?.048:.038,ink);
  }
  return mv(x,y,art);
}
function face(profile,a,center,micro) {
  const classic=profile==='classic', m=a.face, [gx,gy]=a.gaze;
  const [cx,cy]=center, [hx,hy]=F.cheekOffsetR, [cr,ch]=F.cheekRadiiR;
  const [mx,my]=F.mouthOffsetR, [mw,mh]=F.mouthSizeR;
  const cheeks = !micro ? mirror(s=>ell(s*hx+(classic?gx*.02:0),hy,cr*(classic?.85:1),ch*(m==='grin'?1.22:1),P.cheek)) : '';
  let mouth;
  switch (m) {
    case 'focus': mouth=line('M-.066 .018 Q-.005 -.035 .058 -.013',.038);break;
    case 'startle': case 'uneasy': mouth=ell(0,0,m==='startle'?.082:.059,m==='startle'?.104:.063,P.ink);break;
    case 'listen': mouth=ell(.018,-.005,.047,.036,P.ink);break;
    case 'lift': case 'grin': case 'crescent':
      mouth=path('M-.12 -.039 Q-.014 -.006 .123 -.049 Q.109 .090 .002 .093 Q-.076 .088 -.12 -.039 Z',P.ink)+
        (micro?'':path('M-.044 .058 Q-.010 .031 .062 .041 Q.043 .076 .002 .078 Z',P.cheek));break;
    default: mouth=line(`M${n(-mw/2)} ${n(-mh/2)} Q0 ${n(mh*1.5)} ${n(mw/2)} ${n(-mh/2)}`,.035);
  }
  return part('face',mv(cx,cy,cheeks+mirror(s=>eye(profile,a,s,micro))+
    mv(mx+gx*.031,my+(classic?.045:0)+gy*.014,mouth)));
}

// Local micro-props stay smaller than a head. A crown is possible only through
// the classic Lead branch. A Fold shape never acquires the corresponding hat.
function accessory(role,micro) {
  const r=roles[role], edge=micro?.105:.074, t=(d,w=edge,col=P.ink)=>line(d,w,col);
  const face=d=>path(d,P.milk,P.ink,edge), solid=d=>path(d,r.primary,P.ink,edge);
  if (role==='lead') return part('crown',mv(...C.crownAnchorR,
    path(C.crownPath,P.crown,P.ink,.040)+(micro?'':mv(...C.crownBaseOffsetR,line('M-.18 -.061 H.18',.035,P.crownLight)))));
  const art = {
    wireframe_cube:()=>face('M0 -.49 L.44 -.26 V.24 L0 .49 L-.44 .24 V-.26 Z')+t('M-.44 -.26 L0 -.02 L.44 -.26 M0 -.02 V.49'),
    joint_diamond:()=>face('M-.4 .29 L-.23 -.08 L.4 -.32 L.22 .07 Z')+ell(-.4,.29,.115,.115,r.primary,P.ink,.06)+ell(.4,-.32,.115,.115,P.milk,P.ink,.06),
    weight_brush:()=>face('M-.03 .04 L.32 -.44 Q.39 -.53 .49 -.43 L.46 -.34 L.15 .13 Z')+solid('M.13 .12 Q.2 .36 -.46 .48 Q-.31 .35 -.31 .19 Q-.31 -.01 -.1 -.07 Z'),
    keyframe_halo:()=>solid('M0 -.49 L.47 0 L0 .49 L-.47 0 Z')+face('M0 -.22 L.22 0 L0 .22 L-.22 0 Z'),
    param_dial:()=>ell(0,0,.45,.45,P.milk,P.ink,edge)+t('M-.09 .12 L.26 -.19',.115,r.bevel)+circle(-.09,.12,.075,P.ink),
    rim_light_orb:()=>ell(0,0,.45,.45,P.milk,P.ink,edge)+solid('M-.42 .09 Q-.14 .34 .13 .14 Q.42 -.02 .38 -.23 C.68 .38 -.17 .77 -.42 .09 Z'),
    code_brackets:()=>t('M-.19 -.29 L-.47 0 L-.19 .29 M.19 -.29 L.47 0 L.19 .29',.125),
  };
  return part('accessory',mv(...C.accessoryAnchorR,scale(C.accessoryMaxSizeR,C.accessoryMaxSizeR,art[r.accessory]())));
}
function classicBody(role,a,micro) {
  const r=roles[role], h=C.bodyHalfExtentR, k=C.cornerDefaultR, [bx,by]=C.bevelOffsetR;
  return rect(-h+bx,-h+by,2*h,2*h,k,r.bevel,P.ink,.047)+rect(-h,-h,2*h,2*h,k,r.primary,P.ink,.043)+
    (micro?'':line('M-.71 -.71 Q-.66 -.775 -.57 -.775 H-.29',.029,P.classicEye))+
    face('classic',a,[0,0],micro)+accessory(role,micro);
}
function foldMarks(role,r) {
  // Interior sewing/indication lines only; they never define the character identity.
  const l=(d,w=.024,color=r.bevel)=>line(d,w,color);
  switch(role) {
    case 'lead': return l('M-.62 -.44 Q-.58 -.53 -.49 -.58',.043,P.catchlight);
    case 'model': return l('M-.76 -.75 Q-.51 -.56 -.56 -.27 L-.58 .78 M-.97 -.22 Q-.76 -.17 -.55 -.10');
    case 'rig': return l('M.03 .59 Q.20 .56 .36 .65');
    case 'skin': return l('M-.082 .725 Q-.10 .89 .14 .998 M.005 .72 Q.02 .86 .12 .91');
    case 'anim': return l('M-.78 -.08 L-.62 .08 M-.70 -.16 L-.54 0');
    case 'param': return Array.from({length:8},(_,i)=>{const ang=i*Math.PI/4, dx=Math.cos(ang),dy=Math.sin(ang);return l(`M${n(.83*dx)} ${n(.83*dy)} l${n(.06*dx)} ${n(.06*dy)}`);}).join('');
    case 'lookdev': return l('M-.74 .44 Q-.79 .17 -.61 -.11',.045,P.milk)+l('M-.69 .61 L-.66 .65',.030,P.milk);
    case 'code': return l('M-.57 -.53 L-.59 .75 M-.22 -.76 L-.23 .95 M.46 -.81 L.52 .82');
  }
}
function foldBody(role,a,micro) {
  const lead=role==='lead',r=roles[role],s=F.silhouettes[r.silhouette],w=F.outlineWidthR;
  const [kx,ky]=F.tackCenterR,k=F.tackSideR;
  const back=path(F.tabBack,P.tabBack,P.ink,w*.83), front=path(F.tabFront,P.tab,P.ink,w*.83);
  const tack=xf(`rotate(${F.tackRotationDeg} ${kx} ${ky})`,rect(kx-k/2,ky-k/2,k,k,0,P.tack,P.ink,w*.58));
  return mv(...F.depthOffsetR,path(s.outline,lead?P[tokens.paint.fold.seedDepth]:r.bevel,P.ink,w))+
    // Nest two strokes on the same curve: an ink exterior and the role-colored edge.
    path(s.outline,lead?P.milk:r.shell,P.ink,lead?w:w*2.4)+
    (lead?'':line(s.outline,w*1.1,r.primary))+(micro?'':foldMarks(role,r))+
    (lead?'':ell(...s.faceCenterR,...s.faceRadiiR,P.milk,P.ink,w*.86))+
    face('fold',a,s.faceCenterR,micro)+part('fold-tab',mv(...s.tabAnchorR,back+front+tack));
}

// A paw is one closed ball with a small interior highlight, never a sleeve, fist
// or cluster of fingers. The transit cel stretches that same paw; any extra
// speed crescent, impact marks and readback FX belong to the external FX layer.
function paw(profile,side,offset,contact,travel,micro) {
  const t=profile==='classic'?C:F,r=t.pawRadiusR;
  // Reserve a clear pixel at a 24 px proof size, even on the farthest reach.
  const x=side*t.pawHomeR[0]+offset[0]-(micro&&contact?.11:0), y=t.pawHomeR[1]+offset[1];
  const rx=r*(contact?1.29:travel?1.20:1),ry=r*(contact?.71:travel?.84:1);
  const ball = ell(0,0,rx,ry,P.paw,P.ink,.042)+(micro?'':
    line(`M${n(-rx*.60)} ${n(ry*.36)} Q${n(-rx*.20)} ${n(ry*.78)} ${n(rx*.35)} ${n(ry*.55)}`, .018,P.cheek));
  return mv(x,y,part(side<0?'paw-left':'paw-right',travel?xf('rotate(-17)',ball):ball));
}
function cel({profile,role,state,frame,size},offset) {
  const a=acting[state][frame], micro=size<=32, sy=1/a.width;
  const body=(profile==='classic'?classicBody:foldBody)(role,a,micro);
  // At y=+1 the squash/shear leaves the stance unchanged. The root remains
  // [64,64] in every exposure: body and wrists can act without a sliding sprite.
  const k=Math.tan(a.lean*Math.PI/180), A=a.width, B=sy;
  const anchored=xf(`matrix(${n(A)} 0 ${n(k*B)} ${n(B)} ${n(-k*B)} ${n(1-B)})`,body);
  const paws = paw(profile,-1,a.left,false,false,micro)+paw(profile,1,a.right,state==='work'&&frame===2,state==='work'&&frame===1,micro);
  return group(`data-frame="${frame}" transform="translate(${offset+64} 64) scale(${R})"`,part('body',anchored)+paws);
}
function sheet(o,frames) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${o.size*frames.length}" height="${o.size}" viewBox="0 0 ${CELL*frames.length} ${CELL}" role="img" stroke-linecap="round" stroke-linejoin="round">\n<title>${o.profile} ${o.role} / ${o.state}${frames.length===1?' / '+frames[0]:''}</title>\n${frames.map((frame,i)=>cel({...o,frame},i*CELL)).join('\n')}\n</svg>\n`;
}
function renderSprite(options) {const o=validate(options,false);return sheet(o,[o.frame]);}
function renderStrip(options) {const o=validate(options,true);return sheet(o,[0,1,2,3]);}
module.exports={renderSprite,renderStrip};
