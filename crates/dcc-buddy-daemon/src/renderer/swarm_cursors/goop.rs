//! Pure-Rust 2D Signed Distance Field (SDF) + polynomial `smin` skin-driven
//! DCC-MCP companion & Swarm Cursor renderer.
//!
//! Default morphology: **Voxy (SubD Voxel-Puff)** — DCC-MCP's exclusive living
//! Subdivision Default Cube (`sd_round_box` with real-time `subd_level 0..=3`
//! morphing), signature 2.5D left bevel depth, drifting top-left square
//! pixel-voxels, expressive rounded-square voxel eyes, zero dark halo, and
//! full DCC / Browser signal-slot visual impressions (Smooth, Mirror, Bevel,
//! Array, Boolean, Extrude, Sculpt, Rig, UV, Light, Render, Type, Wait, Done).
//!
//! Also supports skin-injected morphologies (`hexie_protocol`, `nody_bezier`,
//! opt-in `goop_cat`) from any `dcc-cua.skin.v1` JSON skin pack.
//!
//! Performance: evaluated strictly inside each companion cluster's tight dirty
//! bounding box (< 0.35ms/frame on CPU for 1..6 agents, zero GPU/VRAM
//! contention with Maya/Blender/Houdini/Unreal viewports).

use dcc_buddy_protocol::skin::{
    SwarmAuraStyle, SwarmBodyShape, SwarmBurstKind, SwarmCelebrateAnimation, SwarmCursorImpression,
    SwarmDoneBadge, SwarmEyeStyle, SwarmGoopCrown, SwarmGoopMood, SwarmIdleAnimation,
    SwarmParticleKind, SwarmSkinSpec, SwarmSpriteAtlas,
};

use super::canvas::{Canvas, CursorTextLayout, Rgba};
use super::sprites::SpriteCache;
use super::state::{ActiveSwarmCursor, resolve_pill_repulsion};

#[inline]
pub(crate) fn smin(a: f32, b: f32, k: f32) -> f32 {
    if k <= 1e-4 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Polynomial smooth minimum returning `(distance, weight_of_b)` where `weight_of_b` is in `0..=1`.
#[inline]
pub(crate) fn smin_blend(a: f32, b: f32, k: f32) -> (f32, f32) {
    if k <= 1e-4 {
        return if a <= b { (a, 0.0) } else { (b, 1.0) };
    }
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    let d = b * (1.0 - h) + a * h - k * h * (1.0 - h);
    (d, 1.0 - h)
}

#[inline]
fn sd_capsule(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, r: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = (bax * bax + bay * bay).max(1e-6);
    let h = ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h) - r
}

#[inline]
fn sd_round_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, rad: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - rad).max(0.0);
    let qy = (py - cy).abs() - (hy - rad).max(0.0);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    outside + inside - rad
}

/// Vertical regular hexagon SDF (pointy top/bottom matching the official MCP hexagon),
/// softly rounded by `corner_r`.
#[inline]
fn sd_rounded_hexagon(lx: f32, ly: f32, r: f32, corner_r: f32) -> f32 {
    // Rotate 90deg so vertices sit at top/bottom (-y/+y), flat sides on left/right
    let mut px = ly.abs();
    let mut py = lx.abs();
    const KX: f32 = -0.866_025_4;
    const KY: f32 = 0.5;
    const KZ: f32 = 0.577_350_26;
    let dot = 2.0 * (KX * px + KY * py).min(0.0);
    px -= dot * KX;
    py -= dot * KY;
    let clamped_x = px.clamp(-KZ * r, KZ * r);
    let dx = px - clamped_x;
    let dy = py - r;
    let d = dx.hypot(dy) * dy.signum();
    d - corner_r
}

/// Faceted isometric rhombus/diamond prism SDF softly rounded by `corner_r`.
#[inline]
fn sd_rounded_diamond(lx: f32, ly: f32, hx: f32, hy: f32, corner_r: f32) -> f32 {
    let px = lx.abs();
    let py = ly.abs();
    let ndot = (hx * (px - hx) - hy * (py - hy)) / (hx * hx + hy * hy).max(1e-5);
    let h = ndot.clamp(-1.0, 1.0);
    let dx = px - 0.5 * hx * (1.0 - h);
    let dy = py - 0.5 * hy * (1.0 + h);
    let d = dx.hypot(dy) * (px * hy + py * hx - hx * hy).signum();
    d - corner_r
}

#[inline]
fn mix_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let u = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * u,
        a[1] + (b[1] - a[1]) * u,
        a[2] + (b[2] - a[2]) * u,
    ]
}

#[inline]
fn rgb_f32(rgb: (u8, u8, u8)) -> [f32; 3] {
    [f32::from(rgb.0), f32::from(rgb.1), f32::from(rgb.2)]
}

struct CompanionNode {
    cx: f32,
    cy: f32,
    r: f32,
    rgb: [f32; 3],
    side_rgb: [f32; 3],
    accent_rgb: [f32; 3],
    navy_rgb: [f32; 3],
    tab_rgb: [f32; 3],
    opacity: f32,
    body_shape: SwarmBodyShape,
    subd_ratio: f32,
    bevel_depth: f32,
    smin_pair_k: f32,
    smin_latch_k: f32,
    // Velocity squash-and-stretch orthonormal frame
    dir_x: f32,
    dir_y: f32,
    stretch: f32,
    squash: f32,
    // Expressive 2.5D head-turn gaze direction
    look_dx: f32,
    look_dy: f32,
    gaze_strength: f32,
    // True when rendered as a user-supplied PNG sprite or animated spritesheet atlas
    use_custom_sprite: bool,
    use_sprite_atlas: bool,
    // Optional legacy window edge latch tab + stretch ratio (GoopCat only!)
    latch: Option<[f32; 2]>,
    latch_dist: f32,
    is_latched: bool,
    // Trailing snap-off droplet
    droplet: Option<[f32; 3]>,
}

impl CompanionNode {
    fn from_cursor(
        c: &ActiveSwarmCursor,
        skin: &SwarmSkinSpec,
        scale: f32,
        has_sprite: bool,
        has_atlas: bool,
    ) -> Self {
        let base_r = c.goop_radius * scale;
        let mut cx = c.x as f32;
        let mut cy = c.y as f32;

        // Only opt-in legacy GoopCat uses the window-edge ceiling tab; all open skins
        // use declarative free-hover / figure-8 / bouncy / gentle idle & celebration motion!
        let allow_ceiling_tab = skin.body_shape == SwarmBodyShape::GoopCat;
        let effective_latch = if allow_ceiling_tab {
            c.latch_anchor
        } else {
            None
        };
        let (latch_dist, is_latched) = if let Some([ax, ay]) = effective_latch {
            let d = (cx - ax).hypot(cy - ay);
            (d, d < base_r * 1.45)
        } else {
            (f32::INFINITY, false)
        };

        // Velocity magnitude for hover / hop / squash-stretch decisions
        let vx = c.vx as f32;
        let vy = c.vy as f32;
        let spd = vx.hypot(vy);
        let hover_amp = skin.motion.hover_amp;
        let hop_h = skin.motion.hop_height;

        // Declarative idle & celebration choreography driven by `skin.motion`!
        let mut hop_stretch = 1.0f32;
        let mut hop_squash = 1.0f32;
        if !allow_ceiling_tab {
            if c.mood == SwarmGoopMood::Happy {
                match skin.motion.celebrate_animation {
                    SwarmCelebrateAnimation::ConfettiHop => {
                        let t = c.celebrate_age;
                        let bounce = (t * 8.5).sin().abs() * (-t * 1.25).exp() * hop_h;
                        let gentle_float = (c.anim_phase * 1.15).sin() * base_r * 0.10 * hover_amp;
                        cy -= bounce * base_r * 0.52 + gentle_float;
                        hop_stretch = 1.0 + bounce * 0.14;
                        hop_squash = 1.0 / (1.0 + bounce * 0.09);
                    }
                    SwarmCelebrateAnimation::RingBurst
                    | SwarmCelebrateAnimation::HaloSpin
                    | SwarmCelebrateAnimation::SparkleRise => {
                        let t = c.celebrate_age;
                        let pop = (t * 6.5).sin().abs() * (-t * 1.6).exp() * hop_h;
                        cy -= pop * base_r * 0.28
                            + (c.anim_phase * 1.05).sin() * base_r * 0.08 * hover_amp;
                        hop_stretch = 1.0 + pop * 0.08;
                        hop_squash = 1.0 / (1.0 + pop * 0.05);
                    }
                    SwarmCelebrateAnimation::None => {}
                }
            } else if c.mood == SwarmGoopMood::Idle && spd < 24.0 {
                match skin.motion.idle_animation {
                    SwarmIdleAnimation::OrbitalHover => {
                        let float_y = (c.anim_phase * 0.90).sin() * base_r * 0.14 * hover_amp;
                        let float_x = (c.anim_phase * 0.45).cos() * base_r * 0.06 * hover_amp;
                        let hop_cycle = (c.anim_phase * 0.35) % 1.0;
                        let micro_hop = if hop_cycle < 0.18 {
                            let u = hop_cycle / 0.18;
                            (u * std::f32::consts::PI).sin() * hop_h
                        } else {
                            0.0
                        };
                        cx += float_x;
                        cy += float_y - micro_hop * base_r * 0.34;
                        hop_stretch = 1.0 + micro_hop * 0.12;
                        hop_squash = 1.0 / (1.0 + micro_hop * 0.08);
                    }
                    SwarmIdleAnimation::Figure8Float => {
                        let t = c.anim_phase * 0.85;
                        cx += t.sin() * base_r * 0.24 * hover_amp;
                        cy += (t * 2.0).sin() * base_r * 0.14 * hover_amp;
                    }
                    SwarmIdleAnimation::BouncyHop => {
                        let bounce = (c.anim_phase * 1.35).sin().abs() * hop_h;
                        cy -= bounce * base_r * 0.42;
                        hop_stretch = 1.0 + bounce * 0.14;
                        hop_squash = 1.0 / (1.0 + bounce * 0.09);
                    }
                    SwarmIdleAnimation::GentleBob => {
                        cy += (c.anim_phase * 0.72).sin() * base_r * 0.12 * hover_amp;
                    }
                    SwarmIdleAnimation::Still => {}
                }
            } else if spd < 18.0 && skin.motion.idle_animation != SwarmIdleAnimation::Still {
                // Subtle living micro-float while inspecting/working in place
                cy += (c.anim_phase * 0.85).sin() * base_r * 0.05 * hover_amp;
            }
        }

        // Comic / manga sudden pop-in elastic overshoot ("PON!" entrance & wake-up bounce)
        let mut pop_scale = 1.0f32;
        if c.wake_pop_age < 0.42
            && c.merge_age.is_none()
            && !is_latched
            && !has_sprite
            && !has_atlas
        {
            let t = (c.wake_pop_age / 0.42).clamp(0.0, 1.0);
            let damp = (-t * 4.8).exp();
            let osc = (t * std::f32::consts::TAU * 1.15).sin();
            pop_scale = (1.0 - 0.38 * (-t * 10.0).exp() + 0.36 * damp * osc).clamp(0.60, 1.32);
            let squash_wave = damp * (t * std::f32::consts::TAU * 1.15).cos();
            let ps = (1.0 + 0.24 * squash_wave).clamp(0.78, 1.28);
            hop_stretch *= ps;
            hop_squash /= ps;
            cy -= (t * std::f32::consts::PI).sin() * damp * base_r * 0.52;
        }

        // Tactile click/action pulse pop scale (configurable via `motion.pulse_pop_scale`)
        let pop_amp = skin.motion.pulse_pop_scale;
        let pulse_pop = c
            .pulses
            .iter()
            .filter(|p| p.age_secs < 0.24)
            .map(|p| ((p.age_secs / 0.24) * std::f32::consts::PI).sin() * pop_amp)
            .fold(0.0f32, f32::max);

        let size_factor = if is_latched {
            0.86
        } else {
            (1.0 + pulse_pop) * pop_scale
        };
        let breath = 1.0 + skin.geometry.breathing_amp * c.anim_phase.sin();
        let r = base_r * size_factor * breath;

        // Velocity squash-and-stretch along travel axis (or vertical hop squash-stretch)
        let max_s = skin.geometry.stretch_max;
        let (dir_x, dir_y, stretch, squash) = if spd > 22.0 && !is_latched && max_s > 0.001 {
            let amount = ((spd - 22.0) / 920.0).clamp(0.0, max_s);
            (
                vx / spd,
                vy / spd,
                1.0 + amount,
                1.0 / (1.0 + amount * 0.58),
            )
        } else if (hop_stretch - 1.0).abs() > 0.002 {
            (0.0, 1.0, hop_stretch, hop_squash)
        } else {
            (0.0, 1.0, 1.0, 1.0)
        };

        let droplet = if allow_ceiling_tab {
            c.snap_droplet.and_then(|[dx, dy, dr, age]| {
                let fade = (1.0 - age / 0.55).clamp(0.0, 1.0);
                let rad = dr * scale * fade;
                (rad > 1.2).then_some([dx, dy, rad])
            })
        } else {
            None
        };

        let rgb = rgb_f32(c.rgb);
        let secondary = rgb_f32(skin.secondary_rgb());
        // Signature Voxy 2.5D side face: blends agent color cleanly with deeper cobalt tone
        let side_rgb = mix_rgb(
            [rgb[0] * 0.62, rgb[1] * 0.68, rgb[2] * 0.86],
            secondary,
            0.35,
        );

        Self {
            cx,
            cy,
            r,
            rgb,
            side_rgb,
            accent_rgb: rgb_f32(skin.accent_rgb()),
            navy_rgb: rgb_f32(skin.navy_rgb()),
            tab_rgb: rgb_f32(skin.tab_rgb()),
            opacity: c.opacity,
            body_shape: skin.body_shape,
            subd_ratio: c.subd_ratio,
            bevel_depth: skin.geometry.bevel_depth,
            smin_pair_k: skin.geometry.smin_pair_k,
            smin_latch_k: skin.geometry.smin_latch_k,
            dir_x,
            dir_y,
            stretch,
            squash,
            look_dx: c.look_dx,
            look_dy: c.look_dy,
            gaze_strength: skin.motion.gaze_strength,
            use_custom_sprite: (skin.body_shape == SwarmBodyShape::CustomSprite && has_sprite)
                || (skin.body_shape == SwarmBodyShape::SpriteAtlas && has_atlas),
            use_sprite_atlas: skin.body_shape == SwarmBodyShape::SpriteAtlas && has_atlas,
            latch: effective_latch,
            latch_dist,
            is_latched,
            droplet,
        }
    }

    #[inline]
    fn to_local(&self, px: f32, py: f32) -> (f32, f32) {
        let dx = px - self.cx;
        let dy = py - self.cy;
        let along = dx * self.dir_x + dy * self.dir_y;
        let perp = -dx * self.dir_y + dy * self.dir_x;
        let u_along = along / self.stretch;
        let u_perp = perp / self.squash;
        (
            u_along * self.dir_x - u_perp * self.dir_y,
            u_along * self.dir_y + u_perp * self.dir_x,
        )
    }

    /// Evaluate body SDF + per-pixel surface shading color (2.5D Voxy bevel / Hexie rim / Nody visor).
    #[inline]
    fn eval_body(&self, px: f32, py: f32) -> (f32, [f32; 3]) {
        let (lx, ly) = self.to_local(px, py);
        let r = self.r;

        let (mut d, col) = match self.body_shape {
            SwarmBodyShape::VoxySubd
            | SwarmBodyShape::ClassicPointer
            | SwarmBodyShape::CustomSprite
            | SwarmBodyShape::SpriteAtlas => {
                // Living SubD Default Cube: corner radius morphs continuously from SubD-0..SubD-3!
                let hx = r * 1.02;
                let hy = r * 0.96;
                let corner_r = (r * self.subd_ratio.clamp(0.12, 0.84)).min(hy * 0.92);
                let d_box = sd_round_box(lx, ly, 0.0, 0.0, hx, hy, corner_r);

                // Crisp 2.5D side-face depth that dynamically turns with `look_dx`!
                // Looking RIGHT shows more left bevel; looking LEFT turns Voxy's cube face left!
                let mut shade = self.rgb;
                if self.bevel_depth > 0.01 {
                    let front_shift = r
                        * (self.bevel_depth * 0.72 + self.look_dx * 0.22 * self.gaze_strength)
                            .clamp(-0.28, 0.34);
                    let d_front = sd_round_box(
                        lx,
                        ly,
                        front_shift,
                        self.look_dy * r * 0.06 * self.gaze_strength,
                        (hx - front_shift.abs() * 0.62).max(r * 0.55),
                        hy,
                        corner_r,
                    );
                    // Smooth 1.2px AA transition between front face & 2.5D side bevel
                    let side_w = (d_front / 1.4).clamp(0.0, 1.0);
                    shade = mix_rgb(self.rgb, self.side_rgb, side_w);
                }
                // Spec Voxy.draw: planted lower chin cel shadow (`mix(hue, #13243B, 0.18)`)
                let chin_w = ((ly - r * 0.50) / 1.8).clamp(0.0, 1.0);
                if chin_w > 0.0 {
                    shade = mix_rgb(shade, [19.0, 36.0, 59.0], chin_w * 0.22);
                }
                // Spec Voxy.draw: crisp top-left cel specular highlight arc (`r >= 14`)
                if r >= 14.0 {
                    let spec_d =
                        ((lx + r * 0.14) / (r * 0.58)).hypot((ly + r * 0.72) / (r * 0.14)) - 1.0;
                    let spec_w = (0.35 - spec_d * r * 0.22).clamp(0.0, 1.0);
                    if spec_w > 0.0 {
                        shade = mix_rgb(shade, [255.0, 255.0, 255.0], spec_w * 0.48);
                    }
                }
                (d_box, shade)
            }
            SwarmBodyShape::OrbBot => {
                // Smooth luminous companion orb with crisp radial core highlight & deep crescent rim
                let d_orb = lx.hypot(ly) - r * 0.98;
                let glow_dist = (lx + r * 0.24 - self.look_dx * r * 0.14 * self.gaze_strength)
                    .hypot(ly + r * 0.26 - self.look_dy * r * 0.12 * self.gaze_strength);
                let spec_w = (1.0 - glow_dist / (r * 0.82)).clamp(0.0, 1.0);
                let rim_w = ((ly - r * 0.15) / (r * 0.95)).clamp(0.0, 1.0);
                let base = mix_rgb(self.rgb, self.side_rgb, rim_w * 0.52);
                let shade = mix_rgb(
                    base,
                    mix_rgb(self.accent_rgb, [245.0, 252.0, 255.0], 0.45),
                    spec_w * 0.42,
                );
                (d_orb, shade)
            }
            SwarmBodyShape::DiamondPrism => {
                // Faceted isometric FX crystal with split-plane 2.5D crystal lighting!
                let cr = r * (0.14 + 0.14 * self.subd_ratio);
                let d_dia = sd_rounded_diamond(lx, ly, r * 0.98, r * 1.02, cr);
                let split_x = self.look_dx * r * 0.18 * self.gaze_strength;
                let left_w = ((split_x - lx) / (r * 0.22 + 1.0)).clamp(0.0, 1.0);
                let top_w = ((-ly) / (r * 0.65 + 1.0)).clamp(0.0, 1.0);
                let faceted = mix_rgb(self.rgb, self.side_rgb, left_w * 0.65);
                let shade = mix_rgb(
                    faceted,
                    mix_rgb(self.accent_rgb, [245.0, 248.0, 255.0], 0.35),
                    top_w * 0.30,
                );
                (d_dia, shade)
            }
            SwarmBodyShape::HexieProtocol => {
                // Softly rounded vertical MCP Protocol Hexagon
                let cr = r * (0.20 + 0.16 * self.subd_ratio);
                let d_hex = sd_rounded_hexagon(lx, ly, r * 0.82, cr);
                // Crisp luminous top-facet cyan highlight rim
                let rim_w = ((-ly - r * 0.52) / (r * 0.28)).clamp(0.0, 1.0);
                let shade = mix_rgb(
                    self.rgb,
                    mix_rgb(self.rgb, [233.0, 246.0, 251.0], 0.35),
                    rim_w * 0.55,
                );
                (d_hex, shade)
            }
            SwarmBodyShape::NodyBezier => {
                // Rounded pointer-drop orb + deep navy inner face visor
                let top_orb = lx.hypot(ly + r * 0.08) - r * 0.92;
                let tip = sd_capsule(lx, ly, 0.0, r * 0.18, 0.0, r * 0.92, r * 0.34);
                let d_drop = smin(top_orb, tip, r * 0.38);
                let d_visor = sd_round_box(lx, ly, 0.0, -r * 0.04, r * 0.66, r * 0.60, r * 0.48);
                let visor_w = (0.5 - d_visor).clamp(0.0, 1.0);
                let shade = mix_rgb(self.rgb, self.navy_rgb, visor_w);
                (d_drop, shade)
            }
            SwarmBodyShape::GoopCat => {
                let ex = lx / (r * 1.06);
                let ey = (ly - r * 0.04) / (r * 0.96);
                let d_body = (ex.hypot(ey) - 1.0) * r * 0.96;
                let ear_l =
                    sd_capsule(lx, ly, -0.44 * r, -0.52 * r, -0.54 * r, -0.96 * r, 0.22 * r);
                let ear_r = sd_capsule(lx, ly, 0.44 * r, -0.52 * r, 0.54 * r, -0.96 * r, 0.22 * r);
                (smin(d_body, ear_l.min(ear_r), 0.26 * r), self.rgb)
            }
        };

        if let Some([tx, ty, tr]) = self.droplet {
            let d_drop = (px - tx).hypot(py - ty) - tr;
            d = smin(d, d_drop, tr * 0.45);
        }
        let _ = self.accent_rgb;
        (d, col)
    }

