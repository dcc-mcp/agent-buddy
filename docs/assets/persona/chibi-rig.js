/* Agent Buddy High-Detail Studio Artisan & Solid Tactile Hardware Engine (v2.5).
   Studio concept direction ("CG / VFX Modern Studio Techwear & Designer Vinyl Hardware"):
   - ZERO fantasy witch hats, ZERO MOBA/RPG robes or rune circles, ZERO twin-tails/double-buns,
     ZERO animal/whale hoodies.
   - Dual Engine:
     1. ChibiBuddy: 24-layer Q-Artisan Studio Crew (multi-strand hair + inner dye, 14-ray iris,
        acrylic loupe visor, bomber/apron/jumpsuit/vest seams, swinging TD pass, real VFX tools).
     2. SolidTactileVoxy: High-detail CNC/vinyl rounded-cube unit with curved OLED glass visor,
        knurled ear encoders, panel seams, silicone-ring white sphere paws, coiled-cable 65%
        mechanical keyboard, and 6-DoF 3D SpaceMouse. */
(() => {
  'use strict';

  const TAU = Math.PI * 2;
  const INK = '#151C28', SKIN_HI = '#FFF7F1', SKIN_MID = '#FFE8DA', SKIN_LO = '#F2C3B0';
  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
  const lerp = (a, b, t) => a + (b - a) * t;
  const smooth = x => { const t = clamp(x, 0, 1); return t * t * (3 - 2 * t); };

  function hexRgb(h) {
    const s = String(h || '#16B9E6').replace('#', '');
    return [parseInt(s.slice(0, 2), 16) || 0, parseInt(s.slice(2, 4), 16) || 0, parseInt(s.slice(4, 6), 16) || 0];
  }
  function rgba(h, a) {
    const [r, g, b] = hexRgb(h);
    return `rgba(${r},${g},${b},${clamp(a, 0, 1).toFixed(3)})`;
  }
  function mixHex(h1, h2, t) {
    const A = hexRgb(h1), B = hexRgb(h2), u = clamp(t, 0, 1);
    return `rgb(${Math.round(lerp(A[0], B[0], u))},${Math.round(lerp(A[1], B[1], u))},${Math.round(lerp(A[2], B[2], u))})`;
  }
  function stepSpring(s, target, k, d, dt) {
    const a = k * (target - s.x) - d * s.v;
    s.v += a * dt;
    s.x += s.v * dt;
  }

  /* ------------------------------------------------------------------
     Original CG/VFX Studio Artisan Crew (6 Distinct Techwear Personas)
     ------------------------------------------------------------------ */
  const PERSONAS = {
    voxie: {
      id: 'voxie', name: '枢 · Shu (Voxy Director)', role: 'lead',
      title: '总控导播匠人 · Lead Studio Director',
      hue: '#16B9E6', sub: '#1E3A8A',
      hairOuter: '#2B3544', hairInner: '#16B9E6', hairHi: '#9CEEFF',
      eyeTop: '#0B2F52', eyeGlow: '#7CEEFF',
      jacket: '#1F2D46', innerTop: '#F8FAFC', accent: '#FACC15',
      hairStyle: 'wolf_bob', headgear: 'loupe_visor', garment: 'bomber', prop: 'pro_pen',
      motto: '炭银短层次剪配青色内层挑染，翻下亚克力取景目镜与黄铜卡尺发夹统筹全组回读。',
      dccSkill: '安全框取景调度 · 航插键鼠主控 · P0 快门守门人'
    },
    poly: {
      id: 'poly', name: '拓朴 · Topo', role: 'model',
      title: '数字雕塑与建模师 · Sculpt & SubD Artist',
      hue: '#3B82F6', sub: '#1D4ED8',
      hairOuter: '#4A3832', hairInner: '#3B82F6', hairHi: '#BFDBFE',
      eyeTop: '#152C6B', eyeGlow: '#93C5FD',
      jacket: '#EAE3D2', innerTop: '#2B4C8C', accent: '#D97706',
      hairStyle: 'tousled_short', headgear: 'corduroy_cap', garment: 'apron', prop: 'calipers',
      motto: '反戴灯芯绒工装帽、身系重磅帆布雕塑围裙，手持黄铜比例规与数位笔精修四边面拓扑。',
      dccSkill: '点/边/面子组件精修 · 比例规测距 · SubD 折痕权重'
    },
    rigi: {
      id: 'rigi', name: '凯妮 · Kine', role: 'rig',
      title: '机械骨骼绑定师 · Kinematics & Rig TD',
      hue: '#8B5CF6', sub: '#5B21B6',
      hairOuter: '#CBD5E1', hairInner: '#8B5CF6', hairHi: '#F3E8FF',
      eyeTop: '#2E1065', eyeGlow: '#DDD6FE',
      jacket: '#333A48', innerTop: '#6D28D9', accent: '#C084FC',
      hairStyle: 'high_pony', headgear: 'gimbal_ring', garment: 'jumpsuit', prop: 'mannequin_ik',
      motto: '银灰高马尾扣在紫色阳极氧化万向节金属环中，半指防滑手套握持扭力扳手校准关节极向量。',
      dccSkill: '万向节 15° 吸附旋转 · IK/FK 无缝对齐 · 骨骼层级认父级'
    },
    lumi: {
      id: 'lumi', name: '珂洛 · Chroma', role: 'lookdev',
      title: '实拍测光与材质灯光师 · Lookdev & Gaffer',
      hue: '#F97316', sub: '#9A3412',
      hairOuter: '#6D3726', hairInner: '#F97316', hairHi: '#FDE68A',
      eyeTop: '#5C1D0C', eyeGlow: '#FDE047',
      jacket: '#272932', innerTop: '#EA580C', accent: '#FBBF24',
      hairStyle: 'layered_bob', headgear: 'gaffer_shades', garment: 'gaffer_vest', prop: 'light_probe',
      motto: '额架偏振灯光师墨镜、身穿反光滚边多袋马甲，手举影视级铬球/18%灰球测光杆与标准色卡。',
      dccSkill: 'HDRI 铬球/灰球采光 · 标准色卡校色 · 节点网烘焙'
    },
    keya: {
      id: 'keya', name: '帧帧 · Frame', role: 'anim',
      title: '定格与关键帧动画师 · Keyframe Animator',
      hue: '#F43F5E', sub: '#9F1239',
      hairOuter: '#59252A', hairInner: '#F43F5E', hairHi: '#FECDD3',
      eyeTop: '#611026', eyeGlow: '#FDE047',
      jacket: '#F5EFE6', innerTop: '#BE123C', accent: '#F43F5E',
      hairStyle: 'side_part', headgear: 'pegbar_clip', garment: 'cardigan', prop: 'clapperboard',
      motto: '侧分短发别着银色三孔动画定位尺发夹，胸前挂机械秒表，干脆利落打响黑白场记板定帧。',
      dccSkill: '24fps 帧尺追帧 · 场记板打关键帧 · 运动弧线切线精修'
    },
    nody: {
      id: 'nody', name: '派奇 · Patch', role: 'code',
      title: '程序化节点与管线导演 · Pipeline & Synth TD',
      hue: '#10B981', sub: '#EC4899',
      hairOuter: '#134E4A', hairInner: '#10B981', hairHi: '#FBCFE8',
      eyeTop: '#064E3B', eyeGlow: '#F9A8D4',
      jacket: '#1F3A3D', innerTop: '#0F172A', accent: '#EC4899',
      hairStyle: 'tech_crop', headgear: 'headphones', garment: 'mod_vest', prop: 'patch_cables',
      motto: '颈挂监听级封闭耳机、战术挂扣垂下双色编织模块跳线，单手敲击分体宏键盘编译几何节点。',
      dccSkill: '模块跳线连端口 · 分体宏键盘脚本 · 批量资产校验'
    }
  };

  /* ------------------------------------------------------------------
     1. ChibiBuddy — 24-Layer Studio Artisan Rig (High Detail, Zero Cliché)
     ------------------------------------------------------------------ */
  class ChibiBuddy {
    constructor(personaId = 'voxie', opts = {}) {
      this.setPersona(personaId);
      this.x = opts.x || 0;
      this.y = opts.y || 0;
      this.R = opts.R || 68;
      this.action = 'idle';
      this.guard = 'normal';
      this.xray = false;
      this.alpha = 1;
      this.t = 0;
      this.blinkT = 2.6;
      this.blink = 0;

      this.pointer = { x: 0, y: 0, active: false };
      this.patTimer = 0;
      this.pokeTimer = 0;
      this.cheekDent = { x: 0, v: 0 };

      // 2nd-order physics channels
      this.yaw = { x: 0, v: 0 };
      this.pitch = { x: 0, v: 0 };
      this.headTilt = { x: 0, v: 0 };
      this.hop = { x: 0, v: 0 };
      this.squash = { x: 1, v: 0 };
      this.hairSway = { x: 0, v: 0 };
      this.ponySway = { x: 0, v: 0 };
      this.bangSway = { x: 0, v: 0 };
      this.lanyard = { x: 0, v: 0 }; // Swinging studio ID pass!
      this.visorDown = { x: 0, v: 0 }; // Flip-down loupe visor / shades!

      this.particles = [];
      this.spawnCooldown = 0;
      this.debugJoints = [];
    }

    setPersona(id) {
      this.P = PERSONAS[id] || PERSONAS.voxie;
      this.personaId = this.P.id;
    }

    pat() {
      this.patTimer = 2.2;
      this.pokeTimer = 0;
      this.squash.v -= 2.2;
      for (let i = 0; i < 5; i++) this.emitParticle('spark');
    }

    poke() {
      this.pokeTimer = 1.7;
      this.patTimer = 0;
      this.cheekDent.v += 5.2;
      this.headTilt.v += (Math.random() > 0.5 ? 1 : -1) * 3.8;
      for (let i = 0; i < 4; i++) this.emitParticle('node');
    }

    emitParticle(kind = 'spark') {
      if (this.particles.length > 32) return;
      const a = -Math.PI * 0.18 - Math.random() * Math.PI * 0.64;
      const sp = (0.45 + Math.random() * 0.85) * this.R;
      this.particles.push({
        kind,
        x: (Math.random() - 0.5) * this.R * 1.35,
        y: -this.R * (1.1 + Math.random() * 1.0),
        vx: Math.cos(a) * sp * 0.58,
        vy: Math.sin(a) * sp * 0.68 - this.R * 0.2,
        rot: Math.random() * TAU,
        vrot: (Math.random() - 0.5) * 3.5,
        age: 0,
        life: 0.9 + Math.random() * 0.65,
        size: (0.08 + Math.random() * 0.08) * this.R,
        col: Math.random() > 0.4 ? this.P.hue : this.P.accent
      });
    }

    update(dt, reduced = false) {
      dt = clamp(dt, 0, 0.05);
      this.t = reduced ? 1.25 : this.t + dt;
      if (this.patTimer > 0) this.patTimer = Math.max(0, this.patTimer - dt);
      if (this.pokeTimer > 0) this.pokeTimer = Math.max(0, this.pokeTimer - dt);

      const act = this.guard === 'yield' ? 'yield' : this.action;
      const t = this.t;

      let tYaw = 0, tPitch = 0, tTilt = Math.sin(t * 1.8) * 0.038, tHop = Math.sin(t * 2.2) * 0.028, tSq = 1;
      const wantVisor = ['holo', 'cast', 'desk'].includes(act) && this.guard === 'normal' ? 1 : 0;

      if (this.pointer.active && this.guard === 'normal') {
        tYaw = clamp(this.pointer.x, -1, 1) * 0.82;
        tPitch = clamp(this.pointer.y, -1, 1) * 0.62;
        tTilt += tYaw * 0.09;
      }

      if (act === 'holo') {
        tHop = -0.06 + Math.sin(t * 2.8) * 0.04;
        if (!this.pointer.active) { tYaw = Math.sin(t * 1.3) * 0.32; tPitch = -0.12; }
      } else if (act === 'desk') {
        const beat = Math.sin(t * 13);
        tPitch = 0.48;
        tYaw = Math.sin(t * 4.8) * 0.44;
        tTilt = beat * 0.045;
        tHop = Math.abs(beat) * 0.028;
        tSq = 1 + Math.abs(beat) * 0.022;
      } else if (act === 'cast') {
        tYaw = 0.56;
        tPitch = 0.10;
        tTilt = 0.08 + Math.sin(t * 2.8) * 0.035;
      } else if (act === 'eureka') {
        const cyc = (t * 0.85) % 1;
        const jump = cyc < 0.35 ? Math.sin((cyc / 0.35) * Math.PI) : 0;
        tHop = -jump * 0.24;
        tSq = 1 - jump * 0.07;
        tPitch = -0.18;
      } else if (act === 'tea') {
        tTilt = -0.07 + Math.sin(t * 1.5) * 0.04;
        tPitch = 0.12;
      } else if (act === 'sleep') {
        tPitch = 0.40 + Math.sin(t * 1.1) * 0.07;
        tTilt = -0.12;
        tSq = 1.03;
      } else if (act === 'victory') {
        const b = Math.abs(Math.sin(t * 5.0));
        tHop = -b * 0.25;
        tSq = 1 - b * 0.06 + (1 - b) * 0.04;
        tTilt = Math.sin(t * 2.5) * 0.11;
      } else if (act === 'yield') {
        tPitch = 0.20;
        tTilt = -0.10;
        tSq = 1.04;
      }

      if (this.patTimer > 0) {
        tTilt = Math.sin(t * 7.0) * 0.11;
        tSq = 1.05;
      }

      if (reduced) {
        for (const [s, v] of [[this.yaw, tYaw], [this.pitch, tPitch], [this.headTilt, tTilt], [this.hop, tHop], [this.squash, tSq], [this.visorDown, wantVisor]]) {
          s.x = v; s.v = 0;
        }
        this.hairSway.x = -tTilt * 0.6; this.ponySway.x = -tTilt * 0.9;
        this.bangSway.x = tYaw * 0.12; this.lanyard.x = -tYaw * 0.2;
        this.particles.length = 0;
        this.blink = 0;
        return;
      }

      stepSpring(this.yaw, tYaw, 155, 16, dt);
      stepSpring(this.pitch, tPitch, 155, 16, dt);
      stepSpring(this.headTilt, tTilt, 125, 13, dt);
      stepSpring(this.hop, tHop, 195, 15, dt);
      stepSpring(this.squash, tSq, 210, 16, dt);
      stepSpring(this.cheekDent, 0, 185, 13, dt);
      stepSpring(this.visorDown, wantVisor, 180, 16, dt);

      const breeze = Math.sin(t * 2.1) * 0.07 + Math.sin(t * 3.9) * 0.025;
      const inertia = -this.yaw.v * 0.04 - this.headTilt.x * 0.75;
      const hopLag = clamp(-this.hop.v * 0.14, -0.30, 0.38);
      stepSpring(this.hairSway, inertia + breeze, 92, 8.2, dt);
      stepSpring(this.ponySway, inertia * 1.3 + hopLag + breeze * 1.2, 78, 6.8, dt);
      stepSpring(this.bangSway, -this.yaw.v * 0.022 + breeze * 0.4, 135, 10.5, dt);
      stepSpring(this.lanyard, -this.yaw.v * 0.05 - this.headTilt.x * 0.5 + breeze * 0.8, 72, 6.2, dt);

      this.blinkT -= dt;
      if (this.blinkT <= 0) {
        this.blink = 0.13;
        this.blinkT = 3.5 + Math.random() * 2.0;
      }
      if (this.blink > 0) this.blink = Math.max(0, this.blink - dt);

      this.spawnCooldown -= dt;
      if (this.guard === 'normal' && this.spawnCooldown <= 0) {
        if (['holo', 'cast', 'eureka', 'victory'].includes(act)) {
          this.emitParticle(act === 'holo' ? 'node' : 'spark');
          this.spawnCooldown = act === 'victory' ? 0.14 : 0.28;
        } else if (act === 'sleep') {
          this.emitParticle('z');
          this.spawnCooldown = 0.9;
        }
      }
      for (const p of this.particles) {
        p.age += dt; p.x += p.vx * dt; p.y += p.vy * dt; p.rot += p.vrot * dt;
      }
      this.particles = this.particles.filter(p => p.age < p.life);
    }

    draw(c, extra = {}) {
      this.debugJoints = [];
      if (this.guard === 'capture') return { rendered: false, priority: 'P0_CAPTURE_0PX', layers: 0 };

      const R = this.R, P = this.P, t = this.t;
      const act = this.guard === 'yield' ? 'yield' : this.action;
      const alpha = (this.guard === 'yield' ? 0.52 : 1) * this.alpha;
      const sqX = this.squash.x, sqY = 2 - sqX;
      const bodyLift = this.hop.x * R;

      c.save();
      c.translate(this.x, this.y);
      c.globalAlpha *= alpha;
      c.lineCap = 'round';
      c.lineJoin = 'round';

      // Layer 0: Contact AO + Studio Perspective Grid / Timecode Telemetry Ring
      const shScale = clamp(1 + this.hop.x * 0.5, 0.7, 1.15);
      c.fillStyle = 'rgba(15, 23, 42, 0.18)';
      c.beginPath(); c.ellipse(0, 2, R * 0.96 * shScale, R * 0.17 * shScale, 0, 0, TAU); c.fill();

      if (['holo', 'cast', 'victory'].includes(act) && this.guard === 'normal') {
        this.drawStudioGroundTelemetry(c, R, P, t);
      }

      c.save();
      c.translate(0, bodyLift);
      c.scale(sqX, sqY);

      const torsoTopY = -R * 1.06;
      const headX = this.yaw.x * R * 0.08;
      const headY = -R * 1.72 + this.pitch.x * R * 0.06;

      // Layer 1–3: Layered Back Hair + Undercut Inner-Dye + High Pony / Gimbal Ring
      c.save();
      c.translate(headX, headY);
      c.rotate(this.headTilt.x);
      this.drawDetailedBackHair(c, R, P, t);
      c.restore();

      // Layer 4–10: Detailed Studio Techwear Outfit, Sneakers, Zippers & Swinging TD Lanyard
      this.drawDetailedTechwearBody(c, R, P, torsoTopY, act, t);

      // Layer 11–19: Detailed Chibi Head, 14-Ray Iris Eyes, Multi-Lock Bangs & Studio Headgear
      c.save();
      c.translate(headX, headY);
      c.rotate(this.headTilt.x);
      this.drawDetailedHeadAndEyes(c, R, P, act, t);
      this.drawMultiStrandFrontHairAndGear(c, R, P, act, t);
      c.restore();

      // Layer 20–23: Ribbed Cuffs, Articulated Chibi Hands & Multi-Part VFX/CG Hardware Props
      this.drawDetailedArmsAndStudioTools(c, R, P, torsoTopY, act, t, extra.targetWorld);

      c.restore(); // end squash/hop

      // Layer 24: Studio Viewport Safe-Frame HUD & Telemetry Callouts (NO RPG rune circles!)
      if (act === 'holo' && this.guard === 'normal') {
        this.drawViewfinderHUD(c, R, P, t);
      }
      this.drawParticles(c);

      if (this.xray) {
        this.drawXRayOverlay(c, R, headX, headY + bodyLift);
      }

      c.restore();
      return {
        rendered: true,
        priority: this.guard === 'yield' ? 'P1_HUMAN_YIELD' : 'P2_STUDIO_RIG_24L',
        layers: 24
      };
    }

    drawStudioGroundTelemetry(c, R, P, t) {
      // Industrial 3D Viewport Turntable Calibration Grid + Degree Ticks (NOT fantasy magic!)
      c.save();
      c.scale(1, 0.28);
      c.strokeStyle = rgba(P.hue, 0.52);
      c.lineWidth = 2;
      c.beginPath(); c.arc(0, 0, R * 1.52, 0, TAU); c.stroke();
      // 24 degree/frame calibration ticks
      for (let i = 0; i < 24; i++) {
        const a = (i / 24) * TAU + t * 0.45;
        const r0 = i % 6 === 0 ? R * 1.34 : R * 1.43;
        c.strokeStyle = i % 6 === 0 ? P.accent : rgba(P.hue, 0.45);
        c.beginPath();
        c.moveTo(Math.cos(a) * r0, Math.sin(a) * r0);
        c.lineTo(Math.cos(a) * R * 1.52, Math.sin(a) * R * 1.52);
        c.stroke();
      }
      // X / Z Orthogonal Origin Crosshair
      c.strokeStyle = 'rgba(239,68,68,0.55)';
      c.beginPath(); c.moveTo(-R * 1.25, 0); c.lineTo(R * 1.25, 0); c.stroke();
      c.strokeStyle = 'rgba(59,130,246,0.55)';
      c.beginPath(); c.moveTo(0, -R * 1.25); c.lineTo(0, R * 1.25); c.stroke();
      c.restore();
    }

    drawDetailedBackHair(c, R, P, t) {
      const lw = Math.max(1.6, R * 0.032);
      const sw = this.hairSway.x * R * 0.35;

      // Rigi's High Mechanical Ponytail + Anodized Gimbal Ring!
      if (P.hairStyle === 'high_pony') {
        const pang = this.ponySway.x * 0.85 + 0.28;
        const px = R * 0.52, py = -R * 0.72;
        this.debugJoints.push(['Gimbal Ponytail', px + R * 0.55, py + R * 0.42, true]);
        c.save();
        c.translate(px, py);
        c.rotate(pang);
        // Layered ponytail strands (inner violet under-dye + outer silver-ash locks)
        c.fillStyle = P.hairInner; c.strokeStyle = INK; c.lineWidth = lw;
        c.beginPath();
        c.moveTo(0, 0);
        c.bezierCurveTo(R * 0.72, -R * 0.16, R * 1.05, R * 0.52, R * 0.62, R * 1.22);
        c.lineTo(R * 0.32, R * 0.98);
        c.bezierCurveTo(R * 0.24, R * 0.55, R * 0.08, R * 0.22, 0, 0);
        c.closePath(); c.fill(); c.stroke();

        c.fillStyle = P.hairOuter;
        c.beginPath();
        c.moveTo(-R * 0.05, -R * 0.04);
        c.bezierCurveTo(R * 0.64, -R * 0.28, R * 0.92, R * 0.32, R * 0.76, R * 0.98);
        c.lineTo(R * 0.48, R * 0.80);
        c.lineTo(R * 0.38, R * 1.02);
        c.bezierCurveTo(R * 0.20, R * 0.58, R * 0.05, R * 0.24, -R * 0.05, -R * 0.04);
        c.closePath(); c.fill(); c.stroke();

        // Machined Violet Anodized Gimbal Bearing Hair-Ring!
        c.fillStyle = P.hue; c.strokeStyle = INK; c.lineWidth = lw * 0.95;
        c.beginPath(); c.ellipse(0, 0, R * 0.18, R * 0.11, -0.5, 0, TAU); c.fill(); c.stroke();
        c.fillStyle = '#FDE047';
        c.beginPath(); c.arc(R * 0.06, -R * 0.04, R * 0.032, 0, TAU); c.fill();
        c.restore();
      }

      // Outer back-hair silhouette with feathered wolf-cut / bob tips (NO twin-tails!)
      c.fillStyle = P.hairOuter;
      c.strokeStyle = INK;
      c.lineWidth = lw;
      c.beginPath();
      c.moveTo(-R * 0.96, -R * 0.34);
      c.bezierCurveTo(-R * 1.18, R * 0.18, -R * 1.16 + sw, R * 0.68, -R * 0.88 + sw, R * 0.88);
      c.lineTo(-R * 0.72 + sw, R * 0.70);
      c.lineTo(-R * 0.62 + sw, R * 0.92);
      c.lineTo(R * 0.62 + sw, R * 0.92);
      c.lineTo(R * 0.74 + sw, R * 0.70);
      c.lineTo(R * 0.92 + sw, R * 0.88);
      c.bezierCurveTo(R * 1.18 + sw, R * 0.68, R * 1.18, R * 0.18, R * 0.96, -R * 0.34);
      c.closePath();
      c.fill(); c.stroke();

      // Inner Undercut Accent-Dye Layer peeking at nape/sides (Signature modern techwear hair!)
      c.fillStyle = P.hairInner;
      c.beginPath();
      c.moveTo(-R * 0.82 + sw, R * 0.42);
      c.lineTo(-R * 0.86 + sw, R * 0.84);
      c.lineTo(-R * 0.54 + sw, R * 0.72);
      c.moveTo(R * 0.82 + sw, R * 0.42);
      c.lineTo(R * 0.88 + sw, R * 0.84);
      c.lineTo(R * 0.54 + sw, R * 0.72);
      c.fill();
    }

    drawDetailedTechwearBody(c, R, P, topY, act, t) {
      const lw = Math.max(1.6, R * 0.032);
      const sw = this.lanyard.x * R * 0.32;

      // 1. Detailed Studio Sneakers (Upper + Tongue + Contrast Air-Sole + Sole Tread!)
      for (const s of [-1, 1]) {
        const lx = s * R * 0.25;
        const lift = act === 'victory' ? -Math.abs(Math.sin(t * 5.0 + s)) * R * 0.10 : 0;
        // Leg / ribbed sock
        c.fillStyle = SKIN_MID; c.strokeStyle = INK; c.lineWidth = lw * 0.9;
        c.beginPath(); c.roundRect(lx - R * 0.10, -R * 0.40 + lift, R * 0.20, R * 0.24, R * 0.06); c.fill(); c.stroke();
        c.fillStyle = '#334155';
        c.fillRect(lx - R * 0.10, -R * 0.26 + lift, R * 0.20, R * 0.08);
        // Chunky Tech Sneaker
        c.fillStyle = '#F8FAFC';
        c.beginPath(); c.roundRect(lx - R * 0.14, -R * 0.20 + lift, R * 0.28, R * 0.18, [R * 0.07, R * 0.07, R * 0.04, R * 0.04]); c.fill(); c.stroke();
        // Hue mudguard & cyan/role air-sole!
        c.fillStyle = P.jacket;
        c.fillRect(lx - R * 0.12, -R * 0.13 + lift, R * 0.24, R * 0.05);
        c.fillStyle = P.hue;
        c.beginPath(); c.roundRect(lx - R * 0.15, -R * 0.06 + lift, R * 0.30, R * 0.06, R * 0.025); c.fill(); c.stroke();
      }

      // 2. Tailored Utility Shorts / Pleated Work Skirt + Metal D-Ring
      c.fillStyle = '#1E2430'; c.strokeStyle = INK; c.lineWidth = lw;
      c.beginPath();
      c.moveTo(-R * 0.46, -R * 0.56);
      c.lineTo(-R * 0.52 + sw * 0.2, -R * 0.32);
      c.lineTo(-R * 0.04, -R * 0.32);
      c.lineTo(0, -R * 0.40);
      c.lineTo(R * 0.04, -R * 0.32);
      c.lineTo(R * 0.52 + sw * 0.2, -R * 0.32);
      c.lineTo(R * 0.46, -R * 0.56);
      c.closePath(); c.fill(); c.stroke();
      // Utility belt + brass D-ring
      c.fillStyle = P.hue;
      c.fillRect(-R * 0.45, -R * 0.54, R * 0.90, R * 0.055);
      c.strokeStyle = '#FACC15'; c.lineWidth = 1.6;
      c.strokeRect(R * 0.24, -R * 0.52, R * 0.08, R * 0.10);

      // 3. Inner Ribbed Mock-Neck Top
      c.fillStyle = P.innerTop; c.strokeStyle = INK; c.lineWidth = lw;
      c.beginPath();
      c.roundRect(-R * 0.30, topY - R * 0.02, R * 0.60, R * 0.56, R * 0.08);
      c.fill(); c.stroke();

      // 4. Outer Techwear Bomber / Sculptor Apron / Gaffer Vest / Cardigan
      c.fillStyle = P.jacket; c.strokeStyle = INK; c.lineWidth = lw;
      if (P.garment === 'apron') {
        // Heavy Canvas Sculptor Bib-Apron over work shirt + chest pocket with spare nibs!
        c.beginPath();
        c.roundRect(-R * 0.42, topY + R * 0.06, R * 0.84, R * 0.66, R * 0.06);
        c.fill(); c.stroke();
        // Stitched chest pocket + brass grommets
        c.strokeStyle = '#94A3B8'; c.lineWidth = 1.2; c.setLineDash([3, 2]);
        c.strokeRect(-R * 0.22, topY + R * 0.20, R * 0.44, R * 0.24);
        c.setLineDash([]);
        c.fillStyle = '#F59E0B';
        c.beginPath(); c.arc(-R * 0.30, topY + R * 0.12, 3, 0, TAU); c.arc(R * 0.30, topY + R * 0.12, 3, 0, TAU); c.fill();
      } else {
        // Left & Right Open Jacket Panels + Collar Lapels + Zipper Track!
        for (const s of [-1, 1]) {
          c.fillStyle = P.jacket; c.strokeStyle = INK; c.lineWidth = lw;
          c.beginPath();
          c.moveTo(s * R * 0.12, topY + R * 0.02);
          c.lineTo(s * R * 0.44, topY + R * 0.06);
          c.bezierCurveTo(s * R * 0.62, topY + R * 0.24, s * R * 0.60 + sw * 0.25, -R * 0.44, s * R * 0.48 + sw * 0.25, -R * 0.44);
          c.lineTo(s * R * 0.14 + sw * 0.1, -R * 0.44);
          c.closePath();
          c.fill(); c.stroke();
          // Collar lapel fold
          c.fillStyle = mixHex(P.jacket, P.hue, 0.28);
          c.beginPath();
          c.moveTo(s * R * 0.12, topY + R * 0.02);
          c.lineTo(s * R * 0.30, topY + R * 0.14);
          c.lineTo(s * R * 0.15, topY + R * 0.32);
          c.closePath();
          c.fill(); c.stroke();
        }
        // Reflective piping on Gaffer Vest or Braided Patch Loops on Mod Vest!
        if (P.garment === 'gaffer_vest') {
          c.strokeStyle = P.hue; c.lineWidth = 2.4;
          c.beginPath();
          c.moveTo(-R * 0.46, -R * 0.52); c.lineTo(-R * 0.16, -R * 0.52);
          c.moveTo(R * 0.16, -R * 0.52); c.lineTo(R * 0.46, -R * 0.52);
          c.stroke();
        } else if (P.garment === 'mod_vest') {
          // Braided emerald & magenta synth patch cables looped on vest!
          c.strokeStyle = P.accent; c.lineWidth = 2.4;
          c.beginPath(); c.moveTo(R * 0.24, topY + R * 0.28); c.quadraticCurveTo(R * 0.58 + sw, -R * 0.25, R * 0.34, -R * 0.48); c.stroke();
          c.strokeStyle = P.hue;
          c.beginPath(); c.moveTo(-R * 0.24, topY + R * 0.28); c.quadraticCurveTo(-R * 0.56 + sw, -R * 0.22, -R * 0.32, -R * 0.48); c.stroke();
        }
      }

      // 5. Swinging Studio Lanyard + Glowing OLED TD Pass / Mechanical Stopwatch!
      const lx = sw * 0.85, ly = topY + R * 0.40;
      this.debugJoints.push(['TD Pass Pendulum', lx, ly, false]);
      c.strokeStyle = P.hue; c.lineWidth = 1.8;
      c.beginPath();
      c.moveTo(-R * 0.14, topY + R * 0.03); c.lineTo(lx, ly - R * 0.08);
      c.moveTo(R * 0.14, topY + R * 0.03); c.lineTo(lx, ly - R * 0.08);
      c.stroke();
      if (P.id === 'keya') {
        // Chrome Mechanical Animator's Stopwatch!
        c.fillStyle = '#F8FAFC'; c.strokeStyle = INK; c.lineWidth = 1.5;
        c.beginPath(); c.arc(lx, ly + R * 0.04, R * 0.11, 0, TAU); c.fill(); c.stroke();
        c.strokeStyle = P.hue;
        c.beginPath(); c.moveTo(lx, ly + R * 0.04); c.lineTo(lx + Math.cos(t * 6) * R * 0.08, ly + R * 0.04 + Math.sin(t * 6) * R * 0.08); c.stroke();
      } else {
        // Translucent OLED Studio Pass Card ("TD 24F")
        c.save();
        c.translate(lx, ly + R * 0.05);
        c.rotate(this.lanyard.x * 0.5);
        c.fillStyle = '#0F172A'; c.strokeStyle = P.hue; c.lineWidth = 1.5;
        c.beginPath(); c.roundRect(-R * 0.13, -R * 0.10, R * 0.26, R * 0.20, 3); c.fill(); c.stroke();
        c.fillStyle = P.hue;
        c.fillRect(-R * 0.09, -R * 0.05, R * 0.18, R * 0.035);
        c.fillStyle = '#E2E8F0';
        c.fillRect(-R * 0.09, R * 0.02, R * 0.12, R * 0.025);
        c.restore();
      }
    }

    drawDetailedHeadAndEyes(c, R, P, act, t) {
      const lw = Math.max(1.6, R * 0.032);
      const fx = this.yaw.x * R * 0.15, fy = this.pitch.x * R * 0.10;
      const dent = clamp(this.cheekDent.x, 0, 1) * R * 0.11;

      // Neck + Collarbone shadow
      c.fillStyle = SKIN_LO; c.strokeStyle = INK; c.lineWidth = lw * 0.85;
      c.beginPath(); c.roundRect(-R * 0.14, R * 0.58, R * 0.28, R * 0.20, R * 0.05); c.fill(); c.stroke();

      // Detailed Ears + Inner Helix + Role Stud/Earring
      for (const s of [-1, 1]) {
        const ex = s * R * 0.95 - fx * 0.20, ey = R * 0.12;
        c.fillStyle = SKIN_MID; c.strokeStyle = INK; c.lineWidth = lw * 0.9;
        c.beginPath(); c.ellipse(ex, ey, R * 0.13, R * 0.19, s * 0.15, 0, TAU); c.fill(); c.stroke();
        c.strokeStyle = SKIN_LO; c.lineWidth = 1.2;
        c.beginPath(); c.arc(ex - s * R * 0.02, ey, R * 0.06, -0.8, 1.2); c.stroke();
        if (P.id === 'rigi' || P.id === 'voxie') {
          c.fillStyle = P.accent; c.strokeStyle = INK; c.lineWidth = 1.1;
          c.beginPath(); c.arc(ex + s * R * 0.03, ey + R * 0.15, R * 0.038, 0, TAU); c.fill(); c.stroke();
        }
      }

      // Sculpted Chibi Head with Soft Chin Rim Light & Shadow
      const sg = c.createLinearGradient(0, -R * 0.94, 0, R * 0.90);
      sg.addColorStop(0, SKIN_HI);
      sg.addColorStop(0.74, SKIN_MID);
      sg.addColorStop(1, SKIN_LO);
      c.fillStyle = sg; c.strokeStyle = INK; c.lineWidth = lw;
      c.beginPath();
      c.moveTo(0, -R * 0.92);
      c.bezierCurveTo(R * 0.80, -R * 0.92, R * 1.02, -R * 0.32, R * 1.01 - dent, R * 0.20);
      c.bezierCurveTo(R * 0.99 - dent, R * 0.64, R * 0.52, R * 0.88, 0, R * 0.90);
      c.bezierCurveTo(-R * 0.52, R * 0.88, -R * 0.99, R * 0.64, -R * 1.01, R * 0.20);
      c.bezierCurveTo(-R * 1.02, -R * 0.32, -R * 0.80, -R * 0.92, 0, -R * 0.92);
      c.closePath();
      c.fill(); c.stroke();

      // Warm Airbrushed Blush + Fine Hatching
      const blushAmt = (this.patTimer > 0 || this.pokeTimer > 0 || ['victory', 'eureka', 'tea'].includes(act)) ? 0.56 : 0.30;
      for (const s of [-1, 1]) {
        const bx = fx + s * R * 0.53, by = fy + R * 0.34;
        const bg = c.createRadialGradient(bx, by, 1, bx, by, R * 0.23);
        bg.addColorStop(0, `rgba(255, 114, 120, ${blushAmt})`);
        bg.addColorStop(1, 'rgba(255, 114, 120, 0)');
        c.fillStyle = bg;
        c.beginPath(); c.ellipse(bx, by, R * 0.23, R * 0.13, 0, 0, TAU); c.fill();
      }

      // 14-Ray High-Detail Studio Anime Eyes
      const closed = act === 'sleep' || act === 'yield' || this.blink > 0;
      const happyArc = this.patTimer > 0 || act === 'victory' || act === 'tea';
      const squeeze = this.pokeTimer > 0;
      const reticle = ['holo', 'cast', 'eureka'].includes(act);

      for (const s of [-1, 1]) {
        const scYaw = 1 - s * this.yaw.x * 0.08;
        this.drawHighDetailEye(c, fx + s * R * 0.38, fy + R * 0.07, R * 0.245 * scYaw, R * 0.275, s, P, {
          closed, happyArc, squeeze, reticle,
          gazeX: this.yaw.x * 0.34, gazeY: this.pitch.x * 0.30
        });
      }

      // Nose bridge shadow + crisp specular highlight dot!
      c.fillStyle = '#DCA293';
      c.beginPath(); c.moveTo(fx, fy + R * 0.22); c.lineTo(fx - R * 0.025, fy + R * 0.29); c.lineTo(fx + R * 0.02, fy + R * 0.29); c.fill();
      c.fillStyle = '#FFFFFF';
      c.beginPath(); c.arc(fx + R * 0.02, fy + R * 0.24, Math.max(1, R * 0.018), 0, TAU); c.fill();

      // Refined Lip & Mouth Expression
      const mx = fx, my = fy + R * 0.47;
      c.strokeStyle = INK; c.lineWidth = Math.max(1.4, R * 0.028);
      if (squeeze) {
        c.beginPath();
        c.moveTo(mx - R * 0.10, my); c.quadraticCurveTo(mx - R * 0.04, my - R * 0.04, mx, my);
        c.quadraticCurveTo(mx + R * 0.04, my + R * 0.04, mx + R * 0.10, my - R * 0.01);
        c.stroke();
      } else if (['victory', 'eureka'].includes(act)) {
        c.fillStyle = '#9F2B48';
        c.beginPath();
        c.moveTo(mx - R * 0.12, my - R * 0.03);
        c.quadraticCurveTo(mx, my - R * 0.01, mx + R * 0.12, my - R * 0.03);
        c.bezierCurveTo(mx + R * 0.10, my + R * 0.14, mx - R * 0.10, my + R * 0.14, mx - R * 0.12, my - R * 0.03);
        c.closePath(); c.fill(); c.stroke();
        c.fillStyle = '#FF94A6';
        c.beginPath(); c.ellipse(mx, my + R * 0.06, R * 0.07, R * 0.04, 0, 0, TAU); c.fill();
      } else {
        // Confident subtle studio smile + soft lower-lip gloss
        c.fillStyle = 'rgba(255, 160, 168, 0.45)';
        c.beginPath(); c.ellipse(mx, my + R * 0.025, R * 0.065, R * 0.022, 0, 0, TAU); c.fill();
        c.beginPath();
        c.moveTo(mx - R * 0.105, my - R * 0.01);
        c.quadraticCurveTo(mx, my + R * 0.055, mx + R * 0.11, my - R * 0.02);
        c.stroke();
      }
    }

    drawHighDetailEye(c, x, y, rx, ry, side, P, o) {
      c.save();
      c.translate(x, y);
      const lw = Math.max(1.4, ry * 0.12);

      if (o.squeeze) {
        c.strokeStyle = INK; c.lineWidth = lw * 1.3;
        c.beginPath();
        c.moveTo(side * rx * 0.75, -ry * 0.48); c.lineTo(-side * rx * 0.55, 0); c.lineTo(side * rx * 0.75, ry * 0.48);
        c.stroke();
        c.restore();
        return;
      }
      if (o.happyArc || o.closed) {
        const up = o.happyArc ? -1 : 1;
        c.strokeStyle = INK; c.lineWidth = lw * 1.35;
        c.beginPath(); c.moveTo(-rx * 0.88, up * ry * 0.10); c.quadraticCurveTo(0, up * -ry * 0.60, rx * 0.88, up * ry * 0.12); c.stroke();
        // 2 delicate outer lash spikes
        c.lineWidth = lw * 0.95;
        c.beginPath();
        c.moveTo(side * rx * 0.76, up * ry * 0.08); c.lineTo(side * rx * 1.06, up * ry * 0.02 - ry * 0.16);
        c.moveTo(side * rx * 0.56, 0); c.lineTo(side * rx * 0.82, -ry * 0.22);
        c.stroke();
        c.restore();
        return;
      }

      // Open Multi-Layered Iris with 14 Radial Fiber Lines
      c.save();
      c.beginPath();
      c.roundRect(-rx, -ry, rx * 2, ry * 2, rx * 0.72);
      c.clip();

      c.fillStyle = '#FFFFFF';
      c.fillRect(-rx, -ry, rx * 2, ry * 2);
      c.fillStyle = '#D5DFEE';
      c.fillRect(-rx, -ry, rx * 2, ry * 0.38);

      const ix = o.gazeX * rx * 0.54, iy = o.gazeY * ry * 0.46 + ry * 0.05;
      const irx = rx * 0.78, iry = ry * 0.84;
      const ig = c.createLinearGradient(ix, iy - iry, ix, iy + iry);
      ig.addColorStop(0, P.eyeTop);
      ig.addColorStop(0.50, P.hue);
      ig.addColorStop(1, P.eyeGlow);
      c.fillStyle = ig;
      c.beginPath(); c.ellipse(ix, iy, irx, iry, 0, 0, TAU); c.fill();

      // 14 Radial Iris Fiber Strokes!
      if (ry >= 10) {
        c.strokeStyle = rgba(P.eyeTop, 0.42);
        c.lineWidth = Math.max(0.8, rx * 0.045);
        for (let i = 0; i < 14; i++) {
          const a = (i / 14) * TAU;
          c.beginPath();
          c.moveTo(ix + Math.cos(a) * irx * 0.42, iy + Math.sin(a) * iry * 0.42);
          c.lineTo(ix + Math.cos(a) * irx * 0.90, iy + Math.sin(a) * iry * 0.90);
          c.stroke();
        }
      }

      // Luminous lower crescent + dark pupil + optional precision HUD reticle ring
      c.fillStyle = P.eyeGlow;
      c.beginPath(); c.ellipse(ix, iy + iry * 0.48, irx * 0.62, iry * 0.28, 0, 0, TAU); c.fill();
      c.fillStyle = P.eyeTop;
      c.beginPath(); c.ellipse(ix, iy - iry * 0.03, irx * 0.38, iry * 0.42, 0, 0, TAU); c.fill();

      if (o.reticle && ry >= 11) {
        c.strokeStyle = '#FEF08A'; c.lineWidth = 1.1;
        c.beginPath(); c.arc(ix, iy, irx * 0.56, -0.6, 0.9); c.stroke();
        c.beginPath(); c.arc(ix, iy, irx * 0.56, 2.4, 3.8); c.stroke();
      }

      // Triple Specular Catchlights (Main window reflection + rim dot + upper prism tint)
      c.fillStyle = '#FFFFFF';
      c.beginPath(); c.ellipse(ix - irx * 0.35, iy - iry * 0.38, irx * 0.28, iry * 0.21, -0.32, 0, TAU); c.fill();
      c.beginPath(); c.arc(ix + irx * 0.36, iy + iry * 0.34, irx * 0.13, 0, TAU); c.fill();
      c.fillStyle = rgba(P.eyeGlow, 0.75);
      c.beginPath(); c.arc(ix + irx * 0.24, iy - iry * 0.42, irx * 0.09, 0, TAU); c.fill();
      c.restore();

      // Detailed Upper Eyelash Fan (3 outer spikes!) + Double Eyelid Fold + Lower Lash Ticks
      c.strokeStyle = INK;
      c.lineWidth = lw * 1.65;
      c.beginPath(); c.moveTo(-rx * 0.96, -ry * 0.24); c.quadraticCurveTo(0, -ry * 1.06, rx * 0.96, -ry * 0.22); c.stroke();
      c.lineWidth = lw * 1.1;
      for (const [u, dx, dy] of [[0.92, 1.18, -0.48], [0.76, 1.02, -0.64]]) {
        c.beginPath(); c.moveTo(side * rx * u, -ry * 0.32); c.lineTo(side * rx * dx, ry * dy); c.stroke();
      }
      c.lineWidth = lw * 0.58;
      c.strokeStyle = rgba(INK, 0.55);
      c.beginPath(); c.moveTo(-rx * 0.64, -ry * 1.08); c.quadraticCurveTo(0, -ry * 1.24, rx * 0.64, -ry * 1.06); c.stroke();
      c.beginPath(); c.moveTo(-rx * 0.52, ry * 0.92); c.quadraticCurveTo(0, ry * 1.02, rx * 0.52, ry * 0.92); c.stroke();
      c.restore();
    }

    drawMultiStrandFrontHairAndGear(c, R, P, act, t) {
      const lw = Math.max(1.6, R * 0.032);
      const bx = this.yaw.x * R * 0.10 + this.bangSway.x * R * 0.24;
      this.debugJoints.push(['Multi-Lock Bangs', bx, -R * 0.56, true]);

      // 1. Multi-stranded Layered Cheek Side-Locks (with inner-dye peek!)
      for (const s of [-1, 1]) {
        // Inner accent-colored strand
        c.fillStyle = P.hairInner; c.strokeStyle = INK; c.lineWidth = lw * 0.85;
        c.beginPath();
        c.moveTo(s * R * 0.72, -R * 0.42);
        c.quadraticCurveTo(s * R * 0.96, R * 0.18, s * R * 0.72 + bx * 0.25, R * 0.58);
        c.lineTo(s * R * 0.60 + bx * 0.2, R * 0.30);
        c.closePath(); c.fill(); c.stroke();

        // Outer main sculpted side-lock with 2 feathered tips
        c.fillStyle = P.hairOuter; c.lineWidth = lw;
        c.beginPath();
        c.moveTo(s * R * 0.76, -R * 0.74);
        c.bezierCurveTo(s * R * 1.15, -R * 0.24, s * R * 1.12 + bx * 0.3, R * 0.36, s * R * 0.88 + bx * 0.35, R * 0.66);
        c.lineTo(s * R * 0.78 + bx * 0.3, R * 0.46);
        c.lineTo(s * R * 0.74 + bx * 0.25, R * 0.62);
        c.quadraticCurveTo(s * R * 0.68, R * 0.18, s * R * 0.78, -R * 0.20);
        c.closePath(); c.fill(); c.stroke();
      }

      // 2. Sculpted 6-Lock Asymmetrical Studio Bangs + Hair-Parting Seam Lines!
      const hg = c.createLinearGradient(0, -R * 1.06, 0, R * 0.05);
      hg.addColorStop(0, mixHex(P.hairOuter, '#FFFFFF', 0.10));
      hg.addColorStop(0.82, P.hairOuter);
      hg.addColorStop(1, mixHex(P.hairOuter, P.hairInner, 0.45));
      c.fillStyle = hg; c.strokeStyle = INK; c.lineWidth = lw;
      c.beginPath();
      c.moveTo(-R * 0.98, -R * 0.24);
      c.bezierCurveTo(-R * 0.96, -R * 0.88, -R * 0.46, -R * 1.06, 0, -R * 1.06);
      c.bezierCurveTo(R * 0.48, -R * 1.06, R * 0.96, -R * 0.88, R * 0.98, -R * 0.24);
      // 5 detailed overlapping bang tips (asymmetrical modern part!)
      c.quadraticCurveTo(R * 0.76 + bx * 0.3, -R * 0.10, R * 0.58 + bx * 0.4, -R * 0.36);
      c.quadraticCurveTo(R * 0.40 + bx * 0.5, -R * 0.02, R * 0.20 + bx * 0.6, -R * 0.28);
      c.quadraticCurveTo(R * 0.06 + bx * 0.65, R * 0.04, -R * 0.10 + bx * 0.6, -R * 0.20);
      c.quadraticCurveTo(-R * 0.30 + bx * 0.5, -R * 0.02, -R * 0.52 + bx * 0.4, -R * 0.38);
      c.quadraticCurveTo(-R * 0.74 + bx * 0.3, -R * 0.10, -R * 0.98, -R * 0.24);
      c.closePath();
      c.fill(); c.stroke();

      // Internal hair strand contour lines + Notched Zig-Zag Specular Sheen!
      c.strokeStyle = rgba(INK, 0.36); c.lineWidth = 1.2;
      c.beginPath();
      c.moveTo(-R * 0.18, -R * 0.98); c.quadraticCurveTo(-R * 0.26, -R * 0.62, -R * 0.12 + bx * 0.5, -R * 0.22);
      c.moveTo(-R * 0.16, -R * 0.98); c.quadraticCurveTo(R * 0.18, -R * 0.64, R * 0.22 + bx * 0.5, -R * 0.26);
      c.stroke();

      c.fillStyle = rgba(P.hairHi, 0.58);
      c.beginPath();
      c.moveTo(-R * 0.58, -R * 0.58);
      c.lineTo(-R * 0.34, -R * 0.68); c.lineTo(-R * 0.28, -R * 0.55);
      c.lineTo(R * 0.04, -R * 0.69); c.lineTo(R * 0.12, -R * 0.56);
      c.lineTo(R * 0.48, -R * 0.65); c.lineTo(R * 0.36, -R * 0.50);
      c.lineTo(-R * 0.02, -R * 0.52); c.lineTo(-R * 0.12, -R * 0.60);
      c.closePath(); c.fill();

      // Eyebrows subtly visible through bangs
      const fx = this.yaw.x * R * 0.15, fy = this.pitch.x * R * 0.10;
      const focusBrow = ['desk', 'cast', 'holo'].includes(act) ? 0.11 : 0.02;
      c.strokeStyle = rgba(INK, 0.78); c.lineWidth = Math.max(1.5, R * 0.028);
      for (const s of [-1, 1]) {
        c.beginPath();
        c.moveTo(fx + s * R * 0.21, fy - R * 0.26 + focusBrow * R * 0.3);
        c.quadraticCurveTo(fx + s * R * 0.38, fy - R * 0.33, fx + s * R * 0.54, fy - R * 0.25 - focusBrow * R * 0.2);
        c.stroke();
      }

      // 3. Brass Vernier-Caliper / Animation Peg-Bar Hairclips!
      if (P.id === 'voxie' || P.id === 'keya') {
        c.save();
        c.translate(-R * 0.66, -R * 0.30);
        c.rotate(-0.28);
        c.fillStyle = P.id === 'voxie' ? '#FACC15' : '#E2E8F0';
        c.strokeStyle = INK; c.lineWidth = 1.3;
        c.beginPath(); c.roundRect(-R * 0.18, -R * 0.045, R * 0.36, R * 0.09, 2); c.fill(); c.stroke();
        // Tiny caliper graduation ticks or 3 peg-bar registration holes!
        c.fillStyle = INK;
        for (const k of [-0.10, 0, 0.10]) {
          c.beginPath(); c.arc(k * R, 0, 1.6, 0, TAU); c.fill();
        }
        c.restore();
      }

      // 4. Studio Headgear (Loupe Visor, Corduroy Cap, Gaffer Shades, Monitor Headphones)
      if (P.headgear === 'loupe_visor') {
        // Matte-black Studio Headband + Flip-Down Translucent Cyan Acrylic Loupe Visor + Cinema Clapper-Tally Badge!
        const drop = this.visorDown.x;
        this.debugJoints.push(['Acrylic Loupe Visor', R * 0.36, -R * (0.68 - drop * 0.62), true]);
        c.strokeStyle = INK; c.lineWidth = lw;
        c.fillStyle = '#1E293B';
        c.beginPath(); c.roundRect(-R * 0.88, -R * 0.80, R * 1.76, R * 0.15, R * 0.06); c.fill(); c.stroke();
        // Exclusive Lead Cinema Clapper-Stripe Tally Module on headband (zero crown silhouette)!
        c.fillStyle = '#F8FAFC';
        c.beginPath(); c.roundRect(-R * 0.56, -R * 0.95, R * 0.48, R * 0.17, 3); c.fill(); c.stroke();
        c.fillStyle = '#0F172A';
        for (let k = 0; k < 3; k++) {
          c.beginPath();
          c.moveTo(-R * 0.52 + k * R * 0.15, -R * 0.78);
          c.lineTo(-R * 0.45 + k * R * 0.15, -R * 0.95);
          c.lineTo(-R * 0.38 + k * R * 0.15, -R * 0.95);
          c.lineTo(-R * 0.45 + k * R * 0.15, -R * 0.78);
          c.closePath(); c.fill();
        }
        // Glowing amber/gold ON-AIR tally lamp
        c.fillStyle = '#FACC15';
        c.beginPath(); c.arc(-R * 0.01, -R * 0.87, Math.max(2.2, R * 0.045), 0, TAU); c.fill(); c.stroke();

        // Translucent Cyan Acrylic Optical Loupe Lens (flips smoothly from brow down over left eye!)
        const vy = lerp(-R * 0.68, fy + R * 0.06, drop);
        c.save();
        c.fillStyle = 'rgba(22, 185, 230, 0.36)';
        c.strokeStyle = '#38BDF8';
        c.lineWidth = 2;
        c.beginPath(); c.roundRect(R * 0.06, vy - R * 0.20, R * 0.66, R * 0.38, R * 0.08); c.fill(); c.stroke();
        // Crosshair etched on acrylic lens
        c.strokeStyle = 'rgba(255,255,255,0.75)'; c.lineWidth = 1.1;
        c.beginPath();
        c.moveTo(R * 0.39 - 6, vy); c.lineTo(R * 0.39 + 6, vy);
        c.moveTo(R * 0.39, vy - 6); c.lineTo(R * 0.39, vy + 6);
        c.stroke();
        c.restore();
      } else if (P.headgear === 'corduroy_cap') {
        // Backwards Navy Corduroy Sculptor's Cap with stitched ribs & rear strap!
        c.save();
        c.translate(0, -R * 0.86);
        c.fillStyle = '#1E3A8A'; c.strokeStyle = INK; c.lineWidth = lw;
        c.beginPath(); c.arc(0, R * 0.14, R * 0.86, Math.PI * 1.04, Math.PI * 1.96); c.closePath(); c.fill(); c.stroke();
        // Rear strap snapback arch + brim peeking at side
        c.fillStyle = '#D97706';
        c.fillRect(-R * 0.24, R * 0.02, R * 0.48, R * 0.09);
        c.fillStyle = '#172554';
        c.beginPath(); c.ellipse(R * 0.82, R * 0.10, R * 0.26, R * 0.09, 0.18, 0, TAU); c.fill(); c.stroke();
        c.restore();
      } else if (P.headgear === 'gaffer_shades') {
        // Polarizing Matte-Black Cinema Gaffer Sunglasses on brow!
        const sy = lerp(-R * 0.64, fy + R * 0.05, this.visorDown.x * 0.85);
        c.fillStyle = '#18181B'; c.strokeStyle = INK; c.lineWidth = lw * 0.9;
        for (const s of [-1, 1]) {
          c.beginPath(); c.roundRect(s * R * 0.36 - R * 0.27, sy - R * 0.14, R * 0.54, R * 0.28, R * 0.06); c.fill(); c.stroke();
          c.fillStyle = 'rgba(249, 115, 22, 0.55)';
          c.fillRect(s * R * 0.36 - R * 0.22, sy - R * 0.09, R * 0.44, R * 0.10);
          c.fillStyle = '#18181B';
        }
        c.beginPath(); c.moveTo(-R * 0.09, sy - R * 0.04); c.lineTo(R * 0.09, sy - R * 0.04); c.stroke();
      } else if (P.headgear === 'headphones') {
        // Studio Monitor Over-Ear Headphones worn around neck / temples!
        for (const s of [-1, 1]) {
          c.fillStyle = '#1E293B'; c.strokeStyle = INK; c.lineWidth = lw;
          c.beginPath(); c.ellipse(s * R * 0.52, R * 0.72, R * 0.22, R * 0.15, s * 0.3, 0, TAU); c.fill(); c.stroke();
          c.strokeStyle = P.accent; c.lineWidth = 2;
          c.beginPath(); c.ellipse(s * R * 0.52, R * 0.72, R * 0.13, R * 0.08, s * 0.3, 0, TAU); c.stroke();
        }
      }
    }

    drawDetailedArmsAndStudioTools(c, R, P, topY, act, t, targetWorld) {
      if (act === 'desk') {
        drawDetailedStudioDesk(c, R, P, t, { chibi: true, drawArm: (sx, sy, hx, hy) => this.drawTechSleeveHand(c, sx, sy, hx, hy, R, P) });
        return;
      }

      if (act === 'tea') {
        this.drawTechSleeveHand(c, -R * 0.34, topY + R * 0.14, -R * 0.14, topY + R * 0.34, R, P);
        this.drawTechSleeveHand(c, R * 0.34, topY + R * 0.14, R * 0.14, topY + R * 0.34, R, P);
        // Brushed Stainless Pour-Over Studio Tumbler + Steam
        const mx = 0, my = topY + R * 0.32;
        c.fillStyle = '#334155'; c.strokeStyle = INK; c.lineWidth = 1.8;
        c.beginPath(); c.roundRect(mx - R * 0.15, my - R * 0.16, R * 0.30, R * 0.34, 4); c.fill(); c.stroke();
        c.fillStyle = P.hue;
        c.fillRect(mx - R * 0.15, my - R * 0.04, R * 0.30, R * 0.08);
        return;
      }

      const cheer = act === 'victory' || act === 'eureka';
      const activeTool = act === 'cast' || act === 'holo' || act === 'idle';
      const lx = cheer ? -R * 0.74 : -R * 0.56;
      const ly = cheer ? topY - R * 0.32 - Math.abs(Math.sin(t * 5.5)) * R * 0.10 : topY + R * 0.36;
      const rx = activeTool ? R * 0.80 : cheer ? R * 0.74 : R * 0.56;
      const ry = activeTool ? topY - R * 0.02 + Math.sin(t * 3.2) * R * 0.06 : cheer ? ly : topY + R * 0.36;

      this.drawTechSleeveHand(c, -R * 0.34, topY + R * 0.14, lx, ly, R, P);
      this.drawTechSleeveHand(c, R * 0.34, topY + R * 0.14, rx, ry, R, P);

      // Authentic Multi-Part CG Production Tool in Right Hand!
      if (activeTool) {
        const tx = rx + R * 0.06, ty = ry - R * 0.06;
        c.save();
        c.translate(tx, ty);
        if (P.prop === 'pro_pen') {
          // Unbranded studio stylus with flared rubber grip & side rocker switch
          c.rotate(-0.62);
          c.fillStyle = '#1E293B'; c.strokeStyle = INK; c.lineWidth = 1.6;
          c.beginPath(); c.roundRect(-R * 0.055, -R * 0.42, R * 0.11, R * 0.62, R * 0.04); c.fill(); c.stroke();
          c.fillStyle = P.hue;
          c.fillRect(-R * 0.055, -R * 0.26, R * 0.11, R * 0.06);
          c.fillStyle = '#E2E8F0';
          c.beginPath(); c.moveTo(-R * 0.04, -R * 0.42); c.lineTo(0, -R * 0.56); c.lineTo(R * 0.04, -R * 0.42); c.closePath(); c.fill(); c.stroke();
        } else if (P.prop === 'calipers') {
          // Hinged Brass Proportional Calipers!
          c.rotate(-0.35);
          c.strokeStyle = '#D97706'; c.lineWidth = 3;
          c.beginPath();
          c.moveTo(-R * 0.16, R * 0.28); c.lineTo(R * 0.14, -R * 0.44);
          c.moveTo(R * 0.16, R * 0.28); c.lineTo(-R * 0.14, -R * 0.44);
          c.stroke();
          c.fillStyle = '#FEF08A'; c.strokeStyle = INK; c.lineWidth = 1.3;
          c.beginPath(); c.arc(0, -R * 0.08, R * 0.06, 0, TAU); c.fill(); c.stroke();
        } else if (P.prop === 'light_probe') {
          // Real VFX Dual-Sphere Chrome + 18% Matte-Grey HDRI Light-Probe Stick + ColorChecker!
          c.strokeStyle = '#94A3B8'; c.lineWidth = 2.4;
          c.beginPath(); c.moveTo(0, R * 0.20); c.lineTo(0, -R * 0.56); c.stroke();
          // Chrome Sphere (top)
          const cg = c.createRadialGradient(-R * 0.05, -R * 0.62, 1, 0, -R * 0.56, R * 0.16);
          cg.addColorStop(0, '#FFFFFF'); cg.addColorStop(0.45, '#94A3B8'); cg.addColorStop(0.75, '#0F172A'); cg.addColorStop(1, '#F97316');
          c.fillStyle = cg; c.strokeStyle = INK; c.lineWidth = 1.4;
          c.beginPath(); c.arc(0, -R * 0.56, R * 0.15, 0, TAU); c.fill(); c.stroke();
          // 18% Matte Grey Sphere (below)
          c.fillStyle = '#737B84';
          c.beginPath(); c.arc(0, -R * 0.24, R * 0.12, 0, TAU); c.fill(); c.stroke();
        } else if (P.prop === 'clapperboard') {
          // Hinged Cinema Clapperboard snapping on beat!
          const clap = act === 'cast' ? Math.abs(Math.sin(t * 5.5)) * 0.38 : 0.22;
          c.fillStyle = '#1E293B'; c.strokeStyle = INK; c.lineWidth = 1.5;
          c.beginPath(); c.roundRect(-R * 0.22, -R * 0.18, R * 0.44, R * 0.32, 3); c.fill(); c.stroke();
          c.save();
          c.translate(-R * 0.22, -R * 0.18);
          c.rotate(-clap);
          c.fillStyle = '#F8FAFC';
          c.fillRect(0, -R * 0.09, R * 0.44, R * 0.09); c.strokeRect(0, -R * 0.09, R * 0.44, R * 0.09);
          c.fillStyle = INK;
          for (let k = 0; k < 3; k++) c.fillRect(k * R * 0.15 + 4, -R * 0.09, R * 0.06, R * 0.09);
          c.restore();
        } else if (P.prop === 'mannequin_ik') {
          // XYZ Gimbal Torque Wrench + Ball-Joint Link
          c.strokeStyle = P.hue; c.lineWidth = 2.4;
          c.beginPath(); c.arc(0, -R * 0.28, R * 0.18, 0, TAU); c.stroke();
          c.strokeStyle = '#EF4444'; c.beginPath(); c.moveTo(0, -R * 0.28); c.lineTo(R * 0.22, -R * 0.28); c.stroke();
          c.strokeStyle = '#22C55E'; c.beginPath(); c.moveTo(0, -R * 0.28); c.lineTo(0, -R * 0.50); c.stroke();
        } else {
          // Split Mechanical Macropad with glowing keys
          c.fillStyle = '#0F172A'; c.strokeStyle = INK; c.lineWidth = 1.5;
          c.beginPath(); c.roundRect(-R * 0.18, -R * 0.24, R * 0.36, R * 0.28, 4); c.fill(); c.stroke();
          for (let i = 0; i < 6; i++) {
            c.fillStyle = i % 2 ? P.hue : P.accent;
            c.fillRect(-R * 0.13 + (i % 3) * R * 0.095, -R * 0.19 + Math.floor(i / 3) * R * 0.10, R * 0.07, R * 0.07);
          }
        }
        c.restore();

        // Precision Bezier Spline Connection with Tangent Handles to 3D Target!
        if ((act === 'cast' || act === 'holo') && targetWorld) {
          const dx = targetWorld.x - this.x, dy = targetWorld.y - this.y - this.hop.x * R;
          const c1x = tx + R * 0.75, c1y = ty - R * 0.45;
          const c2x = dx - R * 0.65, c2y = dy - R * 0.25;
          c.save();
          c.strokeStyle = P.hue; c.lineWidth = 2.6;
          c.beginPath(); c.moveTo(tx, ty); c.bezierCurveTo(c1x, c1y, c2x, c2y, dx, dy); c.stroke();
          // Authentic Bezier tangent handles!
          c.strokeStyle = 'rgba(250,204,21,0.75)'; c.lineWidth = 1.2;
          c.beginPath(); c.moveTo(tx, ty); c.lineTo(c1x, c1y); c.moveTo(dx, dy); c.lineTo(c2x, c2y); c.stroke();
          c.fillStyle = '#FACC15';
          c.fillRect(c1x - 3, c1y - 3, 6, 6); c.fillRect(c2x - 3, c2y - 3, 6, 6);
          c.restore();
        }
      }
    }

    drawTechSleeveHand(c, sx, sy, hx, hy, R, P) {
      const lw = Math.max(1.5, R * 0.030);
      const ang = Math.atan2(hy - sy, hx - sx);
      const nx = -Math.sin(ang) * R * 0.13, ny = Math.cos(ang) * R * 0.13;
      // Jacket sleeve + contrasting ribbed cuff
      c.fillStyle = P.jacket; c.strokeStyle = INK; c.lineWidth = lw;
      c.beginPath();
      c.moveTo(sx - nx * 0.65, sy - ny * 0.65);
      c.lineTo(hx - nx, hy - ny);
      c.lineTo(hx + nx, hy + ny);
      c.lineTo(sx + nx * 0.65, sy + ny * 0.65);
      c.closePath(); c.fill(); c.stroke();

      c.strokeStyle = P.hue; c.lineWidth = Math.max(2, R * 0.042);
      c.beginPath(); c.moveTo(hx - nx * 0.85, hy - ny * 0.85); c.lineTo(hx + nx * 0.85, hy + ny * 0.85); c.stroke();

      // Dainty chibi hand with thumb contour (and fingerless glove on Rigi!)
      c.fillStyle = P.id === 'rigi' ? '#334155' : SKIN_HI;
      c.strokeStyle = INK; c.lineWidth = lw * 0.9;
      c.beginPath(); c.arc(hx, hy, R * 0.115, 0, TAU); c.fill(); c.stroke();
      c.beginPath(); c.arc(hx - nx * 0.55, hy - ny * 0.55, R * 0.052, 0, TAU); c.fill(); c.stroke();
    }

    drawViewfinderHUD(c, R, P, t) {
      if (R < 44) return;
      c.save();
      // Cinema 16:9 Safe-Action Viewfinder Brackets + Timecode Readout!
      const bw = R * 1.95, bh = R * 1.42, cy = -R * 1.38;
      c.strokeStyle = rgba(P.hue, 0.72); c.lineWidth = 1.8;
      for (const [dx, dy] of [[-1, -1], [1, -1], [-1, 1], [1, 1]]) {
        const cx = dx * bw, y0 = cy + dy * bh;
        c.beginPath();
        c.moveTo(cx, y0 - dy * 14); c.lineTo(cx, y0); c.lineTo(cx - dx * 14, y0);
        c.stroke();
      }
      const frame = String(Math.floor((t * 24) % 24)).padStart(2, '0');
      for (const [s, txt] of [[-1, `TC 01:00:42:${frame}`], [1, 'READ-BACK · OK ✓']]) {
        const hx = s * R * 1.82, hy = -R * 1.56 + Math.sin(t * 2.2 + s) * 4;
        c.fillStyle = 'rgba(15, 23, 42, 0.88)'; c.strokeStyle = P.hue; c.lineWidth = 1.4;
        c.beginPath(); c.roundRect(hx - R * 0.48, hy - R * 0.15, R * 0.96, R * 0.30, 4); c.fill(); c.stroke();
        c.fillStyle = '#E0F2FE';
        c.font = `700 ${Math.max(8, Math.round(R * 0.12))}px Consolas,monospace`;
        c.textAlign = 'center'; c.textBaseline = 'middle';
        c.fillText(txt, hx, hy + 0.5);
      }
      c.restore();
    }

    drawParticles(c) {
      for (const p of this.particles) {
        const u = clamp(p.age / p.life, 0, 1);
        c.save();
        c.globalAlpha *= 1 - smooth((u - 0.5) / 0.5);
        c.translate(p.x, p.y);
        if (p.kind === 'spark') {
          c.rotate(p.rot);
          c.strokeStyle = p.col; c.lineWidth = 1.6;
          c.beginPath();
          c.moveTo(-p.size, 0); c.lineTo(p.size, 0);
          c.moveTo(0, -p.size); c.lineTo(0, p.size);
          c.stroke();
        } else if (p.kind === 'node') {
          c.fillStyle = '#0F172A'; c.strokeStyle = p.col; c.lineWidth = 1.5;
          c.fillRect(-p.size * 0.6, -p.size * 0.6, p.size * 1.2, p.size * 1.2);
          c.strokeRect(-p.size * 0.6, -p.size * 0.6, p.size * 1.2, p.size * 1.2);
        } else {
          c.fillStyle = '#94A3B8';
          c.font = `700 ${Math.max(10, Math.round(p.size * 2))}px Consolas,monospace`;
          c.fillText('z', 0, 0);
        }
        c.restore();
      }
    }

    drawXRayOverlay(c, R, hx, hy) {
      c.save();
      c.strokeStyle = '#22D3EE'; c.lineWidth = 1.4; c.setLineDash([4, 3]);
      const pts = [['Head Parallax', hx, hy], ...this.debugJoints.map(([lbl, jx, jy, inHead]) => [lbl, inHead ? hx + jx : jx, inHead ? hy + jy : jy])];
      for (const [, jx, jy] of pts) {
        c.beginPath(); c.moveTo(hx, hy); c.lineTo(jx, jy); c.stroke();
      }
      c.setLineDash([]);
      c.font = '700 9.5px Consolas,monospace';
      for (const [label, jx, jy] of pts) {
        c.fillStyle = '#22D3EE';
        c.beginPath(); c.arc(jx, jy, R < 42 ? 3.2 : 4.2, 0, TAU); c.fill();
        c.strokeStyle = '#0F172A'; c.stroke();
        if (R >= 42) {
          const right = jx >= 0, tw = c.measureText(label).width;
          const bx = right ? jx + 8 : jx - tw - 16;
          c.fillStyle = 'rgba(15,23,42,0.88)';
          c.fillRect(bx, jy - 8, tw + 8, 15);
          c.fillStyle = '#E0F2FE'; c.textAlign = 'left'; c.textBaseline = 'middle';
          c.fillText(label, bx + 4, jy);
        }
      }
      c.restore();
    }
  }

  /* ------------------------------------------------------------------
     2. SolidTactileVoxy — High-Detail Physical CNC / Designer-Vinyl Unit!
     ("然后还有实体的那些的话，就是看看如何细节再多一点")
     ------------------------------------------------------------------ */
  class SolidTactileVoxy {
    constructor(roleId = 'voxie', opts = {}) {
      this.P = PERSONAS[roleId] || PERSONAS.voxie;
      this.x = opts.x || 0;
      this.y = opts.y || 0;
      this.r = opts.r || 64;
      this.mode = 'desk'; // 'idle'|'holo'|'desk'|'cast'|'eureka'|'tea'|'sleep'|'victory'|'inspect'|'yield'|'capture'
      this.xray = false;
      this.t = 0;
      this.gaze = { x: 0, y: 0 };
      this.squash = { x: 1, v: 0 };
      this.patTimer = 0;
      this.pokeTimer = 0;
      this.pointer = { x: 0, y: 0, active: false };
    }

    setRole(id) { this.P = PERSONAS[id] || PERSONAS.voxie; }
    pat() { this.patTimer = 1.8; this.squash.v -= 2.4; }
    poke() { this.pokeTimer = 1.5; this.squash.v += 2.2; }

    update(dt, reduced = false) {
      const step = clamp(dt, 0, 0.05);
      this.t = reduced ? 1.2 : this.t + step;
      this.patTimer = Math.max(0, this.patTimer - step);
      this.pokeTimer = Math.max(0, this.pokeTimer - step);
      if (reduced) {
        this.squash.x = 1; this.squash.v = 0;
      } else {
        stepSpring(this.squash, 1, 210, 17, step);
      }
      const m = this.mode;
      const tx = this.pointer.active ? clamp(this.pointer.x, -1, 1)
        : m === 'desk' ? Math.sin(this.t * 4.5) * 0.55
        : m === 'cast' ? 0.68
        : Math.sin(this.t * 0.9) * 0.25;
      const ty = this.pointer.active ? clamp(this.pointer.y, -1, 1)
        : m === 'desk' ? 0.58
        : m === 'tea' ? 0.36
        : 0.06;
      this.gaze.x = reduced ? tx : lerp(this.gaze.x, tx, Math.min(1, step * 12));
      this.gaze.y = reduced ? ty : lerp(this.gaze.y, ty, Math.min(1, step * 12));
    }

    draw(c, opts = {}) {
      if (this.mode === 'capture') return { rendered: false, priority: 'P0_CAPTURE_0PX' };
      const r = this.r, P = this.P, t = this.t, m = this.mode;
      const hop = (m === 'victory' || m === 'eureka') ? Math.abs(Math.sin(t * 5.2)) * r * 0.14 : 0;
      const breath = Math.sin(t * (m === 'sleep' ? 1.3 : 2.4)) * r * 0.016;
      const sy = clamp(this.squash.x, 0.84, 1.16), sxScale = 1 / Math.sqrt(sy);
      const cy = -r * 1.02 + breath - hop;

      c.save();
      c.translate(this.x, this.y);
      if (m === 'yield') c.globalAlpha *= 0.52;
      c.lineCap = 'round'; c.lineJoin = 'round';

      // Ground ambient-occlusion contact shadow
      c.fillStyle = 'rgba(15, 23, 42, 0.26)';
      c.beginPath(); c.ellipse(0, 3, r * 1.12 * sxScale, r * 0.18, 0, 0, TAU); c.fill();

      c.save();
      c.scale(sxScale, sy);

      // 1. Recessed Knurled Aluminum Side Rotary Ear-Pods + Timecode Port!
      for (const s of [-1, 1]) {
        const ex = s * r * 1.04, ey = cy + r * 0.04;
        c.fillStyle = '#334155'; c.strokeStyle = INK; c.lineWidth = Math.max(1.5, r * 0.032);
        c.beginPath(); c.roundRect(ex - r * 0.15, ey - r * 0.26, r * 0.30, r * 0.52, r * 0.09); c.fill(); c.stroke();
        // Knurled metal grooves + glowing status ring
        c.strokeStyle = '#64748B'; c.lineWidth = 1.2;
        for (let k = -2; k <= 2; k++) {
          c.beginPath(); c.moveTo(ex - r * 0.09, ey + k * r * 0.068); c.lineTo(ex + r * 0.09, ey + k * r * 0.068); c.stroke();
        }
        c.strokeStyle = P.hue; c.lineWidth = 2.2;
        c.beginPath(); c.moveTo(ex + s * r * 0.10, ey - r * 0.15); c.lineTo(ex + s * r * 0.10, ey + r * 0.15); c.stroke();
      }

      // 2. Rear Chamfered Cobalt/Dark-Anodized Housing + Acoustic Cooling Louvers
      c.fillStyle = P.sub; c.strokeStyle = INK; c.lineWidth = Math.max(1.8, r * 0.036);
      c.beginPath(); c.roundRect(-r * 1.04, cy - r * 0.94, r * 1.98, r * 1.88, r * 0.42); c.fill(); c.stroke();
      c.strokeStyle = 'rgba(15, 23, 42, 0.55)'; c.lineWidth = Math.max(1.2, r * 0.024);
      for (let v = 0; v < 3; v++) {
        const vy0 = cy - r * 0.44 + v * r * 0.12;
        c.beginPath(); c.moveTo(-r * 0.98, vy0); c.lineTo(-r * 0.90, vy0); c.stroke();
      }

      // 3. Front Soft-Touch Anodized Shell with Multi-Stop Bevel Shading
      const bg = c.createLinearGradient(-r * 0.8, cy - r * 0.94, r * 0.9, cy + r * 0.94);
      bg.addColorStop(0, mixHex(P.hue, '#FFFFFF', 0.28));
      bg.addColorStop(0.55, P.hue);
      bg.addColorStop(1, mixHex(P.hue, '#0F172A', 0.30));
      c.fillStyle = bg; c.strokeStyle = INK; c.lineWidth = Math.max(1.8, r * 0.036);
      c.beginPath(); c.roundRect(-r * 0.88, cy - r * 0.94, r * 1.90, r * 1.88, r * 0.42); c.fill(); c.stroke();

      // Top Chamfer Specular Rim + Lower Split Panel Groove + Recessed Hex Fasteners + Serial Badge!
      c.strokeStyle = 'rgba(255,255,255,0.72)'; c.lineWidth = Math.max(1.5, r * 0.03);
      c.beginPath(); c.moveTo(-r * 0.52, cy - r * 0.84); c.lineTo(r * 0.64, cy - r * 0.84); c.stroke();
      c.strokeStyle = rgba(INK, 0.30); c.lineWidth = 1.3;
      c.beginPath(); c.moveTo(-r * 0.86, cy + r * 0.56); c.lineTo(r * 1.00, cy + r * 0.56); c.stroke();
      for (const sx of [-r * 0.62, r * 0.76]) {
        c.fillStyle = '#0F172A';
        c.beginPath(); c.arc(sx, cy + r * 0.72, Math.max(1.8, r * 0.032), 0, TAU); c.fill();
      }
      if (r >= 40) {
        c.fillStyle = 'rgba(15, 23, 42, 0.82)';
        c.beginPath(); c.roundRect(-r * 0.76, cy - r * 0.81, r * 0.66, r * 0.15, 3); c.fill();
        c.fillStyle = '#E2E8F0';
        c.font = `700 ${Math.max(7, Math.round(r * 0.088))}px Consolas,monospace`;
        c.textAlign = 'center'; c.textBaseline = 'middle';
        c.fillText(`UNIT-${P.role.toUpperCase()}`, -r * 0.43, cy - r * 0.73);
      }

      // 4. Curved Recessed Dark-Glass OLED Face Visor Screen!
      const vx = r * 0.06, vy = cy - r * 0.06, vw = r * 1.50, vh = r * 1.08;
      c.fillStyle = '#0B1320'; c.strokeStyle = '#334155'; c.lineWidth = Math.max(2, r * 0.042);
      c.beginPath(); c.roundRect(vx - vw * 0.5, vy - vh * 0.5, vw, vh, r * 0.26); c.fill(); c.stroke();

      c.save();
      c.beginPath(); c.roundRect(vx - vw * 0.5, vy - vh * 0.5, vw, vh, r * 0.26); c.clip();
      // Subtle OLED scanlines + diagonal tempered-glass reflection
      c.fillStyle = 'rgba(255,255,255,0.07)';
      c.beginPath();
      c.moveTo(vx - vw * 0.55, vy - vh * 0.5); c.lineTo(vx - vw * 0.10, vy - vh * 0.5);
      c.lineTo(vx - vw * 0.45, vy + vh * 0.5); c.lineTo(vx - vw * 0.80, vy + vh * 0.5);
      c.closePath(); c.fill();

      // Top micro OLED status bar (REC dot + 24FPS telemetry)
      if (r >= 42) {
        c.fillStyle = m === 'sleep' ? '#64748B' : '#22C55E';
        c.beginPath(); c.arc(vx - vw * 0.34, vy - vh * 0.36, 2.5, 0, TAU); c.fill();
        c.fillStyle = 'rgba(148,163,184,0.85)';
        c.font = `700 ${Math.max(7, Math.round(r * 0.088))}px Consolas,monospace`;
        c.textAlign = 'left'; c.textBaseline = 'middle';
        c.fillText(m === 'sleep' ? 'STBY · LOW' : '24FPS · SYNC', vx - vw * 0.27, vy - vh * 0.36);
      }

      // High-Density Glowing OLED Expressive Eyes + Cheek LED Diffusers!
      const gx = this.gaze.x * r * 0.14, gy = this.gaze.y * r * 0.11;
      const happyArc = this.patTimer > 0 || m === 'victory' || m === 'tea';
      for (const s of [-1, 1]) {
        const ex = vx + s * r * 0.34 + gx, ey = vy + r * 0.01 + gy;
        if (m === 'yield' || m === 'sleep') {
          c.strokeStyle = m === 'sleep' ? '#64748B' : '#94A3B8'; c.lineWidth = Math.max(2.2, r * 0.055);
          c.beginPath();
          c.moveTo(ex - r * 0.14, ey);
          c.quadraticCurveTo(ex, ey + (m === 'sleep' ? r * 0.06 : 0), ex + r * 0.14, ey);
          c.stroke();
        } else if (happyArc) {
          c.strokeStyle = '#7CEEFF'; c.lineWidth = Math.max(2.6, r * 0.062);
          c.beginPath();
          c.moveTo(ex - r * 0.15, ey + r * 0.05);
          c.quadraticCurveTo(ex, ey - r * 0.18, ex + r * 0.15, ey + r * 0.05);
          c.stroke();
        } else {
          c.fillStyle = '#E0F7FF';
          c.beginPath(); c.roundRect(ex - r * 0.16, ey - r * 0.20, r * 0.32, r * 0.40, r * 0.10); c.fill();
          c.fillStyle = '#0F172A';
          c.beginPath(); c.roundRect(ex - r * 0.08 + gx * 0.25, ey - r * 0.09 + gy * 0.25, r * 0.16, r * 0.20, r * 0.05); c.fill();
          c.fillStyle = '#FFFFFF';
          c.beginPath(); c.arc(ex - r * 0.05, ey - r * 0.07, Math.max(1.5, r * 0.038), 0, TAU); c.fill();
          c.strokeStyle = P.eyeGlow; c.lineWidth = Math.max(2, r * 0.045);
          const tilt = this.pokeTimer > 0 ? -0.05 : 0.04;
          c.beginPath(); c.moveTo(ex - s * r * 0.15, ey - r * 0.26); c.lineTo(ex + s * r * 0.15, ey - r * (0.26 + tilt)); c.stroke();
        }
        c.fillStyle = rgba('#FF8FA3', happyArc || this.pokeTimer > 0 ? 0.85 : 0.62);
        c.beginPath(); c.roundRect(vx + s * r * 0.46 - r * 0.09, vy + r * 0.27, r * 0.18, r * 0.06, 3); c.fill();
      }
      // OLED Mouth waveform / expression
      c.strokeStyle = '#7CEEFF'; c.lineWidth = Math.max(1.8, r * 0.042);
      c.beginPath();
      const my0 = vy + r * 0.29 + gy * 0.4;
      if (this.pokeTimer > 0) {
        c.arc(vx + gx * 0.5, my0 + r * 0.02, r * 0.055, 0, TAU);
      } else {
        c.moveTo(vx - r * 0.11 + gx * 0.5, my0);
        c.quadraticCurveTo(vx + gx * 0.5, my0 + (m === 'sleep' ? 0 : r * 0.09), vx + r * 0.11 + gx * 0.5, my0);
      }
      c.stroke();
      c.restore();

      // 5. Top Magnetic Hardware Shoe (Cinema Clapper-Tally + Optical Rangefinder Pod — zero crown shape!)
      c.fillStyle = '#1E293B'; c.strokeStyle = INK; c.lineWidth = 1.6;
      c.beginPath(); c.roundRect(-r * 0.36, cy - r * 1.01, r * 0.84, r * 0.10, 3); c.fill(); c.stroke();
      if (P.role === 'lead') {
        // Machined Cinema Clapperboard Tally Bar + Brass Optical Finder Lens!
        c.fillStyle = '#F8FAFC';
        c.beginPath(); c.roundRect(-r * 0.32, cy - r * 1.22, r * 0.56, r * 0.22, 4); c.fill(); c.stroke();
        c.fillStyle = '#0F172A';
        for (let k = 0; k < 3; k++) {
          const sx0 = -r * 0.27 + k * r * 0.17;
          c.beginPath();
          c.moveTo(sx0, cy - r * 1.00); c.lineTo(sx0 + r * 0.08, cy - r * 1.22);
          c.lineTo(sx0 + r * 0.15, cy - r * 1.22); c.lineTo(sx0 + r * 0.07, cy - r * 1.00);
          c.closePath(); c.fill();
        }
        // Brass optical finder + glowing amber ON-AIR tally beacon
        c.fillStyle = '#FACC15';
        c.beginPath(); c.arc(r * 0.36, cy - r * 1.12, r * 0.10, 0, TAU); c.fill(); c.stroke();
        c.fillStyle = '#FEF9C3';
        c.beginPath(); c.arc(r * 0.34, cy - r * 1.15, r * 0.038, 0, TAU); c.fill();
      } else {
        // Specialist Anodized Sensor Turret
        c.fillStyle = P.accent;
        c.beginPath(); c.roundRect(-r * 0.12, cy - r * 1.19, r * 0.36, r * 0.19, 5); c.fill(); c.stroke();
        c.fillStyle = '#FFFFFF';
        c.beginPath(); c.arc(r * 0.06, cy - r * 1.095, r * 0.05, 0, TAU); c.fill();
      }
      c.restore(); // end squash/stretch

      // 6. Action-Specific Studio Peripherals, Viewfinder HUD & Tactile Silicone-Ring Sphere Paws!
      if (m === 'desk') {
        drawDetailedStudioDesk(c, r, P, t, {
          chibi: false,
          drawSpherePaw: (px, py, rad, slam) => this.drawTactileSpherePaw(c, px, py, rad, P, slam)
        });
      } else if (m === 'tea') {
        // Brushed Stainless Studio Pour-Over Tumbler held between magnetic sphere paws
        this.drawTactileSpherePaw(c, -r * 0.34, cy + r * 0.62, r * 0.23, P, 0);
        this.drawTactileSpherePaw(c, r * 0.42, cy + r * 0.62, r * 0.23, P, 0);
        c.fillStyle = '#334155'; c.strokeStyle = INK; c.lineWidth = 1.8;
        c.beginPath(); c.roundRect(-r * 0.14, cy + r * 0.42, r * 0.36, r * 0.40, 5); c.fill(); c.stroke();
        c.fillStyle = P.hue; c.fillRect(-r * 0.14, cy + r * 0.56, r * 0.36, r * 0.09);
      } else {
        const cheer = m === 'victory' || m === 'eureka';
        const ly = cheer ? cy - r * 0.42 - Math.abs(Math.sin(t * 6)) * r * 0.12 : cy + r * 0.52;
        const rx = m === 'cast' ? r * 1.24 : r * 1.12;
        const ry = m === 'cast' ? cy + r * 0.06 : ly;
        this.drawTactileSpherePaw(c, -r * 1.06, ly, r * 0.26, P, 0);
        this.drawTactileSpherePaw(c, rx, ry, r * 0.26, P, 0);

        if (m === 'cast' && opts.targetWorld) {
          const dx = opts.targetWorld.x - this.x, dy = opts.targetWorld.y - this.y;
          const c1x = rx + r * 0.65, c1y = ry - r * 0.42;
          const c2x = dx - r * 0.65, c2y = dy - r * 0.22;
          c.strokeStyle = P.hue; c.lineWidth = 2.6;
          c.beginPath(); c.moveTo(rx, ry); c.bezierCurveTo(c1x, c1y, c2x, c2y, dx, dy); c.stroke();
          c.fillStyle = '#FACC15';
          c.fillRect(c1x - 3, c1y - 3, 6, 6); c.fillRect(c2x - 3, c2y - 3, 6, 6);
        }
      }

      // Cinema 16:9 Viewfinder Brackets in 'holo' mode
      if (m === 'holo' && r >= 44) {
        const bw = r * 1.88, bh = r * 1.28, my = cy - r * 0.06;
        c.strokeStyle = rgba(P.hue, 0.78); c.lineWidth = 1.8;
        for (const [dx, dy] of [[-1, -1], [1, -1], [-1, 1], [1, 1]]) {
          const cx0 = dx * bw, y0 = my + dy * bh;
          c.beginPath(); c.moveTo(cx0, y0 - dy * 14); c.lineTo(cx0, y0); c.lineTo(cx0 - dx * 14, y0); c.stroke();
        }
      }

      // CAD Industrial Exploded Callout Overlay when xray === true!
      if (this.xray && r >= 44) {
        const pawAnchorX = m === 'desk' ? -r * 1.20 : m === 'tea' ? -r * 0.34 : -r * 1.06;
        const pawAnchorY = m === 'desk' ? r * 0.12 : m === 'tea' ? cy + r * 0.62 : cy + r * 0.52;
        const callouts = [
          ['Cinema Tally Shoe', r * 0.10, cy - r * 1.12, -r * 1.65, cy - r * 1.32],
          ['Curved OLED Glass', r * 0.25, cy - r * 0.08, r * 1.68, cy - r * 0.72],
          ['Knurled Encoder', r * 1.08, cy + r * 0.04, r * 1.68, cy + r * 0.04],
          ['Silicone Sphere Paw', pawAnchorX, pawAnchorY, -r * 1.68, cy + r * 0.56]
        ];
        c.save();
        c.font = '700 9.5px Consolas,monospace';
        for (const [lbl, ax, ay, lx, ly] of callouts) {
          c.strokeStyle = '#22D3EE'; c.lineWidth = 1.3; c.setLineDash([4, 3]);
          c.beginPath(); c.moveTo(ax, ay); c.lineTo(lx, ly); c.stroke();
          c.setLineDash([]);
          c.fillStyle = '#22D3EE';
          c.beginPath(); c.arc(ax, ay, 3.6, 0, TAU); c.fill();
          const tw = c.measureText(lbl).width;
          const bx = lx < 0 ? lx - tw - 10 : lx + 4;
          c.fillStyle = 'rgba(15,23,42,0.90)';
          c.fillRect(bx, ly - 8, tw + 8, 16);
          c.fillStyle = '#E0F2FE'; c.textAlign = 'left'; c.textBaseline = 'middle';
          c.fillText(lbl, bx + 4, ly);
        }
        c.restore();
      }

      c.restore();
      return { rendered: true, priority: m === 'yield' ? 'P1_HUMAN_YIELD' : 'P2_SOLID_TACTILE' };
    }

    drawTactileSpherePaw(c, x, y, rad, P, slam = 0) {
      const rx = rad * (1 + slam * 0.16), ry = rad * (1 - slam * 0.14);
      c.save();
      c.translate(x, y);
      // Soft matte-white ceramic/silicone sphere gradient
      const g = c.createRadialGradient(-rx * 0.32, -ry * 0.36, 1, 0, 0, rx * 1.15);
      g.addColorStop(0, '#FFFFFF');
      g.addColorStop(0.65, '#F1F5F9');
      g.addColorStop(1, '#CBD5E1');
      c.fillStyle = g; c.strokeStyle = INK; c.lineWidth = Math.max(1.6, rad * 0.14);
      c.beginPath(); c.ellipse(0, 0, rx, ry, 0, 0, TAU); c.fill(); c.stroke();
      // Equatorial precision silicone grip seam + glowing magnetic ring!
      c.strokeStyle = rgba(P.hue, 0.72); c.lineWidth = Math.max(1.2, rad * 0.09);
      c.beginPath(); c.ellipse(0, ry * 0.12, rx * 0.86, ry * 0.26, 0, 0, Math.PI); c.stroke();
      c.fillStyle = '#FFFFFF';
      c.beginPath(); c.ellipse(-rx * 0.28, -ry * 0.34, rx * 0.22, ry * 0.13, -0.35, 0, TAU); c.fill();
      c.restore();
    }
  }

  /* ------------------------------------------------------------------
     Shared High-Detail Studio Hardware Desk:
     - CNC 65% Aluminum Keyboard + Coiled Braided Aviator Cable (GX16)
     - Ergonomic Wireless Mouse (Viewer-Left / Voxy's Right Hand)
     - 6-DoF 3D SpaceMouse Puck (Viewer-Far-Right / Auxiliary 3D Nav)
     ------------------------------------------------------------------ */
  function drawDetailedStudioDesk(c, R, P, t, hooks = {}) {
    const lw = Math.max(1.5, R * 0.030);
    const deskY = R * 0.05;

    // Stitched Wool-Felt Studio Desk Mat
    c.fillStyle = '#E7E2D6'; c.strokeStyle = INK; c.lineWidth = lw;
    c.beginPath();
    c.moveTo(-R * 1.72, deskY - R * 0.16);
    c.lineTo(R * 1.82, deskY - R * 0.16);
    c.lineTo(R * 2.04, deskY + R * 0.50);
    c.lineTo(-R * 1.94, deskY + R * 0.50);
    c.closePath(); c.fill(); c.stroke();
    c.strokeStyle = '#C5BEB0'; c.lineWidth = 1; c.setLineDash([4, 3]);
    c.beginPath(); c.moveTo(-R * 1.82, deskY + R * 0.44); c.lineTo(R * 1.92, deskY + R * 0.44); c.stroke();
    c.setLineDash([]);

    // 1. Coiled Braided Aviator USB-C Cable + Metal GX16 Connector behind keyboard!
    const cabX = R * 0.15, cabY = deskY - R * 0.12;
    c.strokeStyle = P.hue; c.lineWidth = Math.max(2.4, R * 0.048);
    for (let i = 0; i < 6; i++) {
      c.beginPath(); c.ellipse(cabX + i * R * 0.075, cabY, R * 0.032, R * 0.052, 0.2, 0, TAU); c.stroke();
    }
    // Silver GX16 Aviator Barrel
    c.fillStyle = '#CBD5E1'; c.strokeStyle = INK; c.lineWidth = 1.3;
    c.fillRect(cabX + R * 0.46, cabY - R * 0.035, R * 0.22, R * 0.07);
    c.strokeRect(cabX + R * 0.46, cabY - R * 0.035, R * 0.22, R * 0.07);

    // 2. Operator-Facing Ergonomic Wireless Mouse (Viewer-Left)
    const mx = -R * 1.18, my = deskY + R * 0.16;
    c.fillStyle = '#F8FAFC'; c.strokeStyle = INK; c.lineWidth = lw;
    c.beginPath(); c.ellipse(mx, my, R * 0.26, R * 0.20, -0.15, 0, TAU); c.fill(); c.stroke();
    // Split button seam + grooved cyan scroll wheel facing viewer + side thumb buttons
    c.beginPath(); c.moveTo(mx - R * 0.22, my + R * 0.02); c.lineTo(mx + R * 0.22, my + R * 0.04); c.stroke();
    c.fillStyle = P.hue;
    c.beginPath(); c.roundRect(mx - R * 0.035, my + R * 0.04, R * 0.07, R * 0.10, 3); c.fill(); c.stroke();

    // 3. CNC Aluminum 65% Mechanical Keyboard (Spacebar nearest operator, Esc bottom-right!)
    const kx = -R * 0.62, ky = deskY - R * 0.04, kw = R * 1.82, kh = R * 0.42;
    // Chamfered dark gunmetal case + brass weight accent
    c.fillStyle = '#1E293B'; c.strokeStyle = INK; c.lineWidth = lw;
    c.beginPath(); c.roundRect(kx, ky, kw, kh, R * 0.06); c.fill(); c.stroke();
    c.fillStyle = '#FACC15';
    c.fillRect(kx + kw - R * 0.28, ky + kh - R * 0.05, R * 0.20, R * 0.03);

    const activeCol = Math.floor(t * 9) % 7;
    for (let row = 0; row < 4; row++) {
      for (let col = 0; col < 8; col++) {
        const hit = row === 1 && col === activeCol;
        const isEsc = row === 3 && col === 7;
        const isMod = col === 0 || col === 7;
        const capX = kx + R * 0.07 + col * R * 0.212;
        const capY = ky + R * 0.045 + row * R * 0.088 + (hit ? 2 : 0);
        // Keycap side-wall shadow + top dish
        c.fillStyle = '#0F172A';
        c.fillRect(capX, capY + 2, R * 0.18, R * 0.068);
        c.fillStyle = hit ? P.hue : isEsc ? '#EF4444' : isMod ? '#475569' : '#FFF8EB';
        c.fillRect(capX, capY, R * 0.18, R * 0.062);
      }
    }

    // 4. 6-DoF 3D SpaceMouse Puck on Far Right!
    const sx = R * 1.54, sy = deskY + R * 0.18;
    c.fillStyle = '#64748B'; c.strokeStyle = INK; c.lineWidth = lw * 0.9;
    c.beginPath(); c.ellipse(sx, sy + R * 0.05, R * 0.25, R * 0.12, 0, 0, TAU); c.fill(); c.stroke();
    // Glowing cyan 6-DoF LED ring + glossy black puck cap
    c.strokeStyle = '#22D3EE'; c.lineWidth = 2.2;
    c.beginPath(); c.ellipse(sx, sy, R * 0.18, R * 0.085, 0, 0, TAU); c.stroke();
    c.fillStyle = '#0F172A'; c.strokeStyle = INK; c.lineWidth = lw * 0.9;
    c.beginPath(); c.ellipse(sx + Math.sin(t * 3) * 2, sy - R * 0.06, R * 0.17, R * 0.09, 0, 0, TAU); c.fill(); c.stroke();

    // 5. Render Operator Hands / Sphere Paws + Upright Popping Keycap!
    const hitX = kx + R * 0.16 + activeCol * R * 0.212;
    const lift = Math.abs(Math.sin(t * 14)) * R * 0.20;
    if (hooks.chibi && hooks.drawArm) {
      hooks.drawArm(-R * 0.34, -R * 0.88, mx - R * 0.02, my - R * 0.10);
      hooks.drawArm(R * 0.34, -R * 0.88, hitX, ky + R * 0.10 - lift);
    } else if (hooks.drawSpherePaw) {
      hooks.drawSpherePaw(mx - R * 0.02, my - R * 0.09, R * 0.23, 0.1);
      hooks.drawSpherePaw(hitX, ky + R * 0.08 - lift, R * 0.23, lift < R * 0.05 ? 0.85 : 0);
    }

    const pop = (t * 2.5) % 1;
    const capY = ky - R * 0.22 - pop * R * 0.45;
    c.save();
    c.globalAlpha *= 1 - pop;
    c.fillStyle = '#FFFFFF'; c.strokeStyle = INK; c.lineWidth = 1.5;
    c.beginPath(); c.roundRect(hitX - R * 0.14, capY - R * 0.12, R * 0.28, R * 0.24, 4); c.fill(); c.stroke();
    c.fillStyle = INK; c.font = `700 ${Math.max(9, Math.round(R * 0.16))}px Consolas,monospace`;
    c.textAlign = 'center'; c.textBaseline = 'middle';
    c.fillText(['W', 'E', 'R', 'S', 'F', 'G', 'B'][activeCol], hitX, capY + 1);
    c.restore();
  }

  /* ------------------------------------------------------------------
     High-Detail 3D Viewport Solid Subject (SubD Camera-Robot Bust + XYZ Gizmo)
     ------------------------------------------------------------------ */
  function drawDetailed3DSubject(c, x, y, rad, opts = {}) {
    const rot = opts.rot || 0, ghost = !!opts.ghost, lookdev = !!opts.lookdev;
    c.save();
    c.translate(x, y);
    if (rot) c.rotate(rot);

    if (ghost) {
      c.setLineDash([4, 3]);
      c.strokeStyle = 'rgba(255,248,232,0.58)';
      c.lineWidth = 1.5;
      c.beginPath(); c.roundRect(-rad * 0.92, -rad * 0.78, rad * 1.84, rad * 1.56, rad * 0.28); c.stroke();
      c.setLineDash([]);
      c.restore();
      return;
    }

    // Multi-plane shaded 3D SubD Mecha-Camera Head Asset
    const g = c.createLinearGradient(-rad, -rad, rad, rad);
    if (lookdev) {
      g.addColorStop(0, '#FDBA74'); g.addColorStop(0.5, '#EA580C'); g.addColorStop(1, '#431407');
    } else {
      g.addColorStop(0, '#94A3B8'); g.addColorStop(0.5, '#475569'); g.addColorStop(1, '#1E293B');
    }
    c.fillStyle = g; c.strokeStyle = opts.hue || '#38BDF8'; c.lineWidth = 1.8;
    c.beginPath(); c.roundRect(-rad * 0.92, -rad * 0.78, rad * 1.84, rad * 1.56, rad * 0.28); c.fill(); c.stroke();

    // Quad-mesh topology wireframe loops!
    c.strokeStyle = 'rgba(226,232,240,0.32)'; c.lineWidth = 1;
    for (const f of [-0.42, 0, 0.42]) {
      c.beginPath(); c.moveTo(-rad * 0.90, f * rad); c.lineTo(rad * 0.90, f * rad); c.stroke();
      c.beginPath(); c.moveTo(f * rad, -rad * 0.76); c.lineTo(f * rad, rad * 0.76); c.stroke();
    }
    // Central camera lens boss + side ear flanges
    c.fillStyle = '#0F172A'; c.strokeStyle = '#E2E8F0'; c.lineWidth = 1.4;
    c.beginPath(); c.arc(0, 0, rad * 0.36, 0, TAU); c.fill(); c.stroke();
    c.fillStyle = lookdev ? '#FDE047' : '#38BDF8';
    c.beginPath(); c.arc(-rad * 0.10, -rad * 0.10, rad * 0.11, 0, TAU); c.fill();

    // Full 3D XYZ Transform Gizmo with Planar Squares & Cones!
    if (opts.showGizmo) {
      c.fillStyle = 'rgba(59,130,246,0.28)'; c.strokeStyle = '#3B82F6';
      c.fillRect(0, -rad * 0.32, rad * 0.32, rad * 0.32); c.strokeRect(0, -rad * 0.32, rad * 0.32, rad * 0.32);
      c.strokeStyle = '#EF4444'; c.lineWidth = 2.4;
      c.beginPath(); c.moveTo(0, 0); c.lineTo(rad * 1.32, 0); c.stroke();
      c.fillStyle = '#EF4444';
      c.beginPath(); c.moveTo(rad * 1.46, 0); c.lineTo(rad * 1.26, -5); c.lineTo(rad * 1.26, 5); c.closePath(); c.fill();
      c.strokeStyle = '#22C55E';
      c.beginPath(); c.moveTo(0, 0); c.lineTo(0, -rad * 1.24); c.stroke();
      c.fillStyle = '#22C55E';
      c.beginPath(); c.moveTo(0, -rad * 1.38); c.lineTo(-5, -rad * 1.18); c.lineTo(5, -rad * 1.18); c.closePath(); c.fill();
    }
    c.restore();
  }

  window.ChibiPersonaEngine = Object.freeze({
    PERSONAS,
    ChibiBuddy,
    SolidTactileVoxy,
    drawDetailedStudioDesk,
    drawDetailed3DSubject
  });
})();
