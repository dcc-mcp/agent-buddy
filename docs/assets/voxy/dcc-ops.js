/* DCC Viewport Object Selection & Software Operations Lab.
   Host-agnostic 2D screen-space overlay primitives + 5-tier priority arbitration:
   P0 capture (0 overlay px) > P1 human yield > P2 active tool/target gaze & paw >
   P3 task beat > P4 collar wardrobe. */
(() => {
  'use strict';

  const INK = '#13243B', PAPER = '#FFF8E8', SLATE = '#1B222C', PANEL = '#232B36',
    GRID = '#2C3644', MUTED = '#8E9AA8', OK = '#10B981', WARN = '#F59E0B',
    AXIS_X = '#EF4444', AXIS_Y = '#22C55E', AXIS_Z = '#3B82F6';
  const clamp01 = v => Math.max(0, Math.min(1, v));
  const lerp = (a, b, t) => a + (b - a) * t;
  const smooth = x => { const t = clamp01(x); return t * t * (3 - 2 * t); };
  const pulse = (p, a, b, c, d) => smooth((p - a) / (b - a)) * (1 - smooth((p - c) / (d - c)));

  function fontSans() {
    return (typeof getComputedStyle === 'function' && document?.body)
      ? (getComputedStyle(document.body).getPropertyValue('--sans') || 'system-ui,sans-serif')
      : 'system-ui,sans-serif';
  }
  function fontMono() {
    return (typeof getComputedStyle === 'function' && document?.body)
      ? (getComputedStyle(document.body).getPropertyValue('--mono') || 'Consolas,monospace')
      : 'Consolas,monospace';
  }

  function rgba(hex, a) {
    const c = rgb(hex);
    return `rgba(${c[0]},${c[1]},${c[2]},${clamp01(a).toFixed(3)})`;
  }

  function circlePaw(c, x, y, r, o = {}) {
    if (window.VoxyPaws?.drawCirclePaw) {
      window.VoxyPaws.drawCirclePaw(c, x, y, r, o);
      return;
    }
    drawInkPaw(c, x, y, r, 0, 0, 0, o.sq || 0);
  }

  function smearPaw(c, x, y, r, o = {}) {
    if (window.VoxyPaws?.drawSmearPaw) {
      window.VoxyPaws.drawSmearPaw(c, x, y, r, o);
      return;
    }
    const sm = clamp01(o.smear || 0);
    drawInkPaw(c, x, y, r, -(o.tx || 0), -(o.ty || 0), sm > 0.1 ? 6 : 0, o.slam || 0);
  }

  function comicImpact(c, x, y, rad, col, alpha) {
    if (alpha <= 0.02) return;
    if (window.VoxyPaws?.drawComicImpact) {
      window.VoxyPaws.drawComicImpact(c, x, y, rad, col, alpha);
      return;
    }
    c.save();
    c.globalAlpha *= alpha;
    c.strokeStyle = col || INK;
    c.lineWidth = 1.8;
    for (let i = 0; i < 5; i++) {
      const a = -Math.PI * 0.9 + (i / 4) * Math.PI * 0.8;
      c.beginPath();
      c.moveTo(x + Math.cos(a) * rad * 0.55, y + Math.sin(a) * rad * 0.55);
      c.lineTo(x + Math.cos(a) * rad * 1.15, y + Math.sin(a) * rad * 1.15);
      c.stroke();
    }
    c.restore();
  }

  /* ------------------------------------------------------------------
     Normalized DCC Workbench Layout (responsive from 320px to 1200px)
     ------------------------------------------------------------------ */
  function dccStageLayout(w, h) {
    const compact = w < 560;
    const pad = compact ? 8 : 14;
    const topY = compact ? 34 : 42;
    const tlH = compact ? 38 : 44;
    const headerH = compact ? 22 : 25;
    const win = { x: pad, y: topY, w: Math.max(220, w - pad * 2), h: Math.max(180, h - topY - pad) };
    const bodyY = win.y + headerH;
    const bodyH = Math.max(110, win.h - headerH - tlH);
    const inspW = compact ? Math.round(win.w * 0.37) : Math.min(286, Math.round(win.w * 0.34));
    const vpW = win.w - inspW;
    const vp = { x: win.x, y: bodyY, w: vpW, h: bodyH };
    const outH = Math.round(bodyH * 0.46);
    const outliner = { x: vp.x + vp.w, y: bodyY, w: inspW, h: outH };
    const inspector = { x: vp.x + vp.w, y: bodyY + outH, w: inspW, h: bodyH - outH };
    const timeline = { x: win.x, y: bodyY + bodyH, w: win.w, h: tlH };

    const objs = {
      mesh: {
        id: 'mesh', name: 'Mech_Torso', role: 'model',
        cx: vp.x + vp.w * 0.38, cy: vp.y + vp.h * 0.54,
        rx: Math.min(vp.w * 0.125, vp.h * 0.19), ry: Math.min(vp.w * 0.115, vp.h * 0.175)
      },
      rig: {
        id: 'rig', name: 'Arm_IK.L', role: 'rig',
        cx: vp.x + vp.w * 0.69, cy: vp.y + vp.h * 0.49,
        rx: Math.min(vp.w * 0.11, vp.h * 0.165), ry: Math.min(vp.w * 0.105, vp.h * 0.16)
      },
      light: {
        id: 'light', name: 'Rim_Light', role: 'lookdev',
        cx: vp.x + vp.w * 0.21, cy: vp.y + vp.h * 0.27,
        rx: Math.min(vp.w * 0.075, vp.h * 0.11), ry: Math.min(vp.w * 0.068, vp.h * 0.10)
      }
    };

    const rowH = Math.max(16, Math.min(22, (outliner.h - 24) / 4));
    const rows = ['Chr_Rig_Root', 'Mech_Torso', 'Arm_IK.L', 'Sword_Prop'].map((label, i) => ({
      id: ['root', 'mesh', 'rig', 'prop'][i],
      label,
      depth: i === 0 ? 0 : 1,
      x: outliner.x + 8,
      y: outliner.y + 22 + i * rowH,
      w: outliner.w - 16,
      h: rowH - 2
    }));

    const tlPad = compact ? 28 : 44;
    const tlTrack = {
      x0: timeline.x + tlPad,
      x1: timeline.x + timeline.w - (compact ? 16 : 28),
      y: timeline.y + timeline.h * 0.58
    };
    const frameToX = f => lerp(tlTrack.x0, tlTrack.x1, clamp01((f - 1) / 59));

    const sockets = {
      from: { x: inspector.x + inspector.w * 0.35, y: inspector.y + inspector.h * 0.46, label: 'Fac' },
      to:   { x: inspector.x + inspector.w * 0.69, y: inspector.y + inspector.h * 0.64, label: 'Rough' }
    };

    return { compact, win, headerH, vp, outliner, inspector, timeline, objs, rows, tlTrack, frameToX, sockets };
  }

  function hitDccStage(L, pt) {
    if (!L || !pt) return null;
    const { x, y } = pt;
    for (const k of ['mesh', 'rig', 'light']) {
      const o = L.objs[k];
      if (Math.abs(x - o.cx) <= o.rx * 1.28 && Math.abs(y - o.cy) <= o.ry * 1.28) {
        return { zone: 'object', id: k, x: o.cx, y: o.cy };
      }
    }
    for (const r of L.rows) {
      if (x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h) {
        return { zone: 'outliner', id: r.id === 'prop' || r.id === 'root' ? 'rig' : r.id, row: r.id, x: r.x + r.w * 0.5, y: r.y + r.h * 0.5 };
      }
    }
    if (x >= L.inspector.x && x <= L.inspector.x + L.inspector.w && y >= L.inspector.y && y <= L.inspector.y + L.inspector.h) {
      return { zone: 'nodes', id: 'mesh', x: L.sockets.to.x, y: L.sockets.to.y };
    }
    if (x >= L.timeline.x && x <= L.timeline.x + L.timeline.w && y >= L.timeline.y && y <= L.timeline.y + L.timeline.h) {
      const u = clamp01((x - L.tlTrack.x0) / Math.max(1, L.tlTrack.x1 - L.tlTrack.x0));
      return { zone: 'timeline', frame: Math.round(1 + u * 59), x, y: L.tlTrack.y };
    }
    if (x >= L.vp.x && x <= L.vp.x + L.vp.w && y >= L.vp.y && y <= L.vp.y + L.vp.h) {
      return { zone: 'viewport', x, y };
    }
    return null;
  }

  /* ------------------------------------------------------------------
     2D Screen-Space DCC Overlay Primitives
     ------------------------------------------------------------------ */
  function drawCornerBrackets(c, x, y, w, h, col, expand = 0, weight = 2.2) {
    const pad = 4 + expand * 5, arm = Math.min(11, Math.min(w, h) * 0.28);
    const x0 = x - w / 2 - pad, y0 = y - h / 2 - pad, x1 = x + w / 2 + pad, y1 = y + h / 2 + pad;
    c.save();
    c.strokeStyle = INK;
    c.lineWidth = weight + 1.8;
    c.lineCap = 'round';
    c.lineJoin = 'round';
    for (const [cx, cy, dx, dy] of [[x0, y0, 1, 1], [x1, y0, -1, 1], [x0, y1, 1, -1], [x1, y1, -1, -1]]) {
      c.beginPath(); c.moveTo(cx, cy + dy * arm); c.lineTo(cx, cy); c.lineTo(cx + dx * arm, cy); c.stroke();
    }
    c.strokeStyle = col;
    c.lineWidth = weight;
    for (const [cx, cy, dx, dy] of [[x0, y0, 1, 1], [x1, y0, -1, 1], [x0, y1, 1, -1], [x1, y1, -1, -1]]) {
      c.beginPath(); c.moveTo(cx, cy + dy * arm); c.lineTo(cx, cy); c.lineTo(cx + dx * arm, cy); c.stroke();
    }
    c.restore();
  }

  function drawRolePill(c, x, y, text, hue, ok = false) {
    c.save();
    c.font = '700 10px ' + fontMono();
    const tw = c.measureText(text).width;
    const pw = tw + (ok ? 24 : 16), ph = 18;
    const px = x - pw / 2, py = y - ph / 2;
    c.fillStyle = '#11151D';
    c.strokeStyle = ok ? OK : hue;
    c.lineWidth = 1.4;
    c.beginPath(); c.roundRect(px, py, pw, ph, 9); c.fill(); c.stroke();
    c.fillStyle = ok ? OK : hue;
    c.beginPath(); c.arc(px + 8, y, 2.8, 0, TAU); c.fill();
    c.fillStyle = '#F8FAFC';
    c.textAlign = 'left';
    c.textBaseline = 'middle';
    c.fillText(text, px + 14, y + 0.5);
    c.restore();
  }

  function drawMechMesh(c, cx, cy, rx, ry, opts = {}) {
    const ghost = !!opts.ghost, col = opts.tint || '#566981', edge = opts.edge || '#9DB2CA';
    const rot = opts.rot || 0, sc = opts.scale || 1;
    c.save();
    c.translate(cx, cy);
    if (rot) c.rotate(rot);
    if (sc !== 1) c.scale(sc, sc);
    const pts = [
      [-rx * 0.72, -ry * 0.78], [rx * 0.68, -ry * 0.82],
      [rx * 0.92, -ry * 0.12],  [rx * 0.66, ry * 0.82],
      [-rx * 0.68, ry * 0.84],  [-rx * 0.94, -ry * 0.08]
    ];
    c.beginPath();
    pts.forEach(([px, py], i) => i ? c.lineTo(px, py) : c.moveTo(px, py));
    c.closePath();
    if (ghost) {
      c.setLineDash([4, 3]);
      c.strokeStyle = 'rgba(255,248,232,.62)';
      c.lineWidth = 1.5;
      c.stroke();
      c.setLineDash([]);
      c.restore();
      return;
    }
    c.fillStyle = opts.lookdev ? '#D97724' : col;
    c.fill();
    // 2.5D bevel plane
    c.fillStyle = opts.lookdev ? '#9A4412' : '#39475A';
    c.beginPath();
    c.moveTo(pts[3][0], pts[3][1]); c.lineTo(pts[4][0], pts[4][1]);
    c.lineTo(pts[5][0], pts[5][1]); c.lineTo(-rx * 0.14, ry * 0.14);
    c.closePath(); c.fill();
    if (opts.lookdev) {
      c.fillStyle = 'rgba(255,244,214,.55)';
      c.beginPath(); c.ellipse(-rx * 0.22, -ry * 0.34, rx * 0.32, ry * 0.16, -0.35, 0, TAU); c.fill();
    }
    c.strokeStyle = opts.selected ? opts.selHue || ROLES.model.hue : '#10161F';
    c.lineWidth = opts.selected ? 2.2 : 1.5;
    c.beginPath();
    pts.forEach(([px, py], i) => i ? c.lineTo(px, py) : c.moveTo(px, py));
    c.closePath(); c.stroke();

    // Subdivision topology lines
    c.strokeStyle = rgba(edge, 0.45);
    c.lineWidth = 1;
    c.beginPath();
    c.moveTo(-rx * 0.90, -ry * 0.08); c.lineTo(rx * 0.90, -ry * 0.12);
    c.moveTo(0, -ry * 0.80); c.lineTo(-rx * 0.05, ry * 0.83);
    c.stroke();

    // Sub-object overlays
    if (opts.comp === 'vertex') {
      const vcol = ROLES.model.hue;
      c.strokeStyle = rgba(vcol, 0.38);
      c.setLineDash([3, 3]);
      c.beginPath(); c.arc(pts[1][0], pts[1][1], rx * 0.56, 0, TAU); c.stroke();
      c.setLineDash([]);
      pts.forEach(([px, py], i) => {
        const hot = i === 1 || i === 2;
        c.fillStyle = hot ? '#FACC15' : '#CBE7FF';
        c.strokeStyle = INK;
        c.lineWidth = 1.2;
        c.beginPath(); c.arc(px, py, hot ? 4.3 : 2.7, 0, TAU); c.fill(); c.stroke();
      });
    } else if (opts.comp === 'edge') {
      c.strokeStyle = '#FACC15';
      c.lineWidth = 3.2;
      c.beginPath(); c.moveTo(pts[5][0], pts[5][1]); c.lineTo(-rx * 0.04, -ry * 0.02); c.lineTo(pts[2][0], pts[2][1]); c.stroke();
    } else if (opts.comp === 'face') {
      c.fillStyle = rgba(ROLES.model.hue, 0.42);
      c.strokeStyle = '#FACC15';
      c.lineWidth = 2;
      c.beginPath();
      c.moveTo(0, -ry * 0.80); c.lineTo(pts[1][0], pts[1][1]); c.lineTo(pts[2][0], pts[2][1]); c.lineTo(-rx * 0.03, -ry * 0.05);
      c.closePath(); c.fill(); c.stroke();
      // Face normal pin
      c.strokeStyle = '#FACC15';
      c.beginPath(); c.moveTo(rx * 0.38, -ry * 0.42); c.lineTo(rx * 0.78, -ry * 0.78); c.stroke();
      c.fillStyle = '#FACC15';
      c.beginPath(); c.arc(rx * 0.78, -ry * 0.78, 2.6, 0, TAU); c.fill();
    }
    c.restore();
  }

  function drawArmRig(c, cx, cy, rx, ry, opts = {}) {
    const bend = opts.bend || 0, ghost = !!opts.ghost;
    const root = [cx - rx * 0.55, cy + ry * 0.58];
    const mid  = [cx - rx * 0.05 + bend * rx * 0.12, cy - ry * 0.06 - bend * ry * 0.25];
    const tip  = [cx + rx * 0.64 - bend * rx * 0.24, cy - ry * 0.58 - bend * ry * 0.42];
    c.save();
    const boneSeg = (a, b) => {
      const dx = b[0] - a[0], dy = b[1] - a[1], nx = -dy * 0.16, ny = dx * 0.16;
      const mx = a[0] + dx * 0.28, my = a[1] + dy * 0.28;
      c.beginPath();
      c.moveTo(a[0], a[1]); c.lineTo(mx + nx, my + ny); c.lineTo(b[0], b[1]); c.lineTo(mx - nx, my - ny);
      c.closePath();
    };
    if (ghost) {
      c.setLineDash([4, 3]);
      c.strokeStyle = 'rgba(255,248,232,.55)';
      c.lineWidth = 1.4;
      boneSeg(root, mid); c.stroke();
      boneSeg(mid, tip); c.stroke();
      c.setLineDash([]);
      c.restore();
      return { root, mid, tip };
    }
    const hue = ROLES.rig.hue;
    for (const [a, b] of [[root, mid], [mid, tip]]) {
      boneSeg(a, b);
      c.fillStyle = opts.selected ? '#A78BFA' : '#64748B';
      c.fill();
      c.strokeStyle = opts.selected ? '#F8FAFC' : '#0F172A';
      c.lineWidth = 1.5;
      c.stroke();
    }
    for (const [jx, jy] of [root, mid, tip]) {
      c.fillStyle = opts.selected ? '#FACC15' : '#E2E8F0';
      c.strokeStyle = INK;
      c.lineWidth = 1.3;
      c.beginPath(); c.arc(jx, jy, 3.6, 0, TAU); c.fill(); c.stroke();
    }
    // IK diamond control at tip
    const dr = opts.comp === 'bone' || opts.selected ? 7.5 : 5.5;
    c.fillStyle = rgba(hue, 0.28);
    c.strokeStyle = opts.comp === 'bone' ? '#FACC15' : hue;
    c.lineWidth = 1.8;
    c.beginPath();
    c.moveTo(tip[0], tip[1] - dr); c.lineTo(tip[0] + dr, tip[1]);
    c.lineTo(tip[0], tip[1] + dr); c.lineTo(tip[0] - dr, tip[1]);
    c.closePath(); c.fill(); c.stroke();
    if (opts.comp === 'bone') {
      c.setLineDash([3, 3]);
      c.strokeStyle = '#C4B5FD';
      c.beginPath(); c.moveTo(mid[0], mid[1]); c.lineTo(mid[0] - rx * 0.52, mid[1] - ry * 0.48); c.stroke();
      c.setLineDash([]);
    }
    c.restore();
    return { root, mid, tip };
  }

  function drawRimLight(c, cx, cy, rx, ry, opts = {}) {
    if (opts.hidden) return;
    c.save();
    c.translate(cx, cy);
    const hue = ROLES.lookdev.hue;
    c.strokeStyle = opts.selected ? '#FDE047' : hue;
    c.fillStyle = rgba(hue, opts.selected ? 0.34 : 0.18);
    c.lineWidth = 1.6;
    c.beginPath(); c.roundRect(-rx * 0.55, -ry * 0.45, rx * 1.1, ry * 0.9, 4); c.fill(); c.stroke();
    c.strokeStyle = rgba('#FDE047', 0.45);
    c.setLineDash([3, 3]);
    for (const k of [-0.35, 0, 0.35]) {
      c.beginPath(); c.moveTo(rx * 0.55, ry * k); c.lineTo(rx * 1.35, ry * (k + 0.55)); c.stroke();
    }
    c.setLineDash([]);
    c.restore();
  }

  function drawOrientGizmo(c, x, y, r, yaw = 0) {
    c.save();
    c.translate(x, y);
    const axes = [
      { lbl: 'X', col: AXIS_X, a: yaw },
      { lbl: 'Z', col: AXIS_Z, a: yaw + Math.PI * 0.5 },
      { lbl: 'Y', col: AXIS_Y, a: -Math.PI * 0.5 }
    ];
    for (const ax of axes) {
      const px = ax.lbl === 'Y' ? 0 : Math.cos(ax.a) * r;
      const py = ax.lbl === 'Y' ? -r * 0.88 : Math.sin(ax.a) * r * 0.48;
      c.strokeStyle = ax.col;
      c.lineWidth = 1.8;
      c.beginPath(); c.moveTo(0, 0); c.lineTo(px, py); c.stroke();
      c.fillStyle = ax.col;
      c.beginPath(); c.arc(px, py, 4.2, 0, TAU); c.fill();
    }
    c.restore();
  }

  /* ------------------------------------------------------------------
     Core Deterministic Renderer for DCC Operations + 5-Tier Arbitration
     ------------------------------------------------------------------ */
  function renderDccStage(c, actors, w, h, state, t, dt) {
    const L = dccStageLayout(w, h);
    const op = state.op || 'pick';
    const sub = state.sub || (op === 'gizmo' ? 'translate' : op === 'marquee' ? 'box' : 'object');
    const guard = state.guard || 'normal'; // 'normal' | 'yield' | 'capture'
    const selTarget = state.target || (op === 'pick' && sub === 'bone' ? 'rig' : 'mesh');
    const still = typeof prefersReducedComicMotion === 'function' && prefersReducedComicMotion();
    const cyc = still ? 0.54 : ((t / 3.2) % 1 + 1) % 1;

    // 1. Host DCC Window Frame & Panels (Untouched host layer)
    c.save();
    c.fillStyle = PANEL;
    c.strokeStyle = INK;
    c.lineWidth = 1.6;
    c.beginPath(); c.roundRect(L.win.x, L.win.y, L.win.w, L.win.h, 7); c.fill(); c.stroke();

    // Header bar
    c.fillStyle = '#161B22';
    c.beginPath(); c.roundRect(L.win.x + 1, L.win.y + 1, L.win.w - 2, L.headerH, [6, 6, 0, 0]); c.fill();
    for (let i = 0; i < 3; i++) {
      c.fillStyle = ['#F87171', '#FBBF24', '#34D399'][i];
      c.beginPath(); c.arc(L.win.x + 12 + i * 10, L.win.y + L.headerH * 0.5, 2.6, 0, TAU); c.fill();
    }
    c.fillStyle = '#CBD5E1';
    c.font = '600 10px ' + fontMono();
    c.textAlign = 'left';
    c.textBaseline = 'middle';
    const modeTitle = op === 'nodes' ? 'Shader / GeoNodes' : op === 'gizmo' ? `Transform · ${sub}` : `Scene View · ${sub}`;
    if (!L.compact) c.fillText(`DCC Studio — ${modeTitle}`, L.win.x + 44, L.win.y + L.headerH * 0.5 + 0.5);

    // 3D Viewport background & perspective floor grid
    c.fillStyle = SLATE;
    c.fillRect(L.vp.x + 1, L.vp.y, L.vp.w - 1, L.vp.h);
    const camYaw = op === 'camera' && guard === 'normal' ? Math.sin(cyc * TAU) * 0.42 : 0;
    const camShift = camYaw * L.vp.w * 0.08;
    c.save();
    c.beginPath(); c.rect(L.vp.x + 1, L.vp.y, L.vp.w - 1, L.vp.h); c.clip();
    const gy0 = L.vp.y + L.vp.h * 0.36, gy1 = L.vp.y + L.vp.h - 4, gcx = L.vp.x + L.vp.w * 0.48 + camShift;
    c.strokeStyle = GRID;
    c.lineWidth = 1;
    for (let i = -5; i <= 5; i++) {
      c.beginPath();
      c.moveTo(gcx + i * L.vp.w * 0.065, gy0);
      c.lineTo(gcx + i * L.vp.w * 0.145, gy1);
      c.stroke();
    }
    for (let j = 0; j <= 5; j++) {
      const v = j / 5, yy = lerp(gy0, gy1, v * v * 0.65 + v * 0.35);
      c.beginPath(); c.moveTo(L.vp.x + 4, yy); c.lineTo(L.vp.x + L.vp.w - 4, yy); c.stroke();
    }
    drawOrientGizmo(c, L.vp.x + L.vp.w - 24, L.vp.y + 24, 13, 0.55 + camYaw * 1.8);

    // Compute live scene state (pre-transform vs transformed)
    const actAmt = guard === 'normal' ? smooth((cyc - 0.24) / 0.42) : guard === 'yield' ? 0.35 : 0;
    const verified = guard === 'normal' && cyc >= 0.72;
    const dxMesh = op === 'gizmo' && sub === 'translate' ? actAmt * L.objs.mesh.rx * 0.72 : camShift * 0.55;
    const rotMesh = op === 'gizmo' && sub === 'rotate' ? actAmt * (35 * Math.PI / 180) : 0;
    const scMesh = op === 'gizmo' && sub === 'scale' ? 1 + actAmt * 0.26 : 1;
    const rigBend = op === 'timeline' ? pulse(cyc, 0.18, 0.56, 0.88, 1.0) * 0.85 : 0;
    const lightHidden = op === 'outliner' && cyc > 0.28 && cyc < 0.62 && guard === 'normal';

    // Ghost baseline before solid object during Gizmo transform
    if (op === 'gizmo' && guard !== 'capture' && actAmt > 0.04) {
      drawMechMesh(c, L.objs.mesh.cx, L.objs.mesh.cy, L.objs.mesh.rx, L.objs.mesh.ry, { ghost: true });
    }
    if (op === 'timeline' && guard !== 'capture' && rigBend > 0.05) {
      drawArmRig(c, L.objs.rig.cx, L.objs.rig.cy, L.objs.rig.rx, L.objs.rig.ry, { ghost: true, bend: 0 });
    }

    const meshSelected = guard !== 'capture' && (
      (op === 'pick' && selTarget === 'mesh') ||
      (op === 'marquee' && cyc > 0.32) ||
      op === 'gizmo' || op === 'nodes'
    );
    const rigSelected = guard !== 'capture' && (
      (op === 'pick' && (selTarget === 'rig' || sub === 'bone')) ||
      (op === 'marquee' && cyc > 0.46) ||
      op === 'timeline'
    );
    const lightSelected = guard !== 'capture' && (
      (op === 'pick' && selTarget === 'light') ||
      (op === 'marquee' && cyc > 0.24)
    );

    drawRimLight(c, L.objs.light.cx + camShift * 0.3, L.objs.light.cy, L.objs.light.rx, L.objs.light.ry, {
      selected: lightSelected && cyc > 0.34, hidden: lightHidden
    });
    drawMechMesh(c, L.objs.mesh.cx + dxMesh, L.objs.mesh.cy, L.objs.mesh.rx, L.objs.mesh.ry, {
      selected: meshSelected && cyc > 0.34,
      selHue: op === 'nodes' ? ROLES.lookdev.hue : ROLES.model.hue,
      comp: op === 'pick' && selTarget === 'mesh' && guard !== 'capture' && cyc > 0.34 ? sub : 'object',
      rot: rotMesh,
      scale: scMesh,
      lookdev: op === 'nodes' && cyc > 0.56
    });
    const rigPts = drawArmRig(c, L.objs.rig.cx + camShift * 0.45, L.objs.rig.cy, L.objs.rig.rx, L.objs.rig.ry, {
      selected: rigSelected && cyc > 0.34,
      comp: op === 'pick' && (selTarget === 'rig' || sub === 'bone') && guard !== 'capture' && cyc > 0.34 ? 'bone' : 'object',
      bend: rigBend
    });
    c.restore(); // end viewport clip

    // Outliner & Inspector panels
    c.strokeStyle = '#334155';
    c.lineWidth = 1;
    c.beginPath();
    c.moveTo(L.outliner.x, L.outliner.y); c.lineTo(L.outliner.x, L.timeline.y);
    c.moveTo(L.inspector.x, L.inspector.y); c.lineTo(L.inspector.x + L.inspector.w, L.inspector.y);
    c.moveTo(L.timeline.x, L.timeline.y); c.lineTo(L.timeline.x + L.timeline.w, L.timeline.y);
    c.stroke();

    c.fillStyle = MUTED;
    c.font = '700 9.5px ' + fontMono();
    c.textAlign = 'left';
    c.fillText('OUTLINER', L.outliner.x + 8, L.outliner.y + 12);
    L.rows.forEach((r, idx) => {
      const activeRow = guard !== 'capture' && (
        (op === 'pick' && r.id === selTarget && cyc > 0.36) ||
        (op === 'marquee' && ['mesh', 'rig'].includes(r.id) && cyc > 0.48) ||
        (op === 'outliner' && (r.id === 'prop' || (r.id === 'rig' && cyc > 0.52)))
      );
      if (activeRow) {
        c.fillStyle = rgba(op === 'outliner' ? ROLES.rig.hue : ROLES.model.hue, 0.24);
        c.beginPath(); c.roundRect(r.x, r.y, r.w, r.h, 3); c.fill();
      }
      const indent = r.depth * 10 + (op === 'outliner' && r.id === 'prop' && cyc > 0.62 && guard !== 'capture' ? 12 : 0);
      c.fillStyle = activeRow ? '#F8FAFC' : '#CBD5E1';
      c.font = '600 9.5px ' + fontMono();
      c.fillText((idx === 0 ? '▾ ' : '├─ ') + r.label, r.x + 4 + indent, r.y + r.h * 0.55);
      // Visibility dot
      c.fillStyle = lightHidden && idx === 0 ? '#475569' : '#94A3B8';
      c.beginPath(); c.arc(r.x + r.w - 7, r.y + r.h * 0.5, 2.3, 0, TAU); c.fill();
    });

    // Lower-right Inspector: Node Graph in 'nodes' mode, Channel Box otherwise
    c.fillStyle = MUTED;
    c.font = '700 9.5px ' + fontMono();
    c.fillText(op === 'nodes' ? 'SHADER GRAPH' : 'CHANNELS', L.inspector.x + 8, L.inspector.y + 12);
    if (op === 'nodes') {
      const n1 = { x: L.inspector.x + 8, y: L.inspector.y + 22, w: L.inspector.w * 0.36, h: L.inspector.h - 32 };
      const n2 = { x: L.inspector.x + L.inspector.w * 0.56, y: L.inspector.y + 24, w: L.inspector.w * 0.38, h: L.inspector.h - 34 };
      for (const [nd, ttl, hdr] of [[n1, 'Noise', '#0284C7'], [n2, 'BSDF', '#EA580C']]) {
        c.fillStyle = '#18202A'; c.strokeStyle = '#475569'; c.lineWidth = 1.1;
        c.beginPath(); c.roundRect(nd.x, nd.y, nd.w, nd.h, 4); c.fill(); c.stroke();
        c.fillStyle = hdr;
        c.beginPath(); c.roundRect(nd.x + 1, nd.y + 1, nd.w - 2, 13, [3, 3, 0, 0]); c.fill();
        c.fillStyle = '#FFF'; c.font = '700 8.5px ' + fontMono();
        c.fillText(ttl, nd.x + 5, nd.y + 8);
      }
      L.sockets.from.x = n1.x + n1.w; L.sockets.from.y = n1.y + n1.h * 0.56;
      L.sockets.to.x = n2.x;         L.sockets.to.y = n2.y + n2.h * 0.66;
      for (const sk of [L.sockets.from, L.sockets.to]) {
        c.fillStyle = '#FBBF24'; c.strokeStyle = INK; c.lineWidth = 1.2;
        c.beginPath(); c.arc(sk.x, sk.y, 3.8, 0, TAU); c.fill(); c.stroke();
      }
      if (cyc > 0.52 && guard !== 'capture') {
        c.strokeStyle = ROLES.lookdev.hue; c.lineWidth = 2.2;
        c.beginPath();
        c.moveTo(L.sockets.from.x, L.sockets.from.y);
        c.bezierCurveTo(L.sockets.from.x + 18, L.sockets.from.y, L.sockets.to.x - 18, L.sockets.to.y, L.sockets.to.x, L.sockets.to.y);
        c.stroke();
      }
    } else {
      const chRows = [
        ['Mode', op === 'camera' ? 'Camera' : sub],
        ['Tx', op === 'gizmo' && sub === 'translate' ? `+${(0.48 * actAmt).toFixed(2)}m` : '0.00m'],
        ['Rz', op === 'gizmo' && sub === 'rotate' ? `+${(35 * actAmt).toFixed(1)}°` : op === 'timeline' ? `${(42 * rigBend).toFixed(0)}°` : '0.0°'],
        ['Scale', op === 'gizmo' && sub === 'scale' ? `${(1 + 0.26 * actAmt).toFixed(2)}×` : '1.00×']
      ];
      const chH = Math.max(14, Math.min(19, (L.inspector.h - 22) / 4));
      chRows.forEach(([k, val], i) => {
        const yy = L.inspector.y + 21 + i * chH;
        c.fillStyle = '#94A3B8'; c.font = '600 9px ' + fontMono(); c.textAlign = 'left';
        c.fillText(k, L.inspector.x + 8, yy + chH * 0.5);
        const hot = guard !== 'capture' && ((op === 'gizmo' && ((sub === 'translate' && i === 1) || (sub === 'rotate' && i === 2) || (sub === 'scale' && i === 3))) || (op === 'pick' && i === 0));
        c.fillStyle = hot ? '#FDE047' : '#E2E8F0';
        c.textAlign = 'right';
        c.fillText(val, L.inspector.x + L.inspector.w - 8, yy + chH * 0.5);
      });
    }

    // Bottom Timeline bar
    c.fillStyle = '#181E27';
    c.fillRect(L.timeline.x + 1, L.timeline.y + 1, L.timeline.w - 2, L.timeline.h - 2);
    c.strokeStyle = '#334155';
    c.lineWidth = 1.2;
    c.beginPath(); c.moveTo(L.tlTrack.x0, L.tlTrack.y); c.lineTo(L.tlTrack.x1, L.tlTrack.y); c.stroke();
    c.textAlign = 'center';
    c.font = '600 8.5px ' + fontMono();
    for (const f of [1, 12, 24, 36, 42, 60]) {
      const fx = L.frameToX(f);
      c.strokeStyle = '#475569';
      c.beginPath(); c.moveTo(fx, L.tlTrack.y - 5); c.lineTo(fx, L.tlTrack.y + 5); c.stroke();
      c.fillStyle = f === 42 && op === 'timeline' ? '#FDA4AF' : '#64748B';
      c.fillText('f' + String(f).padStart(2, '0'), fx, L.timeline.y + 11);
    }
    const curFrame = op === 'timeline' ? Math.round(lerp(8, 42, smooth(cyc / 0.52))) : (state.scrubFrame || 24);
    const playX = L.frameToX(curFrame);
    c.strokeStyle = '#38BDF8';
    c.lineWidth = 1.5;
    c.beginPath(); c.moveTo(playX, L.timeline.y + 4); c.lineTo(playX, L.timeline.y + L.timeline.h - 4); c.stroke();
    // Existing keyframe diamonds
    const keys = op === 'timeline' && cyc > 0.54 && guard !== 'capture' ? [1, 24, 42] : [1, 24];
    for (const kf of keys) {
      const kx = L.frameToX(kf), ky = L.tlTrack.y, kr = kf === 42 ? 5.2 : 3.8;
      c.fillStyle = kf === 42 ? ROLES.anim.hue : '#FBBF24';
      c.strokeStyle = INK;
      c.lineWidth = 1.2;
      c.beginPath(); c.moveTo(kx, ky - kr); c.lineTo(kx + kr, ky); c.lineTo(kx, ky + kr); c.lineTo(kx - kr, ky); c.closePath();
      c.fill(); c.stroke();
    }
    c.restore();

    /* ----------------------------------------------------------------
       P0 CAPTURE GATE: Zero overlay pixels inside host window!
       ---------------------------------------------------------------- */
    if (guard === 'capture') {
      // Only two outer-margin shutter corners outside L.win; zero Voxy, zero reticles, zero tags.
      c.save();
      c.strokeStyle = ROLES.lead.hue;
      c.lineWidth = 2.2;
      for (const [sx, sy, dx, dy] of [
        [L.win.x - 5, L.win.y - 5, 1, 1],
        [L.win.x + L.win.w + 5, L.win.y + L.win.h + 5, -1, -1]
      ]) {
        c.beginPath(); c.moveTo(sx, sy + dy * 10); c.lineTo(sx, sy); c.lineTo(sx + dx * 10, sy); c.stroke();
      }
      c.restore();
      return {
        layout: L, priority: 'P0_CAPTURE_0PX', overlayCount: 0,
        activeRole: 'lead', eyeTarget: null, verified: false, mutatesScene: false
      };
    }

    /* ----------------------------------------------------------------
       Determine Specialist Role, Target Point, and Overlay Primitives
       ---------------------------------------------------------------- */
    const specRole = {
      pick: selTarget === 'rig' || sub === 'bone' ? 'rig' : selTarget === 'light' ? 'lookdev' : 'model',
      marquee: 'model',
      gizmo: sub === 'rotate' ? 'rig' : 'model',
      outliner: 'rig',
      nodes: 'lookdev',
      timeline: 'anim',
      camera: 'lead'
    }[op] || 'model';
    const hue = ROLES[specRole].hue;
    const mutatesScene = op !== 'camera';

    // Top Bezel Lead Orchestrator Ear-Tab
    const lead = actors.lead;
    const tabX = L.win.x + Math.max(36, Math.min(82, L.win.w * 0.14));
    const pillText = guard === 'yield' ? (L.compact ? 'Paused' : 'Paused · 你在操作')
      : op === 'camera' ? (L.compact ? 'Camera · 只读' : 'Camera · 仅观察视角')
      : (L.compact ? `→ Voxy·${ROLES[specRole].name}` : `Dispatch → Voxy·${ROLES[specRole].name}`);
    c.save();
    c.font = '600 10px ' + fontSans();
    const pillW = Math.min(L.win.w - 68, Math.max(96, c.measureText(pillText).width + 28));
    const tabW = 36 + pillW + 14, tabH = L.compact ? 24 : 28;
    edgeTab(c, tabX + tabW * 0.38, L.win.y, tabW, tabH, '#111318', 8);
    c.fillStyle = '#1B1E25';
    c.strokeStyle = guard === 'yield' ? '#94A3B8' : hue;
    c.lineWidth = 1;
    c.beginPath(); c.roundRect(tabX + 18, L.win.y - tabH * 0.5 - 8, pillW, 17, 8.5); c.fill(); c.stroke();
    c.fillStyle = guard === 'yield' ? '#94A3B8' : hue;
    c.beginPath(); c.arc(tabX + 26, L.win.y - tabH * 0.5 + 0.5, 2.6, 0, TAU); c.fill();
    c.fillStyle = '#F8FAFC';
    c.textAlign = 'left';
    c.textBaseline = 'middle';
    c.fillText(pillText, tabX + 33, L.win.y - tabH * 0.5 + 1);

    lead.r = L.compact ? 10 : 12;
    lead.x = tabX;
    lead.y = L.win.y - 1;
    lead.hands = 'none';
    lead.alpha = guard === 'yield' ? 0.65 : 1;
    lead.expr = guard === 'yield' ? 'closed' : verified ? 'happy' : 'focus';
    lead.look = { x: 0.35, y: 0.45 };
    lead.update(dt);
    lead.draw(c);
    circlePaw(c, lead.x - lead.r * 0.72, L.win.y - 2.5, lead.r * 0.28, { shadow: false });
    circlePaw(c, lead.x + lead.r * 0.72, L.win.y - 2.5, lead.r * 0.28, { shadow: false });
    c.restore();

    // Specialist placement + target computation (Safe stand-off: never occludes target center!)
    const worker = actors.worker;
    worker.hue = hue;
    worker.side = typeof sideOf === 'function' ? sideOf(hue) : '#1E3A8A';
    worker.crown = specRole === 'lead';
    const r = Math.max(16, Math.min(28, L.vp.h * 0.125, L.vp.w * 0.085));
    worker.r = r;

    let wx = L.vp.x + L.vp.w * 0.54, wy = L.vp.y + L.vp.h * 0.80;
    let eyeTarget = { x: L.objs.mesh.cx, y: L.objs.mesh.cy };
    let pawL = null, pawR = null, overlayCount = 1;

    if (op === 'pick') {
      const o = L.objs[selTarget] || L.objs.mesh;
      const contactPt = selTarget === 'rig' ? { x: rigPts.tip[0] + 10, y: rigPts.tip[1] + 8 }
        : { x: o.cx + o.rx * 0.88, y: o.cy - o.ry * 0.62 };
      wx = clamp(contactPt.x + r * 1.95, L.vp.x + r * 1.4, L.vp.x + L.vp.w - r * 1.4);
      wy = clamp(contactPt.y + r * 1.75, L.vp.y + r * 2.4, L.vp.y + L.vp.h - 10);
      eyeTarget = { x: o.cx, y: o.cy };

      if (guard === 'normal') {
        const approach = smooth((cyc - 0.14) / 0.22);
        const hit = pulse(cyc, 0.30, 0.38, 0.58, 0.74);
        const startX = wx - r * 0.95, startY = wy - r * 0.45;
        pawL = {
          x: lerp(startX, contactPt.x, approach),
          y: lerp(startY, contactPt.y, approach),
          tx: startX - contactPt.x, ty: startY - contactPt.y,
          smear: cyc > 0.15 && cyc < 0.34 ? 0.88 : 0,
          slam: hit
        };
        if (cyc > 0.32) {
          drawCornerBrackets(c, o.cx, o.cy, o.rx * 1.9, o.ry * 1.85, hue, 1 - smooth((cyc - 0.32) / 0.14));
          comicImpact(c, contactPt.x, contactPt.y, 15, hue, pulse(cyc, 0.32, 0.38, 0.48, 0.60));
          const tag = verified ? `${o.name} · ${sub} ✓` : `Voxy·${ROLES[specRole].name} · ${sub}`;
          drawRolePill(c, o.cx, o.cy - o.ry - 16, tag, hue, verified);
          overlayCount += 2;
        }
      }
    } else if (op === 'marquee') {
      const x0 = L.vp.x + L.vp.w * 0.12, y0 = L.vp.y + L.vp.h * 0.16;
      const prog = guard === 'normal' ? smooth((cyc - 0.10) / 0.48) : 0.45;
      const x1 = lerp(x0 + 24, L.vp.x + L.vp.w * 0.83, prog);
      const y1 = lerp(y0 + 20, L.vp.y + L.vp.h * 0.76, prog);
      wx = L.vp.x + L.vp.w * 0.84;
      wy = L.vp.y + L.vp.h * 0.90;
      eyeTarget = { x: x1, y: y1 };

      c.save();
      c.fillStyle = rgba(hue, 0.11);
      c.strokeStyle = hue;
      c.lineWidth = 1.8;
      c.setLineDash([5, 4]);
      if (sub === 'lasso') {
        c.beginPath();
        c.moveTo(x0, y0 + 18);
        c.bezierCurveTo((x0 + x1) * 0.5, y0 - 16, x1 + 14, (y0 + y1) * 0.45, x1, y1);
        c.bezierCurveTo((x0 + x1) * 0.55, y1 + 18, x0 - 12, (y0 + y1) * 0.65, x0, y0 + 18);
        c.closePath(); c.fill(); c.stroke();
      } else {
        c.fillRect(x0, y0, x1 - x0, y1 - y0);
        c.strokeRect(x0, y0, x1 - x0, y1 - y0);
      }
      c.setLineDash([]);
      c.restore();
      overlayCount += 1;

      const hits = [['light', 0.24], ['mesh', 0.34], ['rig', 0.46]].filter(([, th]) => cyc > th);
      hits.forEach(([id], idx) => {
        const o = L.objs[id];
        drawCornerBrackets(c, o.cx, o.cy, o.rx * 1.8, o.ry * 1.8, hue, 0, 1.8);
        drawRolePill(c, o.cx, o.cy - o.ry - 14, `#${idx + 1}`, hue, verified);
      });
      if (hits.length) {
        drawRolePill(c, (x0 + x1) * 0.5, y0 - 11, verified ? `+${hits.length} objects ✓` : `${sub === 'lasso' ? 'Lasso' : 'Box'} +${hits.length}`, hue, verified);
      }
      if (guard === 'normal') {
        pawL = { x: x0, y: y0, smear: 0, slam: 0.4 };
        pawR = { x: x1, y: y1, tx: -34, ty: -22, smear: cyc > 0.12 && cyc < 0.56 ? 0.85 : 0, slam: cyc >= 0.56 ? 0.55 : 0 };
      }
    } else if (op === 'gizmo') {
      const baseCx = L.objs.mesh.cx, baseCy = L.objs.mesh.cy;
      const curCx = baseCx + dxMesh, curCy = baseCy;
      wx = L.vp.x + L.vp.w * 0.80;
      wy = L.vp.y + L.vp.h * 0.86;

      c.save();
      if (sub === 'translate') {
        const tipX = curCx + L.objs.mesh.rx * 1.35;
        // Axis arrows
        c.strokeStyle = AXIS_Y; c.lineWidth = 2;
        c.beginPath(); c.moveTo(curCx, curCy); c.lineTo(curCx, curCy - L.objs.mesh.ry * 1.25); c.stroke();
        c.strokeStyle = AXIS_X; c.lineWidth = 3;
        c.beginPath(); c.moveTo(baseCx, baseCy); c.lineTo(tipX, curCy); c.stroke();
        c.fillStyle = AXIS_X;
        c.beginPath(); c.moveTo(tipX + 8, curCy); c.lineTo(tipX - 3, curCy - 5); c.lineTo(tipX - 3, curCy + 5); c.closePath(); c.fill();
        eyeTarget = { x: tipX, y: curCy };
        if (guard === 'normal') {
          pawL = { x: tipX + 3, y: curCy + 4, tx: -28, ty: 0, smear: cyc > 0.24 && cyc < 0.62 ? 0.72 : 0, slam: 0.55 };
        }
        drawRolePill(c, (baseCx + curCx) * 0.5, curCy - L.objs.mesh.ry - 18, verified ? 'ΔX +0.48m ✓' : `ΔX +${(0.48 * actAmt).toFixed(2)}m`, AXIS_X, verified);
      } else if (sub === 'rotate') {
        const rad = L.objs.mesh.rx * 1.28, a0 = -Math.PI * 0.45, a1 = a0 + rotMesh;
        c.fillStyle = rgba('#FACC15', 0.18);
        c.beginPath(); c.moveTo(baseCx, baseCy); c.arc(baseCx, baseCy, rad, a0, a1); c.closePath(); c.fill();
        c.strokeStyle = '#FACC15'; c.lineWidth = 2.4;
        c.beginPath(); c.arc(baseCx, baseCy, rad, 0, TAU); c.stroke();
        // 15 deg snap ticks
        for (let i = 0; i < 12; i++) {
          const a = (i / 12) * TAU;
          c.beginPath(); c.moveTo(baseCx + Math.cos(a) * (rad - 4), baseCy + Math.sin(a) * (rad - 4));
          c.lineTo(baseCx + Math.cos(a) * (rad + 3), baseCy + Math.sin(a) * (rad + 3)); c.stroke();
        }
        const hx = baseCx + Math.cos(a1) * rad, hy = baseCy + Math.sin(a1) * rad;
        eyeTarget = { x: hx, y: hy };
        if (guard === 'normal') pawL = { x: hx, y: hy, tx: -18, ty: -18, smear: cyc > 0.24 && cyc < 0.62 ? 0.76 : 0, slam: 0.5 };
        drawRolePill(c, baseCx, baseCy - rad - 14, verified ? 'ΔRz +35.0° (15° snap) ✓' : `ΔRz +${(35 * actAmt).toFixed(1)}°`, hue, verified);
      } else {
        const sx = baseCx + L.objs.mesh.rx * scMesh * 1.12, sy = baseCy - L.objs.mesh.ry * scMesh * 0.92;
        c.strokeStyle = '#38BDF8'; c.lineWidth = 2.2;
        c.beginPath(); c.moveTo(baseCx, baseCy); c.lineTo(sx, sy); c.stroke();
        c.fillStyle = '#38BDF8'; c.strokeStyle = INK; c.lineWidth = 1.4;
        c.fillRect(sx - 4.5, sy - 4.5, 9, 9); c.strokeRect(sx - 4.5, sy - 4.5, 9, 9);
        eyeTarget = { x: sx, y: sy };
        if (guard === 'normal') pawL = { x: sx + 4, y: sy + 3, tx: -18, ty: 16, smear: cyc > 0.24 && cyc < 0.62 ? 0.7 : 0, slam: 0.5 };
        drawRolePill(c, baseCx, baseCy - L.objs.mesh.ry * 1.45, verified ? 'Scale 1.26× · Pivot ✓' : `Scale ${(1 + 0.26 * actAmt).toFixed(2)}×`, '#38BDF8', verified);
      }
      c.restore();
      overlayCount += 2;
    } else if (op === 'outliner') {
      const rSrc = L.rows[3], rDst = L.rows[2];
      wx = L.vp.x + L.vp.w - r * 1.45;
      wy = L.outliner.y + L.outliner.h + r * 0.65;
      const dragP = guard === 'normal' ? smooth((cyc - 0.22) / 0.40) : 0.4;
      const curY = lerp(rSrc.y + rSrc.h * 0.5, rDst.y + rDst.h * 0.85, dragP);
      eyeTarget = { x: rDst.x + rDst.w * 0.45, y: curY };

      c.save();
      c.strokeStyle = hue; c.lineWidth = 2;
      c.beginPath(); c.moveTo(rDst.x + 12, rDst.y + rDst.h); c.lineTo(rDst.x + rDst.w - 6, rDst.y + rDst.h); c.stroke();
      if (cyc > 0.20 && cyc < 0.68) {
        c.translate(rSrc.x + rSrc.w * 0.46, curY);
        c.rotate(-0.05);
        c.fillStyle = PAPER; c.strokeStyle = INK; c.lineWidth = 1.3;
        c.beginPath(); c.roundRect(-42, -9, 84, 18, 4); c.fill(); c.stroke();
        c.fillStyle = INK; c.font = '700 9px ' + fontMono(); c.textAlign = 'center'; c.textBaseline = 'middle';
        c.fillText('↳ Sword_Prop', 0, 0.5);
      }
      c.restore();
      drawRolePill(c, L.vp.x + L.vp.w * 0.66, L.outliner.y + 18, verified ? 'Parented → Arm_IK.L ✓' : 'Reparenting…', hue, verified);
      if (guard === 'normal') {
        pawR = { x: rSrc.x + 10, y: curY, tx: 0, ty: 22, smear: cyc > 0.22 && cyc < 0.60 ? 0.72 : 0, slam: 0.45 };
      }
      overlayCount += 2;
    } else if (op === 'nodes') {
      const a = L.sockets.from, b = L.sockets.to;
      const prog = guard === 'normal' ? smooth((cyc - 0.14) / 0.40) : 0.5;
      const tipX = lerp(a.x, b.x, prog), tipY = lerp(a.y, b.y, prog);
      wx = L.vp.x + L.vp.w - r * 1.5;
      wy = L.inspector.y + L.inspector.h * 0.74;
      eyeTarget = { x: tipX, y: tipY };

      c.save();
      c.strokeStyle = hue; c.lineWidth = 2.6;
      c.beginPath();
      c.moveTo(a.x, a.y);
      c.bezierCurveTo(lerp(a.x, tipX, 0.55) + 12, a.y, lerp(a.x, tipX, 0.45) - 12, tipY, tipX, tipY);
      c.stroke();
      if (cyc > 0.50 && cyc < 0.72) comicImpact(c, b.x, b.y, 13, '#FDE047', pulse(cyc, 0.50, 0.56, 0.64, 0.72));
      c.restore();
      drawRolePill(c, L.objs.mesh.cx, L.objs.mesh.cy - L.objs.mesh.ry - 16, verified ? 'Shader Roughness ✓' : 'Wiring Fac → Rough', hue, verified);
      if (guard === 'normal') {
        pawL = { x: a.x - 3, y: a.y + 4, smear: 0, slam: 0.35 };
        pawR = { x: tipX, y: tipY, tx: a.x - tipX, ty: a.y - tipY, smear: cyc > 0.16 && cyc < 0.52 ? 0.86 : 0, slam: cyc >= 0.52 ? 0.6 : 0 };
      }
      overlayCount += 2;
    } else if (op === 'timeline') {
      const targetX = L.frameToX(42);
      const curX = L.frameToX(curFrame);
      wx = clamp(targetX + r * 1.65, L.win.x + r * 2, L.win.x + L.win.w - r * 1.5);
      wy = L.timeline.y - 3;
      eyeTarget = { x: curX, y: L.tlTrack.y };
      const stampHit = pulse(cyc, 0.50, 0.58, 0.68, 0.80);
      if (stampHit > 0.05) comicImpact(c, targetX, L.tlTrack.y - 4, 18, hue, stampHit);
      drawRolePill(c, targetX, L.timeline.y - 16, verified ? '◆ Keyed f42 · Auto ✓' : `Scrub f${String(curFrame).padStart(2, '0')}`, hue, verified);
      if (guard === 'normal') {
        pawL = {
          x: curX, y: L.tlTrack.y - 4 - (cyc > 0.42 && cyc < 0.52 ? 12 : 0),
          tx: -28, ty: cyc > 0.50 ? -24 : 0,
          smear: (cyc > 0.08 && cyc < 0.42) || (cyc > 0.50 && cyc < 0.58) ? 0.82 : 0,
          slam: stampHit
        };
      }
      overlayCount += 2;
    } else if (op === 'camera') {
      const ocx = L.vp.x + L.vp.w * 0.48, ocy = L.vp.y + L.vp.h * 0.52;
      const rx = L.vp.w * 0.30, ry = L.vp.h * 0.25;
      const ang = cyc * TAU;
      const px = ocx + Math.cos(ang) * rx, py = ocy + Math.sin(ang) * ry;
      wx = L.vp.x + L.vp.w * 0.84;
      wy = L.vp.y + L.vp.h * 0.84;
      eyeTarget = { x: px, y: py };

      c.save();
      c.strokeStyle = 'rgba(148,163,184,.58)';
      c.lineWidth = 1.6;
      c.setLineDash([6, 5]);
      c.beginPath(); c.ellipse(ocx, ocy, rx, ry, 0, 0, TAU); c.stroke();
      c.setLineDash([]);
      c.restore();
      drawRolePill(c, ocx, L.vp.y + 18, 'Camera Orbit · 0 场景改动', '#38BDF8', false);
      if (guard === 'normal') {
        pawL = { x: px, y: py, tx: Math.sin(ang) * 26, ty: -Math.cos(ang) * 18, smear: 0.74, slam: 0 };
      }
      overlayCount += 1;
    }

    /* ----------------------------------------------------------------
       P1 YIELD vs P2 ACTIVE TOOL GAZE + P4 COLLAR OUTFIT ARBITRATION
       ---------------------------------------------------------------- */
    worker.x = wx;
    worker.y = wy;
    if (guard === 'yield') {
      worker.alpha = 0.52;
      worker.expr = 'closed';
      worker.mouth = 'rest';
      worker.hands = 'cover';
      worker.deskGaze = null;
      worker.look = { x: 0, y: 0 };
      worker.tlean = -0.14;
      worker.tsx = 1.07;
      worker.tsy = 0.89;
      worker.update(dt);
      worker.draw(c);
      return {
        layout: L, priority: 'P1_HUMAN_YIELD', overlayCount,
        activeRole: specRole, eyeTarget: null, verified: false, mutatesScene: false
      };
    }

    // P2 Active Tool Lock: pupils lead and lock onto 3D target; ambient outfits (P4) never override gaze or hands!
    worker.alpha = 1;
    worker.hands = 'none';
    worker.expr = verified ? 'happy' : 'focus';
    worker.mouth = verified ? 'w' : 'flat';
    worker.blush = verified ? 0.78 : 0.22;
    const [ecx, ecy] = worker.center();
    const gx = clamp((eyeTarget.x - ecx) / Math.max(36, r * 3.2), -1, 1);
    const gy = clamp((eyeTarget.y - ecy) / Math.max(30, r * 2.6), -1, 1);
    worker.look = { x: gx * 0.72, y: gy * 0.68 };
    worker.deskGaze = { x: gx, y: gy };
    worker.tlean = clamp(gx * 0.22, -0.22, 0.22);
    worker.tsx = 1 + (pawL?.slam || 0) * 0.06;
    worker.tsy = 1 - (pawL?.slam || 0) * 0.06;
    worker.update(dt);
    worker.draw(c);

    // P4 Ambient Collar Wardrobe (if synced from #theatre and r >= 14), strictly below mouth & behind paws
    const synced = state.theatreState ?? (window.VoxyTheatre?.deskState ? window.VoxyTheatre.deskState() : null);
    if (synced && window.VoxyActing?.costume) {
      window.VoxyActing.costume(c, worker, synced, { desk: true, reduced: still });
    }

    // Detached White-Circle Paws (resting flank paw + active target smear paw)
    const pawRad = r * 0.27;
    if (pawL) {
      smearPaw(c, pawL.x, pawL.y, pawRad, { hue, tx: pawL.tx || 0, ty: pawL.ty || 0, smear: pawL.smear || 0, slam: pawL.slam || 0, curve: -0.48 });
    } else {
      circlePaw(c, wx - r * 0.92, wy - r * 0.34, pawRad, {});
    }
    if (pawR) {
      smearPaw(c, pawR.x, pawR.y, pawRad, { hue, tx: pawR.tx || 0, ty: pawR.ty || 0, smear: pawR.smear || 0, slam: pawR.slam || 0, curve: 0.48 });
    } else {
      circlePaw(c, wx + r * 0.92, wy - r * 0.34, pawRad, {});
    }

    return {
      layout: L,
      priority: 'P2_ACTIVE_TOOL_LOCK',
      overlayCount,
      activeRole: specRole,
      eyeTarget,
      verified,
      mutatesScene
    };
  }

  /* ------------------------------------------------------------------
     Wire Interactive DOM Stage (#dccOpsCanvas + Sub-mode Controls + 6 Grammar Cells)
     ------------------------------------------------------------------ */
  const SUB_OPTIONS = {
    pick: [
      ['object', '物体 [ ]'], ['vertex', '顶点 ●'], ['edge', '边环 —'], ['face', '多边形面 ▢'], ['bone', '骨骼 ◆']
    ],
    marquee: [
      ['box', '矩形框选'], ['lasso', '自由套索']
    ],
    gizmo: [
      ['translate', '移动 W'], ['rotate', '旋转 E'], ['scale', '缩放 R']
    ],
    outliner: [['reparent', '拖拽认父级']],
    nodes: [['wire', '端口连线 + 烘焙']],
    timeline: [['key42', '拨帧 + 打关键帧 ◆']],
    camera: [['orbit', '环绕观察 (0 改动)']]
  };

  const OP_TEXT = {
    pick: '视线先锁定目标，白圆手停在包围盒外角，四角括弧与组件图符亮起，绝不盖住顶点。',
    marquee: '左爪钉住起点，右爪带动态残影拉出选框；框内物体逐个弹跳计数，Shift 合入当前选择集。',
    gizmo: '拖拽坐标轴或旋转环时，原位保留虚线基准轮廓与实时差值，读数核对无误后才落绿勾。',
    outliner: '在层级树旁探身：先点显隐，再把道具卡片拖入骨骼槽位，缩进箭头确认父子关系。',
    nodes: '左爪按稳输出端口，右爪甩出贝塞尔连线扣入输入端，节点头扫过烘焙流光后刷新材质。',
    timeline: '沿帧尺滑到 f42，蓄力盖下红金关键帧菱形（◆），视口骨骼姿态同步到位并回读确认。',
    camera: '中性青灰轨道环配右上角坐标轴旋转，明确告知「仅转相机视角，未改动任何场景资产」。'
  };

  function mountDccOps() {
    const cv = typeof document !== 'undefined' ? document.getElementById('dccOpsCanvas') : null;
    if (!cv) return;

    const opBtns = [...document.querySelectorAll('#dccOpBtns [data-op]')];
    const guardBtns = [...document.querySelectorAll('#dccGuardBtns [data-guard]')];
    const subHost = document.getElementById('dccSubBtns');
    const outRole = document.getElementById('dccOutRole');
    const outPrim = document.getElementById('dccOutPrim');
    const outGate = document.getElementById('dccOutGate');
    const outLog = document.getElementById('dccOpsLog');

    const actors = {
      lead: new Voxy({ hue: ROLES.lead.hue, crown: true, r: 12, hands: 'none' }),
      worker: new Voxy({ hue: ROLES.model.hue, crown: false, r: 24, hands: 'none' })
    };
    const state = { op: 'pick', sub: 'object', guard: 'normal', target: 'mesh', scrubFrame: 24 };
    let clock = 0, lastLayout = null;

    function rebuildSubs() {
      if (!subHost) return;
      const list = SUB_OPTIONS[state.op] || [];
      if (!list.some(([k]) => k === state.sub)) state.sub = list[0]?.[0] || 'object';
      subHost.innerHTML = '';
      list.forEach(([k, label]) => {
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'dkbtn' + (state.sub === k ? ' on' : '');
        b.dataset.sub = k;
        b.setAttribute('aria-pressed', String(state.sub === k));
        b.textContent = label;
        b.addEventListener('click', () => {
          state.sub = k;
          if (state.op === 'pick' && k === 'bone') state.target = 'rig';
          else if (state.op === 'pick' && state.target === 'rig' && k !== 'bone' && k !== 'object') state.target = 'mesh';
          clock = 0;
          rebuildSubs();
        });
        subHost.appendChild(b);
      });
    }

    function selectOp(nextOp) {
      state.op = nextOp;
      clock = 0;
      opBtns.forEach(b => {
        const on = b.dataset.op === nextOp;
        b.classList.toggle('on', on);
        b.setAttribute('aria-pressed', String(on));
      });
      rebuildSubs();
    }

    function selectGuard(nextGuard) {
      state.guard = nextGuard;
      guardBtns.forEach(b => {
        const on = b.dataset.guard === nextGuard;
        b.classList.toggle('on', on);
        b.setAttribute('aria-pressed', String(on));
      });
    }

    opBtns.forEach(b => b.addEventListener('click', () => selectOp(b.dataset.op)));
    guardBtns.forEach(b => b.addEventListener('click', () => selectGuard(b.dataset.guard)));
    rebuildSubs();

    cv.addEventListener('pointerdown', e => {
      if (!lastLayout) return;
      const rect = cv.getBoundingClientRect();
      const hit = hitDccStage(lastLayout, { x: e.clientX - rect.left, y: e.clientY - rect.top });
      if (!hit) return;
      if (hit.zone === 'object') {
        state.target = hit.id;
        if (state.op !== 'pick' && state.op !== 'gizmo') selectOp('pick');
        else clock = 0;
      } else if (hit.zone === 'outliner') {
        state.target = hit.id;
        selectOp(hit.row === 'prop' ? 'outliner' : 'pick');
      } else if (hit.zone === 'nodes') {
        selectOp('nodes');
      } else if (hit.zone === 'timeline') {
        state.scrubFrame = hit.frame;
        selectOp('timeline');
      }
    });

    const primNames = {
      pick: 'SelectionReticle', marquee: 'MarqueeRegion', gizmo: 'GizmoTransform',
      outliner: 'HierarchyDrop', nodes: 'GraphWire', timeline: 'TimelineKey', camera: 'CameraNav'
    };

    addLoop(cv, dt => {
      const { ctx, w, h } = fitCanvas(cv);
      if (w < 8 || h < 8) return;
      ctx.clearRect(0, 0, w, h);
      clock += dt;
      const res = renderDccStage(ctx, actors, w, h, state, clock, dt);
      lastLayout = res.layout;
      if (outRole) outRole.textContent = `Voxy·${ROLES[res.activeRole].name}`;
      if (outPrim) outPrim.textContent = `${primNames[state.op]} · ${state.sub}`;
      if (outGate) {
        outGate.textContent = state.guard === 'capture'
          ? 'P0 纯净取样 · 0 浮层像素'
          : state.guard === 'yield'
          ? 'P1 人工接管 · 已松手退让'
          : !res.mutatesScene
          ? '只读观察 · 无回读事务'
          : res.verified ? 'P2 回读通过 ✓' : 'P2 执行中 → 等待回读';
      }
      if (outLog) outLog.textContent = OP_TEXT[state.op] || '';
    });

    // 6-Cell DCC Operation Visual Grammar Strip (#dccGrammar)
    const gramHost = document.getElementById('dccGrammar');
    if (gramHost) {
      const CELLS = [
        ['外角点选 · 零遮挡', '白圆手停在包围盒外侧，四角括弧锁住目标，绝不盖住中心顶点。', 'pick'],
        ['五类组件图符', '物体 [ ] · 顶点 ● · 边 — · 面 ▢ · 骨骼 ◆，缩至 14 px 依然可分。', 'comp'],
        ['变换前虚影基准', '原位保留虚线旧轮廓与实时差值（+0.48m / +35°），空间位移有据可查。', 'ghost'],
        ['相机观察 ≠ 改场景', '中性轨道环 + 右上角坐标轴旋转，不亮角色色选框，避免误判改坏资产。', 'cam'],
        ['双爪连线与层级', '一爪稳住输出端或父级，另一爪拉出贝塞尔连线或缩进槽位。', 'wire'],
        ['回读门控 (Read-back)', '松爪仅代表指令发出；查询场景树/属性/关键帧一致后才盖绿勾 ✓。', 'verify']
      ];
      CELLS.forEach(([title, desc, kind]) => {
        const d = document.createElement('div');
        d.className = 'cell2';
        d.innerHTML = `<canvas></canvas><b>${title}</b><i>${desc}</i>`;
        gramHost.appendChild(d);
        const mcv = d.querySelector('canvas');
        addLoop(mcv, (dt, t) => {
          const { ctx, w, h } = fitCanvas(mcv);
          if (w < 4 || h < 4) return;
          ctx.clearRect(0, 0, w, h);
          const cx = w * 0.5, cy = h * 0.54, p = ((t * 0.65) % 1);
          if (kind === 'pick') {
            ctx.fillStyle = '#334155'; ctx.strokeStyle = INK; ctx.lineWidth = 1.5;
            ctx.beginPath(); ctx.roundRect(cx - 24, cy - 22, 48, 44, 6); cFillStroke(ctx);
            drawCornerBrackets(ctx, cx, cy, 52, 48, ROLES.model.hue, 0, 2);
            circlePaw(ctx, cx + 34, cy - 26, 10, { sq: pulse(p, 0.2, 0.35, 0.6, 0.8) });
          } else if (kind === 'comp') {
            const idx = Math.floor(t * 0.9) % 5;
            const labels = ['OBJECT [ ]', 'VERTEX ●', 'EDGE —', 'FACE ▢', 'BONE ◆'];
            if (idx === 4) {
              drawArmRig(ctx, cx, cy - 4, 28, 25, { selected: true, comp: 'bone' });
            } else {
              drawMechMesh(ctx, cx, cy - 4, 28, 25, {
                selected: true, comp: ['object', 'vertex', 'edge', 'face'][idx]
              });
            }
            drawRolePill(ctx, cx, h - 15, labels[idx], idx === 4 ? ROLES.rig.hue : ROLES.model.hue, false);
          } else if (kind === 'ghost') {
            const shift = smooth(p) * 34;
            drawMechMesh(ctx, cx - 22, cy, 22, 20, { ghost: true });
            drawMechMesh(ctx, cx - 22 + shift, cy, 22, 20, { selected: true });
            ctx.strokeStyle = AXIS_X; ctx.lineWidth = 2;
            ctx.beginPath(); ctx.moveTo(cx - 22, cy + 28); ctx.lineTo(cx - 22 + shift, cy + 28); ctx.stroke();
          } else if (kind === 'cam') {
            ctx.strokeStyle = '#64748B'; ctx.lineWidth = 1.6; ctx.setLineDash([5, 4]);
            ctx.beginPath(); ctx.ellipse(cx - 8, cy + 4, 40, 20, 0, 0, TAU); ctx.stroke(); ctx.setLineDash([]);
            const a = t * 1.8;
            circlePaw(ctx, cx - 8 + Math.cos(a) * 40, cy + 4 + Math.sin(a) * 20, 8.5, { shadow: false });
            drawOrientGizmo(ctx, w - 26, 26, 13, a);
          } else if (kind === 'wire') {
            const ax = w * 0.22, ay = cy + 8, bx = w * 0.78, by = cy - 10;
            const u = smooth(p);
            const tx = lerp(ax, bx, u), ty = lerp(ay, by, u);
            ctx.strokeStyle = ROLES.lookdev.hue; ctx.lineWidth = 2.5;
            ctx.beginPath(); ctx.moveTo(ax, ay); ctx.bezierCurveTo(ax + 28, ay, tx - 24, ty, tx, ty); ctx.stroke();
            circlePaw(ctx, ax, ay, 8.5, { shadow: false });
            smearPaw(ctx, tx, ty, 9, { hue: ROLES.lookdev.hue, tx: ax - tx, ty: ay - ty, smear: u > 0.08 && u < 0.92 ? 0.78 : 0, slam: u >= 0.92 ? 0.6 : 0 });
          } else {
            const ok = p > 0.56;
            drawRolePill(ctx, cx, cy - 6, ok ? 'read-back · 0 diffs ✓' : 'acting → querying…', ROLES.anim.hue, ok);
            ctx.fillStyle = ok ? OK : WARN;
            ctx.font = '700 10px ' + fontMono();
            ctx.textAlign = 'center';
            ctx.fillText(ok ? 'SCENE VERIFIED' : 'AWAITING READ-BACK', cx, cy + 22);
          }
        });
      });
    }
  }

  function cFillStroke(c) { c.fill(); c.stroke(); }

  function edgeTab(c, cx, y, w, h, color, fillet = 8) {
    if (typeof drawEdgeTab === 'function') {
      drawEdgeTab(c, cx, y, w, h, color, fillet);
      return;
    }
    const l = cx - w / 2, r = cx + w / 2, f = Math.min(fillet, h * 0.62, w * 0.17), top = Math.min(12, h * 0.53, w * 0.16);
    c.fillStyle = color;
    c.beginPath();
    c.moveTo(l - f, y); c.quadraticCurveTo(l, y, l, y - f);
    c.lineTo(l, y - h + top); c.quadraticCurveTo(l, y - h, l + top, y - h);
    c.lineTo(r - top, y - h); c.quadraticCurveTo(r, y - h, r, y - h + top);
    c.lineTo(r, y - f); c.quadraticCurveTo(r, y, r + f, y);
    c.closePath();
    c.fill();
  }

  window.VoxyDccOps = Object.freeze({
    dccStageLayout,
    hitDccStage,
    renderDccStage,
    SUB_OPTIONS
  });

  if (typeof document !== 'undefined') {
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', mountDccOps);
    else mountDccOps();
  }
})();