    #[inline]
    fn sd_latch_and_neck(&self, px: f32, py: f32) -> Option<(f32, [f32; 3], f32)> {
        let [ax, ay] = self.latch?;
        let r = self.r;
        let max_tether = r * 4.85;
        if self.latch_dist > max_tether {
            return None;
        }
        if self.is_latched {
            let tab_w = r * 1.62;
            let tab_h = r * 1.38;
            let d_tab = sd_round_box(px, py, ax, ay + r * 0.08, tab_w, tab_h, r * 0.62);
            let d_bar = sd_round_box(px, py, ax, ay - r * 0.85, tab_w * 1.55, r * 0.34, r * 0.25);
            return Some((smin(d_tab, d_bar, r * 0.38), self.tab_rgb, 0.0));
        }
        let stretch_t = ((self.latch_dist - r * 1.2) / (max_tether - r * 1.2)).clamp(0.0, 1.0);
        let neck_r = r * (0.42 * (1.0 - stretch_t * 0.82)).max(0.06);
        let anchor_blob = (px - ax).hypot(py - ay) - r * (0.72 * (1.0 - stretch_t * 0.48));
        let neck = sd_capsule(px, py, ax, ay, self.cx, self.cy, neck_r);
        let d_tether = smin(anchor_blob, neck, r * 0.42);
        let melt_k = r * (self.smin_latch_k * (1.0 - stretch_t * 0.55));
        Some((d_tether, self.tab_rgb, melt_k))
    }

    fn bounds(&self) -> [i32; 4] {
        let pad = self.r * 2.1 + 12.0;
        let mut x0 = self.cx - pad;
        let mut y0 = self.cy - pad;
        let mut x1 = self.cx + pad;
        let mut y1 = self.cy + pad;
        if let Some([ax, ay]) = self.latch
            && self.latch_dist <= self.r * 4.85
        {
            x0 = x0.min(ax - pad * 1.3);
            y0 = y0.min(ay - pad);
            x1 = x1.max(ax + pad * 1.3);
            y1 = y1.max(ay + pad);
        }
        if let Some([tx, ty, tr]) = self.droplet {
            x0 = x0.min(tx - tr - 6.0);
            y0 = y0.min(ty - tr - 6.0);
            x1 = x1.max(tx + tr + 6.0);
            y1 = y1.max(ty + tr + 6.0);
        }
        [
            x0.floor() as i32,
            y0.floor() as i32,
            x1.ceil() as i32,
            y1.ceil() as i32,
        ]
    }
}

/// Render all active cursors in skin-driven SDF or Custom-Sprite companion mode
/// (default: **Voxy**) and return lightweight anti-overlap text layouts.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_goop_scene(
    canvas: &mut Canvas<'_>,
    cursors: &[&ActiveSwarmCursor],
    skin: &SwarmSkinSpec,
    sprites: &SpriteCache,
    scale: f32,
    font_scale: f32,
    measure_text: &mut dyn FnMut(&str) -> i32,
) -> Vec<CursorTextLayout> {
    if cursors.is_empty() {
        return Vec::new();
    }

    let has_atlas = skin.body_shape == SwarmBodyShape::SpriteAtlas
        && skin.sprite_atlas.is_some()
        && sprites.atlas().is_some();
    let nodes: Vec<CompanionNode> = cursors
        .iter()
        .map(|c| {
            let has_sprite = skin.body_shape == SwarmBodyShape::CustomSprite
                && sprites.sprite_for_mood(skin, c.mood).is_some();
            CompanionNode::from_cursor(c, skin, scale, has_sprite, has_atlas)
        })
        .collect();

    let fscale = font_scale.clamp(0.62, 4.5);
    let mut layouts: Vec<CursorTextLayout> = Vec::new();

    // 1. Subtle low-alpha dotted landmark tethers, parent-child dispatch arcs,
    //    role-colored selection/edit highlights, declarative click bursts, and background auras
    for (c, node) in cursors.iter().zip(nodes.iter()) {
        let (r, g, b) = c.rgb;
        let cx = c.x as f32;
        let cy = c.y as f32;
        let op = c.opacity;

        // Role-colored selection / property edit / text-input highlight frame around target rect
        if let Some(rect) = c.highlight_rect {
            draw_agent_selection_and_edit_fx(
                canvas,
                c,
                rect,
                scale,
                fscale,
                measure_text,
                &mut layouts,
            );
        }

        // Color-coded dashed dispatch arc from parent to active specialist sub-agent (Spec §C)
        if let Some(pid) = c.parent_id.as_deref()
            && let Some(parent_node) = cursors
                .iter()
                .zip(nodes.iter())
                .find(|(pc, _)| pc.agent_id == pid)
                .map(|(_, pn)| pn)
        {
            let dist = (cx - parent_node.cx).hypot(cy - parent_node.cy);
            if dist > (node.r + parent_node.r) * 1.4 {
                canvas.draw_dashed_line(
                    parent_node.cx,
                    parent_node.cy,
                    cx,
                    cy,
                    1.35 * scale,
                    4.5 * scale,
                    5.5 * scale,
                    Rgba::new(r, g, b, (96.0 * op) as u8),
                );
            }
        }

        if let Some([ox, oy]) = c.rubber_band_from {
            use dcc_buddy_protocol::skin::SwarmCursorTool;
            if c.tool == SwarmCursorTool::Inspect {
                // Spec #dcc-ops CameraNav (read-only): neutral slate dashed orbit ellipse +
                // explicit `0 场景改动` pill — never uses destructive role-hue selection frame!
                let ocx = (ox + cx) * 0.5;
                let ocy = (oy + cy) * 0.5;
                let rx = ((cx - ox).abs() * 0.55).clamp(48.0 * scale, 180.0 * scale);
                let ry = (rx * 0.58).clamp(28.0 * scale, 108.0 * scale);
                let segs = 28usize;
                let slate = Rgba::new(148, 163, 184, (158.0 * op) as u8);
                for s in (0..segs).step_by(2) {
                    let a0 = (s as f32 / segs as f32) * std::f32::consts::TAU;
                    let a1 = ((s + 1) as f32 / segs as f32) * std::f32::consts::TAU;
                    canvas.draw_line(
                        ocx + a0.cos() * rx,
                        ocy + a0.sin() * ry,
                        ocx + a1.cos() * rx,
                        ocy + a1.sin() * ry,
                        (1.6 * scale).max(1.3),
                        slate,
                    );
                }
                let cam_lbl = c
                    .signal
                    .as_ref()
                    .and_then(|s| s.badge.as_deref())
                    .unwrap_or("观察视角 · 未修改场景");
                draw_dcc_role_pill(
                    canvas,
                    ocx,
                    (ocy - ry - 14.0 * fscale).max(16.0),
                    cam_lbl,
                    (56, 189, 248),
                    false,
                    op,
                    fscale,
                    measure_text,
                    &mut layouts,
                );
            } else if c.tool == SwarmCursorTool::NodeWire {
                // Spec #dcc-ops GraphWire: smooth cubic Bezier wire + gold `#FBBF24` sockets!
                let steps = 18usize;
                let c1x = ox + (cx - ox) * 0.55 + 14.0 * scale;
                let c2x = ox + (cx - ox) * 0.45 - 14.0 * scale;
                let wire_col = Rgba::new(r, g, b, (242.0 * op) as u8);
                let mut prev = (ox, oy);
                for s in 1..=steps {
                    let t = s as f32 / steps as f32;
                    let u = 1.0 - t;
                    let bx = u * u * u * ox
                        + 3.0 * u * u * t * c1x
                        + 3.0 * u * t * t * c2x
                        + t * t * t * cx;
                    let by = u * u * u * oy
                        + 3.0 * u * u * t * oy
                        + 3.0 * u * t * t * cy
                        + t * t * t * cy;
                    canvas.draw_line(prev.0, prev.1, bx, by, (2.4 * scale).max(1.8), wire_col);
                    prev = (bx, by);
                }
                let ink = Rgba::new(19, 36, 59, (245.0 * op) as u8);
                let gold = Rgba::new(251, 191, 36, (250.0 * op) as u8);
                for (sx, sy) in [(ox, oy), (cx, cy)] {
                    canvas.fill_circle(sx, sy, (4.0 * scale).max(3.2), gold);
                    canvas.stroke_circle(sx, sy, (4.0 * scale).max(3.2), 1.3 * scale, ink);
                }
            } else {
                canvas.draw_dashed_line(
                    ox,
                    oy,
                    cx,
                    cy,
                    1.5 * scale,
                    4.5 * scale,
                    5.0 * scale,
                    Rgba::new(r, g, b, (125.0 * op) as u8),
                );
                canvas.fill_circle(ox, oy, 3.5 * scale, Rgba::new(r, g, b, (205.0 * op) as u8));
                canvas.fill_circle(
                    ox,
                    oy,
                    1.8 * scale,
                    Rgba::new(233, 246, 251, (235.0 * op) as u8),
                );
            }
        }
        if let Some([hx, hy]) = c.handoff_from {
            let life = (1.0 - c.handoff_age_secs / 1.65).clamp(0.0, 1.0) * op;
            let travel = (c.handoff_age_secs / 0.85).clamp(0.0, 1.0);
            if life > 0.02 {
                canvas.draw_handoff_arc(
                    hx,
                    hy,
                    cx,
                    cy,
                    travel,
                    Rgba::new(r, g, b, (240.0 * life) as u8),
                    scale,
                );
            }
        }
        for pulse in &c.pulses {
            draw_click_burst(
                canvas,
                pulse.x,
                pulse.y,
                pulse.age_secs,
                c.goop_radius,
                c.rgb,
                op,
                skin,
                scale,
            );
        }
        // Background DCC/Browser signal-slot auras (respects `effects.aura_style`)
        draw_signal_background_effects(canvas, c, node, skin, scale);
    }

    // 2. Render latched window-edge housings seamlessly matched to toolbar chrome (zero dark halo!)
    let tab_rgb_u8 = skin.tab_rgb();
    for node in &nodes {
        if node.is_latched
            && let Some([ax, ay]) = node.latch
        {
            let b = node.bounds();
            let x0 = b[0].clamp(0, canvas.width - 1);
            let y0 = b[1].clamp(0, canvas.height - 1);
            let x1 = b[2].clamp(0, canvas.width - 1);
            let y1 = b[3].clamp(0, canvas.height - 1);
            canvas.mark_dirty(x0, y0, x1 + 1, y1 + 1);
            let tab_col = Rgba::new(
                tab_rgb_u8.0,
                tab_rgb_u8.1,
                tab_rgb_u8.2,
                (250.0 * node.opacity) as u8,
            );
            let r = node.r;
            let tab_w = r * 1.48;
            let tab_h = r * 1.28;
            for y in y0..=y1 {
                let py = y as f32 + 0.5;
                if py < ay - r * 0.92 {
                    continue;
                }
                for x in x0..=x1 {
                    let px = x as f32 + 0.5;
                    let d_tab = sd_round_box(px, py, ax, ay + r * 0.06, tab_w, tab_h, r * 0.56);
                    let d_bar =
                        sd_round_box(px, py, ax, ay - r * 0.90, tab_w * 1.42, r * 0.28, r * 0.20);
                    let d = smin(d_tab, d_bar, r * 0.34);
                    if d < 0.75 {
                        let cov = (0.5 - d).clamp(0.0, 1.0);
                        if cov > 0.0 {
                            canvas.blend_pixel(x, y, tab_col, cov);
                        }
                    }
                }
            }
        }
    }

    // 2b. Spec §D/§F Dark Island Ear-Tab / Ceiling Pod behind header-perched Voxy companions
    for (c, node) in cursors.iter().zip(nodes.iter()) {
        if c.dock_slot.is_some()
            && node.body_shape == SwarmBodyShape::VoxySubd
            && !node.use_custom_sprite
            && node.opacity > 0.05
        {
            let r = node.r;
            let op = node.opacity;
            let (cr, cg, cb) = c.rgb;
            let pod_w = (r * 3.15).max(52.0 * scale);
            let pod_h = (r * 1.48).max(24.0 * scale);
            let px =
                (node.cx - pod_w * 0.5).clamp(6.0, (canvas.width as f32 - pod_w - 6.0).max(6.0));
            let py = (node.cy - r * 0.72).clamp(2.0, (canvas.height as f32 - pod_h - 4.0).max(2.0));
            let rad = pod_h * 0.48;
            // Outer `#111318` dark island housing + subtle `#1B1E25` inner capsule + role-hue hairline
            canvas.fill_round_rect(
                px,
                py,
                pod_w,
                pod_h,
                rad,
                Rgba::new(17, 19, 24, (238.0 * op) as u8),
            );
            canvas.fill_round_rect(
                px + 2.0 * scale,
                py + 2.0 * scale,
                (pod_w - 4.0 * scale).max(8.0),
                (pod_h - 4.0 * scale).max(6.0),
                (rad - 2.0 * scale).max(2.0),
                Rgba::new(27, 30, 37, (232.0 * op) as u8),
            );
            canvas.stroke_round_rect(
                px,
                py,
                pod_w,
                pod_h,
                rad,
                1.25 * scale,
                Rgba::new(cr, cg, cb, (175.0 * op) as u8),
            );
            // Glowing live status dot on left side of pod
            let dot_x = px + 9.5 * scale;
            let dot_y = py + pod_h * 0.5;
            canvas.fill_circle(
                dot_x,
                dot_y,
                4.4 * scale,
                Rgba::new(cr, cg, cb, (80.0 * op) as u8),
            );
            canvas.fill_circle(
                dot_x,
                dot_y,
                2.4 * scale,
                Rgba::new(cr, cg, cb, (245.0 * op) as u8),
            );
        }
    }

    // 3. Connected-component metaball SDF field pass for parametric nodes
    let mut visited = vec![false; nodes.len()];
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    for i in 0..nodes.len() {
        if visited[i] || nodes[i].use_custom_sprite {
            visited[i] = true;
            continue;
        }
        let mut stack = vec![i];
        let mut comp = Vec::new();
        visited[i] = true;
        while let Some(u) = stack.pop() {
            comp.push(u);
            for v in 0..nodes.len() {
                if visited[v] || nodes[v].use_custom_sprite {
                    continue;
                }
                let dist = (nodes[u].cx - nodes[v].cx).hypot(nodes[u].cy - nodes[v].cy);
                let merge_reach = (nodes[u].r + nodes[v].r) * 2.55;
                if dist <= merge_reach {
                    visited[v] = true;
                    stack.push(v);
                }
            }
        }
        clusters.push(comp);
    }

    for cluster in &clusters {
        let mut x0 = canvas.width;
        let mut y0 = canvas.height;
        let mut x1 = 0i32;
        let mut y1 = 0i32;
        for &idx in cluster {
            let b = nodes[idx].bounds();
            x0 = x0.min(b[0]);
            y0 = y0.min(b[1]);
            x1 = x1.max(b[2]);
            y1 = y1.max(b[3]);
        }
        x0 = (x0 - 2).clamp(0, canvas.width - 1);
        y0 = (y0 - 2).clamp(0, canvas.height - 1);
        x1 = (x1 + 2).clamp(0, canvas.width - 1);
        y1 = (y1 + 2).clamp(0, canvas.height - 1);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        canvas.mark_dirty(x0, y0, x1 + 1, y1 + 1);

        for y in y0..=y1 {
            let py = y as f32 + 0.5;
            for x in x0..=x1 {
                let px = x as f32 + 0.5;
                let mut d_total = f32::INFINITY;
                let mut col_total = [0.0f32; 3];
                let mut op_total = 0.0f32;

                for &idx in cluster {
                    let node = &nodes[idx];
                    let (mut d_node, mut c_node) = node.eval_body(px, py);

                    if !node.is_latched
                        && let Some((d_tether, tab_rgb, melt_k)) = node.sd_latch_and_neck(px, py)
                    {
                        let (d_m, w_tab) = smin_blend(d_node, d_tether, melt_k);
                        d_node = d_m;
                        c_node = mix_rgb(c_node, tab_rgb, w_tab);
                    }

                    if d_total == f32::INFINITY {
                        d_total = d_node;
                        col_total = c_node;
                        op_total = node.opacity;
                    } else {
                        let k_pair = node.r * node.smin_pair_k;
                        let (d_m, w_new) = smin_blend(d_total, d_node, k_pair);
                        d_total = d_m;
                        col_total = mix_rgb(col_total, c_node, w_new);
                        op_total = op_total.max(node.opacity);
                    }
                }

                // Crisp Spec comic ink outline (`#13243B`) around VoxySubd + pure AA matte fill
                let cel_ink = skin.body_shape == SwarmBodyShape::VoxySubd;
                let ink_w = if cel_ink {
                    (nodes[cluster[0]].r * 0.055).clamp(1.05, 2.2)
                } else {
                    0.0
                };
                if d_total < 0.75 {
                    let cov = (0.5 - d_total).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let final_col = if cel_ink && d_total > -ink_w {
                            let ink_t = ((d_total + ink_w) / 0.85).clamp(0.0, 1.0);
                            mix_rgb(col_total, [19.0, 36.0, 59.0], ink_t)
                        } else {
                            col_total
                        };
                        let col = Rgba::new(
                            final_col[0].clamp(0.0, 255.0) as u8,
                            final_col[1].clamp(0.0, 255.0) as u8,
                            final_col[2].clamp(0.0, 255.0) as u8,
                            (255.0 * op_total) as u8,
                        );
                        canvas.blend_pixel(x, y, col, cov);
                    }
                }
            }
        }
    }

    // 3b. Bring-your-own-agent Custom PNG Sprite & Animated SpriteAtlas (Codex Pet v1/v2) pass
    for (c, node) in cursors.iter().zip(nodes.iter()) {
        if !node.use_custom_sprite {
            continue;
        }
        let r = node.r;
        let op = node.opacity;

        if node.use_sprite_atlas {
            let Some(atlas_cfg) = skin.sprite_atlas.as_ref() else {
                continue;
            };
            let Some(decoded) = sprites.atlas() else {
                continue;
            };
            // Subtle agent-colored ring when explicitly enabled OR for multi-agent split sub-agents!
            if atlas_cfg.accent_ring || c.parent_id.is_some() {
                let ring_alpha = if c.parent_id.is_some() { 185.0 } else { 145.0 };
                canvas.stroke_circle(
                    node.cx,
                    node.cy,
                    r * (atlas_cfg.scale * 1.04).max(0.95),
                    1.5 * scale,
                    Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (ring_alpha * op) as u8),
                );
            }
            let cols = u32::from(atlas_cfg.cols.max(1));
            let rows = u32::from(atlas_cfg.rows.max(1));
            let cell_w = (decoded.width / cols).max(1);
            let cell_h = (decoded.height / rows).max(1);
            let (row_idx, col_idx, flip_x) = select_atlas_cell(c, atlas_cfg);
            let src_x = u32::from(col_idx) * cell_w;
            let src_y = u32::from(row_idx) * cell_h;

            let aspect = (cell_w as f32) / (cell_h as f32);
            let base_half = r * atlas_cfg.scale;
            let (mut half_w, mut half_h) = if aspect >= 1.0 {
                (base_half, base_half / aspect)
            } else {
                (base_half * aspect, base_half)
            };
            let vertical_bias = node.dir_y.abs();
            let sx = node.squash * vertical_bias + node.stretch * (1.0 - vertical_bias);
            let sy = node.stretch * vertical_bias + node.squash * (1.0 - vertical_bias);
            half_w *= sx;
            half_h *= sy;

            canvas.draw_sprite_region_rgba(
                decoded.width,
                decoded.height,
                &decoded.rgba,
                src_x,
                src_y,
                cell_w,
                cell_h,
                node.cx,
                node.cy,
                half_w,
                half_h,
                flip_x,
                op,
            );
            continue;
        }

        let Some(sprite_cfg) = skin.sprites.as_ref() else {
            continue;
        };
        let Some(decoded) = sprites.sprite_for_mood(skin, c.mood) else {
            continue;
        };
        if sprite_cfg.accent_ring {
            canvas.stroke_circle(
                node.cx,
                node.cy,
                r * (sprite_cfg.scale * 0.92).max(1.0),
                1.8 * scale,
                Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (175.0 * op) as u8),
            );
        }
        let aspect = (decoded.width as f32) / (decoded.height.max(1) as f32);
        let base_half = r * sprite_cfg.scale;
        let (mut half_w, mut half_h) = if aspect >= 1.0 {
            (base_half, base_half / aspect)
        } else {
            (base_half * aspect, base_half)
        };
        // Apply squash-and-stretch subtly to the custom mascot sprite so it feels physically alive!
        let vertical_bias = node.dir_y.abs();
        let sx = node.squash * vertical_bias + node.stretch * (1.0 - vertical_bias);
        let sy = node.stretch * vertical_bias + node.squash * (1.0 - vertical_bias);
        half_w *= sx;
        half_h *= sy;
        let flip_x = sprite_cfg.flip_with_gaze && c.look_dx < -0.22;
        canvas.draw_sprite_rgba(
            decoded.width,
            decoded.height,
            &decoded.rgba,
            node.cx,
            node.cy,
            half_w,
            half_h,
            flip_x,
            op,
        );
    }

    // 4. Companion particles, celebration effects, expressive eyes/badges,
    //    DCC/Browser foreground signal cues & anti-overlap micro-tags
    let mut chip_items: Vec<(usize, String, i32)> = Vec::new();
    let mut chip_rects: Vec<[i32; 4]> = Vec::new();
    let pad_x = (10.0 * fscale).round() as i32;
    let chip_h = (22.0 * fscale).round() as i32;
    let show_pills = skin.effects.show_label_pill;
    let narrow_window = canvas.width < (820.0 * fscale) as i32;
    let max_chip_w = ((canvas.width as f32) * 0.56).max(96.0 * fscale).round() as i32;

    for (idx, (c, node)) in cursors.iter().zip(nodes.iter()).enumerate() {
        draw_companion_particles(canvas, c, node, skin, scale);
        draw_companion_face_and_crown(canvas, c, node, skin, scale);
        draw_voxy_paws(canvas, c, node, scale);
        draw_comic_entrance_and_motion_fx(canvas, c, node, scale);
        draw_signal_foreground_effects(canvas, c, node, skin, scale);

        let quiet_resting_idle = c.mood == SwarmGoopMood::Idle
            && c.verb.is_none()
            && c.detail.is_none()
            && c.target_progress.is_none();
        // Spec §B / #dcc-ops: when an `afield` owner tag or `SelectionReticle` / `TimelineKey`
        // role pill is already anchored cleanly above the target, suppress the duplicate pill
        // under Voxy so Voxy's paws & mechanical keycaps stay 100% crisp and uncluttered!
        let has_target_role_pill = c.highlight_rect.is_some();
        if node.is_latched || quiet_resting_idle || has_target_role_pill || !show_pills {
            continue;
        }
        let signal_tag = format_signal_suffix(c, skin);
        let mut label = match (&c.verb, signal_tag.as_deref(), c.target_progress) {
            (Some(v), Some(sig), Some(_)) => {
                let pct = (c.display_progress * 100.0).round() as i32;
                if v.eq_ignore_ascii_case(sig) || narrow_window {
                    format!("{} · {v} {pct}%", c.name)
                } else {
                    format!("{} · {v} [{sig}] {pct}%", c.name)
                }
            }
            (Some(v), None, Some(_)) => {
                let pct = (c.display_progress * 100.0).round() as i32;
                format!("{} · {v} {pct}%", c.name)
            }
            (None, Some(sig), Some(_)) => {
                let pct = (c.display_progress * 100.0).round() as i32;
                format!("{} · {sig} {pct}%", c.name)
            }
            (Some(v), Some(sig), None) => {
                if v.eq_ignore_ascii_case(sig) || narrow_window {
                    format!("{} · {v}", c.name)
                } else {
                    format!("{} · {v} [{sig}]", c.name)
                }
            }
            (Some(v), None, None) => format!("{} · {v}", c.name),
            (None, Some(sig), None) => format!("{} · {sig}", c.name),
            (None, None, Some(_)) => {
                let pct = (c.display_progress * 100.0).round() as i32;
                format!("{} {pct}%", c.name)
            }
            (None, None, None) => c.name.clone(),
        };
        let mut tw = measure_text(&label);
        if tw + pad_x * 2 > max_chip_w && label.chars().count() > 14 {
            let trimmed: String = label.chars().take(16).collect();
            label = format!("{trimmed}…");
            tw = measure_text(&label);
        }
        let chip_w = (tw + pad_x * 2).clamp(
            (58.0 * fscale) as i32,
            max_chip_w.max((64.0 * fscale) as i32),
        );
        let chip_x = (node.cx as i32 - chip_w / 2).clamp(8, (canvas.width - chip_w - 8).max(8));
        let top_min = if narrow_window { 28 } else { 44 };
        let chip_y = (node.cy as i32 + (node.r * 1.24) as i32 + (7.0 * fscale) as i32)
            .clamp(top_min, (canvas.height - chip_h - 8).max(top_min));
        chip_items.push((idx, label, chip_w));
        chip_rects.push([chip_x, chip_y, chip_w, chip_h]);
    }

    resolve_pill_repulsion(
        &mut chip_rects,
        canvas.width,
        canvas.height,
        (6.0 * fscale) as i32,
        0,
    );

    let pill_bg = skin.pill_bg_rgb();
    layouts.reserve(chip_items.len());
    for ((idx, label, chip_w), [chip_x, chip_y, _, _]) in chip_items.into_iter().zip(chip_rects) {
        let c = cursors[idx];
        let (cr, cg, cb) = c.rgb;
        let op = c.opacity;
        canvas.fill_round_rect(
            chip_x as f32,
            chip_y as f32,
            chip_w as f32,
            chip_h as f32,
            (chip_h as f32) * 0.5,
            Rgba::new(pill_bg.0, pill_bg.1, pill_bg.2, (232.0 * op) as u8),
        );
        canvas.stroke_round_rect(
            chip_x as f32,
            chip_y as f32,
            chip_w as f32,
            chip_h as f32,
            (chip_h as f32) * 0.5,
            1.15 * fscale,
            Rgba::new(cr, cg, cb, (195.0 * op) as u8),
        );
        if c.target_progress.is_some() {
            let bar_x = chip_x as f32 + 10.0 * fscale;
            let bar_w = (chip_w as f32 - 20.0 * fscale).max(8.0);
            let bar_y = (chip_y + chip_h) as f32 - 3.0 * fscale;
            canvas.fill_round_rect(
                bar_x,
                bar_y,
                bar_w * c.display_progress.clamp(0.0, 1.0),
                2.0 * fscale,
                1.0 * fscale,
                Rgba::new(cr, cg, cb, (235.0 * op) as u8),
            );
        }

        layouts.push(CursorTextLayout {
            title_text: label,
            title_rect: [
                chip_x + pad_x,
                chip_y + (2.0 * fscale) as i32,
                chip_x + chip_w - pad_x + 4,
                chip_y + chip_h - (2.0 * fscale) as i32,
            ],
            title_color: None,
            detail_text: None,
            detail_rect: None,
            opacity: op,
            detail_opacity: 0.0,
            compact_font: true,
        });
    }

    // 5. Floating 3D keycap glyphs & role-colored typed-text ink badges (Spec §B)
    for (c, node) in cursors.iter().zip(nodes.iter()) {
        if !c.keys.is_empty() && c.opacity > 0.05 {
            draw_floating_keycaps(canvas, c, node, fscale, measure_text, &mut layouts);
        }
    }

    layouts
}

/// Map live cursor motion, mood, verb hints, DCC/Browser signal slot, arrival/handoff,
/// and `look_at` angle to an exact `(row, col, flip_x)` cell inside a Codex v1 (`8x9`)
/// or Codex v2 (`8x11` with 16-angle look) or custom sprite atlas.
fn select_atlas_cell(c: &ActiveSwarmCursor, atlas: &SwarmSpriteAtlas) -> (u8, u8, bool) {
    let vx = c.vx as f32;
    let vy = c.vy as f32;
    let spd = vx.hypot(vy);

    // 1. Directional running / trotting takes precedence on brisk horizontal OR diagonal/vertical travel
    if (spd > 28.0 && vx.abs() >= vy.abs() * 0.45) || spd > 48.0 {
        let facing_right = if vx.abs() > 4.0 {
            vx >= 0.0
        } else {
            c.look_dx >= 0.0
        };
        let state_key = if facing_right {
            "move_right"
        } else {
            "move_left"
        };
        let (row, frames) = atlas.row_for_state(state_key);
        let col = ((c.elapsed_secs * atlas.fps).floor() as u32 % u32::from(frames.max(1))) as u8;
        return (row, col, false);
    }

    let imp = c.signal.as_ref().map(|s| s.impression);
    let verb_lower = c.verb.as_deref().unwrap_or("").to_ascii_lowercase();

    // 2. Codex v2 16-angle clockwise look-directions across rows 9 & 10 when `look_at` is set
    if c.look_at.is_some()
        && matches!(c.mood, SwarmGoopMood::Look | SwarmGoopMood::Work)
        && atlas.has_directional_look_rows()
        && c.look_dx.hypot(c.look_dy) > 0.25
    {
        let mut ang = c.look_dx.atan2(-c.look_dy);
        if ang < 0.0 {
            ang += std::f32::consts::TAU;
        }
        let sector = ((ang / std::f32::consts::TAU) * 16.0).round() as u8 % 16;
        let (row, col) = if sector < 8 {
            let (r, f) = atlas.row_for_state("look_a");
            (r, sector % f.max(1))
        } else {
            let (r, f) = atlas.row_for_state("look_b");
            (r, (sector - 8) % f.max(1))
        };
        return (row, col, false);
    }

    // 3. Semantic mood + DCC/Browser signal-slot + verb + arrival/handoff mapping across all 9 Codex states
    let verb_is_wait = verb_lower.contains("wait")
        || verb_lower.contains("pause")
        || verb_lower.contains("confirm")
        || verb_lower.contains("think")
        || verb_lower.contains("load");
    let verb_is_wave = verb_lower.contains("wave")
        || verb_lower.contains("hello")
        || verb_lower.contains("greet")
        || verb_lower.contains("swap");
    let verb_is_review = verb_lower.contains("review")
        || verb_lower.contains("inspect")
        || verb_lower.contains("audit")
        || verb_lower.contains("scan");
    let fresh_handoff_or_arrival = (c.handoff_from.is_some() && c.handoff_age_secs < 0.85)
        || (c.elapsed_secs < 0.80 && c.mood == SwarmGoopMood::Idle && imp.is_none());

    let state_key = if c.mood == SwarmGoopMood::Warn || imp == Some(SwarmCursorImpression::Warn) {
        "warn"
    } else if c.mood == SwarmGoopMood::Happy || imp == Some(SwarmCursorImpression::Done) {
        "happy"
    } else if imp == Some(SwarmCursorImpression::Wait)
        || (c.mood == SwarmGoopMood::Idle && verb_is_wait)
    {
        "wait"
    } else if c.mood == SwarmGoopMood::Shy || verb_is_wave || fresh_handoff_or_arrival {
        "wave"
    } else if c.mood == SwarmGoopMood::Look
        || imp == Some(SwarmCursorImpression::Extract)
        || verb_is_review
    {
        "review"
    } else if c.mood == SwarmGoopMood::Work
        || matches!(
            imp,
            Some(
                SwarmCursorImpression::Sculpt
                    | SwarmCursorImpression::Smooth
                    | SwarmCursorImpression::Bevel
                    | SwarmCursorImpression::Extrude
                    | SwarmCursorImpression::Mirror
                    | SwarmCursorImpression::Array
                    | SwarmCursorImpression::Boolean
                    | SwarmCursorImpression::Rig
                    | SwarmCursorImpression::Uv
                    | SwarmCursorImpression::Light
                    | SwarmCursorImpression::Render
                    | SwarmCursorImpression::Sim
                    | SwarmCursorImpression::Grab
                    | SwarmCursorImpression::Click
                    | SwarmCursorImpression::Type
                    | SwarmCursorImpression::Scroll
            )
        )
    {
        "work"
    } else {
        "idle"
    };

    let (row, frames) = atlas.row_for_state(state_key);
    let col = ((c.elapsed_secs * atlas.fps).floor() as u32 % u32::from(frames.max(1))) as u8;
    let flip_x = !atlas.has_directional_look_rows()
        && matches!(state_key, "review" | "work")
        && c.look_at.is_some()
        && c.look_dx < -0.35;
    (row, col, flip_x)
}

#[allow(clippy::too_many_arguments)]
fn draw_click_burst(
    canvas: &mut Canvas<'_>,
    px: f32,
    py: f32,
    age_secs: f32,
    goop_radius: f32,
    rgb: (u8, u8, u8),
    op: f32,
    skin: &SwarmSkinSpec,
    scale: f32,
) {
    let t = (age_secs / 0.52).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    let (r, g, b) = rgb;
    let alpha = ((1.0 - t) * 190.0 * op) as u8;
    if alpha == 0 {
        return;
    }
    match skin.effects.click_burst {
        SwarmBurstKind::None => {}
        SwarmBurstKind::Rings => {
            let radius = (goop_radius * 0.72 + eased * 26.0) * scale;
            canvas.stroke_circle(
                px,
                py,
                radius,
                (2.2 * (1.0 - t * 0.5)) * scale,
                Rgba::new(r, g, b, alpha),
            );
            let inner = (goop_radius * 0.45 + eased * 15.0) * scale;
            canvas.stroke_circle(
                px,
                py,
                inner,
                1.2 * scale,
                Rgba::new(233, 246, 251, ((1.0 - t) * 120.0 * op) as u8),
            );
        }
        SwarmBurstKind::Voxels => {
            let radius = (goop_radius * 0.72 + eased * 22.0) * scale;
            canvas.stroke_circle(
                px,
                py,
                radius,
                (1.8 * (1.0 - t * 0.5)) * scale,
                Rgba::new(r, g, b, ((1.0 - t) * 145.0 * op) as u8),
            );
            let dist = (goop_radius * 0.55 + eased * 26.0) * scale;
            let sz = ((5.2 * (1.0 - t * 0.45)) * scale).max(2.2 * scale);
            let dirs = [
                (-0.82f32, -0.78f32),
                (0.82, -0.72),
                (-0.74, 0.80),
                (0.78, 0.74),
            ];
            for (dx, dy) in dirs {
                canvas.fill_round_rect(
                    px + dx * dist - sz * 0.5,
                    py + dy * dist - sz * 0.5,
                    sz,
                    sz,
                    sz * 0.28,
                    Rgba::new(r, g, b, alpha),
                );
            }
        }
        SwarmBurstKind::Sparks => {
            let r0 = (goop_radius * 0.50 + eased * 14.0) * scale;
            let r1 = (goop_radius * 0.85 + eased * 28.0) * scale;
            let th = (2.0 * (1.0 - t * 0.4)) * scale;
            for i in 0..6 {
                let ang = (i as f32) * (std::f32::consts::TAU / 6.0) + 0.25;
                canvas.draw_line(
                    px + ang.cos() * r0,
                    py + ang.sin() * r0,
                    px + ang.cos() * r1,
                    py + ang.sin() * r1,
                    th,
                    Rgba::new(r, g, b, alpha),
                );
            }
        }
        SwarmBurstKind::Stars => {
            let dist = (goop_radius * 0.52 + eased * 25.0) * scale;
            let sr = (5.4 * (1.0 - t * 0.35)) * scale;
            let acc = skin.accent_rgb();
            for i in 0..4 {
                let ang = (i as f32) * (std::f32::consts::FRAC_PI_2) + 0.78;
                let col = if i % 2 == 0 {
                    Rgba::new(r, g, b, alpha)
                } else {
                    Rgba::new(acc.0, acc.1, acc.2, alpha)
                };
                canvas.draw_four_point_star(
                    px + ang.cos() * dist,
                    py + ang.sin() * dist,
                    sr,
                    1.4 * scale,
                    col,
                );
            }
        }
    }
}

fn format_signal_suffix(c: &ActiveSwarmCursor, skin: &SwarmSkinSpec) -> Option<String> {
    let sig = c.signal.as_ref()?;
    if let Some(badge) = sig.badge.as_deref() {
        return Some(badge.to_owned());
    }
    if let Some(ov_badge) = skin
        .resolve_impression_override(Some(sig))
        .and_then(|ov| ov.badge.as_deref())
    {
        return Some(ov_badge.to_owned());
    }
    if let Some(mod_name) = sig.modifier.as_deref() {
        if let Some(lvl) = sig.subd_level {
            return Some(format!("{mod_name} L{lvl}"));
        }
        return Some(mod_name.to_owned());
    }
    if let Some(lvl) = sig.subd_level {
        return Some(format!("SubD {lvl}"));
    }
    match sig.impression {
        SwarmCursorImpression::Idle | SwarmCursorImpression::Pointer => None,
        SwarmCursorImpression::Smooth => Some("Smooth".to_owned()),
        SwarmCursorImpression::Mirror => Some("Mirror".to_owned()),
        SwarmCursorImpression::Bevel => Some("Bevel".to_owned()),
        SwarmCursorImpression::Array => Some("Array".to_owned()),
        SwarmCursorImpression::Boolean => Some("Bool".to_owned()),
        SwarmCursorImpression::Extrude => Some("Extrude".to_owned()),
        SwarmCursorImpression::Sculpt => Some("Sculpt".to_owned()),
        SwarmCursorImpression::Rig => Some("Rig".to_owned()),
        SwarmCursorImpression::Uv => Some("UV".to_owned()),
        SwarmCursorImpression::Light => Some("Light".to_owned()),
        SwarmCursorImpression::Render => Some("Render".to_owned()),
        SwarmCursorImpression::Type => Some("Type".to_owned()),
        SwarmCursorImpression::Scroll => Some("Scroll".to_owned()),
        SwarmCursorImpression::Extract => Some("Extract".to_owned()),
        _ => None,
    }
}

/// Draw celebration animations (independent of particle kind) plus signature
/// companion micro-particles (Voxy drifting pixels, Hexie vertex node, Nody Bezier handles).
fn draw_companion_particles(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    scale: f32,
) {
    let r = node.r;
    let op = node.opacity;
    let phase = c.anim_phase * (skin.particles.orbit_speed / 3.0).max(0.2);
    let vel_lag_x = (-(c.vx as f32) * 0.015).clamp(-r * 0.35, r * 0.35);
    let vel_lag_y = (-(c.vy as f32) * 0.015).clamp(-r * 0.35, r * 0.35);
    let sec = skin.secondary_rgb();
    let acc = skin.accent_rgb();
    let ice = skin.eye_rgb();

    // 0. Dynamic velocity wake particles (stardust/voxel motes trailing behind brisk movement!)
    let vx = c.vx as f32;
    let vy = c.vy as f32;
    let spd = vx.hypot(vy);
    if spd > 38.0 {
        let nx = -vx / spd;
        let ny = -vy / spd;
        let px = -ny;
        let py = nx;
        let wake_strength = ((spd - 38.0) / 180.0).clamp(0.25, 1.0);
        for i in 0..4usize {
            let fi = (i + 1) as f32;
            let dist = r * (0.95 + fi * 0.42) * (0.75 + 0.35 * wake_strength);
            let flutter = ((phase * 3.2 + fi * 1.4).sin()) * r * 0.14;
            let wx = node.cx + nx * dist + px * flutter;
            let wy = node.cy + ny * dist + py * flutter;
            let fade = (1.0 - fi * 0.21).max(0.18) * wake_strength * op;
            let (wr, wg, wb) = if i % 2 == 0 { c.rgb } else { acc };
            let sz = (r * (0.20 - fi * 0.03)).max(2.2 * scale);
            if i % 2 == 0 {
                canvas.fill_round_rect(
                    wx - sz * 0.5,
                    wy - sz * 0.5,
                    sz,
                    sz,
                    sz * 0.32,
                    Rgba::new(wr, wg, wb, (215.0 * fade) as u8),
                );
            } else {
                canvas.draw_four_point_star(
                    wx,
                    wy,
                    sz * 0.85,
                    1.1 * scale,
                    Rgba::new(ice.0, ice.1, ice.2, (205.0 * fade) as u8),
                );
            }
        }
    }

    // 0b. State-reactive expressive micro-VFX across Wave / Work / Review (all skins + Codex Pets!)
    if c.mood == SwarmGoopMood::Shy {
        // Cheerful twin wave sparkles + soft welcoming outer halo
        let pulse = 0.5 + 0.5 * (phase * 2.4).sin();
        canvas.stroke_circle(
            node.cx,
            node.cy,
            r * (1.24 + 0.14 * pulse),
            1.4 * scale,
            Rgba::new(
                acc.0,
                acc.1,
                acc.2,
                (115.0 * (1.0 - pulse * 0.4) * op) as u8,
            ),
        );
        for side in [-1.0f32, 1.0] {
            let sx = node.cx + side * r * 1.15;
            let sy = node.cy - r * (0.95 + 0.16 * (phase * 2.8 + side).sin());
            canvas.draw_four_point_star(
                sx,
                sy,
                (r * 0.24).max(3.4 * scale),
                1.3 * scale,
                Rgba::new(ice.0, ice.1, ice.2, (235.0 * op) as u8),
            );
        }
    } else if c.mood == SwarmGoopMood::Work && spd <= 38.0 {
        // Luminous rotating orbital energy comet + active work sparks
        let comet_r = r * 1.38;
        for step in 0..5usize {
            let ang = phase * 1.85 - (step as f32) * 0.24;
            let ox = node.cx + ang.cos() * comet_r;
            let oy = node.cy + ang.sin() * comet_r;
            let fade = (1.0 - step as f32 * 0.18).max(0.18);
            let dot_r = (r * (0.12 - step as f32 * 0.014)).max(1.6 * scale);
            let (dr, dg, db) = if step == 0 { ice } else { c.rgb };
            canvas.fill_circle(
                ox,
                oy,
                dot_r,
                Rgba::new(dr, dg, db, (215.0 * fade * op) as u8),
            );
        }
    } else if c.mood == SwarmGoopMood::Look && c.look_at.is_some() {
        // Directional review focus-reticle glint oriented toward `look_at`
        let len = c.look_dx.hypot(c.look_dy).max(0.001);
        let dx = c.look_dx / len;
        let dy = c.look_dy / len;
        let gx = node.cx + dx * r * 1.42;
        let gy = node.cy + dy * r * 1.42;
        let pulse = 0.75 + 0.25 * (phase * 2.0).sin();
        canvas.stroke_circle(
            gx,
            gy,
            (r * 0.20 * pulse).max(3.2 * scale),
            1.3 * scale,
            Rgba::new(ice.0, ice.1, ice.2, (210.0 * op) as u8),
        );
        canvas.fill_circle(
            gx,
            gy,
            (r * 0.07).max(1.4 * scale),
            Rgba::new(acc.0, acc.1, acc.2, (240.0 * op) as u8),
        );
    }

    // 1. Declarative celebration visual (`motion.celebrate_animation` + `effects.celebrate_colors/count`)
    if c.mood == SwarmGoopMood::Happy {
        let palette = skin.celebrate_palette_rgb(c.rgb);
        let count = usize::from(skin.effects.celebrate_count).max(8);
        let burst_t = (c.celebrate_age * 1.8).clamp(0.0, 1.0);
        let burst_eased = 1.0 - (1.0 - burst_t).powi(3);
        match skin.motion.celebrate_animation {
            SwarmCelebrateAnimation::None => {}
            SwarmCelebrateAnimation::ConfettiHop => {
                // Expanding soft joy halo + ballistic-arc tumbling confetti voxels + rising sparkles!
                let ring_t = (c.celebrate_age * 1.1) % 1.0;
                canvas.stroke_circle(
                    node.cx,
                    node.cy,
                    r * (1.12 + ring_t * 0.92),
                    1.8 * scale,
                    Rgba::new(acc.0, acc.1, acc.2, ((1.0 - ring_t) * 165.0 * op) as u8),
                );
                if count > 0 {
                    for i in 0..count {
                        let (cr, cg, cb) = palette[i % palette.len()];
                        let ang =
                            phase * 0.82 + (i as f32) * (std::f32::consts::TAU / count as f32);
                        let arc_lift =
                            ((phase * 1.6 + i as f32 * 0.9).sin() * 0.5 + 0.5) * r * 0.22;
                        let orbit_r =
                            r * (1.30 + 0.40 * burst_eased + 0.10 * (phase + i as f32).sin());
                        let ox = node.cx + ang.cos() * orbit_r;
                        let oy = node.cy + ang.sin() * orbit_r * 0.80
                            - r * 0.16 * burst_eased
                            - arc_lift;
                        let s = (r * (0.26 - 0.02 * (i % 3) as f32)).max(3.4 * scale);
                        if i % 3 == 0 {
                            canvas.draw_four_point_star(
                                ox,
                                oy,
                                s * 0.72,
                                1.3 * scale,
                                Rgba::new(cr, cg, cb, (248.0 * op) as u8),
                            );
                        } else {
                            canvas.fill_round_rect(
                                ox - s * 0.5,
                                oy - s * 0.5,
                                s,
                                s,
                                s * 0.25,
                                Rgba::new(cr, cg, cb, (245.0 * op) as u8),
                            );
                        }
                    }
                }
            }
            SwarmCelebrateAnimation::RingBurst => {
                let cycle = (c.celebrate_age * 0.95) % 1.0;
                let (c0r, c0g, c0b) = palette[0];
                let (c1r, c1g, c1b) = palette[1 % palette.len()];
                let rad1 = r * (1.05 + cycle * 0.95);
                let a1 = ((1.0 - cycle) * 210.0 * op) as u8;
                canvas.stroke_circle(
                    node.cx,
                    node.cy,
                    rad1,
                    2.2 * scale,
                    Rgba::new(c0r, c0g, c0b, a1),
                );
                let cycle2 = (cycle + 0.5) % 1.0;
                let rad2 = r * (1.05 + cycle2 * 0.95);
                let a2 = ((1.0 - cycle2) * 185.0 * op) as u8;
                canvas.stroke_circle(
                    node.cx,
                    node.cy,
                    rad2,
                    1.6 * scale,
                    Rgba::new(c1r, c1g, c1b, a2),
                );
            }
            SwarmCelebrateAnimation::HaloSpin => {
                let halo_r = r * 1.38;
                let (hr, hg, hb) = palette[1 % palette.len()];
                canvas.stroke_circle(
                    node.cx,
                    node.cy,
                    halo_r,
                    1.8 * scale,
                    Rgba::new(hr, hg, hb, (155.0 * op) as u8),
                );
                let n = count.clamp(3, 8);
                for i in 0..n {
                    let (cr, cg, cb) = palette[i % palette.len()];
                    let ang = phase * 1.15 + (i as f32) * (std::f32::consts::TAU / n as f32);
                    let ox = node.cx + ang.cos() * halo_r;
                    let oy = node.cy + ang.sin() * halo_r;
                    canvas.fill_circle(
                        ox,
                        oy,
                        (r * 0.14).max(2.6 * scale),
                        Rgba::new(cr, cg, cb, (245.0 * op) as u8),
                    );
                }
            }
            SwarmCelebrateAnimation::SparkleRise => {
                let n = count.clamp(2, 10);
                for i in 0..n {
                    let (cr, cg, cb) = palette[i % palette.len()];
                    let u = ((c.celebrate_age * 0.85) + (i as f32) / (n as f32)) % 1.0;
                    let spread = ((i as f32) - (n as f32 - 1.0) * 0.5) / (n as f32).max(1.0);
                    let sx = node.cx + spread * r * 2.5 + (phase + i as f32).sin() * r * 0.18;
                    let sy = node.cy + r * 0.35 - u * r * 2.35;
                    let fade = (1.0 - u).clamp(0.0, 1.0);
                    let sr = (r * 0.24 * (0.65 + 0.35 * fade)).max(3.2 * scale);
                    canvas.draw_four_point_star(
                        sx,
                        sy,
                        sr,
                        1.4 * scale,
                        Rgba::new(cr, cg, cb, (245.0 * fade * op) as u8),
                    );
                }
            }
        }
        return;
    }

    if skin.particles.count == 0 {
        return;
    }

    match skin.particles.kind {
        SwarmParticleKind::Voxels => {
            if c.mood == SwarmGoopMood::Idle
                && skin.motion.idle_animation == SwarmIdleAnimation::OrbitalHover
            {
                // 100% original Voxy Free-Hover Idle: inclined orbital halo of 3-4 glowing pixel-voxels!
                let count = skin.particles.count.clamp(3, 4) as usize;
                let cols = [c.rgb, sec, acc, ice];
                for i in 0..count {
                    let ang = phase * 0.65 + (i as f32) * (std::f32::consts::TAU / count as f32);
                    let depth = 0.82 + 0.24 * ang.sin();
                    let ox = node.cx + ang.cos() * r * 1.48;
                    let oy = node.cy + ang.sin() * r * 0.62 - r * 0.26;
                    let s = (r * 0.26 * depth).max(3.4 * scale);
                    let (cr, cg, cb) = cols[i % cols.len()];
                    canvas.fill_round_rect(
                        ox - s * 0.5,
                        oy - s * 0.5,
                        s,
                        s,
                        s * 0.25,
                        Rgba::new(cr, cg, cb, (235.0 * op) as u8),
                    );
                }
            } else {
                // Active work/look or non-orbital idle: drifting square pixel-voxels off shoulder
                let b1 = phase.sin() * r * 0.09;
                let s1 = (r * 0.34).max(4.5 * scale);
                let p1x = node.cx - r * 1.18 + vel_lag_x - s1 * 0.5;
                let p1y = node.cy - r * 1.12 + b1 + vel_lag_y - s1 * 0.5;
                canvas.fill_round_rect(
                    p1x,
                    p1y,
                    s1,
                    s1,
                    s1 * 0.24,
                    Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (245.0 * op) as u8),
                );
                if skin.particles.count >= 2 {
                    let b2 = (phase * 1.25 + 1.1).cos() * r * 0.10;
                    let s2 = (r * 0.25).max(3.5 * scale);
                    let p2x = node.cx - r * 1.46 + vel_lag_x * 1.35 - s2 * 0.5;
                    let p2y = node.cy - r * 0.62 + b2 + vel_lag_y * 1.35 - s2 * 0.5;
                    canvas.fill_round_rect(
                        p2x,
                        p2y,
                        s2,
                        s2,
                        s2 * 0.24,
                        Rgba::new(sec.0, sec.1, sec.2, (230.0 * op) as u8),
                    );
                }
                if skin.particles.count >= 3 {
                    let b3 = (phase * 1.55 + 2.3).sin() * r * 0.11;
                    let s3 = (r * 0.20).max(3.0 * scale);
                    let p3x = node.cx + r * 1.22 + vel_lag_x * 1.15 - s3 * 0.5;
                    let p3y = node.cy - r * 0.96 + b3 + vel_lag_y * 1.15 - s3 * 0.5;
                    canvas.fill_round_rect(
                        p3x,
                        p3y,
                        s3,
                        s3,
                        s3 * 0.25,
                        Rgba::new(acc.0, acc.1, acc.2, (235.0 * op) as u8),
                    );
                }
                if skin.particles.count >= 4 {
                    let b4 = (phase * 1.85 + 0.7).cos() * r * 0.10;
                    let s4 = (r * 0.18).max(2.8 * scale);
                    let p4x = node.cx + r * 1.36 + vel_lag_x * 1.45 - s4 * 0.5;
                    let p4y = node.cy - r * 0.34 + b4 + vel_lag_y * 1.45 - s4 * 0.5;
                    canvas.fill_round_rect(
                        p4x,
                        p4y,
                        s4,
                        s4,
                        s4 * 0.25,
                        Rgba::new(ice.0, ice.1, ice.2, (220.0 * op) as u8),
                    );
                }
            }
            // Tiny crisp ice pixel accent nested inside top-left corner of Voxy (parametric Voxy only!)
            if node.body_shape == SwarmBodyShape::VoxySubd && !node.use_custom_sprite {
                let in_s = (r * 0.21).max(3.0 * scale);
                canvas.fill_round_rect(
                    node.cx - r * 0.68 + c.look_dx * r * 0.10 * node.gaze_strength - in_s * 0.5,
                    node.cy - r * 0.60 - in_s * 0.5,
                    in_s,
                    in_s,
                    in_s * 0.24,
                    Rgba::new(ice.0, ice.1, ice.2, (220.0 * op) as u8),
                );
            }
        }
        SwarmParticleKind::VertexNode => {
            // Hexie tethered floating MCP vertex-node orb on top-right facet
            let bob = phase.sin() * r * 0.08;
            let nx = node.cx + r * 0.86 + vel_lag_x;
            let ny = node.cy - r * 1.04 + bob + vel_lag_y;
            canvas.draw_dashed_line(
                node.cx + r * 0.44,
                node.cy - r * 0.68,
                nx,
                ny,
                1.4 * scale,
                3.0 * scale,
                3.0 * scale,
                Rgba::new(acc.0, acc.1, acc.2, (220.0 * op) as u8),
            );
            canvas.fill_circle(
                nx,
                ny,
                (r * 0.22).max(3.8 * scale),
                Rgba::new(22, 185, 230, (250.0 * op) as u8),
            );
            canvas.fill_circle(
                nx,
                ny,
                (r * 0.09).max(1.6 * scale),
                Rgba::new(ice.0, ice.1, ice.2, (250.0 * op) as u8),
            );
        }
        SwarmParticleKind::BezierHandles => {
            // Nody floating Bezier tangent arc + twin hollow control-vertex rings
            let sway = phase.sin() * r * 0.06;
            let lx = node.cx - r * 0.96 + vel_lag_x;
            let ly = node.cy - r * 0.82 + sway + vel_lag_y;
            let rx = node.cx + r * 0.96 + vel_lag_x;
            let ry = node.cy - r * 0.82 - sway + vel_lag_y;
            let mid_x = node.cx + vel_lag_x * 0.5;
            let mid_y = node.cy - r * 1.24 + vel_lag_y * 0.5;
            let arc_col = Rgba::new(22, 185, 230, (230.0 * op) as u8);
            canvas.draw_line(lx, ly, mid_x, mid_y, 1.5 * scale, arc_col);
            canvas.draw_line(mid_x, mid_y, rx, ry, 1.5 * scale, arc_col);
            let hr = (r * 0.16).max(3.0 * scale);
            let navy = skin.navy_rgb();
            for (hx, hy) in [(lx, ly), (rx, ry)] {
                canvas.fill_circle(
                    hx,
                    hy,
                    hr,
                    Rgba::new(navy.0, navy.1, navy.2, (240.0 * op) as u8),
                );
                canvas.stroke_circle(
                    hx,
                    hy,
                    hr,
                    1.4 * scale,
                    Rgba::new(ice.0, ice.1, ice.2, (250.0 * op) as u8),
                );
            }
        }
        SwarmParticleKind::None => {}
    }
}

/// Draw background DCC/Browser signal-slot visual cues behind the companion body.
fn draw_signal_background_effects(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    scale: f32,
) {
    draw_activity_effect(canvas, c, node, scale);
    draw_signal_aura(canvas, c, node, skin, scale);
}

/// Sustained activity visuals. Each draws only a few primitives per frame (no full-window
/// fills), so cost stays well under 0.2 ms even with many agents.
fn draw_activity_effect(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    scale: f32,
) {
    use dcc_buddy_protocol::skin::SwarmCursorEffect;
    let op = node.opacity;
    if op <= 0.02 {
        return;
    }
    let (r, g, b) = c.rgb;
    let t = c.elapsed_secs;
    let ink = Rgba::new(19, 36, 59, (242.0 * op) as u8);
    let paper = Rgba::new(255, 248, 232, (248.0 * op) as u8);
    match c.activity {
        SwarmCursorEffect::Scan => {
            // Spec §5 `outsideShutter`: ZERO interior tint or laser line over the viewport!
            // Draw crisp `#13243B`-backed cyan shutter corner brackets hugging the outer margin,
            // pulsing cleanly as the shutter closes.
            let w = canvas.width as f32;
            let h = canvas.height as f32;
            let beat = 0.5 + 0.5 * (t * 2.6).sin();
            let gap = (6.0 + (1.0 - beat) * 5.0) * scale;
            let arm = (18.0 + beat * 8.0) * scale;
            let th = (2.6 * scale).max(2.0);
            let cyan = Rgba::new(22, 185, 230, (246.0 * op) as u8);
            let corners = [
                (gap, gap, 1.0f32, 1.0f32),
                (w - gap, gap, -1.0, 1.0),
                (gap, h - gap, 1.0, -1.0),
                (w - gap, h - gap, -1.0, -1.0),
            ];
            for (x0, y0, sx, sy) in corners {
                canvas.draw_line(x0, y0, x0 + sx * arm, y0, th + 2.0 * scale, ink);
                canvas.draw_line(x0, y0, x0, y0 + sy * arm, th + 2.0 * scale, ink);
                canvas.draw_line(x0, y0, x0 + sx * arm, y0, th, cyan);
                canvas.draw_line(x0, y0, x0, y0 + sy * arm, th, cyan);
            }
        }
        SwarmCursorEffect::Seek => {
            // Spec §5 `search`: comic cream-lens magnifying glass (`#FFF8E8` + `#13243B` ink)
            // with role-hue highlight bar gliding smoothly beside Voxy + subtle radar ripple.
            let p = (t / 1.65).fract();
            let rad_ripple = node.r * (1.25 + 1.45 * p);
            canvas.stroke_circle(
                node.cx,
                node.cy,
                rad_ripple,
                1.3 * scale,
                Rgba::new(r, g, b, (115.0 * (1.0 - p) * op) as u8),
            );
            let sweep = (t * 2.2).sin();
            let gx = node.cx + node.r * (1.35 + 0.35 * sweep);
            let gy = node.cy + node.r * (0.30 + 0.22 * (t * 1.5).cos());
            let lens_r = (node.r * 0.42).clamp(7.0 * scale, 14.0 * scale);
            // Magnifier handle
            canvas.draw_line(
                gx + lens_r * 0.72,
                gy + lens_r * 0.72,
                gx + lens_r * 1.48,
                gy + lens_r * 1.48,
                (3.6 * scale).max(2.6),
                ink,
            );
            // Cream lens fill + ink rim + role-hue scan line inside lens
            canvas.fill_circle(gx, gy, lens_r, paper);
            canvas.stroke_circle(gx, gy, lens_r, (2.2 * scale).max(1.8), ink);
            canvas.draw_line(
                gx - lens_r * 0.52,
                gy + 1.0 * scale,
                gx + lens_r * 0.48,
                gy + 1.0 * scale,
                (1.8 * scale).max(1.4),
                Rgba::new(r, g, b, (242.0 * op) as u8),
            );
        }
        SwarmCursorEffect::Assemble => {
            // Spec §5 `connecting`: curved cord (`#996333`) + cream 2-prong plug hovering
            // playfully near a cream wall socket as Voxy probes/connects to the host.
            let beat = 0.5 + 0.5 * (t * 2.8).sin();
            let hand_x = node.cx + node.r * 0.78;
            let hand_y = node.cy + node.r * 0.12;
            let sock_x = node.cx + node.r * 2.55;
            let sock_y = node.cy + node.r * 0.16;
            let tip_x = sock_x - (16.0 - 5.5 * beat) * scale;
            let tip_y = sock_y;
            let cord_col = Rgba::new(153, 99, 51, (238.0 * op) as u8);
            // Curved cord from Voxy's side to plug body
            let mid_x = (hand_x + tip_x) * 0.5;
            let mid_y = hand_y + node.r * 0.42;
            let segs = 8usize;
            let mut px = hand_x;
            let mut py = hand_y;
            for i in 1..=segs {
                let u = i as f32 / segs as f32;
                let omt = 1.0 - u;
                let nx = omt * omt * hand_x + 2.0 * omt * u * mid_x + u * u * tip_x;
                let ny = omt * omt * hand_y + 2.0 * omt * u * mid_y + u * u * tip_y;
                canvas.draw_line(px, py, nx, ny, (2.0 * scale).max(1.5), cord_col);
                px = nx;
                py = ny;
            }
            // Cream 2-prong plug
            let pw = 8.0 * scale;
            let ph = 8.0 * scale;
            canvas.fill_round_rect(tip_x - pw, tip_y - ph * 0.5, pw, ph, 2.2 * scale, paper);
            canvas.stroke_round_rect(
                tip_x - pw,
                tip_y - ph * 0.5,
                pw,
                ph,
                2.2 * scale,
                1.3 * scale,
                ink,
            );
            canvas.draw_line(
                tip_x,
                tip_y - 2.0 * scale,
                tip_x + 3.5 * scale,
                tip_y - 2.0 * scale,
                1.4 * scale,
                ink,
            );
            canvas.draw_line(
                tip_x,
                tip_y + 2.0 * scale,
                tip_x + 3.5 * scale,
                tip_y + 2.0 * scale,
                1.4 * scale,
                ink,
            );
            // Cream wall socket
            let sw = 12.0 * scale;
            let sh = 15.0 * scale;
            canvas.fill_round_rect(sock_x, sock_y - sh * 0.5, sw, sh, 3.0 * scale, paper);
            canvas.stroke_round_rect(
                sock_x,
                sock_y - sh * 0.5,
                sw,
                sh,
                3.0 * scale,
                1.3 * scale,
                ink,
            );
            canvas.draw_line(
                sock_x + 3.5 * scale,
                sock_y - 2.6 * scale,
                sock_x + 3.5 * scale,
                sock_y + 2.6 * scale,
                1.5 * scale,
                ink,
            );
            canvas.draw_line(
                sock_x + 8.0 * scale,
                sock_y - 2.6 * scale,
                sock_x + 8.0 * scale,
                sock_y + 2.6 * scale,
                1.5 * scale,
                ink,
            );
        }
        _ => {}
    }
}

fn draw_signal_aura(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    scale: f32,
) {
    let r = node.r;
    let op = node.opacity;
    match skin.effects.aura_style {
        SwarmAuraStyle::None => return,
        SwarmAuraStyle::Ring => {
            let pulse = 0.5 + 0.5 * (c.anim_phase * 1.2).sin();
            canvas.stroke_circle(
                node.cx,
                node.cy,
                r * (1.28 + 0.08 * pulse),
                1.6 * scale,
                Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (135.0 * op) as u8),
            );
            return;
        }
        SwarmAuraStyle::Corners => {
            let bx = r * 1.26;
            let by = r * 1.20;
            let tick = (r * 0.30).max(4.5 * scale);
            let col = Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (195.0 * op) as u8);
            let th = 1.5 * scale;
            for sx in [-1.0f32, 1.0] {
                for sy in [-1.0f32, 1.0] {
                    let cx = node.cx + sx * bx;
                    let cy = node.cy + sy * by;
                    canvas.draw_line(cx, cy, cx - sx * tick, cy, th, col);
                    canvas.draw_line(cx, cy, cx, cy - sy * tick, th, col);
                }
            }
            return;
        }
        SwarmAuraStyle::Adaptive => {}
    }
    let Some(sig) = c.signal.as_ref() else {
        return;
    };
    let inten = sig.intensity.unwrap_or(0.65);
    let mod_lower = sig.modifier.as_deref().unwrap_or("").to_ascii_lowercase();
    let is_mirror = sig.symmetry == Some(true)
        || sig.impression == SwarmCursorImpression::Mirror
        || mod_lower.contains("mirror")
        || mod_lower.contains("sym");
    let is_array = sig.impression == SwarmCursorImpression::Array || mod_lower.contains("array");
    let is_sculpt = matches!(
        sig.impression,
        SwarmCursorImpression::Sculpt | SwarmCursorImpression::Smooth
    );

    if is_sculpt {
        // Dual concentric breathing sculpting / smoothing brush aura + 4 orbiting clay/vertex motes!
        let pulse = 0.5 + 0.5 * (c.anim_phase * 1.4).sin();
        let rad = r * (1.35 + 0.45 * inten + 0.08 * pulse);
        canvas.stroke_circle(
            node.cx,
            node.cy,
            rad,
            1.6 * scale,
            Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (125.0 * op) as u8),
        );
        canvas.stroke_circle(
            node.cx,
            node.cy,
            rad * 0.84,
            1.0 * scale,
            Rgba::new(233, 246, 251, (65.0 * op) as u8),
        );
        for i in 0..4usize {
            let ang = c.anim_phase * 1.25 + (i as f32) * std::f32::consts::FRAC_PI_2;
            let mx = node.cx + ang.cos() * rad;
            let my = node.cy + ang.sin() * rad;
            canvas.fill_circle(
                mx,
                my,
                (r * 0.09).max(1.8 * scale),
                Rgba::new(233, 246, 251, (205.0 * op) as u8),
            );
        }
    }

    if is_mirror {
        // Dashed vertical symmetry plane + translucent reflected ghost voxel beside Voxy!
        let axis_x = node.cx + r * 1.38;
        canvas.draw_dashed_line(
            axis_x,
            node.cy - r * 1.25,
            axis_x,
            node.cy + r * 1.25,
            1.4 * scale,
            4.0 * scale,
            3.5 * scale,
            Rgba::new(22, 185, 230, (190.0 * op) as u8),
        );
        let ghost_x = axis_x + r * 0.72;
        let gs = r * 0.78;
        canvas.fill_round_rect(
            ghost_x - gs * 0.5,
            node.cy - gs * 0.5,
            gs,
            gs,
            gs * node.subd_ratio.clamp(0.15, 0.45),
            Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (72.0 * op) as u8),
        );
        canvas.stroke_round_rect(
            ghost_x - gs * 0.5,
            node.cy - gs * 0.5,
            gs,
            gs,
            gs * node.subd_ratio.clamp(0.15, 0.45),
            1.1 * scale,
            Rgba::new(233, 246, 251, (150.0 * op) as u8),
        );
    }

    if is_array {
        // 2 translucent mini-voxel array instances fanning neatly behind Voxy!
        for k in [2usize, 1] {
            let kf = k as f32;
            let off_x = r * (0.62 * kf);
            let off_y = -r * (0.28 * kf);
            let s = r * (1.28 - 0.16 * kf);
            let a = (105.0 - 28.0 * kf).max(28.0) * op;
            canvas.fill_round_rect(
                node.cx + off_x - s * 0.5,
                node.cy + off_y - s * 0.5,
                s,
                s,
                s * 0.28,
                Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, a as u8),
            );
        }
    }

    if sig.impression == SwarmCursorImpression::Light {
        // Warm studio key-light directional rays + shimmering bokeh star glints
        let warm = skin.warn_rgb();
        let lcol = Rgba::new(warm.0, warm.1, warm.2, (175.0 * op) as u8);
        for ang in [-0.50f32, 0.0, 0.50] {
            let x0 = node.cx + r * 1.12 * ang.cos();
            let y0 = node.cy + r * 1.12 * ang.sin();
            let x1 = node.cx + r * 1.76 * ang.cos();
            let y1 = node.cy + r * 1.76 * ang.sin();
            canvas.draw_line(x0, y0, x1, y1, 1.8 * scale, lcol);
        }
        let glint_t = 0.65 + 0.35 * (c.anim_phase * 2.2).sin();
        canvas.draw_four_point_star(
            node.cx + r * 1.56,
            node.cy - r * 0.72,
            (r * 0.24 * glint_t).max(3.2 * scale),
            1.2 * scale,
            Rgba::new(255, 245, 200, (230.0 * op) as u8),
        );
    }

    if sig.impression == SwarmCursorImpression::Sim {
        // Swirling simulation vortex micro-particles
        let acc = skin.accent_rgb();
        for i in 0..6usize {
            let fi = i as f32;
            let ang = c.anim_phase * 2.1 + fi * (std::f32::consts::TAU / 6.0);
            let swirl_r = r * (1.15 + 0.32 * ((c.anim_phase + fi * 0.7).sin() * 0.5 + 0.5));
            let sx = node.cx + ang.cos() * swirl_r;
            let sy = node.cy + ang.sin() * swirl_r;
            let (sr, sg, sb) = if i % 2 == 0 { c.rgb } else { acc };
            canvas.fill_circle(
                sx,
                sy,
                (r * 0.11).max(2.0 * scale),
                Rgba::new(sr, sg, sb, (210.0 * op) as u8),
            );
        }
    }
}

/// Draw crisp foreground DCC/Browser signal-slot indicators (SubD cage brackets,
/// Bevel chamfers, UV 2x2 checker tile, Boolean cut, Extrude arrow, Type caret, Wait voxels).
fn draw_signal_foreground_effects(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    scale: f32,
) {
    if skin.effects.aura_style != SwarmAuraStyle::Adaptive {
        return;
    }
    let Some(sig) = c.signal.as_ref() else {
        return;
    };
    let r = node.r;
    let op = node.opacity;
    let ice = skin.eye_rgb();
    let warn = skin.warn_rgb();
    let mod_lower = sig.modifier.as_deref().unwrap_or("").to_ascii_lowercase();

    // Wireframe / SubD-0 cage corner ticks framing Voxy's cube!
    if sig.wireframe == Some(true) || sig.subd_level == Some(0) {
        let bx = r * 1.16;
        let by = r * 1.10;
        let tick = (r * 0.30).max(4.5 * scale);
        let col = Rgba::new(ice.0, ice.1, ice.2, (215.0 * op) as u8);
        let th = 1.4 * scale;
        for sx in [-1.0f32, 1.0] {
            for sy in [-1.0f32, 1.0] {
                let cx = node.cx + sx * bx;
                let cy = node.cy + sy * by;
                canvas.draw_line(cx, cy, cx - sx * tick, cy, th, col);
                canvas.draw_line(cx, cy, cx, cy - sy * tick, th, col);
            }
        }
    }

    if sig.impression == SwarmCursorImpression::Bevel || mod_lower.contains("bevel") {
        // Luminous 45-degree chamfer accent lines on top-right & bottom-left corners
        let col = Rgba::new(ice.0, ice.1, ice.2, (240.0 * op) as u8);
        canvas.draw_line(
            node.cx + r * 0.56,
            node.cy - r * 1.06,
            node.cx + r * 1.10,
            node.cy - r * 0.52,
            2.1 * scale,
            col,
        );
        canvas.draw_line(
            node.cx - r * 1.10,
            node.cy + r * 0.52,
            node.cx - r * 0.56,
            node.cy + r * 1.06,
            2.1 * scale,
            col,
        );
    }

    if sig.impression == SwarmCursorImpression::Uv || mod_lower.contains("uv") {
        // Adorable 2x2 cyan/ice UV checkerboard badge at top-right shoulder
        let cell = (r * 0.24).max(3.5 * scale);
        let ox = node.cx + r * 0.84;
        let oy = node.cy - r * 1.08;
        for row in 0..2 {
            for col_i in 0..2 {
                let light = (row + col_i) % 2 == 0;
                let rgba = if light {
                    Rgba::new(ice.0, ice.1, ice.2, (245.0 * op) as u8)
                } else {
                    Rgba::new(11, 31, 69, (240.0 * op) as u8)
                };
                canvas.fill_round_rect(
                    ox + (col_i as f32) * cell,
                    oy + (row as f32) * cell,
                    cell,
                    cell,
                    1.0,
                    rgba,
                );
            }
        }
    }

    if sig.impression == SwarmCursorImpression::Extrude || mod_lower.contains("extrude") {
        let ax0 = node.cx + r * 1.10;
        let ax1 = node.cx + r * 1.66;
        let col = Rgba::new(ice.0, ice.1, ice.2, (240.0 * op) as u8);
        canvas.draw_line(ax0, node.cy, ax1, node.cy, 2.0 * scale, col);
        canvas.draw_line(
            ax1,
            node.cy,
            ax1 - r * 0.26,
            node.cy - r * 0.22,
            2.0 * scale,
            col,
        );
        canvas.draw_line(
            ax1,
            node.cy,
            ax1 - r * 0.26,
            node.cy + r * 0.22,
            2.0 * scale,
            col,
        );
    }

    if sig.impression == SwarmCursorImpression::Boolean || mod_lower.contains("bool") {
        let s = r * 0.58;
        canvas.stroke_round_rect(
            node.cx + r * 0.52,
            node.cy - r * 1.12,
            s,
            s,
            s * 0.18,
            1.6 * scale,
            Rgba::new(warn.0, warn.1, warn.2, (235.0 * op) as u8),
        );
    }

    if sig.impression == SwarmCursorImpression::Render {
        // Horizontal live scanline sweep across Voxy's face
        let scan_t = (c.anim_phase * 0.45).sin();
        let sy = node.cy + scan_t * r * 0.68;
        canvas.draw_line(
            node.cx - r * 0.88,
            sy,
            node.cx + r * 0.88,
            sy,
            1.8 * scale,
            Rgba::new(ice.0, ice.1, ice.2, (210.0 * op) as u8),
        );
    }

    if sig.impression == SwarmCursorImpression::Type {
        // Pulsing vertical text caret beside Voxy
        let blink_on = (c.anim_phase * 2.2).sin() > -0.2;
        if blink_on {
            let cx = node.cx + r * 1.24;
            canvas.draw_line(
                cx,
                node.cy - r * 0.56,
                cx,
                node.cy + r * 0.56,
                2.2 * scale,
                Rgba::new(ice.0, ice.1, ice.2, (245.0 * op) as u8),
            );
        }
    }

    if sig.impression == SwarmCursorImpression::Wait {
        // Smooth 6-dot comet-tail orbiting progress spinner (head-to-tail alpha & radius taper)
        let acc = skin.accent_rgb();
        for i in 0..6usize {
            let tail = i as f32 / 5.0;
            let ang = c.anim_phase * 2.4 - (i as f32) * 0.48;
            let ox = node.cx + ang.cos() * r * 1.38;
            let oy = node.cy + ang.sin() * r * 1.38;
            let rad = (r * (0.16 - 0.08 * tail)).max(1.8 * scale);
            let alpha = ((1.0 - tail * 0.72) * 245.0 * op) as u8;
            let (wr, wg, wb) = if i == 0 {
                ice
            } else if i <= 2 {
                c.rgb
            } else {
                acc
            };
            canvas.fill_circle(ox, oy, rad, Rgba::new(wr, wg, wb, alpha));
        }
    }

    if sig.impression == SwarmCursorImpression::Warn {
        let pulse = 0.5 + 0.5 * (c.anim_phase * 3.0).sin();
        canvas.stroke_round_rect(
            node.cx - r * 1.10,
            node.cy - r * 1.04,
            r * 2.20,
            r * 2.08,
            r * 0.52,
            2.0 * scale,
            Rgba::new(warn.0, warn.1, warn.2, (235.0 * op) as u8),
        );
        // Outer pulsing amber radar halo + top-right alert spark ticks
        canvas.stroke_circle(
            node.cx,
            node.cy,
            r * (1.30 + 0.16 * pulse),
            1.4 * scale,
            Rgba::new(
                warn.0,
                warn.1,
                warn.2,
                ((1.0 - pulse * 0.65) * 170.0 * op) as u8,
            ),
        );
        for side in [-1.0f32, 1.0] {
            let tx = node.cx + side * r * 1.18;
            let ty = node.cy - r * 1.06;
            canvas.draw_line(
                tx,
                ty,
                tx + side * r * 0.24,
                ty - r * 0.22,
                1.8 * scale,
                Rgba::new(warn.0, warn.1, warn.2, (240.0 * op) as u8),
            );
        }
    }
}

fn draw_companion_face_and_crown(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    scale: f32,
) {
    let r = node.r;
    let op = node.opacity;
    let gaze_mul = node.gaze_strength;
    // Dynamic 2.5D head-turn bias: front face + eyes shift unmistakably toward `look_at`!
    let front_bias = if node.body_shape == SwarmBodyShape::VoxySubd && !node.use_custom_sprite {
        r * (node.bevel_depth * 0.48 + c.look_dx * 0.22 * gaze_mul)
    } else {
        0.0
    };
    let gaze_x = node.cx + front_bias + c.look_dx * r * 0.16 * gaze_mul;
    let gaze_y = node.cy + c.look_dy * r * 0.19 * gaze_mul + r * 0.02;

    let eye_rgb = skin.eye_rgb();
    let pupil_rgb = skin.pupil_rgb();
    let blush_rgb = skin.blush_rgb();
    let succ_rgb = skin.success_rgb();
    let eye_col = Rgba::new(eye_rgb.0, eye_rgb.1, eye_rgb.2, (252.0 * op) as u8);
    let pupil_col = Rgba::new(pupil_rgb.0, pupil_rgb.1, pupil_rgb.2, (252.0 * op) as u8);

    // Subtle luminous gaze-lock focus ticks when actively looking at a reference/controller!
    if skin.motion.gaze_ticks
        && c.look_at.is_some()
        && matches!(c.mood, SwarmGoopMood::Look | SwarmGoopMood::Work)
    {
        let len = c.look_dx.hypot(c.look_dy);
        if len > 0.25 {
            let ux = c.look_dx / len;
            let uy = c.look_dy / len;
            let pulse = 0.65 + 0.35 * (c.anim_phase * 2.1).sin();
            for (k, dist_mul) in [(0usize, 1.38f32), (1usize, 1.66f32)] {
                let tx = node.cx + ux * r * dist_mul;
                let ty = node.cy + uy * r * dist_mul;
                let sz = (r * (0.14 - 0.03 * k as f32)).max(2.4 * scale);
                let alpha = ((if k == 0 { 220.0 } else { 140.0 }) * pulse * op) as u8;
                canvas.fill_round_rect(
                    tx - sz * 0.5,
                    ty - sz * 0.5,
                    sz,
                    sz,
                    sz * 0.3,
                    Rgba::new(eye_rgb.0, eye_rgb.1, eye_rgb.2, alpha),
                );
            }
        }
    }

    // Completion badge for Happy/Done mood (rendered for both parametric & custom_sprite agents!)
    if c.mood == SwarmGoopMood::Happy {
        draw_done_badge(canvas, node, succ_rgb, op, skin.effects.done_badge, scale);
    }

    // Custom PNG sprites bring their own face artwork; skip parametric blush/eyes.
    if !node.use_custom_sprite {
        // V2 Soft radial cheek blush (always subtle warm glow on V2; brighter on Happy/Shy)
        let blush_a = match c.mood {
            SwarmGoopMood::Shy => 0.56,
            SwarmGoopMood::Happy => 0.44,
            SwarmGoopMood::Warn => 0.12,
            _ => 0.24,
        };
        let blush = Rgba::new(
            blush_rgb.0,
            blush_rgb.1,
            blush_rgb.2,
            (255.0 * blush_a * op) as u8,
        );
        for side in [-1.0f32, 1.0] {
            canvas.fill_round_rect(
                gaze_x + side * r * 0.45 - r * 0.16,
                gaze_y + r * 0.21 - r * 0.085,
                r * 0.32,
                r * 0.17,
                r * 0.085,
                blush,
            );
        }

        let blink_iv = skin.motion.blink_interval_secs;
        let natural_blink = blink_iv > 0.25
            && c.blink_timer > (blink_iv - 0.16)
            && c.blink_timer < (blink_iv - 0.04);
        let eye_spacing = r * 0.28;
        let is_focused = skin.motion.focused_brows
            && (c.mood == SwarmGoopMood::Work
                || matches!(
                    c.signal.as_ref().map(|s| s.impression),
                    Some(
                        SwarmCursorImpression::Grab
                            | SwarmCursorImpression::Sculpt
                            | SwarmCursorImpression::Rig
                            | SwarmCursorImpression::Extrude
                            | SwarmCursorImpression::Type
                            | SwarmCursorImpression::Click
                    )
                ));
        let is_curious = c.mood == SwarmGoopMood::Look;
        let is_surprised = (c.wake_pop_age < 0.62 && c.mood != SwarmGoopMood::Idle)
            || (is_curious
                && (c.activity != dcc_buddy_protocol::skin::SwarmCursorEffect::None
                    || c.verb.is_some()));
        let is_worried = c.mood == SwarmGoopMood::Warn;

        if c.mood == SwarmGoopMood::Happy {
            let arc_w = r * 0.21;
            let arc_h = r * 0.14;
            let thick = (r * 0.11).max(1.8 * scale);
            for side in [-1.0f32, 1.0] {
                let ex = gaze_x + side * eye_spacing;
                let ey = gaze_y + r * 0.02;
                canvas.draw_line(
                    ex - arc_w,
                    ey + arc_h * 0.4,
                    ex,
                    ey - arc_h * 0.6,
                    thick,
                    eye_col,
                );
                canvas.draw_line(
                    ex,
                    ey - arc_h * 0.6,
                    ex + arc_w,
                    ey + arc_h * 0.4,
                    thick,
                    eye_col,
                );
            }
        } else if c.mood == SwarmGoopMood::Blink || natural_blink {
            let ew = r * 0.26;
            let thick = (r * 0.10).max(1.7 * scale);
            for side in [-1.0f32, 1.0] {
                let ex = gaze_x + side * eye_spacing;
                canvas.draw_line(ex - ew * 0.5, gaze_y, ex + ew * 0.5, gaze_y, thick, eye_col);
            }
        } else {
            match skin.geometry.eye_style {
                SwarmEyeStyle::VoxelSquare => {
                    // V2 Voxy signature eyes (Spec §E): softer squircle sockets + cursor/behavior
                    // tracking dark pupils + dual catchlights + comic wide-eye surprise mode!
                    let sw = (r * if is_surprised { 0.43 } else { 0.36 }).max(4.6 * scale);
                    let sh = (r * if is_surprised {
                        0.56
                    } else if is_focused {
                        0.38
                    } else {
                        0.45
                    })
                    .max(5.2 * scale);
                    let pw = sw * if is_surprised { 0.46 } else { 0.52 };
                    let ph = sh * if is_surprised { 0.48 } else { 0.56 };
                    let p_off_x = c.look_dx * sw * 0.31 * gaze_mul;
                    let p_off_y = c.look_dy * sh * 0.26 * gaze_mul;
                    let glint_big = (pw * 0.28).max(1.2 * scale);
                    let glint_small = (pw * 0.16).max(0.85 * scale);
                    let glint_col = Rgba::new(255, 255, 255, (248.0 * op) as u8);
                    let glint_ice = Rgba::new(189, 239, 250, (228.0 * op) as u8);
                    let warm_eye = Rgba::new(255, 254, 248, (254.0 * op) as u8);
                    let socket_ink = Rgba::new(19, 36, 59, (245.0 * op) as u8);
                    let socket_stroke = (r * 0.045).clamp(0.9, 1.8 * scale);
                    for side in [-1.0f32, 1.0] {
                        let ex = gaze_x + side * (r * if is_surprised { 0.31 } else { 0.29 });
                        let er = sw * if is_surprised { 0.46 } else { 0.40 };
                        canvas.fill_round_rect(
                            ex - sw * 0.5,
                            gaze_y - sh * 0.5,
                            sw,
                            sh,
                            er,
                            warm_eye,
                        );
                        // Spec Voxy.draw: crisp `#13243B` ink stroke around squircle eye sockets
                        if r >= 8.0 {
                            canvas.stroke_round_rect(
                                ex - sw * 0.5,
                                gaze_y - sh * 0.5,
                                sw,
                                sh,
                                er,
                                socket_stroke,
                                socket_ink,
                            );
                        }
                        let px = ex + p_off_x;
                        let py = gaze_y + p_off_y;
                        canvas.fill_round_rect(
                            px - pw * 0.5,
                            py - ph * 0.5,
                            pw,
                            ph,
                            pw * 0.44,
                            socket_ink,
                        );
                        if skin.motion.eye_catchlight {
                            if is_surprised {
                                // Exaggerated anime 4-point star sparkle inside wide eyes!
                                canvas.draw_four_point_star(
                                    px - pw * 0.12,
                                    py - ph * 0.14,
                                    (pw * 0.46).max(2.2 * scale),
                                    (1.25 * scale).max(1.0),
                                    glint_col,
                                );
                                canvas.fill_circle(
                                    px + pw * 0.22,
                                    py + ph * 0.22,
                                    glint_small * 1.15,
                                    glint_ice,
                                );
                            } else {
                                // Spec dual catchlights: primary white top-left + `#BDEFFA` bottom-right
                                canvas.fill_circle(
                                    px - pw * 0.18,
                                    py - ph * 0.22,
                                    glint_big,
                                    glint_col,
                                );
                                canvas.fill_circle(
                                    px + pw * 0.18,
                                    py + ph * 0.20,
                                    glint_small,
                                    glint_ice,
                                );
                            }
                        }
                        // Mood-carrying curved brows (extra high arched brows on comic wide-eye surprise!)
                        let brow_th = (r * 0.072).max(1.3 * scale);
                        if is_worried {
                            canvas.draw_line(
                                ex - sw * 0.44,
                                gaze_y - sh * 0.66 + side * r * 0.06,
                                ex + sw * 0.44,
                                gaze_y - sh * 0.66 - side * r * 0.06,
                                brow_th,
                                pupil_col,
                            );
                        } else if is_surprised {
                            canvas.draw_line(
                                ex - sw * 0.34,
                                gaze_y - sh * 0.64,
                                ex,
                                gaze_y - sh * 0.76,
                                brow_th,
                                pupil_col,
                            );
                            canvas.draw_line(
                                ex,
                                gaze_y - sh * 0.76,
                                ex + sw * 0.34,
                                gaze_y - sh * 0.64,
                                brow_th,
                                pupil_col,
                            );
                        } else if is_focused {
                            canvas.draw_line(
                                ex - sw * 0.44,
                                gaze_y - sh * 0.62 - side * r * 0.045,
                                ex + sw * 0.44,
                                gaze_y - sh * 0.62 + side * r * 0.045,
                                brow_th,
                                pupil_col,
                            );
                        } else if is_curious {
                            canvas.draw_line(
                                ex - sw * 0.36,
                                gaze_y - sh * 0.68,
                                ex + sw * 0.36,
                                gaze_y - sh * 0.72,
                                brow_th * 0.85,
                                Rgba::new(
                                    pupil_col.r,
                                    pupil_col.g,
                                    pupil_col.b,
                                    (185.0 * op) as u8,
                                ),
                            );
                        }
                    }
                }
                SwarmEyeStyle::Pill => {
                    let ew = (r * 0.24).max(2.6 * scale);
                    let eh = (r * 0.48).max(5.5 * scale);
                    for side in [-1.0f32, 1.0] {
                        let ex = gaze_x + side * eye_spacing;
                        canvas.fill_round_rect(
                            ex - ew * 0.5,
                            gaze_y - eh * 0.5,
                            ew,
                            eh,
                            ew * 0.5,
                            eye_col,
                        );
                    }
                }
                SwarmEyeStyle::Visor => {
                    // Dual-tone glowing capsules inside dark visor + gaze tracking
                    let ew = (r * 0.23).max(2.6 * scale);
                    let eh = (r * if is_focused { 0.38 } else { 0.47 }).max(5.2 * scale);
                    let left_ex = gaze_x - eye_spacing;
                    let right_ex = gaze_x + eye_spacing;
                    let acc = skin.accent_rgb();
                    canvas.fill_round_rect(
                        left_ex - ew * 0.5,
                        gaze_y - eh * 0.5,
                        ew,
                        eh,
                        ew * 0.5,
                        eye_col,
                    );
                    canvas.fill_round_rect(
                        right_ex - ew * 0.5,
                        gaze_y - eh * 0.5,
                        ew,
                        eh,
                        ew * 0.5,
                        Rgba::new(acc.0, acc.1, acc.2, (252.0 * op) as u8),
                    );
                }
            }
        }

        // V2 Expressive micro-mouths (Spec §E): cat-w on Happy, tiny o on Look, gentle curve otherwise
        let my = gaze_y + r * 0.31;
        let m_th = (r * 0.068).max(1.2 * scale);
        let m_col = Rgba::new(pupil_col.r, pupil_col.g, pupil_col.b, (230.0 * op) as u8);
        match c.mood {
            SwarmGoopMood::Happy => {
                // Cute tiny `w` smile
                let mw = r * 0.15;
                let mh = r * 0.07;
                canvas.draw_line(
                    gaze_x - mw,
                    my - mh * 0.3,
                    gaze_x - mw * 0.45,
                    my + mh,
                    m_th,
                    m_col,
                );
                canvas.draw_line(
                    gaze_x - mw * 0.45,
                    my + mh,
                    gaze_x,
                    my - mh * 0.1,
                    m_th,
                    m_col,
                );
                canvas.draw_line(
                    gaze_x,
                    my - mh * 0.1,
                    gaze_x + mw * 0.45,
                    my + mh,
                    m_th,
                    m_col,
                );
                canvas.draw_line(
                    gaze_x + mw * 0.45,
                    my + mh,
                    gaze_x + mw,
                    my - mh * 0.3,
                    m_th,
                    m_col,
                );
            }
            SwarmGoopMood::Look => {
                // Playful comic `:O` surprise mouth (filled ink oval + tiny coral accent)
                let mr = (r * if is_surprised { 0.11 } else { 0.08 }).max(2.0 * scale);
                canvas.fill_round_rect(
                    gaze_x - mr * 0.85,
                    my - mr * 0.75,
                    mr * 1.7,
                    mr * 1.9,
                    mr * 0.85,
                    m_col,
                );
                canvas.fill_circle(
                    gaze_x,
                    my + mr * 0.45,
                    mr * 0.42,
                    Rgba::new(251, 113, 133, (230.0 * op) as u8),
                );
            }
            SwarmGoopMood::Warn => {
                // Anxious small chevron
                let mw = r * 0.12;
                let mh = r * 0.06;
                canvas.draw_line(gaze_x - mw, my + mh, gaze_x, my - mh * 0.6, m_th, m_col);
                canvas.draw_line(gaze_x, my - mh * 0.6, gaze_x + mw, my + mh, m_th, m_col);
            }
            _ => {
                // Gentle micro-smile
                let mw = r * 0.11;
                let mh = r * 0.045;
                canvas.draw_line(gaze_x - mw, my - mh * 0.2, gaze_x, my + mh, m_th, m_col);
                canvas.draw_line(gaze_x, my + mh, gaze_x + mw, my - mh * 0.2, m_th, m_col);
            }
        }
    }

    // Minimal geometric DCC Crown badge perched cleanly above the top edge
    let crown_x = node.cx + front_bias;
    let crown_y = node.cy - r * 1.12;
    match c.crown {
        SwarmGoopCrown::None => {}
        SwarmGoopCrown::Joint => {
            let cr = (r * 0.22).max(3.5 * scale);
            canvas.fill_circle(
                crown_x,
                crown_y,
                cr,
                Rgba::new(11, 31, 69, (225.0 * op) as u8),
            );
            canvas.stroke_circle(
                crown_x,
                crown_y,
                cr,
                1.4 * scale,
                Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (250.0 * op) as u8),
            );
            canvas.fill_circle(
                crown_x,
                crown_y,
                cr * 0.36,
                Rgba::new(233, 246, 251, (245.0 * op) as u8),
            );
        }
        SwarmGoopCrown::Clay => {
            let cr = (r * 0.16).max(2.8 * scale);
            canvas.fill_circle(
                crown_x,
                crown_y + r * 0.10,
                cr,
                Rgba::new(233, 246, 251, (230.0 * op) as u8),
            );
        }
        SwarmGoopCrown::Spark => {
            // Spec Voxy.drawCrown: golden `#FACC15` 3-point Lead crown + `#13243B` ink + `#FFEDAD` highlight band
            let cw = (r * 0.48).max(7.5 * scale);
            let ch = (r * 0.32).max(5.0 * scale);
            let cy_base = node.cy - r * 0.94;
            let pts = [
                (crown_x - cw * 0.44, cy_base),
                (crown_x - cw * 0.52, cy_base - ch * 0.82),
                (crown_x - cw * 0.18, cy_base - ch * 0.38),
                (crown_x, cy_base - ch * 1.08),
                (crown_x + cw * 0.18, cy_base - ch * 0.38),
                (crown_x + cw * 0.52, cy_base - ch * 0.82),
                (crown_x + cw * 0.44, cy_base),
            ];
            canvas.fill_and_stroke_polygon(
                &pts,
                Rgba::new(250, 204, 21, (252.0 * op) as u8),
                Rgba::new(19, 36, 59, (245.0 * op) as u8),
                (1.35 * scale).max(1.1),
            );
            // Warm `#FFEDAD` inner base highlight stripe
            canvas.draw_line(
                crown_x - cw * 0.30,
                cy_base - ch * 0.18,
                crown_x + cw * 0.30,
                cy_base - ch * 0.18,
                (1.6 * scale).max(1.2),
                Rgba::new(255, 237, 173, (235.0 * op) as u8),
            );
        }
        SwarmGoopCrown::Node => {
            let cr = (r * 0.17).max(3.0 * scale);
            let col = Rgba::new(22, 185, 230, (245.0 * op) as u8);
            canvas.stroke_circle(crown_x - cr * 0.7, crown_y, cr, 1.3 * scale, col);
            canvas.stroke_circle(crown_x + cr * 0.7, crown_y, cr, 1.3 * scale, col);
        }
        SwarmGoopCrown::Cam => {
            let cr = (r * 0.20).max(3.2 * scale);
            canvas.fill_circle(
                crown_x,
                crown_y,
                cr * 1.35,
                Rgba::new(244, 63, 94, (110.0 * op) as u8),
            );
            canvas.fill_circle(
                crown_x,
                crown_y,
                cr,
                Rgba::new(255, 92, 118, (250.0 * op) as u8),
            );
        }
    }
}

/// Role-colored object selection, property/slider edit, and text-input field ink FX.
/// Every visual effect inherits the acting agent's `c.rgb` so viewers immediately know
/// which agent is selecting an object, modifying a property, or typing text.
#[allow(clippy::too_many_arguments)]
fn draw_agent_selection_and_edit_fx(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    rect: [f32; 4],
    scale: f32,
    fscale: f32,
    measure_text: &mut dyn FnMut(&str) -> i32,
    layouts: &mut Vec<CursorTextLayout>,
) {
    use dcc_buddy_protocol::skin::SwarmCursorTool;
    let op = c.opacity;
    if op <= 0.04 {
        return;
    }
    let [raw_x, raw_y, raw_w, raw_h] = rect;
    if raw_w < 6.0 || raw_h < 6.0 {
        return;
    }
    // Clamp target rect cleanly inside canvas bounds (handles small/split windows safely)
    let rx = raw_x.clamp(6.0, (canvas.width as f32 - 12.0).max(6.0));
    let ry = raw_y.clamp(6.0, (canvas.height as f32 - 12.0).max(6.0));
    let rw = raw_w.min((canvas.width as f32 - rx - 6.0).max(6.0));
    let rh = raw_h.min((canvas.height as f32 - ry - 6.0).max(6.0));
    let (r, g, b) = if c.mood == SwarmGoopMood::Happy {
        (16u8, 185u8, 129u8) // Spec `#10B981` verified green on Done
    } else {
        c.rgb
    };
    let pulse = 0.5 + 0.5 * (c.anim_phase * 2.2).sin();
    let pad = (3.5 * scale) + pulse * 1.4 * scale;
    let x = (rx - pad).max(4.0);
    let y = (ry - pad).max(4.0);
    let w = (rw + pad * 2.0).min((canvas.width as f32 - x - 4.0).max(6.0));
    let h = (rh + pad * 2.0).min((canvas.height as f32 - y - 4.0).max(6.0));
    let rad = (8.0 * scale).min(w * 0.25).min(h * 0.25);

    let is_prop_edit = c.tool == SwarmCursorTool::RigAxis
        || matches!(
            c.signal.as_ref().map(|s| s.impression),
            Some(
                SwarmCursorImpression::Smooth
                    | SwarmCursorImpression::Bevel
                    | SwarmCursorImpression::Extrude
                    | SwarmCursorImpression::Sculpt
            )
        );
    let is_type = c.tool == SwarmCursorTool::Type || !c.keys.is_empty();
    let aspect = (rw / rh.max(1.0)).max(rh / rw.max(1.0));
    let is_3d_object =
        !is_prop_edit && !is_type && rw >= 48.0 * scale && rh >= 48.0 * scale && aspect <= 3.2;

    if is_type {
        // Spec §B `afield`: crisp role-hue focus border + subtle outer ring (ZERO murky interior fill!),
        // dark `#111318` owner tag perched OUTSIDE top-left with 2px role-hue bottom accent,
        // crisp 2px role-hue caret + tiny white ink-outlined contact-puck paw tapping underneath!
        let frad = (6.0 * scale).min(rw * 0.25).min(rh * 0.25);
        canvas.stroke_round_rect(
            rx - 2.0 * scale,
            ry - 2.0 * scale,
            rw + 4.0 * scale,
            rh + 4.0 * scale,
            frad + 2.0 * scale,
            3.2 * scale,
            Rgba::new(r, g, b, ((40.0 + 18.0 * pulse) * op) as u8),
        );
        canvas.stroke_round_rect(
            rx,
            ry,
            rw,
            rh,
            frad,
            (1.6 * scale).max(1.4),
            Rgba::new(r, g, b, (238.0 * op) as u8),
        );

        // Spec §B `.afield .tag`: solid role-hue rounded pill perched OUTSIDE top-left
        // (`left: 8px; top: -18px; border-radius: 9px; background: var(--hue); color: #fff`).
        let tag_label = match c.verb.as_deref() {
            Some(v) if !v.is_empty() && v.chars().count() <= 20 => format!("{} · {v}", c.name),
            _ => c.name.clone(),
        };
        let tag_tw = measure_text(&tag_label);
        let tag_pad_x = (9.0 * fscale).round() as i32;
        let dot_w = (12.0 * fscale).round() as i32;
        let tag_h = (20.0 * fscale).round() as i32;
        let tag_w = (tag_tw + tag_pad_x * 2 + dot_w)
            .min(((canvas.width as f32) * 0.60) as i32)
            .max((64.0 * fscale) as i32);
        let tag_x = (rx.round() as i32 + (8.0 * scale).round() as i32)
            .clamp(6, (canvas.width - tag_w - 6).max(6));
        let tag_y = (ry.round() as i32 - tag_h - (4.0 * scale).round() as i32)
            .clamp(4, (canvas.height - tag_h - 4).max(4));
        let tag_rad = (tag_h as f32) * 0.5;
        let ink = Rgba::new(19, 36, 59, (240.0 * op) as u8);
        let verified_type = c.mood == SwarmGoopMood::Happy;
        let (tr, tg, tb) = if verified_type {
            (16, 185, 129)
        } else {
            (r, g, b)
        };
        canvas.fill_round_rect(
            tag_x as f32,
            tag_y as f32,
            tag_w as f32,
            tag_h as f32,
            tag_rad,
            Rgba::new(tr, tg, tb, (248.0 * op) as u8),
        );
        canvas.stroke_round_rect(
            tag_x as f32,
            tag_y as f32,
            tag_w as f32,
            tag_h as f32,
            tag_rad,
            (1.25 * scale).max(1.1),
            ink,
        );
        // Tiny white mini-voxy eye dot inside left of pill
        canvas.fill_circle(
            tag_x as f32 + (9.5 * fscale),
            tag_y as f32 + (tag_h as f32) * 0.5,
            3.0 * fscale,
            Rgba::new(255, 255, 255, (250.0 * op) as u8),
        );
        layouts.push(CursorTextLayout {
            title_text: tag_label,
            title_rect: [
                tag_x + tag_pad_x + dot_w - (4.0 * fscale) as i32,
                tag_y + (1.5 * fscale) as i32,
                tag_x + tag_w - tag_pad_x + 4,
                tag_y + tag_h - (2.0 * fscale) as i32,
            ],
            title_color: Some((255, 255, 255)),
            detail_text: None,
            detail_rect: None,
            opacity: op,
            detail_opacity: 0.0,
            compact_font: true,
        });

        // Spec §B `caret .paw`: crisp 2px vertical role-hue caret + tiny white ink-outlined contact puck
        // tapping cleanly underneath the caret edge!
        if c.mood == SwarmGoopMood::Happy {
            // Verified emerald checkmark `✓` at right inside edge of field
            let ck_x = rx + rw - 16.0 * scale;
            let ck_y = ry + rh * 0.5;
            let ck_r = (6.0 * scale).min(rh * 0.32);
            let ck_col = Rgba::new(16, 185, 129, (250.0 * op) as u8);
            let ck_th = (2.1 * scale).max(1.6);
            canvas.draw_line(
                ck_x - ck_r * 0.6,
                ck_y,
                ck_x - ck_r * 0.1,
                ck_y + ck_r * 0.55,
                ck_th,
                ck_col,
            );
            canvas.draw_line(
                ck_x - ck_r * 0.1,
                ck_y + ck_r * 0.55,
                ck_x + ck_r * 0.72,
                ck_y - ck_r * 0.48,
                ck_th,
                ck_col,
            );
        } else {
            let progress_x = c
                .target_progress
                .map(|_| c.display_progress.clamp(0.08, 0.94))
                .unwrap_or_else(|| 0.14 + 0.74 * (c.elapsed_secs * 0.24).fract());
            let caret_x = rx + 12.0 * scale + (rw - 24.0 * scale).max(8.0) * progress_x;
            let caret_h = (rh * 0.56).clamp(12.0 * scale, 22.0 * scale);
            let caret_cy = ry + rh.min(36.0 * scale) * 0.5;
            if (c.anim_phase * 2.8).sin() > -0.35 {
                canvas.draw_line(
                    caret_x,
                    caret_cy - caret_h * 0.5,
                    caret_x,
                    caret_cy + caret_h * 0.5,
                    (2.0 * scale).max(1.6),
                    Rgba::new(r, g, b, (252.0 * op) as u8),
                );
            }
            // Tiny white ink-outlined contact-puck paw bouncing cleanly beneath the caret!
            let tap = (c.anim_phase * 5.2).sin().abs();
            let puck_r = (4.2 * scale).clamp(3.2, 6.5);
            let puck_y = caret_cy + caret_h * 0.5 + puck_r + 1.8 * scale + tap * 2.6 * scale;
            let ink = Rgba::new(19, 36, 59, (242.0 * op) as u8);
            canvas.fill_circle(
                caret_x,
                puck_y,
                puck_r,
                Rgba::new(255, 255, 255, (252.0 * op) as u8),
            );
            canvas.stroke_circle(caret_x, puck_y, puck_r, (1.25 * scale).max(1.0), ink);
        }
        return;
    }

    if is_3d_object {
        // Spec #dcc-ops `SelectionReticle` (ZERO interior tint fill — never tints the 3D viewport!):
        // Double-stroked comic ink (`#13243B`) + role-hue outer corner brackets tightening onto
        // the target bounds, subtle receding 3D depth corner hints, bottom-left X/Y/Z axis triad,
        // and crisp `#11151D` `drawRolePill` perched cleanly ABOVE top-center of the bounding box!
        let ink = Rgba::new(19, 36, 59, (242.0 * op) as u8);
        let accent = Rgba::new(r, g, b, (248.0 * op) as u8);
        let dx = (w * 0.10).clamp(10.0 * scale, 28.0 * scale);
        let dy = -(h * 0.09).clamp(8.0 * scale, 22.0 * scale);
        let bx = (x + dx).min((canvas.width as f32 - w - 4.0).max(4.0));
        let by = (y + dy).max(4.0);

        let front_corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        let back_corners = [(bx, by), (bx + w, by), (bx + w, by + h), (bx, by + h)];

        // 1. Lightweight receding 3D wireframe depth cues (back dashed + 4 corner struts, zero fill!)
        let back_col = Rgba::new(r, g, b, ((82.0 + 18.0 * pulse) * op) as u8);
        let back_th = (1.15 * scale).max(1.0);
        for i in 0..4 {
            let (x0, y0) = back_corners[i];
            let (x1, y1) = back_corners[(i + 1) % 4];
            canvas.draw_dashed_line(x0, y0, x1, y1, back_th, 5.0 * scale, 5.0 * scale, back_col);
        }
        let depth_col = Rgba::new(r, g, b, ((125.0 + 25.0 * pulse) * op) as u8);
        let depth_th = (1.25 * scale).max(1.05);
        for i in 0..4 {
            let (fx, fy) = front_corners[i];
            let (rx0, ry0) = back_corners[i];
            canvas.draw_line(fx, fy, rx0, ry0, depth_th, depth_col);
        }

        // 2. Spec `drawCornerBrackets`: bold `#13243B` ink backing + vibrant `role_hue` outer L-brackets
        let arm = (22.0 * scale).min(w * 0.24).min(h * 0.24).max(10.0 * scale);
        let fg_th = (2.6 * scale).max(2.1);
        let bg_th = fg_th + (2.0 * scale).max(1.6);
        let brk_corners = [
            (x, y, 1.0f32, 1.0f32),
            (x + w, y, -1.0, 1.0),
            (x, y + h, 1.0, -1.0),
            (x + w, y + h, -1.0, -1.0),
        ];
        for (cx0, cy0, sx, sy) in brk_corners {
            canvas.draw_line(cx0, cy0, cx0 + sx * arm, cy0, bg_th, ink);
            canvas.draw_line(cx0, cy0, cx0, cy0 + sy * arm, bg_th, ink);
        }
        for (cx0, cy0, sx, sy) in brk_corners {
            canvas.draw_line(cx0, cy0, cx0 + sx * arm, cy0, fg_th, accent);
            canvas.draw_line(cx0, cy0, cx0, cy0 + sy * arm, fg_th, accent);
        }

        // 3. Thin hairline perimeter connecting the 4 brackets (zero interior tint!)
        canvas.stroke_round_rect(
            x,
            y,
            w,
            h,
            2.5 * scale,
            (1.1 * scale).max(1.0),
            Rgba::new(r, g, b, (118.0 * op) as u8),
        );

        // 4. Mini X/Y/Z axis triad at bottom-left corner (keeps center 100% unobstructed!)
        let ax_len = (16.0 * scale).min(w * 0.22).min(h * 0.22).max(10.0 * scale);
        let ax0 = x + 10.0 * scale;
        let ay0 = y + h - 10.0 * scale;
        let ax_th = (2.0 * scale).max(1.5);
        canvas.draw_line(
            ax0,
            ay0,
            ax0 + ax_len,
            ay0,
            ax_th,
            Rgba::new(239, 68, 68, (238.0 * op) as u8),
        );
        canvas.draw_line(
            ax0,
            ay0,
            ax0,
            ay0 - ax_len,
            ax_th,
            Rgba::new(34, 197, 94, (238.0 * op) as u8),
        );
        canvas.draw_line(
            ax0,
            ay0,
            ax0 + ax_len * 0.62,
            ay0 - ax_len * 0.52,
            ax_th,
            Rgba::new(59, 130, 246, (238.0 * op) as u8),
        );
        canvas.fill_circle(
            ax0,
            ay0,
            2.4 * scale,
            Rgba::new(255, 255, 255, (245.0 * op) as u8),
        );

        // 5. Spec `drawRolePill` perched cleanly ABOVE top-center of bounding box!
        let verified = c.mood == SwarmGoopMood::Happy;
        let obj_lbl = c
            .signal
            .as_ref()
            .and_then(|s| s.badge.as_deref())
            .or(c.verb.as_deref())
            .unwrap_or(&c.name);
        let pill_text = if verified {
            if obj_lbl.ends_with('✓') {
                obj_lbl.to_owned()
            } else {
                format!("{obj_lbl} ✓")
            }
        } else if obj_lbl.is_empty() || obj_lbl == c.name || obj_lbl.starts_with(&c.name) {
            obj_lbl.to_owned()
        } else {
            format!("{} · {obj_lbl}", c.name)
        };
        draw_dcc_role_pill(
            canvas,
            x + w * 0.5,
            (by - 14.0 * fscale).max(16.0),
            &pill_text,
            c.rgb,
            verified,
            op,
            fscale,
            measure_text,
            layouts,
        );
        return;
    }

    // Spec #dcc-ops `TimelineKey` (wide horizontal timeline strip: ZERO interior tint covering frames!)
    let is_timeline_scrub = is_prop_edit && rw >= rh * 4.5;
    if is_timeline_scrub {
        let ink = Rgba::new(19, 36, 59, (240.0 * op) as u8);
        let accent = Rgba::new(r, g, b, (242.0 * op) as u8);
        let verified = c.mood == SwarmGoopMood::Happy;
        let frac = c
            .signal
            .as_ref()
            .and_then(|s| s.intensity)
            .unwrap_or_else(|| 0.35 + 0.45 * (0.5 + 0.5 * (c.anim_phase * 1.4).sin()))
            .clamp(0.05, 0.95);
        canvas.stroke_round_rect(
            rx,
            ry,
            rw,
            rh,
            4.0 * scale,
            (1.6 * scale).max(1.3),
            Rgba::new(r, g, b, (185.0 * op) as u8),
        );
        // Playhead line (`#38BDF8`) + stamped keyframe diamond (`◆`) at active frame!
        let play_x = rx + 10.0 * scale + (rw - 20.0 * scale).max(12.0) * frac;
        let mid_y = ry + rh * 0.5;
        canvas.draw_line(
            play_x,
            ry + 2.0 * scale,
            play_x,
            ry + rh - 2.0 * scale,
            (2.0 * scale).max(1.6),
            Rgba::new(56, 189, 248, (245.0 * op) as u8),
        );
        let kr = (6.5 * scale).min(rh * 0.36).max(4.5);
        let dia = [
            (play_x, mid_y - kr),
            (play_x + kr, mid_y),
            (play_x, mid_y + kr),
            (play_x - kr, mid_y),
        ];
        canvas.fill_and_stroke_polygon(&dia, accent, ink, (1.4 * scale).max(1.1));
        // Role pill perched cleanly above playhead
        let base_lbl = c
            .signal
            .as_ref()
            .and_then(|s| s.badge.as_deref())
            .or(c.verb.as_deref())
            .unwrap_or("Timeline");
        let tl_text = if verified {
            if base_lbl.ends_with('✓') {
                format!("◆ {base_lbl}")
            } else {
                format!("◆ {base_lbl} ✓")
            }
        } else if base_lbl == c.name || base_lbl.starts_with(&c.name) {
            base_lbl.to_owned()
        } else {
            format!("{} · {base_lbl}", c.name)
        };
        draw_dcc_role_pill(
            canvas,
            play_x,
            (ry - 14.0 * fscale).max(16.0),
            &tl_text,
            c.rgb,
            verified,
            op,
            fscale,
            measure_text,
            layouts,
        );
        return;
    }

    // 1. Flat 2D UI control / property highlight frame (ZERO text-obscuring interior tint!)
    let ink = Rgba::new(19, 36, 59, (240.0 * op) as u8);
    canvas.stroke_round_rect(
        x - 1.5 * scale,
        y - 1.5 * scale,
        w + 3.0 * scale,
        h + 3.0 * scale,
        rad + 1.5 * scale,
        3.0 * scale,
        Rgba::new(r, g, b, ((44.0 + 20.0 * pulse) * op) as u8),
    );
    canvas.stroke_round_rect(
        x,
        y,
        w,
        h,
        rad,
        (1.65 * scale).max(1.4),
        Rgba::new(r, g, b, ((215.0 + 30.0 * pulse) * op) as u8),
    );

    // 2. Crisp `#13243B`-backed 4-corner selection brackets
    let brk = (10.0 * scale).min(w * 0.24).min(h * 0.24).max(5.0 * scale);
    let brk_th = (2.2 * scale).max(1.7);
    let hi = Rgba::new(
        r.saturating_add(40),
        g.saturating_add(40),
        b.saturating_add(40),
        (248.0 * op) as u8,
    );
    let corners = [
        (x, y, 1.0f32, 1.0f32),
        (x + w, y, -1.0, 1.0),
        (x, y + h, 1.0, -1.0),
        (x + w, y + h, -1.0, -1.0),
    ];
    for (cx0, cy0, sx, sy) in corners {
        canvas.draw_line(cx0, cy0, cx0 + sx * brk, cy0, brk_th + 1.5 * scale, ink);
        canvas.draw_line(cx0, cy0, cx0, cy0 + sy * brk, brk_th + 1.5 * scale, ink);
        canvas.draw_line(cx0, cy0, cx0 + sx * brk, cy0, brk_th, hi);
        canvas.draw_line(cx0, cy0, cx0, cy0 + sy * brk, brk_th, hi);
    }

    // 3. Property / slider edit effect: live role-hued scrub track + glowing thumb bead + role pill above
    if is_prop_edit {
        let track_x = rx + 6.0 * scale;
        let track_w = (rw - 12.0 * scale).max(16.0 * scale);
        let track_y = ry + rh - 4.5 * scale;
        let frac = c
            .signal
            .as_ref()
            .and_then(|s| s.intensity)
            .unwrap_or_else(|| 0.35 + 0.45 * (0.5 + 0.5 * (c.anim_phase * 1.4).sin()))
            .clamp(0.08, 0.96);
        canvas.fill_round_rect(
            track_x,
            track_y,
            track_w,
            3.0 * scale,
            1.5 * scale,
            Rgba::new(15, 23, 42, (165.0 * op) as u8),
        );
        canvas.fill_round_rect(
            track_x,
            track_y,
            track_w * frac,
            3.0 * scale,
            1.5 * scale,
            Rgba::new(r, g, b, (242.0 * op) as u8),
        );
        let knob_x = track_x + track_w * frac;
        let knob_y = track_y + 1.5 * scale;
        canvas.fill_circle(
            knob_x,
            knob_y,
            5.0 * scale,
            Rgba::new(r, g, b, (110.0 * op) as u8),
        );
        canvas.fill_circle(
            knob_x,
            knob_y,
            3.2 * scale,
            Rgba::new(255, 255, 255, (252.0 * op) as u8),
        );
        canvas.stroke_circle(knob_x, knob_y, 3.2 * scale, 1.3 * scale, ink);

        let verified = c.mood == SwarmGoopMood::Happy;
        let prop_lbl = c
            .signal
            .as_ref()
            .and_then(|s| s.badge.as_deref())
            .or(c.verb.as_deref())
            .unwrap_or(&c.name);
        let pill_text = if verified {
            if prop_lbl.ends_with('✓') {
                prop_lbl.to_owned()
            } else {
                format!("{prop_lbl} ✓")
            }
        } else if prop_lbl == c.name || prop_lbl.starts_with(&c.name) {
            prop_lbl.to_owned()
        } else {
            format!("{} · {prop_lbl}", c.name)
        };
        draw_dcc_role_pill(
            canvas,
            rx + rw * 0.5,
            (ry - 14.0 * fscale).max(16.0),
            &pill_text,
            c.rgb,
            verified,
            op,
            fscale,
            measure_text,
            layouts,
        );
    }
}

/// Spec `#dcc-ops` `drawRolePill`: dark `#11151D` rounded badge with glowing role/verified dot
/// and crisp role-hue (or emerald `#10B981` when verified) border perched cleanly outside targets.
#[allow(clippy::too_many_arguments)]
fn draw_dcc_role_pill(
    canvas: &mut Canvas<'_>,
    center_x: f32,
    center_y: f32,
    label: &str,
    rgb: (u8, u8, u8),
    verified: bool,
    op: f32,
    fscale: f32,
    measure_text: &mut dyn FnMut(&str) -> i32,
    layouts: &mut Vec<CursorTextLayout>,
) {
    let (r, g, b) = if verified { (16u8, 185u8, 129u8) } else { rgb };
    let tw = measure_text(label);
    let pad_x = (10.0 * fscale).round() as i32;
    let dot_space = (14.0 * fscale).round() as i32;
    let ph = (20.0 * fscale).round() as i32;
    let max_pw = ((canvas.width as f32) * 0.72).max(120.0 * fscale).round() as i32;
    let pw = (tw + pad_x * 2 + dot_space + (6.0 * fscale).round() as i32)
        .clamp((64.0 * fscale) as i32, max_pw);
    let px = (center_x.round() as i32 - pw / 2).clamp(6, (canvas.width - pw - 6).max(6));
    let py = (center_y.round() as i32 - ph / 2).clamp(6, (canvas.height - ph - 6).max(6));
    let rad = (ph as f32) * 0.5;
    canvas.fill_round_rect(
        px as f32,
        py as f32,
        pw as f32,
        ph as f32,
        rad,
        Rgba::new(17, 21, 29, (242.0 * op) as u8),
    );
    canvas.stroke_round_rect(
        px as f32,
        py as f32,
        pw as f32,
        ph as f32,
        rad,
        (1.35 * fscale).max(1.2),
        Rgba::new(r, g, b, (240.0 * op) as u8),
    );
    canvas.fill_circle(
        px as f32 + 9.5 * fscale,
        py as f32 + (ph as f32) * 0.5,
        (3.0 * fscale).max(2.2),
        Rgba::new(r, g, b, (250.0 * op) as u8),
    );
    layouts.push(CursorTextLayout {
        title_text: label.to_owned(),
        title_rect: [
            px + dot_space + (3.0 * fscale) as i32,
            py + (1.5 * fscale) as i32,
            px + pw - (4.0 * fscale) as i32,
            py + ph - (2.0 * fscale) as i32,
        ],
        title_color: Some((248, 250, 252)),
        detail_text: None,
        detail_rect: None,
        opacity: op,
        detail_opacity: 0.0,
        compact_font: true,
    });
}

/// Comic / manga entrance burst ("PON!"), surprise `!` props, and anime speed lines.
fn draw_comic_entrance_and_motion_fx(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    scale: f32,
) {
    let op = node.opacity;
    if op <= 0.04 || node.is_latched {
        return;
    }
    let r = node.r;
    let (cr, cg, cb) = c.rgb;
    let ink = Rgba::new(19, 36, 59, (242.0 * op) as u8);

    // 1. Radiating 8-spoke manga "PON!" pop-in burst when an agent suddenly appears / wakes up
    if c.wake_pop_age < 0.36 && c.merge_age.is_none() && c.dock_slot.is_none() {
        let p = (c.wake_pop_age / 0.36).clamp(0.0, 1.0);
        let fade = (1.0 - p).powf(1.3) * op;
        let inner = r * (1.18 + 0.55 * p);
        let outer = inner + r * (0.58 * (1.0 - 0.35 * p));
        let th = (2.6 * scale * (1.0 - 0.4 * p)).max(1.3);
        for i in 0..8usize {
            let ang = (i as f32) * (std::f32::consts::TAU / 8.0) + 0.22;
            let col = if i % 2 == 0 {
                Rgba::new(255, 250, 220, (240.0 * fade) as u8)
            } else {
                Rgba::new(cr, cg, cb, (235.0 * fade) as u8)
            };
            canvas.draw_line(
                node.cx + ang.cos() * inner,
                node.cy + ang.sin() * inner,
                node.cx + ang.cos() * outer,
                node.cy + ang.sin() * outer,
                th,
                col,
            );
        }
    }

    // 2. Spec `drawComicSymbol`: crisp cel-shaded `!` on brief wake-up or active Scan/Seek recognition
    let show_surprise_prop = (c.wake_pop_age < 0.55 && c.mood != SwarmGoopMood::Idle)
        || (c.mood == SwarmGoopMood::Look
            && c.activity != dcc_buddy_protocol::skin::SwarmCursorEffect::None);
    if show_surprise_prop && c.dock_slot.is_none() {
        let bob = (c.anim_phase * 2.4).sin() * r * 0.06;
        let bx = (node.cx + r * 1.18).clamp(12.0, (canvas.width as f32 - 14.0).max(12.0));
        let by = (node.cy - r * 1.02 + bob).clamp(18.0, (canvas.height as f32 - 12.0).max(18.0));
        let bar_h = (r * 0.44).max(7.0 * scale);
        let bar_w = (r * 0.15).max(2.5 * scale);
        let white = Rgba::new(255, 255, 255, (245.0 * op) as u8);
        let coral = Rgba::new(250, 204, 21, (250.0 * op) as u8);
        // White sticker halo + `#13243B` ink + vibrant comic yellow fill
        canvas.draw_line(
            bx,
            by - bar_h,
            bx,
            by - bar_h * 0.15,
            bar_w + 4.0 * scale,
            white,
        );
        canvas.draw_line(
            bx,
            by - bar_h,
            bx,
            by - bar_h * 0.15,
            bar_w + 2.0 * scale,
            ink,
        );
        canvas.draw_line(bx, by - bar_h, bx, by - bar_h * 0.15, bar_w, coral);
        canvas.fill_circle(bx, by + bar_w * 0.90, bar_w * 0.78 + 2.0 * scale, white);
        canvas.fill_circle(bx, by + bar_w * 0.90, bar_w * 0.72 + 1.0 * scale, ink);
        canvas.fill_circle(bx, by + bar_w * 0.90, bar_w * 0.65, coral);
    }

    // 3. Crisp anime speed lines when dashing across the viewport
    let vx = c.vx as f32;
    let vy = c.vy as f32;
    let spd = vx.hypot(vy);
    if spd > 135.0 {
        let ux = -vx / spd;
        let uy = -vy / spd;
        let px = -uy;
        let py = ux;
        let strength = ((spd - 135.0) / 420.0).clamp(0.15, 1.0) * op;
        let len = (r * (0.95 + 0.85 * strength)).min(52.0 * scale);
        for (i, lateral) in [-0.72f32, 0.0, 0.72].iter().enumerate() {
            let start_dist = r * (1.05 + if i == 1 { 0.18 } else { 0.0 });
            let sx = node.cx + ux * start_dist + px * (*lateral * r);
            let sy = node.cy + uy * start_dist + py * (*lateral * r);
            let col = if i == 1 {
                Rgba::new(255, 255, 255, (215.0 * strength) as u8)
            } else {
                Rgba::new(cr, cg, cb, (190.0 * strength) as u8)
            };
            canvas.draw_line(
                sx,
                sy,
                sx + ux * len,
                sy + uy * len,
                (1.9 * scale).max(1.3),
                col,
            );
        }
    }

    // 4. Extra twinkling 4-point manga sparkles during Happy celebration
    if c.mood == SwarmGoopMood::Happy && c.celebrate_age < 1.8 {
        let fade = (1.0 - (c.celebrate_age / 1.8)).clamp(0.0, 1.0) * op;
        for (k, (ang, dist_mul, sz_mul)) in [
            (-0.65f32, 1.48f32, 0.24f32),
            (-2.45, 1.42, 0.20),
            (-1.55, 1.62, 0.18),
        ]
        .iter()
        .enumerate()
        {
            let tw = 0.65 + 0.35 * (c.anim_phase * 2.5 + k as f32 * 1.4).sin();
            let sx = node.cx + ang.cos() * r * (*dist_mul);
            let sy = node.cy + ang.sin() * r * (*dist_mul) - c.celebrate_age * 6.0 * scale;
            canvas.draw_four_point_star(
                sx,
                sy,
                (r * (*sz_mul) * tw).max(3.2 * scale),
                (1.3 * scale).max(1.0),
                Rgba::new(254, 240, 138, (235.0 * fade) as u8),
            );
        }
    }
}

/// 2D anime white-circle paws & velocity/action smear-arc engine (Spec §A).
/// At rest: crisp white circles with `#111318` dark ink outlines cleanly separated from body.
/// In motion / typing / clicking / dragging / scrubbing: smears along the velocity/action arc
/// in the agent's own role hue with feathered motion streaks and comic impact ticks.
fn draw_voxy_paws(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    scale: f32,
) {
    use dcc_buddy_protocol::skin::SwarmCursorTool;
    if node.use_custom_sprite || node.body_shape != SwarmBodyShape::VoxySubd {
        return;
    }
    let r = node.r;
    let op = node.opacity;
    if r < 7.0 || op <= 0.04 {
        return;
    }
    let (cr, cg, cb) = c.rgb;
    let paw_r = (r * 0.255).max(3.6 * scale);
    let ink_th = (paw_r * 0.24).clamp(1.25 * scale, 2.4 * scale);
    let ink = Rgba::new(19, 36, 59, (245.0 * op) as u8);
    let white = Rgba::new(255, 255, 255, (252.0 * op) as u8);
    let shadow = Rgba::new(19, 36, 59, (46.0 * op) as u8);

    let vx = c.vx as f32;
    let vy = c.vy as f32;
    let spd = vx.hypot(vy);
    let is_typing = c.tool == SwarmCursorTool::Type;
    let is_acting = matches!(
        c.tool,
        SwarmCursorTool::Click
            | SwarmCursorTool::Drag
            | SwarmCursorTool::Brush
            | SwarmCursorTool::RigAxis
    ) || c.pulses.iter().any(|p| p.age_secs < 0.28);

    // Spec §B `statusKey`: 2 tactile cream mechanical keycaps (`#FFF8E8` + `#A3AFB3` 3D skirt +
    // `#13243B` ink) positioned cleanly beneath Voxy's alternating typing paws!
    if is_typing {
        let kw = (r * 0.86).max(13.0 * scale);
        let kh = (r * 0.50).max(8.0 * scale);
        let skirt = (3.2 * scale).max(2.2);
        let key_y = node.cy + r * 0.96;
        let krad = (3.2 * scale).max(2.0);
        for (idx, side) in [-1.0f32, 1.0f32].into_iter().enumerate() {
            let phase = c.anim_phase * 5.2 + (idx as f32) * std::f32::consts::PI;
            let struck = phase.sin() > 0.35;
            let sink = if struck { 2.2 * scale } else { 0.0 };
            let kx = node.cx + side * (r * 0.62) - kw * 0.5;
            let ky = key_y + sink;
            // 3D extruded mechanical keycap skirt (`#A3AFB3`) + ink outline
            canvas.fill_round_rect(
                kx,
                ky + skirt,
                kw,
                kh,
                krad,
                Rgba::new(163, 175, 179, (245.0 * op) as u8),
            );
            canvas.stroke_round_rect(kx, ky + skirt, kw, kh, krad, (1.15 * scale).max(1.0), ink);
            // Keycap top face: flashes `#BCEFFD` (`COMIC.ice`) on strike, `#FFF8E8` cream at rest
            let face_col = if struck {
                Rgba::new(188, 239, 253, (252.0 * op) as u8)
            } else {
                Rgba::new(255, 248, 232, (252.0 * op) as u8)
            };
            canvas.fill_round_rect(kx, ky, kw, kh, krad, face_col);
            canvas.stroke_round_rect(kx, ky, kw, kh, krad, (1.25 * scale).max(1.0), ink);
            // 2 crisp coral `#DA6751` comic impact ticks when struck!
            if struck {
                let tick_col = Rgba::new(218, 103, 81, (242.0 * op) as u8);
                let tx = kx + if side < 0.0 { 0.0 } else { kw };
                let ty = ky + kh * 0.2;
                canvas.draw_line(
                    tx + side * 2.0 * scale,
                    ty - 1.0 * scale,
                    tx + side * 7.5 * scale,
                    ty - 5.5 * scale,
                    (1.5 * scale).max(1.2),
                    tick_col,
                );
                canvas.draw_line(
                    tx + side * 2.5 * scale,
                    ty + 2.5 * scale,
                    tx + side * 8.5 * scale,
                    ty + 1.0 * scale,
                    (1.5 * scale).max(1.2),
                    tick_col,
                );
            }
        }
    }

    // Base resting positions: left & right lower shoulders with a clean gap outside the body
    let gap_x = if c.dock_slot.is_some() {
        r * 1.18
    } else {
        r * 1.12
    };
    let base_y = if c.dock_slot.is_some() {
        node.cy + r * 0.56
    } else {
        node.cy + r * 0.42
    };

    for (idx, side) in [-1.0f32, 1.0f32].into_iter().enumerate() {
        let mut px = node.cx + side * gap_x;
        let mut py = base_y;
        let mut smear_x = 0.0f32;
        let mut smear_y = 0.0f32;
        let mut smear_amt = 0.0f32;

        if is_typing {
            // Spec §B alternating mechanical keycap strike flurry!
            let phase = c.anim_phase * 5.2 + (idx as f32) * std::f32::consts::PI;
            let tap = phase.sin();
            let strike = tap.max(0.0);
            px = node.cx + side * (r * 0.62) + phase.cos() * r * 0.10;
            py = node.cy + r * (0.76 + strike * 0.24 - (1.0 - strike) * 0.18);
            smear_x = -side * r * 0.16;
            smear_y = (if tap > 0.0 { -1.0 } else { 1.0 }) * r * 0.84;
            smear_amt = (0.45 + 0.55 * tap.abs()).clamp(0.0, 1.0);
        } else if is_acting && let Some([hx, hy, hw, hh]) = c.highlight_rect {
            // Spec #dcc-ops: near-side paw reaches cleanly to the outer bounding-box corner
            // (SelectionReticle) or directly to the active playhead/scrub thumb (TimelineKey/Scrub),
            // leaving the other paw cleanly at rest on Voxy's flank!
            let target_cx = hx + hw * 0.5;
            let near_side = if node.cx >= target_cx { 0usize } else { 1usize };
            if idx == near_side {
                let is_scrub = c.tool == SwarmCursorTool::RigAxis;
                let (goal_x, goal_y) = if is_scrub {
                    let frac = c
                        .signal
                        .as_ref()
                        .and_then(|s| s.intensity)
                        .unwrap_or(0.5)
                        .clamp(0.05, 0.95);
                    (
                        hx + 10.0 * scale + (hw - 20.0 * scale).max(12.0) * frac,
                        hy + hh * 0.45,
                    )
                } else {
                    let corner_x = if node.cx >= target_cx { hx + hw } else { hx };
                    (corner_x, hy + hh * 0.16)
                };
                let dx = goal_x - node.cx;
                let dy = goal_y - node.cy;
                let dist = dx.hypot(dy).max(1.0);
                let max_reach = (r * 2.85).min(dist);
                let tap_bob = (c.anim_phase * 3.8).sin() * 0.08;
                px = node.cx + (dx / dist) * max_reach * (1.0 + tap_bob);
                py = node.cy + (dy / dist) * max_reach * (1.0 + tap_bob);
                smear_x = -(dx / dist) * r * 0.90;
                smear_y = -(dy / dist) * r * 0.90;
                smear_amt = 0.68;
                // Subtle comic impact rays right at the bounding-box contact corner!
                if !is_scrub && dist <= r * 3.6 {
                    let imp_col = Rgba::new(cr, cg, cb, (220.0 * op) as u8);
                    for ray in 0..4usize {
                        let a = -2.4 + (ray as f32) * 0.65;
                        canvas.draw_line(
                            px + a.cos() * paw_r * 1.15,
                            py + a.sin() * paw_r * 1.15,
                            px + a.cos() * paw_r * 1.95,
                            py + a.sin() * paw_r * 1.95,
                            (1.4 * scale).max(1.1),
                            imp_col,
                        );
                    }
                }
            } else {
                py += (c.anim_phase * 0.9 + idx as f32 * 0.8).sin() * r * 0.05;
            }
        } else if is_acting && idx == 1 {
            // Right paw reaches toward the operated control / drag direction with crisp smear
            let reach = (c.anim_phase * 3.4).sin() * 0.5 + 0.5;
            let dir_x = if spd > 15.0 { vx / spd } else { c.look_dx };
            let dir_y = if spd > 15.0 {
                vy / spd
            } else {
                c.look_dy.max(0.2)
            };
            px = node.cx + side * (r * 0.96) + dir_x * r * (0.36 + 0.22 * reach);
            py = node.cy + r * 0.34 + dir_y * r * (0.36 + 0.22 * reach);
            smear_x = -dir_x * r * 0.95;
            smear_y = -dir_y * r * 0.95;
            smear_amt = 0.72;
        } else if spd > 42.0 {
            // Fast glide smear trailing behind the moving companion
            let ux = vx / spd;
            let uy = vy / spd;
            let s = ((spd - 42.0) / 420.0).clamp(0.18, 0.95);
            px -= ux * r * 0.18;
            py -= uy * r * 0.18;
            smear_x = -ux * r * (0.95 + 0.55 * s);
            smear_y = -uy * r * (0.95 + 0.55 * s);
            smear_amt = s;
        } else if c.mood == SwarmGoopMood::Happy {
            // Cheerful raised paws on Done celebration!
            py = node.cy - r * 0.12 - (c.anim_phase * 2.5 + idx as f32).sin().abs() * r * 0.22;
            smear_y = r * 0.65;
            smear_amt = 0.42;
        } else {
            // Gentle living micro-bob at rest
            py += (c.anim_phase * 0.9 + idx as f32 * 0.8).sin() * r * 0.06;
        }

        // 2D Anime dynamic-blur smear wake tinted in the agent's role hue (`c.rgb`)
        if smear_amt > 0.12 {
            let steps = 4;
            for k in (1..=steps).rev() {
                let frac = (k as f32) / (steps as f32);
                let sx = px + smear_x * frac * smear_amt;
                let sy = py + smear_y * frac * smear_amt;
                let sr = paw_r * (1.06 - frac * 0.28);
                let alpha = ((1.0 - frac * 0.76) * 165.0 * smear_amt * op) as u8;
                // Blend from white near the paw head to luminous role hue along the wake
                let mr = (255.0 + (f32::from(cr) - 255.0) * (frac * 0.85)) as u8;
                let mg = (255.0 + (f32::from(cg) - 255.0) * (frac * 0.85)) as u8;
                let mb = (255.0 + (f32::from(cb) - 255.0) * (frac * 0.85)) as u8;
                canvas.fill_circle(sx, sy, sr, Rgba::new(mr, mg, mb, alpha));
            }
            // Broken tapered ink speed streaks hugging the sweep
            let len = smear_x.hypot(smear_y).max(1.0);
            let nx = -smear_y / len;
            let ny = smear_x / len;
            for rail in [-0.72f32, 0.72f32] {
                let x0 = px + nx * paw_r * rail + smear_x * 0.22 * smear_amt;
                let y0 = py + ny * paw_r * rail + smear_y * 0.22 * smear_amt;
                let x1 = px + nx * paw_r * rail * 0.78 + smear_x * 0.92 * smear_amt;
                let y1 = py + ny * paw_r * rail * 0.78 + smear_y * 0.92 * smear_amt;
                canvas.draw_line(
                    x0,
                    y0,
                    x1,
                    y1,
                    (1.25 * scale).max(1.0),
                    Rgba::new(17, 19, 24, (150.0 * smear_amt * op) as u8),
                );
            }
        }

        // Contact shadow + crisp white circle paw + ink outline + specular dot
        canvas.fill_circle(px + paw_r * 0.08, py + paw_r * 0.76, paw_r * 0.65, shadow);
        canvas.fill_circle(px, py, paw_r, white);
        canvas.stroke_circle(px, py, paw_r, ink_th, ink);
        canvas.fill_circle(
            px - paw_r * 0.28,
            py - paw_r * 0.30,
            (paw_r * 0.24).max(1.0),
            Rgba::new(255, 255, 255, (245.0 * op) as u8),
        );
    }

    // Manga prop: tiny animated sweat drop 💧 during rapid typing flurry (Spec Hero / §A)
    if is_typing {
        let drop_y = node.cy - r * 0.92 + (c.anim_phase * 2.4).sin().abs() * r * 0.16;
        let drop_x = node.cx + r * 1.05;
        let dr = (r * 0.16).max(2.6 * scale);
        canvas.fill_circle(
            drop_x,
            drop_y,
            dr,
            Rgba::new(125, 211, 252, (235.0 * op) as u8),
        );
        canvas.stroke_circle(drop_x, drop_y, dr, 1.1 * scale, ink);
    }
}

/// Floating 3D keycap badges & role-colored typed text ink (Spec §10 B `inkLab`).
/// Single keystrokes pop as crisp pure-white `#FFFFFF` keycaps with `#111318` 3D lip & dark ink;
/// Hotkey chords (`Ctrl + S`) fuse into ONE unified role-hue (`c.rgb`) block with bold white text!
fn draw_floating_keycaps(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    fscale: f32,
    measure_text: &mut dyn FnMut(&str) -> i32,
    layouts: &mut Vec<CursorTextLayout>,
) {
    let op = c.opacity;
    let is_hotkey_chord = c.keys.len() >= 2;
    let key_h = (22.0 * fscale).round() as i32;
    let pad_x = (9.0 * fscale).round() as i32;
    let depth = (2.4 * fscale).round().max(2.0);
    let ink = Rgba::new(17, 19, 24, (248.0 * op) as u8);

    // Spec §10 B: hotkey chords combine into ONE unified `Ctrl + S` role-hue block;
    // single keystrokes pop individually as crisp white `#FFFFFF` keycaps.
    let label_text = if is_hotkey_chord {
        c.keys.join(" + ")
    } else {
        c.keys.first().cloned().unwrap_or_default()
    };
    if label_text.is_empty() {
        return;
    }
    let kw = (measure_text(&label_text) + pad_x * 2).max((26.0 * fscale).round() as i32);

    // Spec §B: released keycap pops cleanly UP & OUTWARD from Voxy's shoulder
    let bob = ((c.anim_phase * 3.4).sin() * 2.8 * fscale).round() as i32;
    let anchor_x = if node.cx + node.r * 1.2 + kw as f32 * 0.5 < canvas.width as f32 - 12.0 {
        node.cx as i32 + (node.r * 1.05) as i32
    } else {
        node.cx as i32 - kw / 2
    };
    let cur_x = anchor_x.clamp(8, (canvas.width - kw - 8).max(8));
    let base_y = (node.cy as i32 - (node.r * 1.35) as i32 - key_h - (6.0 * fscale) as i32 + bob)
        .clamp(8, (canvas.height - key_h - 10).max(8));

    let kx = cur_x as f32;
    let ky = base_y as f32;
    let kw_f = kw as f32;
    let kh_f = key_h as f32;
    let rad = 5.0 * fscale;

    // Solid `#111318` hard comic 3D bottom lip (`roundRect(x, y + 2, bw, bh, 4)`)
    canvas.fill_round_rect(kx, ky + depth, kw_f, kh_f, rad, ink);
    let (face_col, text_col) = if is_hotkey_chord {
        (
            Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (252.0 * op) as u8),
            (255, 255, 255),
        )
    } else {
        (Rgba::new(255, 255, 255, (254.0 * op) as u8), (17, 19, 24))
    };
    canvas.fill_round_rect(kx, ky, kw_f, kh_f, rad, face_col);
    canvas.stroke_round_rect(kx, ky, kw_f, kh_f, rad, (1.35 * fscale).max(1.2), ink);

    let ky_i = ky.round() as i32;
    layouts.push(CursorTextLayout {
        title_text: label_text,
        title_rect: [
            cur_x + pad_x,
            ky_i + (2.0 * fscale) as i32,
            cur_x + kw - pad_x + 4,
            ky_i + key_h - (2.0 * fscale) as i32,
        ],
        title_color: Some(text_col),
        detail_text: None,
        detail_rect: None,
        opacity: op,
        detail_opacity: 0.0,
        compact_font: true,
    });
}

fn draw_done_badge(
    canvas: &mut Canvas<'_>,
    node: &CompanionNode,
    succ_rgb: (u8, u8, u8),
    op: f32,
    badge: SwarmDoneBadge,
    scale: f32,
) {
    let r = node.r;
    let dot_x = node.cx + r * 0.88;
    let dot_y = node.cy - r * 0.88;
    let orb_r = (r * 0.29).max(5.5 * scale);
    match badge {
        SwarmDoneBadge::None => {}
        SwarmDoneBadge::CheckOrb => {
            // Spec Voxy.drawBadge: `#10B981` circle with crisp `#FFFFFF` border ring & white `✓`
            canvas.fill_circle(
                dot_x,
                dot_y,
                orb_r,
                Rgba::new(succ_rgb.0, succ_rgb.1, succ_rgb.2, (255.0 * op) as u8),
            );
            canvas.stroke_circle(
                dot_x,
                dot_y,
                orb_r,
                (1.6 * scale).max(1.3),
                Rgba::new(255, 255, 255, (252.0 * op) as u8),
            );
            let ck_t = (orb_r * 0.28).max(1.4 * scale);
            let ck_col = Rgba::new(255, 255, 255, (252.0 * op) as u8);
            canvas.draw_line(
                dot_x - orb_r * 0.42,
                dot_y + orb_r * 0.04,
                dot_x - orb_r * 0.08,
                dot_y + orb_r * 0.38,
                ck_t,
                ck_col,
            );
            canvas.draw_line(
                dot_x - orb_r * 0.08,
                dot_y + orb_r * 0.38,
                dot_x + orb_r * 0.46,
                dot_y - orb_r * 0.32,
                ck_t,
                ck_col,
            );
        }
        SwarmDoneBadge::StarOrb => {
            canvas.fill_circle(
                dot_x,
                dot_y,
                orb_r * 1.24,
                Rgba::new(250, 204, 21, (115.0 * op) as u8),
            );
            canvas.fill_circle(
                dot_x,
                dot_y,
                orb_r,
                Rgba::new(245, 158, 11, (255.0 * op) as u8),
            );
            canvas.draw_four_point_star(
                dot_x,
                dot_y,
                orb_r * 0.68,
                1.3 * scale,
                Rgba::new(255, 255, 255, (252.0 * op) as u8),
            );
        }
        SwarmDoneBadge::HaloRing => {
            canvas.stroke_circle(
                node.cx,
                node.cy,
                r * 1.24,
                2.2 * scale,
                Rgba::new(succ_rgb.0, succ_rgb.1, succ_rgb.2, (225.0 * op) as u8),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::swarm_cursors::state::SwarmSceneState;
    use base64::Engine as _;
    use dcc_buddy_protocol::skin::{
        SwarmCursorEffect, SwarmCursorEvent, SwarmCursorSpace, SwarmOverlaySettings,
        SwarmSkinSprites,
    };
    use std::time::Instant;

    fn make_solid_png_data_uri(r: u8, g: u8, b: u8) -> String {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, 8, 8);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("header");
            let mut px = Vec::with_capacity(8 * 8 * 4);
            for _ in 0..64 {
                px.extend_from_slice(&[r, g, b, 255]);
            }
            writer.write_image_data(&px).expect("pixels");
        }
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(out)
        )
    }

    #[test]
    fn renders_orb_prism_and_custom_sprite_agents_cleanly() {
        let now = Instant::now();
        let mut pixels = vec![0u8; 200 * 200 * 4];

        // 1. Custom PNG sprite renders its exact crimson pixel color at center!
        let mut sprite_skin = SwarmSkinSpec::voxy_default();
        sprite_skin.id = "community.crimson-bot".to_owned();
        sprite_skin.body_shape = SwarmBodyShape::CustomSprite;
        sprite_skin.sprites = Some(SwarmSkinSprites {
            idle: Some(make_solid_png_data_uri(235, 42, 95)),
            ..SwarmSkinSprites::default()
        });
        let mut scene = SwarmSceneState::default();
        scene.apply_settings(SwarmOverlaySettings {
            skin: Some(sprite_skin),
            ..SwarmOverlaySettings::default()
        });
        let ev: SwarmCursorEvent = serde_json::from_str(
            r#"{"agent_id":"my-bot","x":100,"y":100,"space":"window_px","mood":"work","effect":"pulse"}"#,
        )
        .expect("event");
        scene.apply_event(ev.normalized().expect("norm"), [0, 0, 200, 200], now);
        let cursors: Vec<_> = scene.cursors.values().collect();
        {
            let mut canvas = Canvas::new(200, 200, &mut pixels);
            let layouts = draw_goop_scene(
                &mut canvas,
                &cursors,
                &scene.skin,
                &scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 48,
            );
            assert_eq!(layouts.len(), 1);
        }
        // Center BGRA pixel should be crimson (B=95, G=42, R=235, A=255)
        let center_idx = (100 * 200 + 100) * 4;
        assert!(
            pixels[center_idx + 2] > 220,
            "expected custom sprite red channel at center, got {}",
            pixels[center_idx + 2]
        );
        assert!(
            pixels[center_idx + 3] > 240,
            "expected opaque alpha at center"
        );

        // 2. OrbBot and DiamondPrism also render non-empty pixels without panicking
        for preset in [SwarmSkinSpec::orb_preset(), SwarmSkinSpec::prism_preset()] {
            pixels.fill(0);
            scene.apply_settings(SwarmOverlaySettings {
                skin: Some(preset),
                ..SwarmOverlaySettings::default()
            });
            let ev_happy: SwarmCursorEvent = serde_json::from_str(
                r#"{"agent_id":"my-bot","x":100,"y":100,"space":"window_px","mood":"happy","effect":"pulse"}"#,
            )
            .expect("happy event");
            scene.apply_event(ev_happy.normalized().expect("norm"), [0, 0, 200, 200], now);
            scene.step(0.12, now);
            let cursors: Vec<_> = scene.cursors.values().collect();
            let mut canvas = Canvas::new(200, 200, &mut pixels);
            let _ = draw_goop_scene(
                &mut canvas,
                &cursors,
                &scene.skin,
                &scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 48,
            );
            let non_zero = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 20)
                .count();
            assert!(
                non_zero > 500,
                "expected rendered pixels for {}, got {non_zero}",
                scene.skin.id
            );
        }
        let _ = (SwarmCursorEffect::Pulse, SwarmCursorSpace::WindowPx);
    }

    #[test]
    fn codex_pet_atlas_dynamically_maps_all_nine_v1_states() {
        use dcc_buddy_protocol::skin::{SwarmAtlasFormat, SwarmSignalSlot};

        let atlas = SwarmSpriteAtlas {
            image: "spritesheet.webp".to_owned(),
            format: SwarmAtlasFormat::CodexV1,
            cols: 8,
            rows: 9,
            fps: 9.0,
            scale: 0.98,
            accent_ring: false,
            states: Default::default(),
        };
        let now = Instant::now();
        let mut scene = SwarmSceneState::default();
        let ev: SwarmCursorEvent = serde_json::from_str(
            r#"{"agent_id":"boba","x":100,"y":100,"space":"window_px","mood":"idle"}"#,
        )
        .unwrap();
        scene.apply_event(ev.normalized().unwrap(), [0, 0, 800, 600], now);
        let c = scene.cursors.get_mut("boba").unwrap();

        // Fresh arrival (<0.8s idle) automatically maps to Row 3 (wave)
        c.elapsed_secs = 0.2;
        assert_eq!(select_atlas_cell(c, &atlas).0, 3);

        // Steady idle -> Row 0
        c.elapsed_secs = 2.0;
        assert_eq!(select_atlas_cell(c, &atlas).0, 0);

        // Moving right -> Row 1; moving left -> Row 2
        c.vx = 180.0;
        c.vy = 10.0;
        assert_eq!(select_atlas_cell(c, &atlas).0, 1);
        c.vx = -180.0;
        assert_eq!(select_atlas_cell(c, &atlas).0, 2);
        c.vx = 0.0;
        c.vy = 0.0;

        // Happy -> Row 4
        c.mood = SwarmGoopMood::Happy;
        assert_eq!(select_atlas_cell(c, &atlas).0, 4);

        // Warn -> Row 5
        c.mood = SwarmGoopMood::Warn;
        assert_eq!(select_atlas_cell(c, &atlas).0, 5);

        // Wait signal -> Row 6
        c.mood = SwarmGoopMood::Idle;
        c.signal = Some(SwarmSignalSlot {
            impression: SwarmCursorImpression::Wait,
            ..SwarmSignalSlot::default()
        });
        assert_eq!(select_atlas_cell(c, &atlas).0, 6);

        // Work / Sculpt -> Row 7
        c.signal = Some(SwarmSignalSlot {
            impression: SwarmCursorImpression::Sculpt,
            ..SwarmSignalSlot::default()
        });
        assert_eq!(select_atlas_cell(c, &atlas).0, 7);

        // Review / Look -> Row 8
        c.signal = None;
        c.mood = SwarmGoopMood::Look;
        assert_eq!(select_atlas_cell(c, &atlas).0, 8);
    }

    #[test]
    fn smin_smoothly_blends_below_minimum_when_within_k() {
        let exact = smin(2.0, 3.0, 0.0);
        assert!((exact - 2.0).abs() < 1e-6);
        let smooth = smin(2.0, 3.0, 4.0);
        assert!(
            smooth < 2.0,
            "smooth minimum should undercut min(a, b) inside radius k"
        );
        let (blended, w) = smin_blend(2.0, 2.0, 4.0);
        assert!((blended - 1.0).abs() < 1e-5);
        assert!((w - 0.5).abs() < 1e-5);
    }

    #[test]
    fn voxy_subd_cube_sdf_rounds_corners_smoothly_by_subd_ratio() {
        let hard = sd_round_box(19.0, 19.0, 0.0, 0.0, 20.0, 20.0, 20.0 * 0.14);
        let soft = sd_round_box(19.0, 19.0, 0.0, 0.0, 20.0, 20.0, 20.0 * 0.74);
        // A point near the corner (19, 19) is inside SubD-0 sharp cube (<0) and outside SubD-3 smooth puff (>0)!
        assert!(
            hard < 0.0,
            "SubD-0 sharp corner should enclose (19,19), got {hard}"
        );
        assert!(
            soft > 0.0,
            "SubD-3 rounded corner should carve (19,19), got {soft}"
        );
    }

    #[test]
    fn hexie_protocol_sdf_is_symmetric_and_negative_at_origin() {
        let center = sd_rounded_hexagon(0.0, 0.0, 20.0, 4.0);
        assert!(center < -15.0);
        let left = sd_rounded_hexagon(-12.0, 5.0, 20.0, 4.0);
        let right = sd_rounded_hexagon(12.0, 5.0, 20.0, 4.0);
        assert!((left - right).abs() < 1e-5);
    }
}
