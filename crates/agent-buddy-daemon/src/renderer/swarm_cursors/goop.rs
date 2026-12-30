//! Pure-Rust 2D Signed Distance Field (SDF) + polynomial `smin` skin-driven
//! DCC-MCP companion & Swarm Cursor renderer.
//!
//! Voxy Studio sprites share the movement and FX passes with the legacy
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

use agent_buddy_protocol::BuddyGesture;
use agent_buddy_protocol::skin::{
    SwarmAuraStyle, SwarmBodyShape, SwarmBurstKind, SwarmCelebrateAnimation, SwarmCursorImpression,
    SwarmDoneBadge, SwarmEyeStyle, SwarmFxLayer, SwarmFxMotion, SwarmFxShape, SwarmGoopCrown,
    SwarmGoopMood, SwarmIdleAnimation, SwarmParticleKind, SwarmSkinSpec, SwarmSpriteAtlas,
};

use super::BodyForm;
use super::behavior::{CLICK_SECS, ENTER_SECS, PointerCue, RestPose, press_weight};
use super::canvas::{Canvas, CursorTextLayout, Rgba};
use super::sprites::SpriteCache;
use super::state::{
    ActiveSwarmCursor, BUBBLE_FADE_SECS, BUBBLE_HOLD_SECS, resolve_pill_repulsion_with_obstacles,
};
use super::studio::Pack;
use super::vector_pack::{
    DynamicIslandRenderParams, FoldDangoRenderParams, MouseActionCue, MouseActiveButton,
    RelayAssetKind, compute_operator_desk_keyboard_pos, compute_operator_desk_mouse_pos,
    compute_relay_portal_pos, current_design_pack, is_fold_profile_active,
    render_dango_progress_ring, render_dual_paw_node_wire, render_dynamic_island_with_pack,
    render_fold_dango_with_pack, render_fx_recipe, render_fx_recipe_with_pack,
    render_motion_blur_dash_with_pack, render_operator_desk_keyboard, render_operator_desk_mouse,
    render_relay_meteor_arc, render_relay_portal_handoff, render_studio_viewfinder,
    render_typing_output_arc, render_typing_tail_caret, render_workstation_card,
};

#[derive(Debug, Clone, Copy)]
struct DynamicIslandSpringState {
    width: f32,
    vel: f32,
    last_instant: Option<std::time::Instant>,
}

impl Default for DynamicIslandSpringState {
    fn default() -> Self {
        Self {
            width: 0.0,
            vel: 0.0,
            last_instant: None,
        }
    }
}

thread_local! {
    static DYNAMIC_ISLAND_SPRING: std::cell::RefCell<DynamicIslandSpringState> =
        std::cell::RefCell::new(DynamicIslandSpringState::default());
}

fn step_dynamic_island_spring_width(target_w: f32) -> f32 {
    let now = std::time::Instant::now();
    DYNAMIC_ISLAND_SPRING.with(|cell| {
        let mut st = cell.borrow_mut();
        let dt = st
            .last_instant
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
            .unwrap_or(1.0);
        st.last_instant = Some(now);
        if st.width <= 1.0 || dt > 0.50 {
            st.width = target_w;
            st.vel = 0.0;
            return target_w;
        }
        // Analytical critically-damped spring: unconditionally stable and
        // frame-rate independent even under 5-20 FPS remote/laggy cadence.
        let step_dt = dt.clamp(0.001, 0.25);
        let omega = 14.0f32;
        let exp_f = (-omega * step_dt).exp();
        let dx = st.width - target_w;
        let new_dx = (dx + (st.vel + omega * dx) * step_dt) * exp_f;
        st.vel = (st.vel - omega * (st.vel + omega * dx) * step_dt) * exp_f;
        st.width = (target_w + new_dx).max(64.0);
        if (st.width - target_w).abs() < 0.35 && st.vel.abs() < 1.5 {
            st.width = target_w;
            st.vel = 0.0;
        }
        st.width
    })
}

/// Quality budgets driven by the adaptive frame-pacing governor (full 60fps
/// local desktop vs. remote session / high-density swarm / under-budget fallback).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RenderQuality {
    pub local_activity: bool,
    pub particles_scale: f32,
    pub motion_blur_enabled: bool,
    pub breathing_border_hz: u8,
    pub ambient_glow: bool,
}

impl Default for RenderQuality {
    fn default() -> Self {
        Self::full()
    }
}

impl RenderQuality {
    #[must_use]
    pub(crate) const fn full() -> Self {
        Self {
            local_activity: false,
            particles_scale: 1.0,
            motion_blur_enabled: true,
            breathing_border_hz: 60,
            ambient_glow: true,
        }
    }
}

/// Surface context passed from the OS overlay host so visual elements like the
/// Dynamic Island (`灵动岛`) only appear at restrained, high-signal moments instead
/// of duplicating across every tiled quadrant window, and smoothly yield to nearby
/// companions, active viewfinders, HUD chrome, and the human pointer.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct GoopSceneContext {
    pub is_desktop_stage: bool,
    pub is_maximized: bool,
    pub quality: RenderQuality,
    pub local_mouse: Option<[f32; 2]>,
    pub hud_rect: Option<[i32; 4]>,
}

impl GoopSceneContext {
    #[must_use]
    pub(crate) const fn maximized_window() -> Self {
        Self {
            is_desktop_stage: false,
            is_maximized: true,
            quality: RenderQuality::full(),
            local_mouse: None,
            hud_rect: None,
        }
    }
}

struct PlannedDynamicIsland<'a> {
    hero: DynamicIslandCandidate<'a>,
    phrase: String,
    center_x: f32,
    top_y: f32,
    width_px: f32,
    height_px: f32,
    opacity: f32,
}

impl PlannedDynamicIsland<'_> {
    fn obstacle_rect(&self, pad: f32) -> [i32; 4] {
        let x0 = (self.center_x - self.width_px * 0.5 - pad).floor() as i32;
        let y0 = (self.top_y - pad).floor() as i32;
        let w = (self.width_px + pad * 2.0).ceil() as i32;
        let h = (self.height_px + pad * 2.0).ceil() as i32;
        [x0, y0, w.max(0), h.max(0)]
    }
}

fn rect_overlap_area(a: [f32; 4], b: [f32; 4]) -> f32 {
    let ox = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let oy = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if ox > 0.0 && oy > 0.0 { ox * oy } else { 0.0 }
}

/// Choose an unobstructed upper-band position for the Dynamic Island so it never
/// overlaps active highlight frames, top-right HUD chrome, or pinned working companions.
#[allow(clippy::too_many_arguments)]
fn resolve_dynamic_island_center_x(
    canvas_w: f32,
    top_y: f32,
    width_px: f32,
    height_px: f32,
    fscale: f32,
    cursors: &[&ActiveSwarmCursor],
    nodes: &[CompanionNode],
    hud_rect: Option<[i32; 4]>,
) -> f32 {
    let half_w = width_px * 0.5;
    let margin_x = (14.0 * fscale).max(10.0);
    let min_cx = (margin_x + half_w).min(canvas_w * 0.5);
    let max_cx = (canvas_w - margin_x - half_w).max(min_cx);
    let center = (canvas_w * 0.5).clamp(min_cx, max_cx);

    // Collect fixed obstacles in the upper band (pinned tool targets, HUD pill, pinned nodes).
    let mut fixed_obstacles: Vec<[f32; 4]> = Vec::new();
    let pad = 12.0 * fscale;
    if let Some([hx, hy, hw, hh]) = hud_rect
        && hw > 0
        && hh > 0
    {
        fixed_obstacles.push([
            hx as f32 - pad,
            hy as f32 - pad,
            hw as f32 + pad * 2.0,
            hh as f32 + pad * 2.0,
        ]);
    }
    for (c, node) in cursors.iter().zip(nodes.iter()) {
        if c.tool != agent_buddy_protocol::skin::SwarmCursorTool::Relay
            && !is_long_running_progress_task(c)
            && let Some([rx, ry, rw, rh]) = c.highlight_rect
            && rw > 4.0
            && rh > 4.0
        {
            fixed_obstacles.push([rx - pad, ry - pad, rw + pad * 2.0, rh + pad * 2.0]);
            // Pinned companion next to a visible highlight rect cannot be casually relocated.
            let nr = node.r * 1.45 + pad;
            fixed_obstacles.push([node.cx - nr, node.cy - nr, nr * 2.0, nr * 2.0]);
        }
    }
    if fixed_obstacles.is_empty() {
        return center;
    }

    let shift = (width_px * 0.62 + 48.0 * fscale).max(120.0 * fscale);
    let candidates = [
        center,
        (center - shift).clamp(min_cx, max_cx),
        (center + shift).clamp(min_cx, max_cx),
        min_cx,
        max_cx,
    ];

    let mut best_cx = center;
    let mut best_cost = f32::INFINITY;
    for cx in candidates {
        let box_i = [cx - half_w, top_y, width_px, height_px];
        let mut overlap = 0.0f32;
        for &obs in &fixed_obstacles {
            overlap += rect_overlap_area(box_i, obs);
        }
        // Small bias keeps top-center preferred when overlap is identical (e.g. 0).
        let center_bias = (cx - center).abs() * 0.05;
        let cost = overlap + center_bias;
        if cost < best_cost {
            best_cost = cost;
            best_cx = cx;
            if overlap <= 0.01 && (cx - center).abs() < 1.0 {
                break;
            }
        }
    }
    best_cx
}

/// Keep unpinned companions (e.g. Desktop Conductor or narrow-window header perch)
/// cleanly flanked beside the Dynamic Island instead of stacking behind/on top of it.
fn separate_nodes_from_dynamic_island(
    cursors: &[&ActiveSwarmCursor],
    nodes: &mut [CompanionNode],
    island_rect: [f32; 4],
    canvas_w: f32,
    canvas_h: f32,
    scale: f32,
    hud_rect: Option<[i32; 4]>,
) {
    let [ix, iy, iw, ih] = island_rect;
    let pad_x = 14.0 * scale;
    let pad_y = 10.0 * scale;
    let ex_left = ix - pad_x;
    let ex_right = ix + iw + pad_x;
    let ex_top = iy - pad_y;
    let ex_bottom = iy + ih + pad_y;
    let island_cx = ix + iw * 0.5;
    let island_cy = iy + ih * 0.5;

    let hud_right_limit = hud_rect
        .filter(|h| h[2] > 0 && h[3] > 0 && (h[1] as f32) < ex_bottom + 24.0 * scale)
        .map_or(canvas_w - 22.0 * scale, |h| h[0] as f32 - 14.0 * scale);

    for (c, node) in cursors.iter().zip(nodes.iter_mut()) {
        if c.highlight_rect.is_some() || node.opacity <= 0.02 {
            continue;
        }
        let body_r = (node.r * 1.42).max(16.0 * scale);
        let hits_x = node.cx + body_r > ex_left && node.cx - body_r < ex_right;
        let hits_y = node.cy + body_r > ex_top && node.cy - body_r < ex_bottom;
        if !(hits_x && hits_y) {
            continue;
        }
        let left_flank = ex_left - body_r;
        let right_flank = ex_right + body_r;
        let min_x = body_r + 12.0 * scale;
        let max_x = (hud_right_limit - body_r).max(min_x);
        let can_right = right_flank <= max_x;
        let can_left = left_flank >= min_x;
        if can_right && (!can_left || node.cx >= island_cx) {
            node.cx = right_flank;
            node.cy = island_cy.clamp(body_r + 6.0 * scale, (canvas_h - body_r - 8.0).max(body_r));
        } else if can_left {
            node.cx = left_flank;
            node.cy = island_cy.clamp(body_r + 6.0 * scale, (canvas_h - body_r - 8.0).max(body_r));
        } else {
            // Very narrow viewport: tuck neatly below the Dynamic Island instead of overlapping it.
            let below_y = ex_bottom + body_r + 4.0 * scale;
            if below_y + body_r < canvas_h - 12.0 {
                node.cy = below_y;
            }
        }
    }
}

struct DynamicIslandCandidate<'a> {
    cursor: &'a ActiveSwarmCursor,
    phrase: String,
    progress: Option<f32>,
    done: bool,
    priority: u8,
}

fn select_dynamic_island_hero<'a>(
    cursors: &[&'a ActiveSwarmCursor],
    di: &super::vector_pack::DynamicIslandConfig,
    ctx: GoopSceneContext,
) -> Option<DynamicIslandCandidate<'a>> {
    use agent_buddy_protocol::skin::SwarmCursorTool;
    if !di.allows_surface(ctx.is_desktop_stage, ctx.is_maximized) {
        return None;
    }

    let allow_orchestration = di.has_trigger("orchestration");
    let allow_long_progress = di.has_trigger("long_progress");
    let allow_timeline = di.has_trigger("timeline_scrub");
    let allow_warn = di.has_trigger("warn");
    let allow_all = di.has_trigger("all");

    let mut best: Option<DynamicIslandCandidate<'a>> = None;

    for &c in cursors {
        if c.opacity <= 0.04 {
            continue;
        }
        let clean_badge = c
            .signal
            .as_ref()
            .and_then(|s| s.badge.as_deref())
            .and_then(sanitize_overlay_label);
        let clean_verb = c.verb.as_deref().and_then(sanitize_overlay_label);
        let clean_detail = c.detail.as_deref().and_then(sanitize_overlay_label);

        let is_local_dedicated_cue = c.tool == SwarmCursorTool::Type
            || !c.keys.is_empty()
            || matches!(
                c.tool,
                SwarmCursorTool::NodeWire
                    | SwarmCursorTool::Relay
                    | SwarmCursorTool::Gizmo
                    | SwarmCursorTool::Marquee
                    | SwarmCursorTool::Inspect
            );
        if is_local_dedicated_cue && !allow_all {
            continue;
        }

        let is_long_prog = is_long_running_progress_task(c);
        let is_timeline = c.tool == SwarmCursorTool::RigAxis;
        let is_warn = c.mood == SwarmGoopMood::Warn;
        let is_done = c.mood == SwarmGoopMood::Happy;
        let has_viewfinder_box = c.highlight_rect.is_some() && !is_timeline && !is_long_prog;

        let (priority, phrase, show_progress) = if ctx.is_desktop_stage {
            // Single global top-center Dynamic Island for Desktop Stage orchestration & finale
            if !allow_orchestration && !allow_all {
                continue;
            }
            if is_long_prog {
                let p = clean_badge
                    .or(clean_verb)
                    .or(clean_detail)
                    .or_else(|| sanitize_overlay_label(&c.name))?;
                (3u8, p, true)
            } else if is_done {
                let p = clean_badge.or(clean_verb).or(clean_detail)?;
                (2u8, p, false)
            } else if is_warn && allow_warn {
                let p = clean_badge.or(clean_verb).or(clean_detail)?;
                (3u8, p, false)
            } else if c.mood != SwarmGoopMood::Idle
                && (clean_verb.is_some() || clean_detail.is_some() || clean_badge.is_some())
            {
                let p = clean_badge.or(clean_verb).or(clean_detail)?;
                (1u8, p, c.target_progress.is_some())
            } else {
                continue;
            }
        } else {
            // Maximized single-app window: ONLY show Dynamic Island for restrained high-level
            // moments (long-running background progress, Sequencer/timeline playback, or error).
            // Never duplicate local Viewfinder / Mini Keyboard / NodeWire / Relay / Done cues!
            if has_viewfinder_box && !allow_all {
                continue;
            }
            if is_long_prog && allow_long_progress {
                let p = clean_badge
                    .or(clean_verb)
                    .or(clean_detail)
                    .or_else(|| sanitize_overlay_label(&c.name))?;
                (3u8, p, true)
            } else if is_timeline && allow_timeline {
                let p = clean_badge.or(clean_verb).or(clean_detail)?;
                (2u8, p, c.target_progress.is_some())
            } else if is_warn && allow_warn {
                let p = clean_badge.or(clean_verb).or(clean_detail)?;
                (3u8, p, false)
            } else if allow_all && (clean_badge.is_some() || clean_verb.is_some()) {
                let p = clean_badge.or(clean_verb).or(clean_detail)?;
                (1u8, p, c.target_progress.is_some())
            } else {
                continue;
            }
        };

        let progress = show_progress.then(|| effective_progress_fraction(c));
        let replace = match &best {
            None => true,
            Some(prev) => {
                priority > prev.priority
                    || (priority == prev.priority && c.last_event_at >= prev.cursor.last_event_at)
            }
        };
        if replace {
            best = Some(DynamicIslandCandidate {
                cursor: c,
                phrase,
                progress,
                done: is_done && !show_progress,
                priority,
            });
        }
    }
    best
}

/// Returns `true` when the cursor represents a long-running / export / compile / import task
/// (`progress` in `0.01..0.99`, not typing, not timeline scrub / gizmo / node wire / relay).
/// In this mode we suppress any big target selection box and instead render the Dango radial
/// progress ring + compact 2-line Work-Station Card + clay kneading motion.
pub(crate) fn is_long_running_progress_task(c: &ActiveSwarmCursor) -> bool {
    use agent_buddy_protocol::skin::SwarmCursorTool;
    let is_type = c.tool == SwarmCursorTool::Type || !c.keys.is_empty();
    if is_type
        || matches!(
            c.tool,
            SwarmCursorTool::RigAxis
                | SwarmCursorTool::Gizmo
                | SwarmCursorTool::NodeWire
                | SwarmCursorTool::Relay
        )
    {
        return false;
    }
    c.target_progress.is_some_and(|p| {
        (p > 0.01 && p < 0.99)
            || (p >= 0.99 && c.display_progress > 0.01 && c.display_progress < 0.99)
    })
}

fn effective_progress_fraction(c: &ActiveSwarmCursor) -> f32 {
    if c.display_progress > 0.005 {
        c.display_progress.clamp(0.0, 1.0)
    } else {
        c.target_progress.unwrap_or(0.0).clamp(0.0, 1.0)
    }
}

/// Defense-in-depth display-text sanitizer: suppresses silent read-only background RPC polling
/// (`call_batch`, `list_windows`, `get_scene_info`, `gate_*`, `*_info`) and prevents raw ASCII
/// `snake_case` technical identifiers from ever flashing verbatim on screen.
fn sanitize_overlay_label(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if crate::renderer::NativeOverlayRenderer::is_silent_background_rpc(trimmed) {
        return None;
    }
    if crate::renderer::NativeOverlayRenderer::is_pure_ascii_snake_case(trimmed) {
        let readable =
            crate::renderer::NativeOverlayRenderer::humanize_snake_case_identifier(trimmed);
        return (!readable.is_empty()).then_some(readable);
    }
    Some(trimmed.to_owned())
}

/// Resolve the active typing tail anchor `(tail_x, tail_cy)` at the right/caret end of the
/// target rect (or beside the cursor when no target rect is provided).
fn compute_typing_tail(
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    canvas_w: f32,
    canvas_h: f32,
    scale: f32,
) -> (f32, f32) {
    if let Some([raw_x, raw_y, raw_w, raw_h]) = c.highlight_rect
        && raw_w >= 6.0
        && raw_h >= 6.0
    {
        let rx = raw_x.clamp(6.0, (canvas_w - 12.0).max(6.0));
        let ry = raw_y.clamp(6.0, (canvas_h - 12.0).max(6.0));
        let rw = raw_w.min((canvas_w - rx - 6.0).max(6.0));
        let rh = raw_h.min((canvas_h - ry - 6.0).max(6.0));
        let tail_x = if c.target_progress.is_some() {
            rx + (rw - 6.0 * scale).max(4.0) * c.display_progress.clamp(0.45, 0.98)
        } else {
            (rx + rw - 4.0 * scale).max(rx + 4.0 * scale)
        };
        let tail_cy = ry + rh.min(36.0 * scale) * 0.5;
        return (
            tail_x.clamp(8.0, (canvas_w - 8.0).max(8.0)),
            tail_cy.clamp(16.0, (canvas_h - 16.0).max(16.0)),
        );
    }
    (
        (node.cx - node.r * 1.25).clamp(10.0, (canvas_w - 10.0).max(10.0)),
        (node.cy + node.r * 0.15).clamp(16.0, (canvas_h - 16.0).max(16.0)),
    )
}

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
    motion: Option<super::motion::Frame>,
    form: BodyForm,
    rest_pose: RestPose,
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
    // Desktop-pet presentation: sleep / petted state (gesture is read from the cursor)
    asleep: bool,
    petted: bool,
}

impl CompanionNode {
    fn from_cursor(
        c: &ActiveSwarmCursor,
        skin: &SwarmSkinSpec,
        scale: f32,
        has_sprite: bool,
        has_atlas: bool,
        studio: Option<&Pack>,
        motion: Option<super::motion::Frame>,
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
        let mut rest_pose = c.rest.pose(
            !c.reduced_motion
                && skin.motion.idle_animation != SwarmIdleAnimation::Still
                && spd < 24.0,
        );
        // The exterior top dock holds the window rim. Only actual travel leaves it.
        if let Some(edge) = c.perch_y
            && (c.y - c.target_y).abs() < f64::from(base_r * 0.35)
        {
            cy = edge - base_r * 0.65;
            rest_pose.ledge_y = Some(edge);
            rest_pose.offset[0] *= 0.45;
            rest_pose.offset[1] = rest_pose.offset[1].clamp(-0.12, 0.06);
        }
        cx += rest_pose.offset[0] * base_r;
        cy += rest_pose.offset[1] * base_r;

        // Declarative idle & celebration choreography driven by `skin.motion`!
        let mut hop_stretch = 1.0f32;
        let mut hop_squash = 1.0f32;
        if !c.reduced_motion && !allow_ceiling_tab && rest_pose.ledge_y.is_none() {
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
            // Gentle rhythmic clay kneading squash-stretch during long-running progress tasks
            if is_long_running_progress_task(c) {
                let knead = (c.anim_phase * 4.4).sin() * 0.068;
                hop_stretch *= 1.0 + knead;
                hop_squash /= 1.0 + knead;
            }
        }

        // Comic / manga sudden pop-in elastic overshoot ("PON!" entrance & wake-up bounce)
        let mut pop_scale = 1.0f32;
        if !c.reduced_motion
            && c.wake_pop_age < 0.42
            && c.merge_age.is_none()
            && !is_latched
            && rest_pose.ledge_y.is_none()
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
        let pulse_pop = c.pulse.filter(|_| !c.reduced_motion).map_or(0.0, |p| {
            press_weight(p.beat_age()) * skin.motion.pulse_pop_scale.min(0.12)
        });

        let size_factor = if is_latched {
            0.86
        } else {
            (1.0 + pulse_pop) * pop_scale
        };
        let breath = 1.0 + skin.geometry.breathing_amp * c.anim_phase.sin();
        let r = base_r * size_factor * breath;

        // Desktop-pet gesture choreography: a one-shot `Express` gesture moves the body.
        let gesture_t = (c.gesture_age / super::state::GESTURE_DURATION_SECS).clamp(0.0, 1.0);
        let gesture_wave = (gesture_t * std::f32::consts::PI).sin();
        let mut gesture_dx = 0.0f32;
        let mut gesture_dy = 0.0f32;
        let mut gesture_stretch = 1.0f32;
        let mut gesture_squash = 1.0f32;
        // Facing: toward the thing being worked on (`look_at`), defaulting to the right.
        let face = facing_sign(c, cx);
        let active_gesture = c.gesture.filter(|_| skin.pet.gestures && !c.reduced_motion);
        // Work in place without changing the spring, target or gesture clock.
        if let Some(pack) = studio
            && !c.reduced_motion
            && c.mood == SwarmGoopMood::Work
            && active_gesture.is_none()
            && !c.asleep
            && spd < 18.0
            && rest_pose.ledge_y.is_none()
            && skin.motion.idle_animation != SwarmIdleAnimation::Still
        {
            let [dx, dy] = pack.work_beat(c.elapsed_secs);
            cx += base_r * dx;
            cy += base_r * dy;
        }
        match active_gesture {
            Some(BuddyGesture::Wave) => {
                gesture_dx = (c.gesture_age * 9.0).sin() * base_r * 0.22;
            }
            Some(BuddyGesture::Nod) => {
                gesture_dy = (c.gesture_age * 9.0).sin().abs() * base_r * 0.24;
            }
            Some(BuddyGesture::Shake) => {
                gesture_dx = (c.gesture_age * 13.0).sin() * base_r * 0.30;
            }
            Some(BuddyGesture::Jump) => {
                let hop = gesture_wave;
                gesture_dy = -hop * base_r * 0.85;
                gesture_stretch = 1.0 + hop * 0.18;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Spin) => {
                let s = (c.gesture_age * 9.0).sin();
                gesture_stretch = 1.0 + s * 0.20;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Bow) => {
                gesture_dy = gesture_wave * base_r * 0.30;
                gesture_squash = 1.0 + gesture_wave * 0.16;
                gesture_stretch = 1.0 / gesture_squash;
            }
            Some(BuddyGesture::Cheer) => {
                let hop = (c.gesture_age * 11.0).sin().abs();
                gesture_dy = -hop * base_r * 0.55;
                gesture_stretch = 1.0 + hop * 0.14;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Think) => {
                gesture_dx = base_r * 0.10;
                gesture_dy = -base_r * 0.06;
            }
            Some(BuddyGesture::Love) => {
                let beat = (c.gesture_age * 10.0).sin().abs();
                gesture_stretch = 1.0 + beat * 0.10;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Shrug) => {
                gesture_dy = -gesture_wave * base_r * 0.14;
            }
            Some(BuddyGesture::Sleep) => {
                gesture_dy = base_r * 0.06;
            }
            Some(BuddyGesture::Wake) => {
                gesture_dy = -gesture_wave * base_r * 0.40;
                gesture_stretch = 1.0 + gesture_wave * 0.16;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Attention) => {
                let ping = (c.gesture_age * 16.0).sin();
                gesture_stretch = 1.0 + ping.abs() * 0.12;
                gesture_squash = 1.0 / gesture_stretch;
            }
            // --- Work-semantic gestures (anime timing: anticipation -> action -> overshoot) ---
            Some(BuddyGesture::Run) => {
                // Fast bob that eases from sprint down to a trot at the end.
                let ease = 1.0 - gesture_t.powi(3) * 0.75;
                let freq = 16.0 - gesture_t * 7.0;
                let hop = (c.gesture_age * freq).sin().abs();
                gesture_dy = -hop * base_r * 0.26 * ease;
                gesture_dx = (c.gesture_age * freq * 0.5).sin() * base_r * 0.10 * ease;
                gesture_stretch = 1.0 + 0.16 * ease * hop;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Dash) => {
                let (dx, st) = anime_dash(gesture_t);
                gesture_dx = dx * base_r * face;
                gesture_stretch = st;
                gesture_squash = 1.0 / st.max(0.5);
            }
            Some(BuddyGesture::Brake) => {
                // Arrives fast, decelerates exponentially, squashes on stop.
                let k = (1.0 - gesture_t).powi(3);
                gesture_dx = k * base_r * 1.1 * -face;
                let thud = ((gesture_t - 0.55).max(0.0) * 6.0 * std::f32::consts::PI)
                    .sin()
                    .max(0.0)
                    * (1.0 - gesture_t);
                gesture_stretch = 1.0 + k * 0.30 - thud * 0.12;
                gesture_squash = 1.0 / gesture_stretch.max(0.5);
            }
            Some(BuddyGesture::Search) => {
                gesture_dx = (c.gesture_age * 5.0).sin() * base_r * 0.34;
                gesture_dy = -(c.gesture_age * 10.0).sin().abs() * base_r * 0.05;
            }
            Some(BuddyGesture::Code) => {
                let tap = (c.gesture_age * 22.0).sin().abs();
                gesture_dy = tap * base_r * 0.06;
                gesture_squash = 1.0 + tap * 0.06;
                gesture_stretch = 1.0 / gesture_squash;
            }
            Some(BuddyGesture::Click) => {
                let press = press_weight(c.gesture_age);
                gesture_dx = face * press * base_r * 0.10;
                gesture_dy = press * base_r * 0.20;
                gesture_squash = 1.0 + press * 0.14;
                gesture_stretch = 1.0 / gesture_squash.max(0.5);
            }
            Some(BuddyGesture::Delete) => {
                let decay = (1.0 - gesture_t).powi(2);
                gesture_dx = (c.gesture_age * 30.0).sin() * base_r * 0.22 * decay;
                let shrink = if gesture_t < 0.5 {
                    gesture_t * 2.0
                } else {
                    (1.0 - gesture_t) * 2.0
                };
                gesture_squash = 1.0 - shrink * 0.14;
                gesture_stretch = 1.0 - shrink * 0.10;
            }
            Some(BuddyGesture::Clean) => {
                gesture_dx = (c.gesture_age * 10.0).sin() * base_r * 0.36;
                gesture_stretch = 1.0 + (c.gesture_age * 20.0).sin().abs() * 0.07;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Tweak) => {
                gesture_dx = (c.gesture_age * 3.2).sin() * base_r * 0.14;
                gesture_stretch = 1.0 + (c.gesture_age * 6.4).sin() * 0.05;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Keyframe) => {
                // Pop with overshoot: squash, spring tall, settle.
                let (_, st) = anime_dash(gesture_t.min(1.0) * 0.8);
                gesture_dy = -gesture_wave * base_r * 0.30;
                gesture_stretch = st.max(1.0) + gesture_wave * 0.12;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Build) => {
                let strike = (c.gesture_age * 8.0).sin().max(0.0).powi(2);
                gesture_dy = strike * base_r * 0.20;
                gesture_squash = 1.0 + strike * 0.12;
                gesture_stretch = 1.0 / gesture_squash;
            }
            Some(BuddyGesture::Read) => {
                gesture_dx = (c.gesture_age * 2.2).sin() * base_r * 0.16;
                gesture_dy = base_r * 0.05;
            }
            Some(BuddyGesture::Oops) => {
                let flinch = (1.0 - gesture_t).powi(2);
                gesture_dx = (c.gesture_age * 24.0).sin() * base_r * 0.12 * flinch;
                gesture_squash = 1.0 - flinch * 0.12;
                gesture_stretch = 1.0 + flinch * 0.08;
            }
            Some(BuddyGesture::Stretch) => {
                gesture_dy = -gesture_wave * base_r * 0.12;
                gesture_stretch = 1.0 + gesture_wave * 0.30;
                gesture_squash = 1.0 - gesture_wave * 0.12;
            }
            Some(BuddyGesture::Yawn) => {
                gesture_stretch = 1.0 + gesture_wave * 0.14;
                gesture_squash = 1.0 + gesture_wave * 0.10;
                gesture_dy = gesture_wave * base_r * 0.05;
            }
            Some(BuddyGesture::Takeover) => {
                // Open a clear space for the human, then settle at the side.
                gesture_dx = -face * base_r * (0.16 + gesture_wave * 0.20);
                gesture_dy = -gesture_wave * base_r * 0.10;
                gesture_stretch = 1.0 + gesture_wave * 0.08;
                gesture_squash = 1.0 / gesture_stretch;
            }
            Some(BuddyGesture::Queue) => {
                // A compact stack-like bob communicates pending work without input.
                let bob = (c.gesture_age * 12.0).sin().abs();
                gesture_dy = -bob * base_r * 0.14;
                gesture_dx = (c.gesture_age * 6.0).sin() * base_r * 0.08;
            }
            Some(BuddyGesture::Capture | BuddyGesture::Verify) => {
                // Slow scan / read-back motion with a small magnifier-like lean.
                gesture_dx = (c.gesture_age * 4.0).sin() * base_r * 0.20;
                gesture_dy = -gesture_wave * base_r * 0.06;
            }
            Some(BuddyGesture::Pause) => {
                gesture_dy = -gesture_wave * base_r * 0.08;
                gesture_squash = 1.0 + gesture_wave * 0.05;
                gesture_stretch = 1.0 / gesture_squash;
            }
            Some(BuddyGesture::Resume) => {
                gesture_dy = -gesture_wave * base_r * 0.34;
                gesture_stretch = 1.0 + gesture_wave * 0.12;
                gesture_squash = 1.0 / gesture_stretch;
            }
            None => {}
        }
        // Settle every one-shot without a last-frame jump. Keep the gesture
        // inside the local station, particularly when paws are on a ledge.
        let settle =
            ((super::state::GESTURE_DURATION_SECS - c.gesture_age) / ENTER_SECS).clamp(0.0, 1.0);
        let weight = settle * settle * (3.0 - 2.0 * settle);
        let travel = if rest_pose.ledge_y.is_some() {
            0.10
        } else {
            0.44
        };
        let limit = (base_r * travel).min(12.0 * scale);
        gesture_dx = gesture_dx.clamp(-limit, limit) * weight;
        gesture_dy = gesture_dy.clamp(-limit, limit) * weight;
        gesture_stretch = 1.0 + (gesture_stretch - 1.0).clamp(-0.16, 0.18) * weight;
        gesture_squash = 1.0 + (gesture_squash - 1.0).clamp(-0.16, 0.18) * weight;
        // Sleeping breathes slowly and sinks a little; being petted leans into the hand.
        if !c.reduced_motion && c.asleep {
            let slow = (c.elapsed_secs * 1.1).sin();
            gesture_stretch *= 1.0 + slow * 0.045;
            gesture_squash *= 1.0 - slow * 0.035;
            gesture_dy += base_r * 0.05;
        } else if !c.reduced_motion && c.petted_age < super::state::PETTING_DURATION_SECS {
            let purr = (c.petted_age * 12.0).sin();
            gesture_stretch *= 1.0 + purr * 0.07;
            gesture_squash *= 1.0 - purr * 0.05;
        }
        cx += gesture_dx;
        cy += gesture_dy;
        hop_stretch *= gesture_stretch;
        hop_squash *= gesture_squash;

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

        let mut node = Self {
            form: c.form,
            motion,
            rest_pose,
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
            asleep: c.asleep,
            petted: c.petted_age < super::state::PETTING_DURATION_SECS,
        };
        if has_sprite {
            node.stage_sprite(c, base_r, studio);
        }
        node
    }

    /// PNG bodies have no separate eyes or paws. Keep the shared work target
    /// and ledge, apply the body motion once, and never distort a human face.
    fn stage_sprite(&mut self, c: &ActiveSwarmCursor, base_r: f32, pack: Option<&Pack>) {
        let ledge = self.rest_pose.ledge_y;
        if self.motion.is_some() || c.reduced_motion || matches!(c.form, BodyForm::Portrait(_)) {
            self.cx = c.x as f32;
            self.cy = ledge.map_or(c.y as f32, |y| y - base_r * 0.65);
            self.stretch = 1.0;
            self.squash = 1.0;
            self.r = base_r;
            self.asleep = false;
            self.petted = false;
            if self.motion.is_none()
                && let (BodyForm::Portrait(pose), Some(pack)) = (c.form, pack)
            {
                let sample = pack.sample_portrait(pose, c.form_age.as_secs_f32(), c.reduced_motion);
                self.form = BodyForm::Portrait(sample.pose);
                self.cx += sample.offset[0] * base_r;
                self.cy += sample.offset[1] * base_r;
                self.r *= sample.scale;
            }
        } else if self.rest_pose.stretch != 0.0 && c.gesture.is_none() {
            let stretch = 1.0 + self.rest_pose.stretch.clamp(-0.10, 0.12);
            self.stretch *= stretch;
            self.squash /= stretch;
        }
    }

    fn sprite_pose(&self, c: &ActiveSwarmCursor, skin: &SwarmSkinSpec) -> SwarmGoopMood {
        use SwarmGoopMood::*;
        if matches!(c.form, BodyForm::Partner(_)) || matches!(c.mood, Happy | Warn) {
            return c.mood;
        }
        if c.signal
            .as_ref()
            .is_some_and(|s| s.impression == SwarmCursorImpression::Wait)
        {
            return Look;
        }
        let gesture = c.gesture.filter(|_| skin.pet.enabled && skin.pet.gestures);
        if !c.reduced_motion
            && gesture.is_none()
            && !c.asleep
            && c.mood == Idle
            && self.rest_pose.gaze.is_some()
        {
            return Look;
        }
        let phase = if c.reduced_motion {
            0.5
        } else {
            c.gesture_age / super::state::GESTURE_DURATION_SECS
        };
        super::studio::gesture_pose(c.mood, gesture, phase)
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
#[cfg_attr(windows, allow(dead_code))]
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
    draw_goop_scene_with_context(
        canvas,
        cursors,
        skin,
        sprites,
        scale,
        font_scale,
        GoopSceneContext::maximized_window(),
        measure_text,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_goop_scene_with_context(
    canvas: &mut Canvas<'_>,
    cursors: &[&ActiveSwarmCursor],
    skin: &SwarmSkinSpec,
    sprites: &SpriteCache,
    scale: f32,
    font_scale: f32,
    ctx: GoopSceneContext,
    measure_text: &mut dyn FnMut(&str) -> i32,
) -> Vec<CursorTextLayout> {
    if cursors.is_empty() {
        return Vec::new();
    }

    let has_atlas = skin.body_shape == SwarmBodyShape::SpriteAtlas
        && skin.sprite_atlas.is_some()
        && sprites.atlas().is_some();
    let use_fold = is_fold_profile_active(skin);
    let mut nodes: Vec<CompanionNode> = cursors
        .iter()
        .map(|c| {
            let has_sprite = skin.body_shape == SwarmBodyShape::CustomSprite
                && sprites
                    .frame_for(c.form, c.role.as_deref(), c.mood)
                    .is_some();
            let pack = sprites
                .studio
                .map(|p| p.body_for(c.role.as_deref(), c.form));
            let body_skin = pack.map_or(skin, |p| &p.skin);
            let motion = if sprites.motion_enabled && has_sprite && !c.reduced_motion {
                pack.and_then(|p| super::motion::sample(p.key, c.form, c.form_age))
            } else {
                None
            };
            CompanionNode::from_cursor(c, body_skin, scale, has_sprite, has_atlas, pack, motion)
        })
        .collect();

    let fscale = font_scale.clamp(0.62, 4.5);
    let mut layouts: Vec<CursorTextLayout> = Vec::new();
    let design_pack = current_design_pack();
    let show_tether_line = design_pack.family.motion_blur.show_tether_line;

    let island_hero = select_dynamic_island_hero(cursors, &design_pack.family.dynamic_island, ctx);
    let planned_island: Option<PlannedDynamicIsland<'_>> =
        if design_pack.family.dynamic_island.enabled
            && let Some(hero) = island_hero
        {
            let di = &design_pack.family.dynamic_island;
            let compact_w = (di.compact_width_px * fscale).max(112.0 * fscale);
            let expanded_w = (di.expanded_width_px * fscale).max(compact_w + 32.0 * fscale);
            let max_w = ((canvas.width as f32) - 20.0).max(96.0);
            let left_slot_w = 46.0 * fscale;
            let right_slot_w = if hero.progress.is_some() {
                82.0 * fscale
            } else {
                18.0 * fscale
            };
            let mut phrase = hero.phrase.clone();
            let mut tw = measure_text(&phrase) as f32;
            let max_text_w = (max_w - left_slot_w - right_slot_w - 8.0 * fscale).max(40.0);
            if tw > max_text_w && phrase.chars().count() > 14 {
                let trimmed: String = phrase.chars().take(16).collect();
                phrase = format!("{trimmed}…");
                tw = measure_text(&phrase) as f32;
            }
            let content_w = left_slot_w + tw + right_slot_w + 10.0 * fscale;
            let target_w = if hero.progress.is_some() {
                content_w.max(expanded_w).min(max_w)
            } else if hero.done || content_w > compact_w {
                content_w.clamp(compact_w, expanded_w.max(content_w).min(max_w))
            } else {
                compact_w.min(max_w)
            };
            let animated_w = step_dynamic_island_spring_width(target_w).clamp(96.0, max_w);
            let island_h = (di.pill_height_px * fscale).max(28.0);
            let top_y =
                (di.top_margin_px * fscale).clamp(4.0, (canvas.height as f32 * 0.22).max(8.0));
            let center_x = resolve_dynamic_island_center_x(
                canvas.width as f32,
                top_y,
                animated_w,
                island_h,
                fscale,
                cursors,
                &nodes,
                ctx.hud_rect,
            );
            let island_rect = [center_x - animated_w * 0.5, top_y, animated_w, island_h];
            separate_nodes_from_dynamic_island(
                cursors,
                &mut nodes,
                island_rect,
                canvas.width as f32,
                canvas.height as f32,
                scale,
                ctx.hud_rect,
            );
            let hover_yield = ctx.local_mouse.map_or(1.0f32, |[mx, my]| {
                let pad = 16.0 * fscale;
                let inside = mx >= island_rect[0] - pad
                    && mx <= island_rect[0] + island_rect[2] + pad
                    && my >= island_rect[1] - pad
                    && my <= island_rect[1] + island_rect[3] + pad;
                if inside { 0.24 } else { 1.0 }
            });
            let opacity = (hero.cursor.opacity * hover_yield).clamp(0.0, 1.0);
            Some(PlannedDynamicIsland {
                hero,
                phrase,
                center_x,
                top_y,
                width_px: animated_w,
                height_px: island_h,
                opacity,
            })
        } else {
            None
        };
    let island_hero_id = planned_island
        .as_ref()
        .map(|p| p.hero.cursor.agent_id.as_str());

    // 1. Subtle low-alpha dotted landmark tethers, parent-child dispatch arcs,
    //    role-colored selection/edit highlights, declarative click bursts, and background auras
    for (c, node) in cursors.iter().zip(nodes.iter()) {
        let (r, g, b) = c.rgb;
        let cx = c.x as f32;
        let cy = c.y as f32;
        let op = c.opacity;
        let is_island_hero_here = island_hero_id == Some(c.agent_id.as_str());

        // Role-colored selection / property edit / text-input / gizmo / marquee highlight frame
        if c.tool == agent_buddy_protocol::skin::SwarmCursorTool::Relay {
            draw_relay_handoff_fx(canvas, c, node, scale, fscale, measure_text, &mut layouts);
        } else if is_long_running_progress_task(c) {
            // Long-running export/import/compile tasks: skip drawing any big target box!
            // The Dango renders its radial progress ring + compact 2-line Work-Station Card below.
        } else if let Some(rect) = c.highlight_rect {
            draw_agent_selection_and_edit_fx(
                canvas,
                c,
                node,
                rect,
                scale,
                fscale,
                is_island_hero_here,
                measure_text,
                &mut layouts,
            );
        } else if c.tool == agent_buddy_protocol::skin::SwarmCursorTool::Type {
            // Typing without a target rect still anchors the compact tail caret cleanly at cursor!
            let (tail_x, tail_cy) =
                compute_typing_tail(c, node, canvas.width as f32, canvas.height as f32, scale);
            render_typing_tail_caret(
                canvas,
                tail_x,
                tail_cy,
                c.role.as_deref(),
                c.rgb,
                is_save_chord(c),
                c.mood == SwarmGoopMood::Happy,
                c.anim_phase,
                c.elapsed_secs,
                scale,
                op,
            );
        } else if c.tool == agent_buddy_protocol::skin::SwarmCursorTool::Gizmo {
            let gx = c.look_at.map_or(cx, |[lx, _]| lx);
            let gy = c.look_at.map_or(cy, |[_, ly]| ly);
            let fallback_sz = (84.0 * scale).max(56.0);
            draw_gizmo_transform_fx(
                canvas,
                c,
                gx - fallback_sz * 0.5,
                gy - fallback_sz * 0.5,
                fallback_sz,
                fallback_sz,
                scale,
                fscale,
                measure_text,
                &mut layouts,
            );
        }

        let body_skin = sprites
            .studio
            .map_or(skin, |p| &p.body_for(c.role.as_deref(), c.form).skin);
        if !matches!(c.form, BodyForm::Portrait(_)) {
            draw_pointer_feedback(canvas, c, node, body_skin, scale, use_fold, ctx.quality);
            if !c.reduced_motion && ctx.quality.particles_scale > 0.01 {
                // Paint props before every body pass, including transparent PNGs and atlases.
                draw_gesture_fx(canvas, c, node, body_skin, scale);
            }
        }
        if c.reduced_motion {
            // Only an explicitly opted-in review can start a reduced-mode sweep.
            if c.lifecycle_bound && c.scan_progress.is_some() {
                draw_activity_effect(canvas, c, node, scale, true);
            }
            continue;
        }
        // Optional dashed dispatch tether from parent to active specialist sub-agent.
        // Disabled by default (`motionBlur.showTetherLine = false`) in favor of high-speed
        // comic motion-blur dash afterimages + anime wind wisps!
        if show_tether_line
            && let Some(pid) = c.parent_id.as_deref()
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

        if c.tool != agent_buddy_protocol::skin::SwarmCursorTool::Relay
            && let Some([ox, oy]) = c.rubber_band_from
        {
            use agent_buddy_protocol::skin::SwarmCursorTool;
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
                if design_pack.family.node_wire.enabled {
                    let dst = c
                        .look_at
                        .filter(|[lx, ly]| (lx - ox).hypot(ly - oy) > 8.0)
                        .unwrap_or_else(|| {
                            let tx = c.target_x as f32;
                            let ty = c.target_y as f32;
                            if (tx - ox).hypot(ty - oy) > 8.0 {
                                [tx, ty]
                            } else {
                                [cx, cy]
                            }
                        });
                    let connect_t = if c.target_progress.is_some() {
                        effective_progress_fraction(c)
                    } else if c.mood == SwarmGoopMood::Happy {
                        1.0
                    } else if c.path_duration > 0.05 {
                        (c.path_elapsed / c.path_duration).clamp(0.10, 1.0)
                    } else {
                        (c.elapsed_secs / 0.65).clamp(0.22, 1.0)
                    };
                    render_dual_paw_node_wire(
                        canvas,
                        [ox, oy],
                        dst,
                        connect_t,
                        c.rgb,
                        c.anim_phase,
                        scale,
                        op,
                    );
                } else {
                    // Fallback cubic Bezier wire + sockets when `nodeWire.enabled == false`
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
                    let snap_frame = ((c.elapsed_secs * 6.0) as usize) % 3;
                    let _ = render_fx_recipe(
                        canvas,
                        "node-snap",
                        cx,
                        cy,
                        (46.0 * scale).max(32.0),
                        snap_frame,
                        c.role.as_deref(),
                        Some(c.rgb),
                        0.0,
                        false,
                        op * 0.90,
                    );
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
        if show_tether_line
            && c.tool != agent_buddy_protocol::skin::SwarmCursorTool::Relay
            && let Some([hx, hy]) = c.handoff_from
        {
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
        // Background DCC/Browser signal-slot auras (respects `effects.aura_style`)
        draw_signal_background_effects(canvas, c, node, skin, scale, ctx.quality);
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

    // 3. Connected-component metaball SDF field pass for non-Fold parametric nodes
    //    (classic Voxy when `AGENT_BUDDY_PROFILE=classic`, plus OrbBot / DiamondPrism / Hexie / Nody / GoopCat)
    let mut visited = vec![false; nodes.len()];
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    for i in 0..nodes.len() {
        if visited[i] || nodes[i].use_custom_sprite || use_fold {
            visited[i] = true;
            continue;
        }
        let mut stack = vec![i];
        let mut comp = Vec::new();
        visited[i] = true;
        while let Some(u) = stack.pop() {
            comp.push(u);
            for v in 0..nodes.len() {
                if visited[v] || nodes[v].use_custom_sprite || use_fold {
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

        // Crisp Spec comic ink outline (`#13243B`) around VoxySubd + pure AA matte fill
        let cel_ink = skin.body_shape == SwarmBodyShape::VoxySubd;
        let ink_w = if cel_ink {
            (nodes[cluster[0]].r * 0.055).clamp(1.05, 2.2)
        } else {
            0.0
        };
        let single_unlatched = cluster.len() == 1
            && (nodes[cluster[0]].is_latched || nodes[cluster[0]].latch.is_none());

        if single_unlatched {
            let node = &nodes[cluster[0]];
            let op_u8 = (255.0 * node.opacity) as u8;
            for y in y0..=y1 {
                let py = y as f32 + 0.5;
                for x in x0..=x1 {
                    let px = x as f32 + 0.5;
                    let (d_total, col_total) = node.eval_body(px, py);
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
                                op_u8,
                            );
                            canvas.blend_pixel(x, y, col, cov);
                        }
                    }
                }
            }
            continue;
        }

        let node_bounds: Vec<[i32; 4]> = cluster.iter().map(|&idx| nodes[idx].bounds()).collect();
        let filter_bounds = cluster.len() >= 3;

        for y in y0..=y1 {
            let py = y as f32 + 0.5;
            for x in x0..=x1 {
                let px = x as f32 + 0.5;
                let mut d_total = f32::INFINITY;
                let mut col_total = [0.0f32; 3];
                let mut op_total = 0.0f32;

                for (pos, &idx) in cluster.iter().enumerate() {
                    if filter_bounds {
                        let nb = node_bounds[pos];
                        if x < nb[0] || x > nb[2] || y < nb[1] || y > nb[3] {
                            continue;
                        }
                    }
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

    // 3a. Data-driven `fold` (折角粘土团子) `tiny-skia` Clay Dango pass (default profile!)
    //     + High-Speed Comic Motion-Blur Dash + Operator Desk + Radial Progress Ring
    if use_fold {
        let blink_iv = skin.motion.blink_interval_secs;
        let canvas_w = canvas.width as f32;
        let canvas_h = canvas.height as f32;
        for (c, node) in cursors.iter().zip(nodes.iter()) {
            if node.use_custom_sprite || node.opacity <= 0.02 {
                continue;
            }
            use agent_buddy_protocol::skin::SwarmCursorTool;
            let long_progress = is_long_running_progress_task(c);
            let is_typing = c.tool == SwarmCursorTool::Type || !c.keys.is_empty();
            let is_acting = matches!(
                c.tool,
                SwarmCursorTool::Click
                    | SwarmCursorTool::Drag
                    | SwarmCursorTool::Brush
                    | SwarmCursorTool::RigAxis
                    | SwarmCursorTool::Gizmo
                    | SwarmCursorTool::NodeWire
                    | SwarmCursorTool::Inspect
                    | SwarmCursorTool::Marquee
                    | SwarmCursorTool::Relay
            ) || c.pulse.is_some();
            let dual_paw_wire_active = c.tool == SwarmCursorTool::NodeWire
                && design_pack.family.node_wire.enabled
                && c.rubber_band_from.is_some();
            let is_search_or_scan = matches!(
                c.activity,
                agent_buddy_protocol::skin::SwarmCursorEffect::Seek
                    | agent_buddy_protocol::skin::SwarmCursorEffect::Scan
                    | agent_buddy_protocol::skin::SwarmCursorEffect::Assemble
            );
            let mouse_action = match (c.tool, c.pointer_cue) {
                (SwarmCursorTool::Click, Some(PointerCue::Left)) if c.pulse.is_some() => {
                    Some((MouseActiveButton::Left, MouseActionCue::Click))
                }
                (SwarmCursorTool::Inspect, Some(PointerCue::Orbit)) => {
                    Some((MouseActiveButton::Middle, MouseActionCue::OrbitRotate))
                }
                (SwarmCursorTool::RigAxis, _) => {
                    Some((MouseActiveButton::Middle, MouseActionCue::TimelineScrub))
                }
                _ => None,
            }
            .filter(|_| {
                !c.reduced_motion
                    && !is_typing
                    && !long_progress
                    && !dual_paw_wire_active
                    && !is_search_or_scan
                    && c.dock_slot.is_none()
                    && c.mood != SwarmGoopMood::Idle
            });
            let natural_blink = blink_iv > 0.25
                && c.blink_timer > (blink_iv - 0.16)
                && c.blink_timer < (blink_iv - 0.04);
            let pulse_impact = c.pulse.map_or(0.0, |p| press_weight(p.beat_age()));
            let reach_target = if c.tool == SwarmCursorTool::Relay
                && !design_pack.family.relay_portal.show_long_arc
            {
                let portal = compute_relay_portal_pos(
                    &design_pack,
                    node.cx,
                    node.cy,
                    node.r,
                    canvas_w,
                    canvas_h,
                    scale,
                );
                let dir_x = if portal[0] >= node.cx {
                    1.0f32
                } else {
                    -1.0f32
                };
                Some([portal[0] - dir_x * node.r * 0.72, portal[1]])
            } else if is_acting && !long_progress {
                c.highlight_rect.map(|[hx, hy, hw, hh]| {
                    let target_cx = hx + hw * 0.5;
                    if c.tool == SwarmCursorTool::RigAxis {
                        let frac = c
                            .signal
                            .as_ref()
                            .and_then(|s| s.intensity)
                            .unwrap_or(0.5)
                            .clamp(0.0, 1.0);
                        [hx + hw * frac, hy + hh * 0.45]
                    } else {
                        let corner_x = if node.cx >= target_cx { hx + hw } else { hx };
                        [corner_x, hy + hh * 0.16]
                    }
                })
            } else {
                None
            };
            let typing_tail = is_typing.then(|| {
                let (tx, ty) = compute_typing_tail(c, node, canvas_w, canvas_h, scale);
                [tx, ty]
            });

            // High-Speed Comic Motion-Blur Dash (stretched clay afterimages + anime wind wisps)
            // drawn right behind the streaking Dango body whenever speed exceeds dash threshold!
            if ctx.quality.motion_blur_enabled {
                let _ = render_motion_blur_dash_with_pack(
                    canvas,
                    &design_pack,
                    node.cx,
                    node.cy,
                    node.r,
                    c.vx as f32,
                    c.vy as f32,
                    c.role.as_deref(),
                    Some(c.rgb),
                    scale,
                    node.opacity,
                );
            }

            // Operator Desk Keyboard Mode (drawn underneath the Dango so paws tap on top of active keys)
            let desk_keyboard_pos = if is_typing && c.dock_slot.is_none() {
                let pos = compute_operator_desk_keyboard_pos(
                    &design_pack,
                    node.cx,
                    node.cy,
                    node.r,
                    typing_tail,
                    canvas_w,
                    canvas_h,
                    scale,
                );
                if let Some([kx, ky]) = pos {
                    render_operator_desk_keyboard(
                        canvas,
                        kx,
                        ky,
                        node.r,
                        c.rgb,
                        c.anim_phase,
                        scale,
                        node.opacity,
                    );
                }
                pos
            } else {
                None
            };

            // Operator Desk Mouse Mode (enlarged mini-mouse with unmistakable Click / Orbit / Scrub cues)
            let mut desk_mouse_cue: Option<MouseActionCue> = None;
            let desk_mouse_pos = if let Some((active_btn, cue)) = mouse_action {
                let base_pos = compute_operator_desk_mouse_pos(
                    &design_pack,
                    node.cx,
                    node.cy,
                    node.r,
                    canvas_w,
                    canvas_h,
                    scale,
                );
                if let Some([base_mx, base_my]) = base_pos {
                    desk_mouse_cue = Some(cue);
                    // Subtle mouse glide motion synchronized with the paw sitting atop it
                    let (glide_x, glide_y) = match cue {
                        MouseActionCue::OrbitRotate => (
                            (c.anim_phase * 2.4).cos() * 3.2 * scale,
                            (c.anim_phase * 2.4).sin() * 2.2 * scale,
                        ),
                        MouseActionCue::TimelineScrub => {
                            ((c.anim_phase * 3.0).sin() * 4.5 * scale, 0.0)
                        }
                        MouseActionCue::Click => (0.0, 0.0),
                    };
                    let mx = (base_mx + glide_x)
                        .clamp(16.0 * scale, (canvas_w - 16.0 * scale).max(16.0 * scale));
                    let my = (base_my + glide_y)
                        .clamp(16.0 * scale, (canvas_h - 16.0 * scale).max(16.0 * scale));

                    let ripple = c
                        .pulse
                        .map_or(0.0, |p| (p.beat_age() / CLICK_SECS).clamp(0.02, 1.0));
                    render_operator_desk_mouse(
                        canvas,
                        mx,
                        my,
                        node.r,
                        c.rgb,
                        active_btn,
                        cue,
                        ripple,
                        c.anim_phase,
                        scale,
                        node.opacity,
                    );
                    Some([mx, my])
                } else {
                    None
                }
            } else {
                None
            };

            // Long-running task: Dango Radial Progress Ring drawn cleanly around the Dango
            if long_progress {
                render_dango_progress_ring(
                    canvas,
                    node.cx,
                    node.cy,
                    node.r,
                    effective_progress_fraction(c),
                    c.rgb,
                    scale,
                    node.opacity,
                );
            }

            render_fold_dango_with_pack(
                canvas,
                &design_pack,
                &FoldDangoRenderParams {
                    cx: node.cx,
                    cy: node.cy,
                    radius: node.r,
                    role: c.role.as_deref(),
                    override_primary_rgb: Some(c.rgb),
                    opacity: node.opacity,
                    scale,
                    mood: c.mood,
                    look_dx: if c.look_at.is_none() {
                        node.rest_pose.gaze.map_or(c.look_dx, |g| g[0])
                    } else {
                        c.look_dx
                    },
                    look_dy: if c.look_at.is_none() {
                        node.rest_pose.gaze.map_or(c.look_dy, |g| g[1])
                    } else {
                        c.look_dy
                    },
                    gaze_strength: node.gaze_strength,
                    blink: natural_blink || node.rest_pose.blink,
                    anim_phase: c.anim_phase,
                    elapsed_secs: c.elapsed_secs,
                    celebrate_age: c.celebrate_age,
                    wake_pop_age: c.wake_pop_age,
                    vx: c.vx as f32,
                    vy: c.vy as f32,
                    is_typing,
                    is_acting,
                    is_docked: c.dock_slot.is_some(),
                    is_kneading_progress: long_progress,
                    pulse_impact,
                    reach_target,
                    typing_tail,
                    desk_keyboard_pos,
                    desk_mouse_pos,
                    landing_squash_age: c.landing_squash_age,
                    desk_mouse_cue,
                    love: skin.pet.enabled
                        && skin.pet.gestures
                        && c.gesture == Some(BuddyGesture::Love),
                    love_age_secs: if c.reduced_motion { 0.0 } else { c.gesture_age },
                },
                node.rest_pose,
            );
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

        draw_png_body(canvas, c, node, skin, sprites, scale);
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

    let skip_legacy_dash_lines = use_fold && design_pack.family.motion_blur.enabled;
    for (idx, (c, node)) in cursors.iter().zip(nodes.iter()).enumerate() {
        let skin = sprites
            .studio
            .map_or(skin, |p| &p.body_for(c.role.as_deref(), c.form).skin);
        let decorative_motion = !c.reduced_motion && !matches!(c.form, BodyForm::Portrait(_));
        if decorative_motion && ctx.quality.particles_scale > 0.01 {
            draw_companion_particles(
                canvas,
                c,
                node,
                skin,
                scale,
                skip_legacy_dash_lines,
                ctx.quality.particles_scale,
            );
        }
        if use_fold && !node.use_custom_sprite {
            // Fold Clay Dango already rendered its face, cyan temple fold, amber tack & paws;
            // layer declarative `effects.v1.json` completion / attention badges cleanly on top.
            if c.mood == SwarmGoopMood::Happy {
                let fx_frame = if c.celebrate_age > 0.35 { 2 } else { 1 };
                let _ = render_fx_recipe_with_pack(
                    canvas,
                    &design_pack,
                    "verified-check",
                    node.cx + node.r * 0.72,
                    node.cy - node.r * 0.62,
                    (node.r * 1.9).max(32.0 * scale),
                    fx_frame,
                    c.role.as_deref(),
                    Some(c.rgb),
                    0.0,
                    false,
                    node.opacity,
                );
            } else if c.mood == SwarmGoopMood::Warn {
                let fx_frame = ((c.elapsed_secs * 5.0) as usize) % 3;
                let _ = render_fx_recipe_with_pack(
                    canvas,
                    &design_pack,
                    "attention",
                    node.cx + node.r * 0.72,
                    node.cy - node.r * 0.56,
                    (node.r * 2.0).max(34.0 * scale),
                    fx_frame,
                    c.role.as_deref(),
                    Some(c.rgb),
                    0.0,
                    false,
                    node.opacity,
                );
            }
        } else {
            draw_companion_face_and_crown(canvas, c, node, skin, scale, sprites.studio.is_none());
            draw_voxy_paws(canvas, c, node, scale);
        }
        if decorative_motion {
            draw_comic_entrance_and_motion_fx(canvas, c, node, scale, skip_legacy_dash_lines);
            draw_signal_foreground_effects(canvas, c, node, skin, scale);
            draw_declarative_fx_layers(canvas, c, node, skin, scale);
        }
        draw_pet_overlays(
            canvas,
            c,
            node,
            skin,
            scale,
            fscale,
            measure_text,
            &mut layouts,
        );

        // Long-running task: keep ONLY the subtle organic breathing clay energy halo around Dango;
        // hide the old blunt 2-line rectangular Work-Station Card when `dynamicIsland.showInlineWorkstationCard == false`.
        if is_long_running_progress_task(c) && node.opacity > 0.04 {
            if !use_fold || node.use_custom_sprite {
                render_dango_progress_ring(
                    canvas,
                    node.cx,
                    node.cy,
                    node.r,
                    effective_progress_fraction(c),
                    c.rgb,
                    scale,
                    node.opacity,
                );
            }
            if design_pack
                .family
                .dynamic_island
                .show_inline_workstation_card
            {
                draw_workstation_progress_card(
                    canvas,
                    c,
                    node,
                    &design_pack.family.progress_ring,
                    scale,
                    fscale,
                    measure_text,
                    &mut layouts,
                );
            }
            continue;
        }

        let is_island_hero = island_hero_id == Some(c.agent_id.as_str());

        let clean_verb = c.verb.as_deref().and_then(sanitize_overlay_label);
        let clean_detail = c.detail.as_deref().and_then(sanitize_overlay_label);
        let quiet_resting_idle = c.mood == SwarmGoopMood::Idle
            && clean_verb.is_none()
            && clean_detail.is_none()
            && c.target_progress.is_none();
        // Spec §B / #dcc-ops: when a typing tail pill or `SelectionReticle` / `TimelineKey`
        // role pill is already anchored cleanly beside the target, suppress the duplicate pill
        // under Voxy so the Dango & floating keycaps stay 100% crisp and uncluttered!
        let has_target_role_pill = c.highlight_rect.is_some()
            || matches!(
                c.tool,
                agent_buddy_protocol::skin::SwarmCursorTool::Relay
                    | agent_buddy_protocol::skin::SwarmCursorTool::Gizmo
            );
        if node.is_latched
            || (quiet_resting_idle && !c.on_rim)
            || has_target_role_pill
            || is_island_hero
            || !show_pills
        {
            continue;
        }
        let signal_tag = format_signal_suffix(c, skin).and_then(|s| sanitize_overlay_label(&s));
        let clean_name = sanitize_overlay_label(&c.name).unwrap_or_else(|| "Voxy".to_owned());
        let mut label = match (
            clean_verb.as_deref(),
            signal_tag.as_deref(),
            c.target_progress,
        ) {
            (Some(v), Some(sig), Some(_)) => {
                let pct = (c.display_progress * 100.0).round() as i32;
                if v.eq_ignore_ascii_case(sig) || narrow_window {
                    format!("{v} {pct}% · {clean_name}")
                } else {
                    format!("{v} [{sig}] {pct}% · {clean_name}")
                }
            }
            (Some(v), None, Some(_)) => {
                let pct = (c.display_progress * 100.0).round() as i32;
                format!("{v} {pct}% · {clean_name}")
            }
            (None, Some(sig), Some(_)) => {
                let pct = (c.display_progress * 100.0).round() as i32;
                format!("{sig} {pct}% · {clean_name}")
            }
            (Some(v), Some(sig), None) => {
                if v.eq_ignore_ascii_case(sig) || narrow_window {
                    format!("{v} · {clean_name}")
                } else {
                    format!("{v} [{sig}] · {clean_name}")
                }
            }
            (Some(v), None, None) => format!("{v} · {clean_name}"),
            (None, Some(sig), None) => format!("{sig} · {clean_name}"),
            (None, None, Some(_)) => {
                let pct = (c.display_progress * 100.0).round() as i32;
                format!("{pct}% · {clean_name}")
            }
            (None, None, None) => clean_name,
        };
        if c.on_rim {
            // Peer chips identify the retained job. Per-command details and
            // progress remain available in the genuine status and ORAV stream.
            label = sanitize_overlay_label(&c.name).unwrap_or_else(|| "Voxy".into());
        }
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
        let perched = node.rest_pose.ledge_y.is_some();
        let top_min = if perched {
            3
        } else if narrow_window {
            28
        } else {
            44
        };
        let chip_y = if perched {
            node.cy as i32 - (node.r * 1.2) as i32 - chip_h - (5.0 * fscale) as i32
        } else {
            node.cy as i32 + (node.r * 1.24) as i32 + (7.0 * fscale) as i32
        }
        .clamp(top_min, (canvas.height - chip_h - 8).max(top_min));
        chip_items.push((idx, label, chip_w));
        chip_rects.push([chip_x, chip_y, chip_w, chip_h]);
    }

    let mut chip_obstacles: Vec<[i32; 4]> = Vec::with_capacity(2);
    if let Some(ref island) = planned_island {
        chip_obstacles.push(island.obstacle_rect(8.0 * fscale));
    }
    if let Some(hud) = ctx.hud_rect {
        chip_obstacles.push(hud);
    }
    resolve_pill_repulsion_with_obstacles(
        &mut chip_rects,
        &chip_obstacles,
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

    // 6. Top Floating Dynamic Island (`灵动岛`) with spring width, collision-free anchor & hover yield
    if let Some(island) = planned_island
        && let Some(slots) = render_dynamic_island_with_pack(
            canvas,
            &design_pack,
            &DynamicIslandRenderParams {
                center_x: island.center_x,
                top_y: island.top_y,
                width_px: island.width_px,
                progress: island.hero.progress,
                done: island.hero.done,
                role_rgb: island.hero.cursor.rgb,
                anim_phase: island.hero.cursor.anim_phase,
                scale: fscale,
                opacity: island.opacity,
            },
        )
    {
        let pct_text = island.hero.progress.map(|frac| {
            let pct = (frac * 100.0).round().clamp(1.0, 100.0) as i32;
            format!("{pct}%")
        });
        layouts.push(CursorTextLayout {
            title_text: island.phrase,
            title_rect: slots.title_rect,
            title_color: Some((248, 250, 252)),
            detail_text: pct_text,
            detail_rect: slots.pct_rect,
            opacity: island.opacity,
            detail_opacity: if island.hero.progress.is_some() {
                1.0
            } else {
                0.0
            },
            compact_font: true,
        });
    }

    layouts
}

/// The native PNG pass is also used by the offline animation sampler.
fn draw_png_body(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    sprites: &SpriteCache,
    scale: f32,
) {
    let r = node.r;
    let op = node.opacity;
    let Some(sprite_cfg) = skin.sprites.as_ref() else {
        return;
    };
    if let Some(frame) = &node.motion {
        let [x, y] = frame.origin;
        let half = r * sprite_cfg.scale;
        let sheet = &frame.sheet;
        canvas.draw_sprite_region_rgba(
            sheet.width,
            sheet.height,
            &sheet.rgba,
            x,
            y,
            super::motion::CELL,
            super::motion::CELL,
            node.cx,
            node.cy,
            half,
            half,
            false,
            op,
        );
        return;
    }
    let sprite = sprites.frame_for(node.form, c.role.as_deref(), node.sprite_pose(c, skin));
    let Some(decoded) = sprite else {
        return;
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
    let flip_x = !c.reduced_motion && sprite_cfg.flip_with_gaze && c.look_dx < -0.22;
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

fn draw_pointer_feedback(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    scale: f32,
    fold: bool,
    quality: RenderQuality,
) {
    if node.opacity < 0.03 {
        return;
    }
    let color = Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (235.0 * node.opacity) as u8);
    let pulse = c.pulse.filter(|_| !c.reduced_motion);
    if let Some(p) = pulse {
        let kind = match skin.effects.click_burst {
            SwarmBurstKind::None => SwarmBurstKind::None,
            _ if quality.particles_scale < 0.5 => SwarmBurstKind::Rings,
            kind => kind,
        };
        canvas.draw_contact(p.point, p.rect, p.beat_age(), kind, color, scale);
    }

    let Some(cue) = c.pointer_cue else { return };
    if cue.is_click() && !c.reduced_motion && pulse.is_none() {
        return;
    }
    // The vector desk already has its own left-button and orbit illustrations.
    if fold
        && !node.use_custom_sprite
        && !c.reduced_motion
        && c.dock_slot.is_none()
        && c.mood != SwarmGoopMood::Idle
        && !is_long_running_progress_task(c)
        && (cue == PointerCue::Orbit || (cue == PointerCue::Left && pulse.is_some()))
    {
        return;
    }
    let press = pulse.map_or(0.0, |p| press_weight(p.beat_age()));
    let gap = 12.0 * scale;
    let side = -facing_sign(c, node.cx);
    for sign in [side, -side] {
        let x = node.cx + sign * (node.r * 1.22 + gap);
        let y = node.cy - node.r * 0.36;
        if x < gap || y < gap || x + gap > canvas.width as f32 || y + gap > canvas.height as f32 {
            continue;
        }
        let bounds = [x - gap, y - gap, 2.0 * gap, 2.0 * gap];
        if c.highlight_rect
            .is_some_and(|rect| rect_overlap_area(bounds, rect) > 0.0)
        {
            continue;
        }
        canvas.draw_pointer_cue(cue, [x, y], scale, color, press);
        break;
    }
}

fn format_signal_suffix(c: &ActiveSwarmCursor, skin: &SwarmSkinSpec) -> Option<String> {
    let sig = c.signal.as_ref()?;
    if let Some(badge) = sig.badge.as_deref() {
        return Some(badge.to_owned());
    }
    // The host gesture already has a human-readable verb. Internal signal
    // names such as Extract or Sculpt are not a second user-facing action.
    if c.verb.is_some()
        && (c.pointer_cue.is_some() || matches!(sig.modifier.as_deref(), Some("wheel" | "pen")))
    {
        return None;
    }
    if let Some(ov_badge) = skin
        .resolve_impression_override(Some(sig))
        .and_then(|ov| ov.badge.as_deref())
    {
        return Some(ov_badge.to_owned());
    }
    if let Some(mod_name) = sig.modifier.as_deref()
        && c.pointer_cue.is_none()
    {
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
    skip_legacy_dash_wake: bool,
    particles_scale: f32,
) {
    let particles_scale = particles_scale.clamp(0.0, 1.0);
    if particles_scale <= 0.01 {
        return;
    }
    let r = node.r;
    let op = node.opacity;
    let phase = c.anim_phase * (skin.particles.orbit_speed / 3.0).max(0.2);
    let vel_lag_x = (-(c.vx as f32) * 0.015).clamp(-r * 0.35, r * 0.35);
    let vel_lag_y = (-(c.vy as f32) * 0.015).clamp(-r * 0.35, r * 0.35);
    let sec = skin.secondary_rgb();
    let acc = skin.accent_rgb();
    let ice = skin.eye_rgb();

    // 0. Dynamic velocity wake particles (superseded by tiny-skia comic motion-blur dash in Fold mode!)
    let vx = c.vx as f32;
    let vy = c.vy as f32;
    let spd = vx.hypot(vy);
    if spd > 38.0 && !(skip_legacy_dash_wake && spd > 95.0) {
        let nx = -vx / spd;
        let ny = -vy / spd;
        let px = -ny;
        let py = nx;
        let wake_strength = ((spd - 38.0) / 180.0).clamp(0.25, 1.0);
        let wake_count = (4.0 * particles_scale).round().clamp(1.0, 4.0) as usize;
        for i in 0..wake_count {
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
    } else if c.mood == SwarmGoopMood::Work && spd <= 38.0 && !is_long_running_progress_task(c) {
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
        let raw_count = usize::from(skin.effects.celebrate_count).max(8);
        let count = ((raw_count as f32) * particles_scale).round().max(3.0) as usize;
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

    if skin.particles.count == 0 || (particles_scale < 0.50 && c.mood == SwarmGoopMood::Idle) {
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
    quality: RenderQuality,
) {
    draw_activity_effect(canvas, c, node, scale, quality.local_activity);
    if quality.ambient_glow {
        draw_signal_aura(canvas, c, node, skin, scale);
    }
}

pub(super) fn scan_row(top: f32, height: f32, progress: f32, scale: f32) -> i32 {
    let inset = (24.0 * scale).min(height * 0.08);
    let lock = (progress * 6.0).min(1.0);
    (top + height * progress + inset * (1.0 - lock)).round() as i32
}

/// Sustained activity visuals stay sparse so the host remains accessible.
fn draw_activity_effect(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    scale: f32,
    local_activity: bool,
) {
    use agent_buddy_protocol::skin::SwarmCursorEffect;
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
            // A narrow laser sweep and locking corners make a fast capture visible.
            // The content stays readable: there is no filled viewport overlay.
            let w = canvas.width as f32;
            let h = canvas.height as f32;
            let Some(progress) = c.scan_progress else {
                return;
            };
            let op = op * ((1.0 - progress) * 6.0).min(1.0);

            // Lock after the initial snap. Stable corner hashes let the presenter
            // reuse the same four layered windows without repainting them.
            let lock = (progress * 6.0).min(1.0);
            let gap = (11.0 - lock * 5.0) * scale;
            let arm = if local_activity {
                (8.0 * scale).min(node.r * 0.5)
            } else {
                (18.0 + lock * 8.0) * scale
            };
            let th = (2.6 * scale).max(2.0);
            let cyan = Rgba::new(22, 185, 230, (246.0 * op) as u8);
            // Clamp the rect to canvas bounds before any edge reaches draw_line:
            // a finite but enormous rect (e.g. width = 1e20) would saturate the
            // `f32 -> i32` conversion there and overflow `max_x + 1` in debug
            // builds, or produce invalid dirty bounds. Normalize first so all
            // downstream integer bounds arithmetic stays within the canvas.
            let [raw_x, raw_y, raw_w, raw_h] = c.scan_bounds.or(c.highlight_rect).unwrap_or([
                gap,
                gap,
                (w - gap * 2.0).max(1.0),
                (h - gap * 2.0).max(1.0),
            ]);
            let safe_w = w.max(1.0);
            let safe_h = h.max(1.0);
            let clamp_edge = |value: f32, hi: f32| -> f32 {
                if value.is_finite() {
                    value.clamp(0.0, hi)
                } else {
                    0.0
                }
            };
            let x0 = clamp_edge(raw_x, safe_w - 1.0);
            let y0 = clamp_edge(raw_y, safe_h - 1.0);
            let far_x = raw_x + raw_w;
            let far_y = raw_y + raw_h;
            let x1 = clamp_edge(far_x, safe_w - 1.0).max(x0);
            let y1 = clamp_edge(far_y, safe_h - 1.0).max(y0);
            // Under pressure keep the viewfinder with the companion and
            // its live label. Planned captures still mark the actual target.
            let target_width = (x1 - x0).max(1.0);
            let target_height = (y1 - y0).max(1.0);
            let scan_y = scan_row(y0, target_height, progress, scale) as f32;
            let (x, y, width, height) = if local_activity {
                let half_w = node.r * 1.2;
                let half_h = node.r * 0.9;
                (
                    node.cx - half_w,
                    node.cy - half_h,
                    half_w * 2.0,
                    half_h * 2.0,
                )
            } else {
                (x0, y0, target_width, target_height)
            };
            let corners = [
                (x, y, 1.0f32, 1.0f32),
                (x + width, y, -1.0, 1.0),
                (x, y + height, 1.0, -1.0),
                (x + width, y + height, -1.0, -1.0),
            ];
            for (x0, y0, sx, sy) in corners {
                canvas.draw_line(x0, y0, x0 + sx * arm, y0, th + 2.0 * scale, ink);
                canvas.draw_line(x0, y0, x0, y0 + sy * arm, th + 2.0 * scale, ink);
                canvas.draw_line(x0, y0, x0 + sx * arm, y0, th, cyan);
                canvas.draw_line(x0, y0, x0, y0 + sy * arm, th, cyan);
            }
            if local_activity {
                // One thin, whole-pixel translation can reuse its layered
                // bitmap. Skip the fan and trails, never the sweep itself.
                if c.lifecycle_bound {
                    // Keep the two central rows legible until handoff, even
                    // when a late wake lands in the viewfinder's fade-out.
                    // Stable coverage also keeps the layered bitmap reusable.
                    canvas.draw_line(
                        x0,
                        scan_y,
                        x0 + target_width,
                        scan_y,
                        (1.5 * scale).clamp(2.0, 4.0),
                        Rgba::new(22, 185, 230, (246.0 * node.opacity) as u8),
                    );
                } else {
                    let row = (y + height * progress).round();
                    canvas.draw_line(x, row, x + width, row, (1.5 * scale).max(1.0), cyan);
                }
                return;
            }
            // Keep the emitter fan local. Each isolated diagonal crossing a
            // 24 px band can otherwise require another layered window.
            let reach = (84.0 * scale).min(112.0);
            for fraction in [0.0, 0.5, 1.0] {
                let dx = x + width * fraction - node.cx;
                let dy = scan_y - node.cy;
                let length = dx.hypot(dy);
                let portion = (reach / length.max(1.0)).min(1.0);
                canvas.draw_dashed_line(
                    node.cx,
                    node.cy,
                    node.cx + dx * portion,
                    node.cy + dy * portion,
                    (0.8 * scale).max(0.7),
                    12.0 * scale,
                    2.0 * scale,
                    Rgba::new(34, 204, 246, (86.0 * op) as u8),
                );
            }
            for index in 1..=3 {
                let trail_y = scan_y - index as f32 * 5.0 * scale;
                if trail_y >= y {
                    canvas.draw_line(
                        x,
                        trail_y,
                        x + width,
                        trail_y,
                        scale.max(0.8),
                        Rgba::new(24, 200, 244, ((52.0 / index as f32) * op) as u8),
                    );
                }
            }
            canvas.draw_line(
                x,
                scan_y,
                x + width,
                scan_y,
                (7.0 * scale).max(3.0),
                Rgba::new(22, 185, 230, (38.0 * op) as u8),
            );
            canvas.draw_line(
                x,
                scan_y,
                x + width,
                scan_y,
                (1.5 * scale).max(1.0),
                Rgba::new(172, 246, 255, (236.0 * op) as u8),
            );
        }
        SwarmCursorEffect::Seek => {
            // Spec §5 `search`: balanced proportional comic magnifying glass (`#FFF8E8` + `#13243B` ink)
            // gliding cleanly beside Voxy + tight proportional radar ripple (never colliding with
            // the Dango body or bottom label pill, and never paired with an Operator Desk mouse!).
            let p = (t / 1.55).fract();
            let rad_ripple = node.r * (1.14 + 0.72 * p);
            canvas.stroke_circle(
                node.cx,
                node.cy,
                rad_ripple,
                (1.45 * scale).max(1.1),
                Rgba::new(r, g, b, (128.0 * (1.0 - p) * op) as u8),
            );
            let sweep = (t * 2.1).sin();
            let gx = node.cx + node.r * (1.34 + 0.18 * sweep);
            let gy = node.cy - node.r * 0.12 + node.r * 0.14 * (t * 1.5).cos();
            let lens_r = (node.r * 0.40).clamp(8.5 * scale, 18.0 * scale);
            // Magnifier handle angled cleanly down-right away from the body
            canvas.draw_line(
                gx + lens_r * 0.70,
                gy + lens_r * 0.70,
                gx + lens_r * 1.44,
                gy + lens_r * 1.44,
                (3.4 * scale).max(2.4),
                ink,
            );
            canvas.draw_line(
                gx + lens_r * 0.76,
                gy + lens_r * 0.76,
                gx + lens_r * 1.36,
                gy + lens_r * 1.36,
                (1.6 * scale).max(1.2),
                Rgba::new(r, g, b, (220.0 * op) as u8),
            );
            // Cream lens fill + subtle specular dot + ink rim + role-hue scan line inside lens
            canvas.fill_circle(gx, gy, lens_r, paper);
            canvas.stroke_circle(gx, gy, lens_r, (2.1 * scale).max(1.6), ink);
            canvas.fill_circle(
                gx - lens_r * 0.30,
                gy - lens_r * 0.30,
                (lens_r * 0.18).max(1.5 * scale),
                Rgba::new(255, 255, 255, (235.0 * op) as u8),
            );
            let scan_y = gy + (t * 3.0).sin() * lens_r * 0.34;
            canvas.draw_line(
                gx - lens_r * 0.50,
                scan_y,
                gx + lens_r * 0.50,
                scan_y,
                (1.8 * scale).max(1.3),
                Rgba::new(r, g, b, (242.0 * op) as u8),
            );
        }
        SwarmCursorEffect::Assemble => {
            if local_activity {
                return;
            }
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
    draw_crown: bool,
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

    // Desktop-pet expressions: asleep (closed eyes), petted (blissful arcs), love (hearts).
    let pet_asleep = skin.pet.enabled && node.asleep;
    let pet_petted = skin.pet.enabled && node.petted;
    let pet_love = skin.pet.enabled && skin.pet.gestures && c.gesture == Some(BuddyGesture::Love);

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
                && (c.activity != agent_buddy_protocol::skin::SwarmCursorEffect::None
                    || c.verb.is_some()));
        let is_worried = c.mood == SwarmGoopMood::Warn;

        if pet_love {
            // Heart eyes while performing a `love` gesture.
            for side in [-1.0f32, 1.0] {
                let ex = gaze_x + side * eye_spacing;
                let ey = gaze_y - r * 0.02;
                let hs = r * 0.17;
                let beat = if c.reduced_motion {
                    1.0
                } else {
                    1.0 + 0.14 * (c.gesture_age * 10.0).sin().abs()
                };
                let col = Rgba::new(251, 113, 133, (252.0 * op) as u8);
                canvas.fill_circle(ex - hs * 0.5 * beat, ey, hs * 0.55 * beat, col);
                canvas.fill_circle(ex + hs * 0.5 * beat, ey, hs * 0.55 * beat, col);
                canvas.draw_line(
                    ex - hs * 0.98 * beat,
                    ey + hs * 0.25,
                    ex,
                    ey + hs * 1.25 * beat,
                    hs * 0.75,
                    col,
                );
                canvas.draw_line(
                    ex + hs * 0.98 * beat,
                    ey + hs * 0.25,
                    ex,
                    ey + hs * 1.25 * beat,
                    hs * 0.75,
                    col,
                );
            }
        } else if pet_asleep {
            // Sleeping: relaxed closed-eye arcs.
            let ew = r * 0.24;
            let thick = (r * 0.09).max(1.6 * scale);
            for side in [-1.0f32, 1.0] {
                let ex = gaze_x + side * eye_spacing;
                let ey = gaze_y + r * 0.04;
                canvas.draw_line(ex - ew * 0.5, ey, ex, ey + r * 0.05, thick, eye_col);
                canvas.draw_line(ex, ey + r * 0.05, ex + ew * 0.5, ey, thick, eye_col);
            }
        } else if pet_petted {
            // Petted: blissful upward arcs (`^ ^`).
            let arc_w = r * 0.20;
            let arc_h = r * 0.13;
            let thick = (r * 0.10).max(1.7 * scale);
            for side in [-1.0f32, 1.0] {
                let ex = gaze_x + side * eye_spacing;
                let ey = gaze_y + r * 0.03;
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
        } else if c.mood == SwarmGoopMood::Happy {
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

    // Studio artwork already carries the crown, folded tab or headset.
    if !draw_crown {
        return;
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
    node: &CompanionNode,
    rect: [f32; 4],
    scale: f32,
    fscale: f32,
    suppress_timeline_pill: bool,
    measure_text: &mut dyn FnMut(&str) -> i32,
    layouts: &mut Vec<CursorTextLayout>,
) {
    use agent_buddy_protocol::skin::SwarmCursorTool;
    let op = c.opacity;
    if op <= 0.04 || is_long_running_progress_task(c) {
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

    if c.tool == SwarmCursorTool::Gizmo {
        draw_gizmo_transform_fx(
            canvas,
            c,
            rx,
            ry,
            rw,
            rh,
            scale,
            fscale,
            measure_text,
            layouts,
        );
        return;
    }

    if c.tool == SwarmCursorTool::Marquee {
        draw_marquee_select_fx(
            canvas,
            c,
            rx,
            ry,
            rw,
            rh,
            scale,
            fscale,
            measure_text,
            layouts,
        );
        return;
    }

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
        // Tail-append Typing UX (ZERO rigid full-row `.afield` rectangle box!):
        // Anchors at the active typing tail (right/caret end of the target rect) with a compact
        // 3px × 28px role-hue breathing vertical pill caret (`tiny-skia`), and on save chords
        // (`Ctrl+S` / `Cmd+S`) renders a clean emerald `#10B981` radial completion ripple + `✓`
        // sparkle directly at the tail.
        let save_chord = is_save_chord(c);
        let tail_x = if c.target_progress.is_some() {
            rx + (rw - 6.0 * scale).max(4.0) * c.display_progress.clamp(0.45, 0.98)
        } else {
            (rx + rw - 4.0 * scale).max(rx + 4.0 * scale)
        };
        let tail_cy = ry + rh.min(36.0 * scale) * 0.5;
        let verified_type = c.mood == SwarmGoopMood::Happy;

        render_typing_tail_caret(
            canvas,
            tail_x,
            tail_cy,
            c.role.as_deref(),
            c.rgb,
            save_chord,
            verified_type,
            c.anim_phase,
            c.elapsed_secs,
            scale,
            op,
        );

        // Compact floating owner tag tucked cleanly above the typing tail (never a full-row box!)
        let clean_name = sanitize_overlay_label(&c.name).unwrap_or_else(|| "Voxy".to_owned());
        let clean_verb = c.verb.as_deref().and_then(sanitize_overlay_label);
        let tag_label = match clean_verb.as_deref() {
            Some(v) if !v.is_empty() && v.chars().count() <= 18 => format!("{clean_name} · {v}"),
            _ => clean_name,
        };
        let pill_y = (tail_cy - 26.0 * scale - 10.0 * fscale).max(16.0);
        draw_dcc_role_pill(
            canvas,
            tail_x,
            pill_y,
            &tag_label,
            c.rgb,
            verified_type || save_chord,
            op,
            fscale,
            measure_text,
            layouts,
        );
        return;
    }

    if is_3d_object {
        // Ultra-Crisp Studio Viewfinder (0 interior paint, ZERO closed 4-edge perimeter box,
        // ZERO thick double-bracket `selection-corners`, ZERO heavy L-bars!):
        // 4 delicate rounded short corner pins + 2 tiny exterior registration dots (TL & BR),
        // exterior `draw_dcc_role_pill` intent badge, and whisper-thin dashed leader line to Dango!
        let lock_t = if c.reduced_motion {
            1.0
        } else {
            (c.highlight_age_secs / ENTER_SECS).clamp(0.0, 1.0)
        };
        let lock_ease = 1.0 - (1.0 - lock_t).powi(3);
        let lock_expand = (1.0 - lock_ease) * (12.0 * scale);
        let lx = (x - lock_expand).max(4.0);
        let ly = (y - lock_expand).max(4.0);
        let lw = (w + lock_expand * 2.0).min((canvas.width as f32 - lx - 4.0).max(8.0));
        let lh = (h + lock_expand * 2.0).min((canvas.height as f32 - ly - 4.0).max(8.0));

        let pill_cx = lx + lw * 0.5;
        let pill_cy = (ly - 14.0 * fscale).max(16.0);

        // Whisper-thin dashed leader line from exterior intent badge edge toward Dango standoff
        let dx = node.cx - pill_cx;
        let dy = node.cy - pill_cy;
        let dist = dx.hypot(dy);
        let dango_standoff = node.r * 1.42;
        let pill_standoff = 18.0 * fscale;
        let leader_line = if dist > dango_standoff + pill_standoff + 8.0 * scale
            && dist < 112.0 * scale
            && dy <= 0.0
        {
            let ux = dx / dist;
            let uy = dy / dist;
            Some((
                [pill_cx + ux * pill_standoff, pill_cy + uy * pill_standoff],
                [node.cx - ux * dango_standoff, node.cy - uy * dango_standoff],
            ))
        } else {
            None
        };

        render_studio_viewfinder(canvas, [lx, ly, lw, lh], (r, g, b), leader_line, scale, op);

        // Exterior `draw_dcc_role_pill` intent badge perched cleanly above top-center
        let verified = c.mood == SwarmGoopMood::Happy;
        let raw_lbl = c
            .signal
            .as_ref()
            .and_then(|s| s.badge.as_deref())
            .or(c.verb.as_deref())
            .and_then(sanitize_overlay_label)
            .unwrap_or_else(|| {
                sanitize_overlay_label(&c.name).unwrap_or_else(|| "Voxy".to_owned())
            });
        let clean_name = sanitize_overlay_label(&c.name).unwrap_or_else(|| "Voxy".to_owned());
        let pill_text = if verified {
            if raw_lbl.ends_with('✓') {
                raw_lbl
            } else {
                format!("{raw_lbl} ✓")
            }
        } else if raw_lbl.is_empty() || raw_lbl == clean_name || raw_lbl.starts_with(&clean_name) {
            raw_lbl
        } else {
            format!("{clean_name} · {raw_lbl}")
        };
        draw_dcc_role_pill(
            canvas,
            pill_cx,
            pill_cy,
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
            .clamp(0.0, 1.0);
        canvas.stroke_round_rect(
            rx,
            ry,
            rw,
            rh,
            4.0 * scale,
            (1.6 * scale).max(1.3),
            Rgba::new(r, g, b, (185.0 * op) as u8),
        );
        // Playhead line (`#38BDF8`) + stamped keyframe diamond (`◆`) at exact calibrated frame!
        let play_x = rx + rw * frac;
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
        // Role pill perched cleanly above playhead — suppressed when already displayed in
        // the top-center Dynamic Island so the playhead Dango & Mini Mouse stay 100% unobstructed!
        if !suppress_timeline_pill {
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
        }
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

    // 2. Crisp `#13243B`-backed 4-corner selection brackets with 0..180ms lock-in ease
    let lock_t = if c.reduced_motion {
        1.0
    } else {
        (c.highlight_age_secs / ENTER_SECS).clamp(0.0, 1.0)
    };
    let lock_ease = 1.0 - (1.0 - lock_t).powi(3);
    let lock_expand = if c.tool == SwarmCursorTool::Click {
        (1.0 - lock_ease) * (12.0 * scale)
    } else {
        0.0
    };
    let lx = (x - lock_expand).max(3.0);
    let ly = (y - lock_expand).max(3.0);
    let lw = (w + lock_expand * 2.0).min((canvas.width as f32 - lx - 3.0).max(8.0));
    let lh = (h + lock_expand * 2.0).min((canvas.height as f32 - ly - 3.0).max(8.0));
    let brk = (10.0 * scale).min(w * 0.24).min(h * 0.24).max(5.0 * scale);
    let brk_th = (2.2 * scale).max(1.7);
    let hi = Rgba::new(
        r.saturating_add(40),
        g.saturating_add(40),
        b.saturating_add(40),
        (248.0 * op) as u8,
    );
    let corners = [
        (lx, ly, 1.0f32, 1.0f32),
        (lx + lw, ly, -1.0, 1.0),
        (lx, ly + lh, 1.0, -1.0),
        (lx + lw, ly + lh, -1.0, -1.0),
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

/// Sleek compact 2-line **Work-Station Card** perched right beside the Dango during long-running
/// export / import / compile tasks (`#161D28` 90% translucent dark glass, `1.5px` role-hue border):
/// - Line 1: clean humanized task label (e.g. `导入 60 帧刚体破碎缓存`)
/// - Line 2: sleek horizontal progress bar (`4px` rounded track + role-hue gradient fill) + percentage (`68%`)
#[allow(clippy::too_many_arguments)]
fn draw_workstation_progress_card(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    pr: &super::vector_pack::ProgressRingConfig,
    scale: f32,
    fscale: f32,
    measure_text: &mut dyn FnMut(&str) -> i32,
    layouts: &mut Vec<CursorTextLayout>,
) {
    let op = node.opacity;
    if op <= 0.04 {
        return;
    }
    let frac = effective_progress_fraction(c);
    let pct = (frac * 100.0).round().clamp(1.0, 99.0) as i32;
    let pct_text = format!("{pct}%");

    let raw_label = c
        .signal
        .as_ref()
        .and_then(|s| s.badge.as_deref())
        .and_then(sanitize_overlay_label)
        .or_else(|| c.verb.as_deref().and_then(sanitize_overlay_label))
        .or_else(|| c.detail.as_deref().and_then(sanitize_overlay_label))
        .unwrap_or_else(|| sanitize_overlay_label(&c.name).unwrap_or_else(|| "Voxy".to_owned()));

    let pad_x = (11.0 * fscale).round();
    let pad_y = (7.0 * fscale).round();
    let min_w = (pr.card_min_width_px * fscale).max(120.0 * fscale);
    let max_w = ((canvas.width as f32) * 0.46).max(min_w);
    let mut title_text = raw_label;
    let mut tw = measure_text(&title_text) as f32;
    if tw + pad_x * 2.0 > max_w && title_text.chars().count() > 16 {
        let trimmed: String = title_text.chars().take(18).collect();
        title_text = format!("{trimmed}…");
        tw = measure_text(&title_text) as f32;
    }
    let card_w = (tw + pad_x * 2.0).clamp(min_w, max_w).round();
    let card_h = (42.0 * fscale).round().max(34.0);

    let ring_r = (node.r * pr.radius_mul).max(node.r + 8.0 * scale);
    let gap = 12.0 * scale;
    let right_x = node.cx + ring_r + gap;
    let card_x = if right_x + card_w <= canvas.width as f32 - 8.0 {
        right_x
    } else {
        (node.cx - ring_r - gap - card_w).clamp(8.0, (canvas.width as f32 - card_w - 8.0).max(8.0))
    };
    let card_y =
        (node.cy - card_h * 0.5).clamp(8.0, (canvas.height as f32 - card_h - 8.0).max(8.0));

    let pct_w = (measure_text(&pct_text) as f32).max(28.0 * fscale);
    let bar_h = (4.0 * fscale).clamp(3.0, 6.0);
    let bar_x = card_x + pad_x;
    let bar_w = (card_w - pad_x * 2.0 - pct_w - 8.0 * fscale).max(36.0 * fscale);
    let line2_mid_y = card_y + card_h - pad_y - 5.0 * fscale;
    let bar_y = line2_mid_y - bar_h * 0.5;

    render_workstation_card(
        canvas,
        [card_x, card_y, card_w, card_h],
        [bar_x, bar_y, bar_w, bar_h],
        frac,
        c.rgb,
        fscale,
        op,
    );

    let cx_i = card_x.round() as i32;
    let cy_i = card_y.round() as i32;
    let cw_i = card_w.round() as i32;
    let ch_i = card_h.round() as i32;
    let pad_xi = pad_x as i32;
    let pct_xi = (bar_x + bar_w + 6.0 * fscale).round() as i32;
    let line2_top = (card_y + card_h * 0.50).round() as i32;

    layouts.push(CursorTextLayout {
        title_text,
        title_rect: [
            cx_i + pad_xi,
            cy_i + (5.0 * fscale) as i32,
            cx_i + cw_i - pad_xi + 4,
            cy_i + (card_h * 0.55) as i32,
        ],
        title_color: Some((248, 250, 252)),
        detail_text: Some(pct_text),
        detail_rect: Some([
            pct_xi,
            line2_top,
            cx_i + cw_i - pad_xi + 6,
            cy_i + ch_i - (3.0 * fscale) as i32,
        ]),
        opacity: op,
        detail_opacity: 1.0,
        compact_font: true,
    });
}

/// Comic / manga entrance burst ("PON!"), surprise `!` props, and anime speed lines.
fn draw_comic_entrance_and_motion_fx(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    scale: f32,
    skip_legacy_speed_lines: bool,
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
            && c.activity != agent_buddy_protocol::skin::SwarmCursorEffect::None);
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

    // 3. Crisp anime speed lines when dashing across the viewport (for non-Fold skins;
    //    Fold Clay Dango uses `render_motion_blur_dash`'s tapered tiny-skia wind wisps!)
    let vx = c.vx as f32;
    let vy = c.vy as f32;
    let spd = vx.hypot(vy);
    if !skip_legacy_speed_lines && spd > 135.0 {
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
    use agent_buddy_protocol::skin::SwarmCursorTool;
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
            | SwarmCursorTool::Gizmo
            | SwarmCursorTool::Marquee
            | SwarmCursorTool::Relay
    ) || c.pulse.is_some();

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

/// Floating 3D keycap badges & smooth `tiny-skia` elastic parabolic Bezier output arc
/// launching from the active typing tail!
/// Single keystrokes pop as crisp pure-white `#FFFFFF` keycaps with `#111318` 3D lip & dark ink;
/// Hotkey chords (`Ctrl + S`) fuse into ONE unified role-hue (or emerald `#10B981` on save) block!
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

    let label_text = if is_hotkey_chord {
        c.keys.join(" + ")
    } else {
        c.keys.first().cloned().unwrap_or_default()
    };
    if label_text.is_empty() {
        return;
    }
    let kw = (measure_text(&label_text) + pad_x * 2).max((26.0 * fscale).round() as i32);

    // Anchor launch origin at the active typing tail (or Dango shoulder if no rect)
    let (tail_x, tail_cy) =
        compute_typing_tail(c, node, canvas.width as f32, canvas.height as f32, fscale);

    let save_chord = is_save_chord(c);
    let (arc_dx, arc_dy, eff_op, launch_cycle) = if is_hotkey_chord {
        let spring = (c.anim_phase * 3.8).sin() * 3.2 * fscale;
        (
            (18.0 * fscale).round() as i32,
            (-36.0 * fscale + spring).round() as i32,
            op,
            (c.elapsed_secs * 1.45).fract(),
        )
    } else {
        let cycle = (c.elapsed_secs * 1.65).fract();
        let pop_in = (cycle / 0.16).clamp(0.0, 1.0);
        // Elastic spring overshoot bounce along the parabolic ascent
        let spring_bounce = 1.0 - (-cycle * 6.5).exp() * (cycle * 14.0).cos() * 0.28;
        let tail_fade = if cycle > 0.80 {
            ((1.0 - cycle) / 0.20).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let dx = ((14.0 + cycle * 24.0) * fscale * spring_bounce).round() as i32;
        let dy =
            -((28.0 + 4.0 * cycle * (1.0 - cycle) * 22.0 + cycle * 12.0) * fscale).round() as i32;
        (dx, dy, op * (0.40 + 0.60 * pop_in) * tail_fade, cycle)
    };
    if eff_op <= 0.03 {
        return;
    }

    // Prefer launching outward to the right of the typing tail; flip left near right window edge
    let launch_dir = if tail_x + kw as f32 + 44.0 * fscale < canvas.width as f32 - 10.0 {
        1.0f32
    } else {
        -1.0f32
    };
    let desired_x = if launch_dir > 0.0 {
        tail_x as i32 + arc_dx
    } else {
        tail_x as i32 - kw - arc_dx
    };
    let cur_x = desired_x.clamp(8, (canvas.width - kw - 8).max(8));
    let base_y =
        (tail_cy as i32 + arc_dy - key_h / 2).clamp(8, (canvas.height - key_h - 10).max(8));

    let kx = cur_x as f32;
    let ky = base_y as f32;
    let kw_f = kw as f32;
    let kh_f = key_h as f32;
    let rad = 5.0 * fscale;
    let ink_eff = Rgba::new(17, 19, 24, (248.0 * eff_op) as u8);

    // Smooth anti-aliased `tiny-skia` elastic parabolic Bezier output arc from typing tail -> keycap!
    render_typing_output_arc(
        canvas,
        tail_x,
        tail_cy - 6.0 * fscale,
        kx + kw_f * 0.5,
        ky + kh_f * 0.65,
        c.role.as_deref(),
        c.rgb,
        save_chord,
        launch_cycle,
        c.elapsed_secs,
        fscale,
        eff_op,
    );

    // Emerald pulse halo around unified `Ctrl + S` / `Cmd + S` save chord keycap
    if is_hotkey_chord && save_chord {
        let wave = (c.elapsed_secs * 1.65).fract();
        let expand = (2.0 + wave * 6.5) * fscale;
        canvas.stroke_round_rect(
            (kx - expand).max(2.0),
            (ky - expand).max(2.0),
            kw_f + expand * 2.0,
            kh_f + depth + expand * 2.0,
            rad + expand * 0.5,
            (1.9 * fscale).max(1.4),
            Rgba::new(16, 185, 129, ((1.0 - wave) * 205.0 * eff_op) as u8),
        );
    }

    // Solid `#111318` hard comic 3D bottom lip (`roundRect(x, y + 2, bw, bh, 4)`)
    canvas.fill_round_rect(kx, ky + depth, kw_f, kh_f, rad, ink_eff);
    let (face_col, text_col) = if is_hotkey_chord {
        let (kr, kg, kb) = if save_chord { (16, 185, 129) } else { c.rgb };
        (
            Rgba::new(kr, kg, kb, (252.0 * eff_op) as u8),
            (255, 255, 255),
        )
    } else {
        (
            Rgba::new(255, 255, 255, (254.0 * eff_op) as u8),
            (17, 19, 24),
        )
    };
    canvas.fill_round_rect(kx, ky, kw_f, kh_f, rad, face_col);
    canvas.stroke_round_rect(kx, ky, kw_f, kh_f, rad, (1.35 * fscale).max(1.2), ink_eff);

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
        opacity: eff_op,
        detail_opacity: 0.0,
        compact_font: true,
    });
}

/// Detect whether the active typing/keycap interaction is a Save hotkey chord (`Ctrl+S` / `Cmd+S`).
fn is_save_chord(c: &ActiveSwarmCursor) -> bool {
    if c.keys.len() >= 2 {
        let has_mod = c.keys.iter().any(|k| {
            let l = k.trim().to_ascii_lowercase();
            matches!(
                l.as_str(),
                "ctrl" | "control" | "cmd" | "command" | "meta" | "⌘"
            )
        });
        let has_s = c.keys.iter().any(|k| k.trim().eq_ignore_ascii_case("s"));
        if has_mod && has_s {
            return true;
        }
    }
    for text in [
        c.signal.as_ref().and_then(|s| s.badge.as_deref()),
        c.verb.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        let compact: String = text
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .map(|ch| ch.to_ascii_lowercase())
            .collect();
        if compact.contains("ctrl+s") || compact.contains("cmd+s") || compact.contains("⌘+s") {
            return true;
        }
    }
    false
}

/// Draw a small crisp arrowhead at `(tx, ty)` pointing along unit vector `(ux, uy)`.
#[allow(clippy::too_many_arguments)]
fn draw_arrow_head(
    canvas: &mut Canvas<'_>,
    tx: f32,
    ty: f32,
    ux: f32,
    uy: f32,
    size: f32,
    fill: Rgba,
    ink: Rgba,
    scale: f32,
) {
    let px = -uy;
    let py = ux;
    let bx = tx - ux * size;
    let by = ty - uy * size;
    let wing = size * 0.48;
    let pts = [
        (tx, ty),
        (bx + px * wing, by + py * wing),
        (bx - px * wing, by - py * wing),
    ];
    canvas.fill_and_stroke_polygon(&pts, fill, ink, (1.1 * scale).max(1.0));
}

/// Spec `#dcc-ops` `GizmoTransform`: 3-axis color-coded (`#EF4444` X / `#22C55E` Y / `#3B82F6` Z)
/// arrows/arcs/scale-handles around the target center + subtle dashed ghost preview outline +
/// clean, understated fact chip showing `delta` (e.g. `旋转 Y +180°` or `粗糙度 0.22 → 0.06`).
#[allow(clippy::too_many_arguments)]
fn draw_gizmo_transform_fx(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    rx: f32,
    ry: f32,
    rw: f32,
    rh: f32,
    scale: f32,
    fscale: f32,
    measure_text: &mut dyn FnMut(&str) -> i32,
    layouts: &mut Vec<CursorTextLayout>,
) {
    let op = c.opacity;
    if op <= 0.04 {
        return;
    }
    let modifier = c
        .signal
        .as_ref()
        .and_then(|s| s.modifier.as_deref())
        .unwrap_or("translate");
    let mut parts = modifier.splitn(2, ':');
    let mode_str = parts.next().unwrap_or("translate").to_ascii_lowercase();
    let active_axis = parts.next().unwrap_or("").to_ascii_uppercase();

    let gx = rx + rw * 0.5;
    let gy = ry + rh * 0.5;
    let gizmo_r = (rw.min(rh) * 0.36).clamp(24.0 * scale, 62.0 * scale);
    let ink = Rgba::new(19, 36, 59, (238.0 * op) as u8);
    let sweep = (c.anim_phase * 1.4).sin();

    // 1. Subtle dashed ghost preview outline (0 interior paint!)
    let (ghost_dx, ghost_dy, ghost_scale) = match mode_str.as_str() {
        "rotate" => (sweep * 4.5 * scale, -3.5 * scale, 1.0f32),
        "scale" => (0.0, 0.0, 1.0 + 0.08 * (0.5 + 0.5 * sweep)),
        _ => (
            if active_axis.contains('X') {
                (10.0 + 5.0 * sweep) * scale
            } else {
                6.0 * scale
            },
            if active_axis.contains('Y') {
                -(10.0 + 5.0 * sweep) * scale
            } else {
                -5.0 * scale
            },
            1.0f32,
        ),
    };
    let gw = rw * ghost_scale;
    let gh = rh * ghost_scale;
    let g_left = (gx - gw * 0.5 + ghost_dx).clamp(4.0, (canvas.width as f32 - 12.0).max(4.0));
    let g_top = (gy - gh * 0.5 + ghost_dy).clamp(4.0, (canvas.height as f32 - 12.0).max(4.0));
    let g_right = (g_left + gw).min((canvas.width as f32 - 4.0).max(g_left + 4.0));
    let g_bottom = (g_top + gh).min((canvas.height as f32 - 4.0).max(g_top + 4.0));
    let ghost_col = Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (118.0 * op) as u8);
    let ghost_th = (1.35 * scale).max(1.1);
    let dash = 5.5 * scale;
    let gap = 4.5 * scale;
    canvas.draw_dashed_line(
        g_left, g_top, g_right, g_top, ghost_th, dash, gap, ghost_col,
    );
    canvas.draw_dashed_line(
        g_right, g_top, g_right, g_bottom, ghost_th, dash, gap, ghost_col,
    );
    canvas.draw_dashed_line(
        g_right, g_bottom, g_left, g_bottom, ghost_th, dash, gap, ghost_col,
    );
    canvas.draw_dashed_line(
        g_left, g_bottom, g_left, g_top, ghost_th, dash, gap, ghost_col,
    );

    // Axis color coding: X = #EF4444, Y = #22C55E, Z = #3B82F6
    let axis_alpha = |ch: char| -> f32 {
        if active_axis.is_empty() || active_axis.contains(ch) {
            1.0
        } else {
            0.55
        }
    };
    let x_a = axis_alpha('X');
    let y_a = axis_alpha('Y');
    let z_a = axis_alpha('Z');
    let col_x = Rgba::new(239, 68, 68, (248.0 * x_a * op) as u8);
    let col_y = Rgba::new(34, 197, 94, (248.0 * y_a * op) as u8);
    let col_z = Rgba::new(59, 130, 246, (248.0 * z_a * op) as u8);

    // 2. Declarative `effects.v1.json` `joint-arc` / `axis-ghost` accent + 3-axis color-coded handles
    let fx_id = if mode_str == "rotate" {
        "joint-arc"
    } else {
        "axis-ghost"
    };
    let fx_frame = ((c.elapsed_secs * 5.0) as usize) % 3;
    let _ = render_fx_recipe(
        canvas,
        fx_id,
        gx,
        gy,
        (gizmo_r * 2.2).max(52.0 * scale),
        fx_frame,
        c.role.as_deref(),
        Some(c.rgb),
        0.0,
        false,
        op * 0.72,
    );

    match mode_str.as_str() {
        "rotate" => {
            // Outer Z gimbal circle (`#3B82F6`)
            let z_th = if z_a > 0.8 { 2.6 * scale } else { 1.8 * scale };
            canvas.stroke_circle(
                gx,
                gy,
                gizmo_r,
                z_th + 1.4 * scale,
                ink.with_alpha_scale(z_a),
            );
            canvas.stroke_circle(gx, gy, gizmo_r, z_th, col_z);
            // X vertical-tilted ellipse arc (`#EF4444`) & Y horizontal-tilted ellipse arc (`#22C55E`)
            let segs = 28usize;
            for (rx_m, ry_m, col, a_w) in [
                (0.42f32, 0.96f32, col_x, x_a),
                (0.96f32, 0.42f32, col_y, y_a),
            ] {
                let th = if a_w > 0.8 { 2.6 * scale } else { 1.8 * scale };
                let mut prev = (gx + gizmo_r * rx_m, gy);
                for s in 1..=segs {
                    let ang = (s as f32 / segs as f32) * std::f32::consts::TAU;
                    let nx = gx + ang.cos() * gizmo_r * rx_m;
                    let ny = gy + ang.sin() * gizmo_r * ry_m;
                    canvas.draw_line(
                        prev.0,
                        prev.1,
                        nx,
                        ny,
                        th + 1.3 * scale,
                        ink.with_alpha_scale(a_w * 0.85),
                    );
                    canvas.draw_line(prev.0, prev.1, nx, ny, th, col);
                    prev = (nx, ny);
                }
            }
            // Active rotation sweep indicator tick
            let active_ang = -0.6 + sweep * 0.85;
            let (arx, ary, acol) = if active_axis.contains('X') {
                (0.42, 0.96, col_x)
            } else if active_axis.contains('Z') {
                (1.0, 1.0, col_z)
            } else {
                (0.96, 0.42, col_y)
            };
            let tx = gx + active_ang.cos() * gizmo_r * arx;
            let ty = gy + active_ang.sin() * gizmo_r * ary;
            let tang_x = -active_ang.sin() * arx;
            let tang_y = active_ang.cos() * ary;
            let tlen = tang_x.hypot(tang_y).max(1e-4);
            draw_arrow_head(
                canvas,
                tx,
                ty,
                tang_x / tlen,
                tang_y / tlen,
                (7.5 * scale).max(6.0),
                acol,
                ink,
                scale,
            );
        }
        "scale" => {
            let axes = [
                (1.0f32, 0.0f32, col_x, x_a),
                (0.0, -1.0, col_y, y_a),
                (0.68, 0.50, col_z, z_a),
            ];
            let handle_sz = (7.2 * scale).max(5.6);
            for (ux, uy, col, a_w) in axes {
                let len = gizmo_r * (1.0 + if a_w > 0.8 { 0.12 * sweep } else { 0.0 });
                let ex = gx + ux * len;
                let ey = gy + uy * len;
                let th = if a_w > 0.8 { 2.7 * scale } else { 1.9 * scale };
                canvas.draw_line(gx, gy, ex, ey, th + 1.5 * scale, ink.with_alpha_scale(a_w));
                canvas.draw_line(gx, gy, ex, ey, th, col);
                canvas.fill_round_rect(
                    ex - handle_sz * 0.5,
                    ey - handle_sz * 0.5,
                    handle_sz,
                    handle_sz,
                    1.6 * scale,
                    col,
                );
                canvas.stroke_round_rect(
                    ex - handle_sz * 0.5,
                    ey - handle_sz * 0.5,
                    handle_sz,
                    handle_sz,
                    1.6 * scale,
                    (1.2 * scale).max(1.0),
                    ink.with_alpha_scale(a_w),
                );
            }
        }
        _ => {
            // Translate: 3 color-coded axis arrows (+X red, +Y green, +Z blue)
            let axes = [
                (1.0f32, 0.0f32, col_x, x_a),
                (0.0, -1.0, col_y, y_a),
                (0.68, 0.50, col_z, z_a),
            ];
            let head_sz = (8.2 * scale).max(6.4);
            for (ux, uy, col, a_w) in axes {
                let len = gizmo_r * (1.0 + if a_w > 0.8 { 0.10 * sweep } else { 0.0 });
                let ex = gx + ux * len;
                let ey = gy + uy * len;
                let th = if a_w > 0.8 { 2.7 * scale } else { 1.9 * scale };
                canvas.draw_line(gx, gy, ex, ey, th + 1.5 * scale, ink.with_alpha_scale(a_w));
                canvas.draw_line(gx, gy, ex, ey, th, col);
                draw_arrow_head(
                    canvas,
                    ex,
                    ey,
                    ux,
                    uy,
                    head_sz,
                    col,
                    ink.with_alpha_scale(a_w),
                    scale,
                );
            }
        }
    }

    // Crisp center pivot dot
    canvas.fill_circle(
        gx,
        gy,
        (3.8 * scale).max(3.0),
        Rgba::new(255, 255, 255, (248.0 * op) as u8),
    );
    canvas.stroke_circle(gx, gy, (3.8 * scale).max(3.0), (1.3 * scale).max(1.0), ink);

    // 3. Clean, understated fact chip showing `delta` (e.g. `旋转 Y +180°` or `粗糙度 0.22 → 0.06`)
    let verified = c.mood == SwarmGoopMood::Happy;
    let fact_lbl = c
        .signal
        .as_ref()
        .and_then(|s| s.badge.as_deref())
        .or(c.verb.as_deref())
        .unwrap_or(&c.name);
    let chip_text = if verified && !fact_lbl.ends_with('✓') {
        format!("{fact_lbl} ✓")
    } else {
        fact_lbl.to_owned()
    };
    draw_dcc_role_pill(
        canvas,
        gx,
        (ry - 14.0 * fscale).max(16.0),
        &chip_text,
        c.rgb,
        verified,
        op,
        fscale,
        measure_text,
        layouts,
    );
}

/// Spec `#dcc-ops` `MarqueeSelect`: dashed role-hue selection box or smooth freehand lasso
/// with translucent 8% fill and crisp corner ticks.
#[allow(clippy::too_many_arguments)]
fn draw_marquee_select_fx(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    rx: f32,
    ry: f32,
    rw: f32,
    rh: f32,
    scale: f32,
    fscale: f32,
    measure_text: &mut dyn FnMut(&str) -> i32,
    layouts: &mut Vec<CursorTextLayout>,
) {
    let op = c.opacity;
    if op <= 0.04 {
        return;
    }
    let (r, g, b) = c.rgb;
    let is_lasso = c
        .signal
        .as_ref()
        .and_then(|s| s.modifier.as_deref())
        .is_some_and(|m| m.eq_ignore_ascii_case("lasso"));
    let fill_col = Rgba::new(r, g, b, (255.0 * 0.08 * op).round() as u8);
    let stroke_col = Rgba::new(r, g, b, (238.0 * op) as u8);
    let ink = Rgba::new(19, 36, 59, (225.0 * op) as u8);
    let line_th = (1.75 * scale).max(1.4);

    if is_lasso {
        // Smooth closed 24-vertex organic lasso loop inscribed inside `(rx, ry, rw, rh)`
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let rad_x = rw * 0.46;
        let rad_y = rh * 0.46;
        let mut pts = Vec::with_capacity(24);
        for i in 0..24usize {
            let a = (i as f32 / 24.0) * std::f32::consts::TAU;
            let wobble = 1.0 + 0.075 * (a * 3.0 + 0.6).sin() + 0.045 * (a * 5.0 - 0.4).cos();
            pts.push((cx + a.cos() * rad_x * wobble, cy + a.sin() * rad_y * wobble));
        }
        canvas.fill_and_stroke_polygon(&pts, fill_col, Rgba::new(0, 0, 0, 0), 0.0);
        for i in (0..pts.len()).step_by(2) {
            let p0 = pts[i];
            let p1 = pts[(i + 1) % pts.len()];
            canvas.draw_line(p0.0, p0.1, p1.0, p1.1, line_th + 1.0 * scale, ink);
            canvas.draw_line(p0.0, p0.1, p1.0, p1.1, line_th, stroke_col);
        }
        if let Some(&(sx, sy)) = pts.first() {
            canvas.fill_circle(sx, sy, (3.2 * scale).max(2.4), stroke_col);
            canvas.stroke_circle(sx, sy, (3.2 * scale).max(2.4), (1.1 * scale).max(1.0), ink);
        }
    } else {
        // Dashed role-hue selection box with translucent 8% fill
        canvas.fill_round_rect(rx, ry, rw, rh, 3.0 * scale, fill_col);
        let dash = 6.0 * scale;
        let gap = 4.5 * scale;
        canvas.draw_dashed_line(rx, ry, rx + rw, ry, line_th, dash, gap, stroke_col);
        canvas.draw_dashed_line(
            rx + rw,
            ry,
            rx + rw,
            ry + rh,
            line_th,
            dash,
            gap,
            stroke_col,
        );
        canvas.draw_dashed_line(
            rx + rw,
            ry + rh,
            rx,
            ry + rh,
            line_th,
            dash,
            gap,
            stroke_col,
        );
        canvas.draw_dashed_line(rx, ry + rh, rx, ry, line_th, dash, gap, stroke_col);
    }

    // Crisp corner ticks anchoring the marquee bounds
    let tick = (11.0 * scale)
        .min(rw * 0.22)
        .min(rh * 0.22)
        .max(6.0 * scale);
    let tick_th = (2.2 * scale).max(1.7);
    let corners = [
        (rx, ry, 1.0f32, 1.0f32),
        (rx + rw, ry, -1.0, 1.0),
        (rx, ry + rh, 1.0, -1.0),
        (rx + rw, ry + rh, -1.0, -1.0),
    ];
    for (cx0, cy0, sx, sy) in corners {
        canvas.draw_line(cx0, cy0, cx0 + sx * tick, cy0, tick_th + 1.4 * scale, ink);
        canvas.draw_line(cx0, cy0, cx0, cy0 + sy * tick, tick_th + 1.4 * scale, ink);
        canvas.draw_line(cx0, cy0, cx0 + sx * tick, cy0, tick_th, stroke_col);
        canvas.draw_line(cx0, cy0, cx0, cy0 + sy * tick, tick_th, stroke_col);
    }

    if let Some(lbl) = c
        .signal
        .as_ref()
        .and_then(|s| s.badge.as_deref())
        .filter(|s| !s.is_empty())
    {
        draw_dcc_role_pill(
            canvas,
            rx + rw * 0.5,
            (ry - 14.0 * fscale).max(16.0),
            lbl,
            c.rgb,
            c.mood == SwarmGoopMood::Happy,
            op,
            fscale,
            measure_text,
            layouts,
        );
    }
}

/// Spec `#dcc-ops` `Relay`: compact, tactile **Comic Pack-Pop & Portal Warp** right beside the
/// Dango (`cx + 2.35 * r`, `cy - 0.35 * r`, clamped inside screen — ZERO long cross-screen wire!).
/// Renders 2 concentric glowing `tiny-skia` Portal Warp Rings + inner swirl + 4 twinkling corner
/// sparkles, with the miniature asset badge (`Cube` / `Crystal` / `MaterialOrb`) popping out from
/// the Dango's paws with 3 short motion-blur ghosts into the portal + clean dark-glass pill above!
#[allow(clippy::too_many_arguments)]
fn draw_relay_handoff_fx(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    scale: f32,
    fscale: f32,
    measure_text: &mut dyn FnMut(&str) -> i32,
    layouts: &mut Vec<CursorTextLayout>,
) {
    let op = c.opacity;
    if op <= 0.04 {
        return;
    }

    let modifier = c
        .signal
        .as_ref()
        .and_then(|s| s.modifier.as_deref())
        .unwrap_or("mesh");
    let asset_kind = RelayAssetKind::from_modifier(modifier);
    let pack = current_design_pack();

    let (pill_x, pill_y) = if pack.family.relay_portal.show_long_arc {
        let end_x = node.cx;
        let end_y = node.cy;
        let [start_x, start_y] = c.rubber_band_from.or(c.handoff_from).unwrap_or([
            (16.0 * scale).min(end_x * 0.25),
            (end_y - 24.0 * scale).max(24.0),
        ]);
        let (apex_x, apex_y) = render_relay_meteor_arc(
            canvas,
            [start_x, start_y],
            [end_x, end_y],
            c.rgb,
            asset_kind,
            c.elapsed_secs,
            scale,
            op,
        );
        (apex_x, (apex_y - 16.0 * fscale).max(16.0))
    } else {
        let (portal_x, portal_y, portal_r) = render_relay_portal_handoff(
            canvas,
            node.cx,
            node.cy,
            node.r,
            c.rgb,
            asset_kind,
            c.elapsed_secs,
            scale,
            op,
        );
        (portal_x, (portal_y - portal_r - 16.0 * fscale).max(16.0))
    };

    // Clean, understated dark-glass pill right above the portal (ZERO long wire across viewport!)
    let relay_lbl = c
        .signal
        .as_ref()
        .and_then(|s| s.badge.as_deref())
        .or(c.verb.as_deref())
        .and_then(sanitize_overlay_label)
        .unwrap_or_else(|| "Relay".to_owned());
    draw_dcc_role_pill(
        canvas,
        pill_x,
        pill_y,
        &relay_lbl,
        c.rgb,
        c.mood == SwarmGoopMood::Happy,
        op,
        fscale,
        measure_text,
        layouts,
    );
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

/// Whether a declarative FX layer's impression / mood filters match the live cursor.
fn fx_layer_matches(layer: &SwarmFxLayer, c: &ActiveSwarmCursor) -> bool {
    let mood_ok = layer.when_moods.is_empty() || {
        let mood = mood_key(c.mood);
        layer.when_moods.iter().any(|m| m == mood)
    };
    let impression_ok = layer.when_impressions.is_empty() || {
        let impression = c
            .signal
            .as_ref()
            .map(|s| s.impression.as_str())
            .unwrap_or("idle");
        let modifier = c.signal.as_ref().and_then(|s| s.modifier.as_deref());
        layer
            .when_impressions
            .iter()
            .any(|key| key == impression || modifier.is_some_and(|m| m.eq_ignore_ascii_case(key)))
    };
    mood_ok && impression_ok
}

fn mood_key(mood: SwarmGoopMood) -> &'static str {
    match mood {
        SwarmGoopMood::Idle => "idle",
        SwarmGoopMood::Look => "look",
        SwarmGoopMood::Work => "work",
        SwarmGoopMood::Happy => "happy",
        SwarmGoopMood::Shy => "shy",
        SwarmGoopMood::Blink => "blink",
        SwarmGoopMood::Warn => "warn",
    }
}

/// Render the skin's declarative `effects.fx_layers` — composable primitives
/// (`ring`, `star`, `orbiter`, `spark_burst`, `halo`, `scanline`, `badge_dot`,
/// `diamond`) animated by `motion` and gated by impression / mood filters.
fn draw_declarative_fx_layers(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    scale: f32,
) {
    if skin.effects.fx_layers.is_empty() || node.opacity <= 0.03 {
        return;
    }
    for layer in &skin.effects.fx_layers {
        if !fx_layer_matches(layer, c) {
            continue;
        }
        let el = &layer.element;
        let (r, g, b) = el
            .color
            .as_deref()
            .and_then(agent_buddy_protocol::skin::parse_hex_rgb)
            .unwrap_or(c.rgb);
        let alpha = (255.0 * el.opacity * node.opacity).clamp(0.0, 255.0) as u8;
        if alpha == 0 {
            continue;
        }
        let color = Rgba::new(r, g, b, alpha);
        let cx = node.cx + el.offset[0] * node.r;
        let cy = node.cy + el.offset[1] * node.r;
        let radius = (node.r * el.radius_ratio).max(2.0);
        let t = c.elapsed_secs * el.speed;
        let count = el.count.max(1);
        match el.shape {
            SwarmFxShape::Ring => {
                let pulse = match el.motion {
                    SwarmFxMotion::Pulse => 1.0 + 0.08 * (t * 3.0).sin(),
                    SwarmFxMotion::Flash => 1.0 + 0.25 * (t * 6.0).sin().abs(),
                    _ => 1.0,
                };
                canvas.stroke_circle(cx, cy, radius * pulse, (1.6 * scale).max(1.2), color);
            }
            SwarmFxShape::Halo => {
                let wobble = match el.motion {
                    SwarmFxMotion::Pulse | SwarmFxMotion::Flash => 0.10 * (t * 2.4).sin(),
                    _ => 0.0,
                };
                canvas.stroke_circle(
                    cx,
                    cy,
                    radius * (1.0 + wobble),
                    (3.2 * scale).max(2.0),
                    color.with_alpha_scale(0.45),
                );
            }
            SwarmFxShape::Star | SwarmFxShape::Diamond => {
                // Static instances share one position; drawing all of them stacks identical
                // strokes and wastes raster work. Draw once for static motion, keep the full
                // count for orbiting / rising elements.
                let static_count = if el.motion == SwarmFxMotion::Static {
                    1
                } else {
                    count
                };
                for i in 0..static_count {
                    let phase = if count == 1 {
                        0.0
                    } else {
                        (i as f32 / count as f32) * std::f32::consts::TAU
                    };
                    let (px, py) = match el.motion {
                        SwarmFxMotion::Orbit => (
                            cx + (t * 1.4 + phase).cos() * radius,
                            cy + (t * 1.4 + phase).sin() * radius,
                        ),
                        SwarmFxMotion::Rise => {
                            let rise = (t * 0.6 + phase).sin().abs();
                            (cx + phase.cos() * radius * 0.6, cy - rise * radius)
                        }
                        _ => (cx, cy),
                    };
                    let size = (radius * 0.30).max(3.0 * scale);
                    if el.shape == SwarmFxShape::Star {
                        canvas.draw_four_point_star(px, py, size, (1.3 * scale).max(1.0), color);
                    } else {
                        canvas.draw_line(
                            px,
                            py - size,
                            px + size,
                            py,
                            (1.4 * scale).max(1.0),
                            color,
                        );
                        canvas.draw_line(
                            px + size,
                            py,
                            px,
                            py + size,
                            (1.4 * scale).max(1.0),
                            color,
                        );
                        canvas.draw_line(
                            px,
                            py + size,
                            px - size,
                            py,
                            (1.4 * scale).max(1.0),
                            color,
                        );
                        canvas.draw_line(
                            px - size,
                            py,
                            px,
                            py - size,
                            (1.4 * scale).max(1.0),
                            color,
                        );
                    }
                }
            }
            SwarmFxShape::Orbiter => {
                for i in 0..count {
                    let phase = (i as f32 / count as f32) * std::f32::consts::TAU;
                    let ang = match el.motion {
                        SwarmFxMotion::Static => phase,
                        _ => t * 1.8 + phase,
                    };
                    canvas.fill_circle(
                        cx + ang.cos() * radius,
                        cy + ang.sin() * radius,
                        (node.r * 0.09).max(2.2 * scale),
                        color,
                    );
                }
            }
            SwarmFxShape::SparkBurst => {
                let burst = match el.motion {
                    SwarmFxMotion::Static => 0.6,
                    _ => (t * 1.2).fract(),
                };
                let fade = 1.0 - burst;
                if fade > 0.02 {
                    for i in 0..count {
                        let ang = (i as f32 / count as f32) * std::f32::consts::TAU;
                        let inner = radius * (0.55 + burst * 0.25);
                        let outer = radius * (0.75 + burst * 0.55);
                        canvas.draw_line(
                            cx + ang.cos() * inner,
                            cy + ang.sin() * inner,
                            cx + ang.cos() * outer,
                            cy + ang.sin() * outer,
                            (1.8 * scale).max(1.2),
                            color.with_alpha_scale(fade),
                        );
                    }
                }
            }
            SwarmFxShape::Scanline => {
                let sweep = match el.motion {
                    SwarmFxMotion::Sweep | SwarmFxMotion::Orbit => (t * 0.8).fract(),
                    _ => 0.5,
                };
                let y = cy - radius + sweep * radius * 2.0;
                canvas.draw_line(
                    cx - radius,
                    y,
                    cx + radius,
                    y,
                    (1.6 * scale).max(1.1),
                    color.with_alpha_scale(0.85),
                );
            }
            SwarmFxShape::BadgeDot => {
                let blink = match el.motion {
                    SwarmFxMotion::Pulse | SwarmFxMotion::Flash => 0.65 + 0.35 * (t * 4.0).sin(),
                    _ => 1.0,
                };
                canvas.fill_circle(
                    cx + radius * 0.72,
                    cy - radius * 0.72,
                    (node.r * 0.16).max(3.0 * scale),
                    color.with_alpha_scale(blink),
                );
            }
        }
    }
}

/// Anime-style dash curve: wind-up (back + squash), explosive launch with stretch,
/// overshoot and damped settle. Returns (x offset in radii, stretch).
fn anime_dash(t: f32) -> (f32, f32) {
    let t = t.clamp(0.0, 1.0);
    if t < 0.20 {
        let k = t / 0.20;
        (-0.30 * k, 1.0 - 0.18 * k)
    } else if t < 0.42 {
        let k = (t - 0.20) / 0.22;
        let e = 1.0 - (1.0 - k).powi(3);
        (-0.30 + 1.50 * e, 0.82 + 0.58 * e)
    } else {
        let k = (t - 0.42) / 0.58;
        let damp = (1.0 - k).powi(2);
        (
            1.20 * damp + (k * 9.0).sin() * 0.10 * damp,
            1.0 + 0.40 * damp,
        )
    }
}

/// -1 when the body faces left (its `look_at` target lies to the left), else +1.
fn facing_sign(c: &ActiveSwarmCursor, cx: f32) -> f32 {
    match c.look_at {
        Some([tx, _]) if tx < cx - 6.0 => -1.0,
        Some(_) => 1.0,
        None if c.look_dx < -0.22 => -1.0,
        None => 1.0,
    }
}

/// Work-semantic gesture props (speed lines, magnifier, sparks, ripples...).
/// Presentation-only and gated by `skin.pet.enabled`.
fn draw_gesture_fx(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    scale: f32,
) {
    let Some(g) = c.gesture.filter(|_| skin.pet.gestures) else {
        return;
    };
    if c.reduced_motion || !skin.pet.enabled || node.opacity <= 0.03 {
        return;
    }
    let t = (c.gesture_age / super::state::GESTURE_DURATION_SECS).clamp(0.0, 1.0);
    let fade = (1.0 - t).clamp(0.0, 1.0).sqrt();
    // Props are drawn larger than the body radius so they stay legible at desktop scale.
    let (cx, cy, r, op) = (
        node.cx,
        node.cy,
        (node.r * 1.32).min(42.0 * scale),
        node.opacity,
    );
    if g != BuddyGesture::Click
        && let Some(rect) = c.highlight_rect
        && rect_overlap_area([cx - 2.6 * r, cy - 2.1 * r, 5.2 * r, 4.2 * r], rect) > 0.0
    {
        return;
    }
    let a = |v: f32| (v * op * fade).clamp(0.0, 255.0) as u8;
    let th = (r * 0.07).max(1.2 * scale);
    let age = c.gesture_age;
    let white = |al: f32| Rgba::new(240, 246, 255, a(al));
    let accent = |al: f32| Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, a(al));
    let face = facing_sign(c, cx);

    match g {
        BuddyGesture::Run | BuddyGesture::Dash => {
            // Horizontal speed lines trailing behind.
            for i in 0..4 {
                let y = cy + (i as f32 - 1.5) * r * 0.34;
                let len = r * (0.7 + 0.5 * ((age * 7.0 + i as f32).sin().abs()));
                let x0 = cx - face * (r * 1.05 + (i % 2) as f32 * r * 0.25);
                canvas.draw_line(x0 - face * len, y, x0, y, th, white(190.0));
            }
        }
        BuddyGesture::Brake => {
            // Dust puffs kicked up at the feet.
            for i in 0..4 {
                let k = (t + i as f32 * 0.12).fract();
                let px = cx + face * (r * (0.6 + k * 1.2) - i as f32 * r * 0.1);
                let py = cy + r * (0.95 - k * 0.25);
                canvas.fill_circle(
                    px,
                    py,
                    r * (0.10 + k * 0.16),
                    Rgba::new(210, 205, 195, a(170.0 * (1.0 - k))),
                );
            }
        }
        BuddyGesture::Search => {
            // Magnifier lens sweeping over the target direction.
            let sweep = (age * 5.0).sin();
            let lx = cx + sweep * r * 0.45 + face * r * 0.75;
            let ly = cy - r * 1.15;
            canvas.stroke_circle(lx, ly, r * 0.30, th * 1.6, white(235.0));
            canvas.draw_line(
                lx + r * 0.21,
                ly + r * 0.21,
                lx + r * 0.45,
                ly + r * 0.45,
                th * 1.8,
                white(235.0),
            );
        }
        BuddyGesture::Code => {
            // Rising code glyph sparks: `<` `/` `>` strokes.
            for i in 0..3 {
                let k = (age * 1.4 + i as f32 * 0.33).fract();
                let gx = cx + (i as f32 - 1.0) * r * 0.55;
                let gy = cy - r * (0.9 + k * 0.9);
                let s = r * 0.12;
                let col = accent(230.0 * (1.0 - k));
                match i {
                    0 => {
                        canvas.draw_line(gx + s, gy - s, gx - s, gy, th, col);
                        canvas.draw_line(gx - s, gy, gx + s, gy + s, th, col);
                    }
                    1 => canvas.draw_line(gx + s * 0.6, gy - s, gx - s * 0.6, gy + s, th, col),
                    _ => {
                        canvas.draw_line(gx - s, gy - s, gx + s, gy, th, col);
                        canvas.draw_line(gx + s, gy, gx - s, gy + s, th, col);
                    }
                }
            }
        }
        BuddyGesture::Click if c.pointer_cue.is_none() && c.pulse.is_none() => {
            let point = c
                .look_at
                .unwrap_or([cx + face * (node.r + 14.0 * scale), cy]);
            canvas.draw_contact(
                point,
                c.highlight_rect,
                age,
                skin.effects.click_burst,
                accent(235.0),
                scale,
            );
        }
        BuddyGesture::Delete => {
            // Debris flying outward + a red cross flash.
            for i in 0..6 {
                let ang = i as f32 * std::f32::consts::TAU / 6.0 + 0.4;
                let d = r * (0.6 + t * 1.3);
                canvas.fill_circle(
                    cx + ang.cos() * d,
                    cy + ang.sin() * d,
                    r * 0.09 * (1.0 - t * 0.6),
                    Rgba::new(248, 113, 113, a(220.0)),
                );
            }
            let s = r * 0.22;
            let (xx, yy) = (cx, cy - r * 1.2);
            let red = Rgba::new(239, 68, 68, a(235.0));
            canvas.draw_line(xx - s, yy - s, xx + s, yy + s, th * 1.8, red);
            canvas.draw_line(xx + s, yy - s, xx - s, yy + s, th * 1.8, red);
        }
        BuddyGesture::Clean => {
            // Sparkle stars along the wipe path.
            for i in 0..5 {
                let k = (age * 1.8 + i as f32 * 0.2).fract();
                let sx = cx + (i as f32 - 2.0) * r * 0.5;
                let sy = cy - r * (0.2 + k * 0.9);
                let s = r * 0.11 * (1.0 - k * 0.5);
                let col = Rgba::new(190, 242, 255, a(230.0 * (1.0 - k)));
                canvas.draw_line(sx - s, sy, sx + s, sy, th, col);
                canvas.draw_line(sx, sy - s, sx, sy + s, th, col);
            }
        }
        BuddyGesture::Tweak => {
            // Slider track with a knob that moves as the body wobbles.
            let y = cy - r * 1.3;
            let half = r * 0.75;
            canvas.draw_line(cx - half, y, cx + half, y, th * 1.4, white(170.0));
            let kx = cx + (age * 3.2).sin() * half;
            canvas.fill_circle(kx, y, r * 0.13, accent(240.0));
        }
        BuddyGesture::Keyframe => {
            // Diamond keyframe marker popping above the head.
            let pop = (t * 4.0).min(1.0);
            let s = r * 0.24 * (0.4 + 0.6 * pop);
            let (dx, dy) = (cx, cy - r * 1.35);
            let col = Rgba::new(250, 204, 21, a(245.0));
            canvas.draw_line(dx, dy - s, dx + s, dy, s * 0.9, col);
            canvas.draw_line(dx + s, dy, dx, dy + s, s * 0.9, col);
            canvas.draw_line(dx, dy + s, dx - s, dy, s * 0.9, col);
            canvas.draw_line(dx - s, dy, dx, dy - s, s * 0.9, col);
        }
        BuddyGesture::Build => {
            let strike = (age * 8.0).sin().max(0.0);
            if strike > 0.6 {
                for i in 0..4 {
                    let ang = -0.4 - i as f32 * 0.5;
                    let d = r * (0.5 + (strike - 0.6) * 2.5);
                    canvas.fill_circle(
                        cx + face * (r * 0.9 + ang.cos() * d),
                        cy + r * 0.6 + ang.sin() * d,
                        r * 0.06,
                        Rgba::new(252, 211, 77, a(235.0)),
                    );
                }
            }
        }
        BuddyGesture::Read => {
            // Page with scanning text lines.
            let (px, py) = (cx + face * r * 1.15, cy - r * 0.2);
            canvas.fill_round_rect(
                px - r * 0.34,
                py - r * 0.42,
                r * 0.68,
                r * 0.84,
                r * 0.08,
                white(215.0),
            );
            let scan = ((age * 2.2).sin() * 0.5 + 0.5) * r * 0.6;
            for i in 0..4 {
                let ly = py - r * 0.30 + i as f32 * r * 0.18;
                canvas.draw_line(
                    px - r * 0.22,
                    ly,
                    px + r * 0.22,
                    ly,
                    th * 0.9,
                    Rgba::new(80, 100, 130, a(200.0)),
                );
            }
            canvas.draw_line(
                px - r * 0.30,
                py - r * 0.35 + scan,
                px + r * 0.30,
                py - r * 0.35 + scan,
                th,
                accent(240.0),
            );
        }
        BuddyGesture::Oops => {
            // Sweat drop sliding down the side of the head.
            let k = t;
            let (sx, sy) = (cx - face * r * 0.85, cy - r * 0.6 + k * r * 0.8);
            canvas.fill_circle(sx, sy, r * 0.11, Rgba::new(147, 197, 253, a(235.0)));
            canvas.draw_line(
                sx,
                sy - r * 0.26,
                sx,
                sy - r * 0.05,
                r * 0.10,
                Rgba::new(147, 197, 253, a(235.0)),
            );
        }
        BuddyGesture::Stretch => {
            // Little stretch ticks radiating outward.
            for i in 0..4 {
                let ang = -std::f32::consts::FRAC_PI_2 + (i as f32 - 1.5) * 0.45;
                let (x0, y0) = (cx + ang.cos() * r * 1.15, cy + ang.sin() * r * 1.15);
                let (x1, y1) = (cx + ang.cos() * r * 1.40, cy + ang.sin() * r * 1.40);
                canvas.draw_line(x0, y0, x1, y1, th, white(220.0));
            }
        }
        BuddyGesture::Yawn => {
            // Drifting `...` that turns into zzz territory.
            for i in 0..3 {
                canvas.fill_circle(
                    cx + r * (0.9 + i as f32 * 0.22),
                    cy - r * (0.7 + i as f32 * 0.22),
                    r * (0.05 + i as f32 * 0.03),
                    white(210.0),
                );
            }
        }
        _ => {}
    }
}

/// Render desktop-pet overlays: producer speech bubbles, sleeping `Z`s, and
/// the petting reaction. All presentation-only and gated by `skin.pet`.
#[allow(clippy::too_many_arguments)]
fn draw_pet_overlays(
    canvas: &mut Canvas<'_>,
    c: &ActiveSwarmCursor,
    node: &CompanionNode,
    skin: &SwarmSkinSpec,
    scale: f32,
    fscale: f32,
    measure_text: &mut dyn FnMut(&str) -> i32,
    layouts: &mut Vec<CursorTextLayout>,
) {
    if !skin.pet.enabled || node.opacity <= 0.03 {
        return;
    }
    let op = node.opacity;
    let r = node.r;

    // Sleeping: drifting `Z` glyphs above the dozing body.
    if node.asleep {
        for i in 0..3 {
            let phase = (c.elapsed_secs * 0.55 + i as f32 * 0.33).fract();
            let zx = node.cx + r * (0.55 + phase * 0.55) + (phase * 6.0).sin() * r * 0.08;
            let zy = node.cy - r * (0.70 + phase * 0.95);
            let size = r * (0.16 + phase * 0.14);
            let alpha = ((1.0 - phase) * 215.0 * op) as u8;
            let col = Rgba::new(226, 236, 255, alpha);
            let th = (size * 0.24).max(1.2 * scale);
            canvas.draw_line(zx - size, zy - size, zx + size, zy - size, th, col);
            canvas.draw_line(zx + size, zy - size, zx - size, zy + size, th, col);
            canvas.draw_line(zx - size, zy + size, zx + size, zy + size, th, col);
        }
    }

    // Petted: floating hearts while the human rubs the body.
    if node.petted {
        for i in 0..3 {
            let phase = (c.petted_age * 1.6 + i as f32 * 0.37).fract();
            let hx = node.cx + r * ((i as f32) - 1.0) * 0.55 + (phase * 5.0).sin() * r * 0.10;
            let hy = node.cy - r * (0.85 + phase * 0.90);
            let size = r * (0.15 + phase * 0.10);
            let alpha = ((1.0 - phase) * 235.0 * op) as u8;
            let col = Rgba::new(251, 113, 133, alpha);
            canvas.fill_circle(hx - size * 0.5, hy, size * 0.55, col);
            canvas.fill_circle(hx + size * 0.5, hy, size * 0.55, col);
            canvas.draw_line(
                hx - size * 0.98,
                hy + size * 0.25,
                hx,
                hy + size * 1.25,
                size * 0.75,
                col,
            );
            canvas.draw_line(
                hx + size * 0.98,
                hy + size * 0.25,
                hx,
                hy + size * 1.25,
                size * 0.75,
                col,
            );
        }
    }

    // Speech bubble from `Express { text }`.
    if skin.pet.speech_bubble
        && let Some(text) = c.bubble.as_deref()
        && !text.is_empty()
    {
        let fade = if c.bubble_age <= BUBBLE_HOLD_SECS {
            1.0
        } else {
            (1.0 - (c.bubble_age - BUBBLE_HOLD_SECS) / BUBBLE_FADE_SECS).clamp(0.0, 1.0)
        };
        if fade > 0.02 {
            let tw = measure_text(text);
            let pad_x = (12.0 * fscale).round() as i32;
            let ph = (26.0 * fscale).round() as i32;
            let max_pw = ((canvas.width as f32) * 0.70).max(120.0 * fscale).round() as i32;
            let pw = (tw + pad_x * 2).clamp((56.0 * fscale) as i32, max_pw);
            let px = (node.cx.round() as i32 - pw / 2).clamp(6, (canvas.width - pw - 6).max(6));
            let bubble_bottom = (node.cy - r * 1.35 - 6.0 * scale).round() as i32;
            let py = (bubble_bottom - ph).clamp(6, (canvas.height - ph - 6).max(6));
            let bop = op * fade;
            // Tail pointing down at the companion.
            let tail_x = node
                .cx
                .clamp(px as f32 + 12.0 * fscale, (px + pw) as f32 - 12.0 * fscale);
            canvas.draw_line(
                tail_x - 5.0 * fscale,
                py as f32 + ph as f32 - 1.0,
                node.cx.clamp(px as f32, (px + pw) as f32),
                node.cy - r * 1.05,
                (7.0 * fscale).max(4.0),
                Rgba::new(248, 250, 255, (236.0 * bop) as u8),
            );
            canvas.fill_round_rect(
                px as f32,
                py as f32,
                pw as f32,
                ph as f32,
                (ph as f32) * 0.42,
                Rgba::new(248, 250, 255, (240.0 * bop) as u8),
            );
            canvas.stroke_round_rect(
                px as f32,
                py as f32,
                pw as f32,
                ph as f32,
                (ph as f32) * 0.42,
                (1.3 * fscale).max(1.1),
                Rgba::new(c.rgb.0, c.rgb.1, c.rgb.2, (235.0 * bop) as u8),
            );
            layouts.push(CursorTextLayout {
                title_text: text.to_owned(),
                title_rect: [
                    px + pad_x,
                    py + (3.0 * fscale) as i32,
                    px + pw - pad_x,
                    py + ph - (3.0 * fscale) as i32,
                ],
                title_color: Some((19, 36, 59)),
                detail_text: None,
                detail_rect: None,
                opacity: bop,
                detail_opacity: 0.0,
                compact_font: true,
            });
        }
    }
}

#[cfg(test)]
#[path = "studio_demo.rs"]
mod studio_demo;

#[cfg(test)]
#[path = "scan_tests.rs"]
mod scan_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_status_pill_keeps_activity_before_a_long_task_name() {
        use super::super::state::SwarmSceneState;
        let now = std::time::Instant::now();
        let mut scene = SwarmSceneState::default();
        let event = serde_json::from_value(serde_json::json!({
            "agent_id":"actor", "name":"A very long native application workflow",
            "x":160.0, "y":90.0, "space":"window_px", "tool":"pointer",
            "mood":"look", "verb":"Waiting for application"
        }))
        .unwrap();
        scene.apply_event(event, [0, 0, 520, 300], now);
        scene.step(0.25, now);
        let mut pixels = vec![0; 520 * 300 * 4];
        let mut canvas = Canvas::new(520, 300, &mut pixels);
        let cursors: Vec<_> = scene.cursors.values().collect();
        let labels = draw_goop_scene(
            &mut canvas,
            &cursors,
            &scene.skin,
            &scene.sprite_cache,
            1.0,
            1.0,
            &mut |label| (label.chars().count() * 8) as i32,
        );
        assert!(
            labels
                .iter()
                .any(|label| label.title_text.starts_with("Waiting"))
        );
    }
    use crate::renderer::swarm_cursors::state::SwarmSceneState;
    use agent_buddy_protocol::skin::{
        SwarmCursorEffect, SwarmCursorEvent, SwarmCursorSpace, SwarmOverlaySettings,
        SwarmSkinSprites,
    };
    use base64::Engine as _;
    use std::time::Instant;

    #[test]
    fn studio_switch_recasts_existing_cursors_without_resetting_springs() {
        let mut scene = SwarmSceneState::default();
        let event = serde_json::from_str(
            r#"{"agent_id":"studio","role":"lead","x":120,"y":100,"space":"window_px","mood":"work"}"#,
        ).unwrap();
        scene.apply_event(event, [0, 0, 240, 200], Instant::now());
        let render = |scene: &SwarmSceneState| {
            let mut pixels = vec![0; 240 * 200 * 4];
            let mut canvas = Canvas::new(240, 200, &mut pixels);
            draw_goop_scene(
                &mut canvas,
                &[&scene.cursors["studio"]],
                &scene.skin,
                &scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 40,
            );
            pixels
        };
        let select = |scene: &mut SwarmSceneState, key: &str| {
            scene.apply_settings(SwarmOverlaySettings {
                skin: Some(super::super::config::load_skin_spec_with_paths(key, &[], &[]).unwrap()),
                ..Default::default()
            });
        };
        let cursor = scene.cursors.get_mut("studio").unwrap();
        cursor.vx = 2.5;
        let before = (cursor.x, cursor.y, cursor.vx, cursor.target_x);
        select(&mut scene, "voxy:classic");
        let l = render(&scene);
        select(&mut scene, "voxy:fold");
        let x = render(&scene);
        select(&mut scene, "voxy:chick");
        let c = render(&scene);
        assert!(l != x && x != c && c != l);
        let cursor = scene.cursors.get_mut("studio").unwrap();
        assert_eq!((cursor.x, cursor.y, cursor.vx, cursor.target_x), before);
        cursor.role = Some("rig".into());
        let rig = render(&scene);
        assert!(rig != c);
        select(&mut scene, "voxy:classic");
        assert!(
            rig == render(&scene),
            "the rig specialist keeps its own art"
        );
        select(&mut scene, "voxy");
        assert!(scene.sprite_cache.studio.is_none());
    }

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
        use agent_buddy_protocol::skin::{SwarmAtlasFormat, SwarmSignalSlot};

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

    #[test]
    fn scan_effect_clamps_extreme_highlight_rect_to_canvas() {
        // A finite but enormous highlight rect must not overflow draw_line's
        // integer bounds arithmetic (it used to panic in debug builds).
        let now = Instant::now();
        let bounds = [0, 0, 500, 400];
        let mut pixels = vec![0u8; 500 * 400 * 4];
        let mut scene = SwarmSceneState::default();
        let scan_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"scan","x":200,"y":120,"space":"window_px","tool":"inspect","effect":"scan","highlight_rect":[100,100,1e20,100]}"##,
        )
        .unwrap();
        scene.apply_event(scan_ev.normalized().unwrap(), bounds, now);
        scene.step(0.016, now);
        let cursors: Vec<_> = scene.cursors.values().collect();
        assert_eq!(cursors[0].activity, SwarmCursorEffect::Scan);
        let mut canvas = Canvas::new(500, 400, &mut pixels);
        let _ = draw_goop_scene(
            &mut canvas,
            &cursors,
            &scene.skin,
            &scene.sprite_cache,
            1.0,
            1.0,
            &mut |_| 64,
        );
    }

    #[test]
    fn selection_reticle_keeps_zero_interior_paint_and_semantic_ops_render_cleanly() {
        use agent_buddy_protocol::skin::{SwarmCursorTool, SwarmSignalSlot};

        let now = Instant::now();
        let bounds = [0, 0, 500, 400];

        // 1. SelectionReticle: 0 interior paint at target center during 0..180ms lock-in!
        let mut pixels = vec![0u8; 500 * 400 * 4];
        let mut scene = SwarmSceneState::default();
        let click_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"sel","x":360,"y":190,"space":"window_px","tool":"click","mood":"work","color":"#16B9E6","highlight_rect":[120,120,160,140],"signal":{"impression":"click","badge":"HeroMesh"}}"##,
        )
        .unwrap();
        scene.apply_event(click_ev.normalized().unwrap(), bounds, now);
        scene.step(0.06, now); // mid-way through 180ms lock-in
        {
            let cursors: Vec<_> = scene.cursors.values().collect();
            let mut canvas = Canvas::new(500, 400, &mut pixels);
            let _ = draw_goop_scene(
                &mut canvas,
                &cursors,
                &scene.skin,
                &scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 64,
            );
        }
        // Center of the selected 3D object `(200, 190)` must have strictly 0 alpha (zero interior paint)
        let center_alpha = pixels[(190 * 500 + 200) * 4 + 3];
        assert_eq!(
            center_alpha, 0,
            "SelectionReticle must not paint over the 3D asset interior"
        );

        // 2. Typing UX with Ctrl+S save chord emits emerald halo pixels around `.afield`
        pixels.fill(0);
        let mut type_scene = SwarmSceneState::default();
        let type_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"code","x":300,"y":120,"space":"window_px","tool":"type","mood":"work","color":"#6366F1","highlight_rect":[100,190,260,34],"keys":["Ctrl","S"],"signal":{"impression":"type","badge":"Ctrl+S"}}"##,
        )
        .unwrap();
        type_scene.apply_event(type_ev.normalized().unwrap(), bounds, now);
        type_scene.step(0.15, now);
        {
            let cursors: Vec<_> = type_scene.cursors.values().collect();
            assert!(is_save_chord(cursors[0]));
            let mut canvas = Canvas::new(500, 400, &mut pixels);
            let _ = draw_goop_scene(
                &mut canvas,
                &cursors,
                &type_scene.skin,
                &type_scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 64,
            );
        }
        let emerald_pixels = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 30 && p[1] > p[2].saturating_add(40))
            .count();
        assert!(
            emerald_pixels > 80,
            "expected emerald #10B981 pulse halo pixels on Ctrl+S save chord, got {emerald_pixels}"
        );
        // Verify ZERO rigid full-row `.afield` rectangle box is drawn at the left edge of [100, 190, 260, 34]!
        let left_edge_alpha = pixels[(207 * 500 + 100) * 4 + 3];
        assert_eq!(
            left_edge_alpha, 0,
            "typing UX must NOT draw a rigid full-row box at the left edge of the text field"
        );

        // 3. GizmoTransform (Translate/Rotate/Scale), MarqueeSelect (Box/Lasso), and Relay (mesh/material)
        let semantic_cases = [
            (SwarmCursorTool::Gizmo, "translate:X", "移动 X +1.5m", None),
            (SwarmCursorTool::Gizmo, "rotate:Y", "旋转 Y +180°", None),
            (SwarmCursorTool::Gizmo, "scale:XYZ", "缩放 1.25x", None),
            (SwarmCursorTool::Marquee, "box", "Box Select", None),
            (SwarmCursorTool::Marquee, "lasso", "Lasso Select", None),
            (
                SwarmCursorTool::Relay,
                "mesh",
                "Blender → Maya · mesh",
                Some([30.0, 140.0]),
            ),
            (
                SwarmCursorTool::Relay,
                "material",
                "Blender → Maya · material",
                Some([30.0, 140.0]),
            ),
        ];
        for (tool, modifier, badge, rb) in semantic_cases {
            pixels.fill(0);
            let mut s = SwarmSceneState::default();
            let ev = SwarmCursorEvent {
                agent_id: format!("op-{modifier}"),
                name: Some("Modeler".into()),
                avatar: None,
                color: Some("#16B9E6".into()),
                window_handle: None,
                space: SwarmCursorSpace::WindowPx,
                x: 340.0,
                y: 200.0,
                highlight_rect: (tool != SwarmCursorTool::Relay)
                    .then_some([120.0, 120.0, 160.0, 140.0]),
                zone_rect: None,
                rubber_band_from: rb,
                handoff_from: rb,
                role: Some("model".into()),
                tool,
                verb: Some(badge.into()),
                detail: None,
                progress: None,
                progress_target: None,
                progress_duration_ms: None,
                path: Vec::new(),
                path_duration_ms: None,
                effect: SwarmCursorEffect::Trail,
                mood: Some(SwarmGoopMood::Work),
                crown: Some(SwarmGoopCrown::Clay),
                latch_anchor: None,
                look_at: Some([200.0, 190.0]),
                look_at_space: None,
                radius: Some(22.0),
                parent_id: None,
                signal: Some(SwarmSignalSlot {
                    impression: SwarmCursorImpression::Grab,
                    modifier: Some(modifier.into()),
                    badge: Some(badge.into()),
                    ..Default::default()
                }),
                keys: Vec::new(),
                gesture: None,
                gesture_age_secs: None,
                bubble: None,
                bubble_age_secs: None,
                ttl_ms: None,
                remove: false,
            };
            s.apply_event(ev.normalized().unwrap(), bounds, now);
            s.step(0.25, now);
            let cursors: Vec<_> = s.cursors.values().collect();
            let mut canvas = Canvas::new(500, 400, &mut pixels);
            let layouts = draw_goop_scene(
                &mut canvas,
                &cursors,
                &s.skin,
                &s.sprite_cache,
                1.0,
                1.0,
                &mut |_| 84,
            );
            assert!(
                !layouts.is_empty(),
                "expected at least one fact/role chip layout for {modifier}"
            );
            let drawn = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 15)
                .count();
            assert!(
                drawn > 600,
                "expected rich comic FX pixels for {modifier}, got {drawn}"
            );
        }
    }

    #[test]
    fn typing_single_keycap_uses_tail_arc_without_full_row_box_and_silences_rpc_verbs() {
        let now = Instant::now();
        let bounds = [0, 0, 500, 400];
        let mut pixels = vec![0u8; 500 * 400 * 4];

        // 1. Single keycap typing ("Plan") renders tail caret + elastic output arc with ZERO left-edge box
        let mut type_scene = SwarmSceneState::default();
        let type_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"writer","name":"Code","role":"code","x":395,"y":200,"space":"window_px","tool":"type","mood":"work","color":"#EC4899","highlight_rect":[80,190,260,32],"keys":["Plan"],"signal":{"impression":"type","badge":"Plan"}}"##,
        )
        .unwrap();
        type_scene.apply_event(type_ev.normalized().unwrap(), bounds, now);
        type_scene.step(0.12, now);
        let layouts = {
            let cursors: Vec<_> = type_scene.cursors.values().collect();
            let mut canvas = Canvas::new(500, 400, &mut pixels);
            draw_goop_scene(
                &mut canvas,
                &cursors,
                &type_scene.skin,
                &type_scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 42,
            )
        };
        assert!(
            layouts.iter().any(|l| l.title_text == "Plan"),
            "expected floating 'Plan' keycap layout"
        );
        // Far left of rect [80, 190, 260, 32] must have strictly 0 alpha (no rigid full-row box!)
        assert_eq!(pixels[(206 * 500 + 80) * 4 + 3], 0);
        // Active typing tail at x≈336, y≈206 must have non-zero caret pixels!
        let mut tail_drawn = 0usize;
        for x in 330..=342 {
            for y in 194..=218 {
                if pixels[(y * 500 + x) * 4 + 3] > 25 {
                    tail_drawn += 1;
                }
            }
        }
        assert!(
            tail_drawn > 25,
            "expected crisp breathing caret pixels at active typing tail, got {tail_drawn}"
        );

        // 2. Direct raw SwarmCursorEvent with noisy RPC verb (`call_batch`) is silenced in HUD pill
        pixels.fill(0);
        let mut rpc_scene = SwarmSceneState::default();
        let rpc_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"lead","name":"Voxy","role":"lead","x":250,"y":200,"space":"window_px","mood":"work","verb":"call_batch","detail":"gate_status"}"##,
        )
        .unwrap();
        rpc_scene.apply_event(rpc_ev.normalized().unwrap(), bounds, now);
        let rpc_layouts = {
            let cursors: Vec<_> = rpc_scene.cursors.values().collect();
            let mut canvas = Canvas::new(500, 400, &mut pixels);
            draw_goop_scene(
                &mut canvas,
                &cursors,
                &rpc_scene.skin,
                &rpc_scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 48,
            )
        };
        for l in &rpc_layouts {
            assert!(
                !l.title_text.contains("call_batch") && !l.title_text.contains("gate_status"),
                "internal RPC verb must never render in overlay pill, got {:?}",
                l.title_text
            );
        }
    }

    #[test]
    fn long_running_progress_skips_target_box_and_renders_radial_ring_plus_workstation_card() {
        let now = Instant::now();
        let bounds = [0, 0, 720, 460];
        let mut pixels = vec![0u8; 720 * 460 * 4];

        // Long-running export/import task (progress = 0.68) with a large highlight_rect on the left
        // and the Dango perched cleanly on the right at (420, 220).
        let mut scene = SwarmSceneState::default();
        let ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"exporter","name":"Lookdev","role":"lookdev","x":420,"y":220,"space":"window_px","tool":"click","mood":"work","color":"#F97316","progress":0.68,"highlight_rect":[40,60,220,240],"verb":"导入 60 帧刚体破碎缓存","signal":{"impression":"render","badge":"导入 60 帧刚体破碎缓存"}}"##,
        )
        .unwrap();
        scene.apply_event(ev.normalized().unwrap(), bounds, now);
        scene.step(0.10, now);

        let layouts = {
            let cursors: Vec<_> = scene.cursors.values().collect();
            assert!(is_long_running_progress_task(cursors[0]));
            let mut canvas = Canvas::new(720, 460, &mut pixels);
            draw_goop_scene(
                &mut canvas,
                &cursors,
                &scene.skin,
                &scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 132,
            )
        };

        // 1. Target selection box [40, 60, 220, 240] must be COMPLETELY SKIPPED (0 pixels on all corners & interior!)
        for (px, py) in [
            (40usize, 60usize),
            (260, 60),
            (40, 300),
            (260, 300),
            (150, 180),
        ] {
            let a = pixels[(py * 720 + px) * 4 + 3];
            assert_eq!(
                a, 0,
                "long-running progress task must skip target selection box at ({px}, {py}), got alpha={a}"
            );
        }

        // 2. Radial progress ring around the Dango at (420, 220) with radius ~24 * 1.62 ≈ 39px must have painted pixels!
        let mut ring_pixels = 0usize;
        for deg in 0..240 {
            let ang = -std::f32::consts::FRAC_PI_2 + (deg as f32).to_radians();
            for r_off in 34..=46 {
                let x = (420.0 + ang.cos() * (r_off as f32)).round() as usize;
                let y = (220.0 + ang.sin() * (r_off as f32)).round() as usize;
                if x < 720 && y < 460 && pixels[(y * 720 + x) * 4 + 3] > 25 {
                    ring_pixels += 1;
                }
            }
        }
        assert!(
            ring_pixels > 200,
            "expected Dango radial progress ring pixels around (420, 220), got {ring_pixels}"
        );

        // 3. Top-Center Dynamic Island (`灵动岛`) carries humanized label & percentage ("68%"),
        //    while the old blunt 2-line rectangular inline Work-Station Card beside Dango is hidden!
        let summary: Vec<_> = layouts
            .iter()
            .map(|l| (l.title_text.as_str(), l.detail_text.as_deref()))
            .collect();
        assert!(
            layouts
                .iter()
                .any(|l| l.title_text == "导入 60 帧刚体破碎缓存"
                    && l.detail_text.as_deref() == Some("68%")
                    && l.title_rect[1] < 48),
            "expected top-center Dynamic Island layout with task label & '68%', got {summary:?}"
        );
        // Verify top-center Dynamic Island capsule pixels exist at y in 14..56, x in 205..515
        let mut island_px = 0usize;
        for y in 14..=56 {
            for x in 205..=515 {
                if pixels[(y * 720 + x) * 4 + 3] > 180 {
                    island_px += 1;
                }
            }
        }
        assert!(
            island_px > 6000,
            "expected matte-obsidian top-center Dynamic Island capsule pixels, got {island_px}"
        );
        // Verify old blunt inline rectangular Work-Station Card box to the right of Dango (`x in 500..660, y in 200..242`) is hidden!
        let mut inline_card_px = 0usize;
        for y in 200..=242 {
            for x in 500..=660 {
                if pixels[(y * 720 + x) * 4 + 3] > 20 {
                    inline_card_px += 1;
                }
            }
        }
        assert_eq!(
            inline_card_px, 0,
            "old inline rectangular Work-Station Card must be hidden when showInlineWorkstationCard=false (found {inline_card_px} px)"
        );
    }

    #[test]
    fn dual_paw_node_wire_and_dynamic_island_milestones_render_cleanly_in_goop_scene() {
        let now = Instant::now();
        let bounds = [0, 0, 760, 440];
        let mut pixels = vec![0u8; 760 * 440 * 4];

        // 1. Dual-Paw Catenary NodeWire (`Houdini / Nuke / ComfyUI / UE Blueprint`) snapping at t >= 0.88
        let mut wire_scene = SwarmSceneState::default();
        let wire_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"graph","name":"Param","role":"param","x":540,"y":220,"space":"window_px","tool":"node_wire","mood":"work","color":"#F59E0B","progress":0.94,"rubber_band_from":[180,220],"verb":"连接刚体解算节点"}"##,
        )
        .unwrap();
        wire_scene.apply_event(wire_ev.normalized().unwrap(), bounds, now);
        {
            let c = wire_scene.cursors.get_mut("graph").expect("graph cursor");
            c.x = 540.0;
            c.y = 220.0;
            c.target_x = 540.0;
            c.target_y = 220.0;
            c.display_progress = 0.94;
            c.anim_phase = 0.85;
        }
        let wire_layouts = {
            let cursors: Vec<_> = wire_scene.cursors.values().collect();
            let mut canvas = Canvas::new(760, 440, &mut pixels);
            draw_goop_scene(
                &mut canvas,
                &cursors,
                &wire_scene.skin,
                &wire_scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 120,
            )
        };
        // Under the restrained Dynamic Island policy, NodeWire uses its own dedicated
        // Dual-Paw Catenary Wire cue and must NOT duplicate a top-center Dynamic Island.
        assert!(
            !wire_layouts
                .iter()
                .any(|l| l.detail_text.as_deref() == Some("94%")),
            "NodeWire should not duplicate a Dynamic Island progress pill"
        );
        // Catenary wire midpoint `(x=360)` MUST droop below the straight chord `y=220` (`y in 232..276`)!
        let mut sag_px = 0usize;
        for y in 232..=276 {
            for x in 340..=380 {
                if pixels[(y * 760 + x) * 4 + 3] > 35 {
                    sag_px += 1;
                }
            }
        }
        assert!(
            sag_px > 40,
            "expected catenary downward-sagging Bezier wire pixels around x=360, y=232..276, got {sag_px}"
        );
        // Source output socket + pinching Paw #1 around `(180, 220)` must be vividly painted!
        let mut src_px = 0usize;
        for y in 202..=238 {
            for x in 158..=196 {
                if pixels[(y * 760 + x) * 4 + 3] > 80 {
                    src_px += 1;
                }
            }
        }
        assert!(
            src_px > 260,
            "expected glowing source socket + pinching Paw #1 pixels around (180, 220), got {src_px}"
        );

        // 2. Long-running background progress in a maximized app renders the Dynamic Island with `%` gauge
        pixels.fill(0);
        let mut prog_scene = SwarmSceneState::default();
        let prog_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"exp","name":"Param","role":"param","x":380,"y":280,"space":"window_px","tool":"pointer","mood":"work","color":"#F59E0B","progress":0.62,"verb":"导出 60 帧破碎缓存"}"##,
        )
        .unwrap();
        prog_scene.apply_event(prog_ev.normalized().unwrap(), bounds, now);
        {
            let c = prog_scene.cursors.get_mut("exp").expect("exp cursor");
            c.display_progress = 0.62;
        }
        let prog_layouts = {
            let cursors: Vec<_> = prog_scene.cursors.values().collect();
            let mut canvas = Canvas::new(760, 440, &mut pixels);
            draw_goop_scene_with_context(
                &mut canvas,
                &cursors,
                &prog_scene.skin,
                &prog_scene.sprite_cache,
                1.0,
                1.0,
                GoopSceneContext::maximized_window(),
                &mut |_| 132,
            )
        };
        assert!(
            prog_layouts
                .iter()
                .any(|l| l.title_text == "导出 60 帧破碎缓存"
                    && l.detail_text.as_deref() == Some("62%")),
            "expected Dynamic Island progress layout for long-running export"
        );

        // 3. Global Desktop Stage completed milestone (`四软件管线全部完成`) with emerald check & no progress bar
        pixels.fill(0);
        let mut done_scene = SwarmSceneState::default();
        let done_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"lead","name":"Voxy","role":"lead","x":380,"y":280,"space":"window_px","mood":"happy","color":"#16B9E6","verb":"四软件管线全部完成"}"##,
        )
        .unwrap();
        done_scene.apply_event(done_ev.normalized().unwrap(), bounds, now);
        let done_layouts = {
            let cursors: Vec<_> = done_scene.cursors.values().collect();
            let mut canvas = Canvas::new(760, 440, &mut pixels);
            draw_goop_scene_with_context(
                &mut canvas,
                &cursors,
                &done_scene.skin,
                &done_scene.sprite_cache,
                1.0,
                1.0,
                GoopSceneContext {
                    is_desktop_stage: true,
                    is_maximized: false,
                    ..Default::default()
                },
                &mut |_| 132,
            )
        };
        assert!(
            done_layouts
                .iter()
                .any(|l| l.title_text == "四软件管线全部完成" && l.detail_text.is_none()),
            "expected completed Dynamic Island milestone layout without progress %, got {:?}",
            done_layouts
                .iter()
                .map(|l| (&l.title_text, &l.detail_text))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn studio_viewfinder_has_no_closed_perimeter_and_operator_desk_renders_keyboard_and_mouse() {
        let now = Instant::now();
        let bounds = [0, 0, 520, 420];
        let mut pixels = vec![0u8; 520 * 420 * 4];

        // 1. Studio Viewfinder + Operator Desk Mouse Mode on 3D object click
        let mut scene = SwarmSceneState::default();
        let ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"modeler","name":"Model","role":"model","x":380,"y":200,"space":"window_px","tool":"click","mood":"work","color":"#3B82F6","highlight_rect":[60,110,180,160],"signal":{"impression":"click","badge":"HeroMesh"}}"##,
        )
        .unwrap();
        scene.apply_event(ev.normalized().unwrap(), bounds, now);
        scene.step(0.25, now); // lock-in complete
        {
            let cursors: Vec<_> = scene.cursors.values().collect();
            let mut canvas = Canvas::new(520, 420, &mut pixels);
            let _ = draw_goop_scene(
                &mut canvas,
                &cursors,
                &scene.skin,
                &scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 64,
            );
        }
        // Strictly 0 interior paint AND 0 bottom-mid perimeter line (x=150, y=274)
        assert_eq!(pixels[(190 * 520 + 150) * 4 + 3], 0);
        assert_eq!(
            pixels[(274 * 520 + 150) * 4 + 3],
            0,
            "Studio Viewfinder must not draw a closed bottom perimeter line"
        );
        // Operator Desk Mouse rendered on viewer-left side of Dango (~x=330..355, y=200..235)
        let mut mouse_px = 0usize;
        for y in 195..=235 {
            for x in 325..=358 {
                if pixels[(y * 520 + x) * 4 + 3] > 40 {
                    mouse_px += 1;
                }
            }
        }
        assert!(
            mouse_px > 120,
            "expected Operator Desk mini-mouse pixels on viewer-left of Dango, got {mouse_px}"
        );

        // 2. Operator Desk Keyboard Mode during typing
        pixels.fill(0);
        let mut kb_scene = SwarmSceneState::default();
        let kb_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"coder","name":"Code","role":"code","x":360,"y":180,"space":"window_px","tool":"type","mood":"work","color":"#EC4899","keys":["Ctrl","S"]}"##,
        )
        .unwrap();
        kb_scene.apply_event(kb_ev.normalized().unwrap(), bounds, now);
        kb_scene.step(0.15, now);
        {
            let cursors: Vec<_> = kb_scene.cursors.values().collect();
            let mut canvas = Canvas::new(520, 420, &mut pixels);
            let _ = draw_goop_scene(
                &mut canvas,
                &cursors,
                &kb_scene.skin,
                &kb_scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 48,
            );
        }
        // Cream enlarged mini comic keyboard directly beneath Dango (~y=192..226, x=322..398)
        let mut kb_px = 0usize;
        for y in 192..=226 {
            for x in 322..=398 {
                if pixels[(y * 520 + x) * 4 + 3] > 40 {
                    kb_px += 1;
                }
            }
        }
        assert!(
            kb_px > 600,
            "expected enlarged Operator Desk mini comic keyboard pixels beneath Dango, got {kb_px}"
        );
    }

    #[test]
    fn sub_agent_dash_renders_motion_blur_without_tether_and_relay_uses_compact_portal_pop() {
        let now = Instant::now();
        let bounds = [0, 0, 760, 420];
        let mut pixels = vec![0u8; 760 * 420 * 4];

        // 1. Master Lead at (100, 120) + dispatched sub-agent flying rapidly rightward at (560, 260)
        //    with `parent_id = Some("lead")` and high velocity `(vx=620, vy=0)`.
        //    Must render stretched motion-blur ghosts behind `(560, 260)` AND ZERO tether line across `(260..420, 150..215)`!
        let mut scene = SwarmSceneState::default();
        let lead_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"lead","name":"Voxy","role":"lead","x":100,"y":120,"space":"window_px","mood":"work","color":"#16B9E6"}"##,
        )
        .unwrap();
        scene.apply_event(lead_ev.normalized().unwrap(), bounds, now);
        let sub_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"modeler","name":"Model","role":"model","parent_id":"lead","x":560,"y":260,"space":"window_px","mood":"work","color":"#3B82F6"}"##,
        )
        .unwrap();
        scene.apply_event(sub_ev.normalized().unwrap(), bounds, now);
        // Set exact mid-flight coordinates & high horizontal velocity for deterministic dash check
        {
            let sub = scene.cursors.get_mut("modeler").expect("sub exists");
            sub.x = 560.0;
            sub.y = 260.0;
            sub.target_x = 680.0;
            sub.target_y = 260.0;
            sub.vx = 620.0;
            sub.vy = 0.0;
            sub.goop_radius = 22.0;
            sub.target_radius = 22.0;
        }
        {
            let cursors: Vec<_> = scene.cursors.values().collect();
            let mut canvas = Canvas::new(760, 420, &mut pixels);
            let _ = draw_goop_scene(
                &mut canvas,
                &cursors,
                &scene.skin,
                &scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 48,
            );
        }
        // Check stretched motion-blur ghosts trailing behind `-u` (x in 475..540, y in 235..285)
        let mut ghost_px = 0usize;
        for y in 235..=285 {
            for x in 475..=540 {
                if pixels[(y * 760 + x) * 4 + 3] > 12 {
                    ghost_px += 1;
                }
            }
        }
        assert!(
            ghost_px > 500,
            "expected motion-blur clay afterimage pixels behind dashing sub-agent, got {ghost_px}"
        );
        // Midpoint along line from Lead (100,120) to Sub (560,260) is (330,190):
        // must have STRICTLY ZERO tether line pixels!
        let mut tether_px = 0usize;
        for y in 170..=210 {
            for x in 290..=370 {
                if pixels[(y * 760 + x) * 4 + 3] > 0 {
                    tether_px += 1;
                }
            }
        }
        assert_eq!(
            tether_px, 0,
            "must NOT draw thin tether line between Lead and dispatched sub-agent (found {tether_px} px)"
        );

        // 2. Portal-Pop Relay Handoff: even with `rubber_band_from` at far-left `[40, 120]`,
        //    must render compact portal rings beside Dango at `(520, 220)` with ZERO long cross-screen arc!
        pixels.fill(0);
        let mut relay_scene = SwarmSceneState::default();
        let relay_ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"relay-agent","name":"Lookdev","role":"lookdev","x":520,"y":220,"space":"window_px","tool":"relay","mood":"work","color":"#F97316","rubber_band_from":[40,120],"handoff_from":[40,120],"signal":{"impression":"grab","modifier":"pbr_material","badge":"PBR 材质 → UE 5.7"}}"##,
        )
        .unwrap();
        relay_scene.apply_event(relay_ev.normalized().unwrap(), bounds, now);
        {
            let c = relay_scene
                .cursors
                .get_mut("relay-agent")
                .expect("relay cursor");
            c.x = 520.0;
            c.y = 220.0;
            c.target_x = 520.0;
            c.target_y = 220.0;
            c.goop_radius = 24.0;
            c.target_radius = 24.0;
            c.elapsed_secs = 0.45;
        }
        let relay_layouts = {
            let cursors: Vec<_> = relay_scene.cursors.values().collect();
            let mut canvas = Canvas::new(760, 420, &mut pixels);
            draw_goop_scene(
                &mut canvas,
                &cursors,
                &relay_scene.skin,
                &relay_scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 110,
            )
        };
        let relay_titles: Vec<&str> = relay_layouts
            .iter()
            .map(|l| l.title_text.as_str())
            .collect();
        assert!(
            relay_titles.contains(&"PBR 材质 → UE 5.7"),
            "expected clean dark-glass pill above portal, got {relay_titles:?}"
        );
        // Portal sits beside Dango around `(520 + 2.35*24 = 576, 212)` -> must have rich portal ring pixels!
        let mut portal_px = 0usize;
        for y in 175..=255 {
            for x in 545..=625 {
                if pixels[(y * 760 + x) * 4 + 3] > 20 {
                    portal_px += 1;
                }
            }
        }
        assert!(
            portal_px > 600,
            "expected compact Portal-Pop ring + asset pixels beside Dango, got {portal_px}"
        );
        // Cross-screen middle band (`x in 80..320`) must have STRICTLY ZERO long arc pixels!
        let mut cross_screen_px = 0usize;
        for y in 40..=360 {
            for x in 80..=320 {
                if pixels[(y * 760 + x) * 4 + 3] > 0 {
                    cross_screen_px += 1;
                }
            }
        }
        assert_eq!(
            cross_screen_px, 0,
            "Relay Portal-Pop must NOT draw a long cross-screen wire (found {cross_screen_px} px)"
        );

        // 3. Operator Desk Mouse Action Cues across Inspect (OrbitRotate) & RigAxis (TimelineScrub)
        for (tool_str, badge) in [("inspect", "旋转视角"), ("rig_axis", "拖动时间轴")] {
            pixels.fill(0);
            let mut desk_scene = SwarmSceneState::default();
            let ev_json = format!(
                r##"{{"agent_id":"op","name":"Anim","role":"anim","x":380,"y":200,"space":"window_px","tool":"{tool_str}","mood":"work","color":"#F43F5E","signal":{{"impression":"scroll","modifier":"orbit","badge":"{badge}"}}}}"##
            );
            let ev: SwarmCursorEvent = serde_json::from_str(&ev_json).unwrap();
            desk_scene.apply_event(ev.normalized().unwrap(), bounds, now);
            desk_scene.step(0.18, now);
            let cursors: Vec<_> = desk_scene.cursors.values().collect();
            let mut canvas = Canvas::new(760, 420, &mut pixels);
            let _ = draw_goop_scene(
                &mut canvas,
                &cursors,
                &desk_scene.skin,
                &desk_scene.sprite_cache,
                1.0,
                1.0,
                &mut |_| 64,
            );
            // Mouse + action cue sits on viewer-left beside Dango (`x in 295..365, y in 160..260`)
            let mut cue_px = 0usize;
            for y in 160..=260 {
                for x in 295..=365 {
                    if pixels[(y * 760 + x) * 4 + 3] > 25 {
                        cue_px += 1;
                    }
                }
            }
            assert!(
                cue_px > 550,
                "expected enlarged Operator Desk mouse + action cue pixels for {tool_str}, got {cue_px}"
            );
        }
    }

    #[test]
    fn dynamic_island_restrained_scope_and_triggers() {
        let now = Instant::now();
        let bounds = [0, 0, 1920, 1080];
        let di = super::super::vector_pack::DynamicIslandConfig::default();

        let make_scene = |json: &str| {
            let mut scene = SwarmSceneState::default();
            let ev: SwarmCursorEvent = serde_json::from_str(json).unwrap();
            scene.apply_event(ev.normalized().unwrap(), bounds, now);
            scene.step(0.12, now);
            scene
        };

        // 1. Tiled 2x2 quadrant window (`!is_desktop_stage && !is_maximized`) must NEVER show a Dynamic Island!
        let tiled_ctx = GoopSceneContext {
            is_desktop_stage: false,
            is_maximized: false,
            ..Default::default()
        };
        let s_prog = make_scene(
            r##"{"agent_id":"h1","name":"刻度团","role":"param","x":400,"y":300,"space":"window_px","tool":"pointer","mood":"work","progress":0.62,"verb":"导出 60 帧破碎缓存"}"##,
        );
        let cursors_prog: Vec<_> = s_prog.cursors.values().collect();
        assert!(
            select_dynamic_island_hero(&cursors_prog, &di, tiled_ctx).is_none(),
            "tiled quadrant window must NOT duplicate Dynamic Island"
        );

        // 2. Desktop Stage (`is_desktop_stage = true`) DOES show single global Dynamic Island for finale/orchestration!
        let desktop_ctx = GoopSceneContext {
            is_desktop_stage: true,
            is_maximized: false,
            ..Default::default()
        };
        let s_done = make_scene(
            r##"{"agent_id":"lead","name":"主控","role":"lead","x":960,"y":64,"space":"window_px","tool":"pointer","mood":"happy","verb":"四软件管线全部完成"}"##,
        );
        let cursors_done: Vec<_> = s_done.cursors.values().collect();
        let hero_desktop = select_dynamic_island_hero(&cursors_done, &di, desktop_ctx)
            .expect("Desktop Stage should render single global Dynamic Island");
        assert_eq!(hero_desktop.phrase, "四软件管线全部完成");
        assert!(hero_desktop.done);

        // 3. Maximized single-app window (`is_maximized = true`):
        //    - Shows Dynamic Island for `long_progress` and `timeline_scrub` (`RigAxis`)
        //    - Suppresses Dynamic Island for local cues (`Type`, `NodeWire`, `Click` + Viewfinder, per-window `Done`)
        let max_ctx = GoopSceneContext::maximized_window();
        let hero_prog = select_dynamic_island_hero(&cursors_prog, &di, max_ctx)
            .expect("maximized long-running progress should show Dynamic Island");
        assert!(hero_prog.progress.is_some());

        let s_seq = make_scene(
            r##"{"agent_id":"u1","name":"帧章","role":"anim","x":960,"y":900,"space":"window_px","tool":"rig_axis","mood":"work","verb":"夏 · 烈日撞击碎裂"}"##,
        );
        let cursors_seq: Vec<_> = s_seq.cursors.values().collect();
        assert!(
            select_dynamic_island_hero(&cursors_seq, &di, max_ctx).is_some(),
            "maximized Sequencer/timeline scrub should show Dynamic Island"
        );

        for (label, json) in [
            (
                "Type",
                r##"{"agent_id":"t1","name":"主控","role":"lead","x":400,"y":300,"space":"window_px","tool":"type","mood":"work","verb":"输入计划","keys":["B"]}"##,
            ),
            (
                "NodeWire",
                r##"{"agent_id":"n1","name":"刻度团","role":"param","x":400,"y":300,"space":"window_px","tool":"node_wire","mood":"work","verb":"连接节点","rubber_band_from":[200,260]}"##,
            ),
            (
                "ViewfinderClick",
                r##"{"agent_id":"c1","name":"拓扑方糖","role":"model","x":400,"y":300,"space":"window_px","tool":"click","mood":"work","verb":"创建底座","highlight_rect":[200,200,320,260]}"##,
            ),
            (
                "PerWindowDone",
                r##"{"agent_id":"d1","name":"灯滴","role":"lookdev","x":400,"y":300,"space":"window_px","tool":"pointer","mood":"happy","verb":"材质完成"}"##,
            ),
        ] {
            let sc = make_scene(json);
            let cs: Vec<_> = sc.cursors.values().collect();
            assert!(
                select_dynamic_island_hero(&cs, &di, max_ctx).is_none(),
                "{label} already has a dedicated local cue and must NOT duplicate a Dynamic Island"
            );
        }
    }

    #[test]
    fn desktop_conductor_and_dynamic_island_never_overlap_at_top_center() {
        let now = Instant::now();
        let bounds = [0, 0, 1920, 1080];
        let mut scene = SwarmSceneState::default();
        // Desktop Stage Lead Conductor placed directly at top-center (x=960, y=52)
        // where Dynamic Island also wants to sit (center_x=960, top_y=14..56).
        let ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"lead","name":"Director","role":"lead","x":960,"y":52,"space":"window_px","tool":"pointer","mood":"work","verb":"多软件编排中"}"##,
        )
        .unwrap();
        scene.apply_event(ev.normalized().unwrap(), bounds, now);
        let cursors: Vec<_> = scene.cursors.values().collect();
        let mut nodes: Vec<CompanionNode> = cursors
            .iter()
            .map(|c| CompanionNode::from_cursor(c, &scene.skin, 1.0, false, false, None, None))
            .collect();
        let island_rect = [960.0 - 140.0, 14.0, 280.0, 42.0];
        separate_nodes_from_dynamic_island(
            &cursors,
            &mut nodes,
            island_rect,
            1920.0,
            1080.0,
            1.0,
            None,
        );
        let node = &nodes[0];
        let r = node.r * 1.42;
        let disjoint_x =
            node.cx + r <= island_rect[0] || node.cx - r >= island_rect[0] + island_rect[2];
        let disjoint_y =
            node.cy + r <= island_rect[1] || node.cy - r >= island_rect[1] + island_rect[3];
        assert!(
            disjoint_x || disjoint_y,
            "companion ({:.1},{:.1}, r={:.1}) must flank cleanly outside Dynamic Island {island_rect:?}",
            node.cx,
            node.cy,
            r
        );
    }
}

#[cfg(test)]
mod work_gesture_tests {
    use super::*;
    use crate::renderer::swarm_cursors::state::SwarmSceneState;
    use agent_buddy_protocol::skin::SwarmCursorEvent;
    use std::time::Instant;

    fn render(gesture: Option<BuddyGesture>, age: f32) -> Vec<u8> {
        render_skin(gesture, age, true)
    }

    fn render_skin(gesture: Option<BuddyGesture>, age: f32, gestures_on: bool) -> Vec<u8> {
        let now = Instant::now();
        let bounds = [0, 0, 400, 300];
        let mut scene = SwarmSceneState::default();
        scene.skin.pet.gestures = gestures_on;
        let mut ev: SwarmCursorEvent = serde_json::from_str(
            r##"{"agent_id":"a","name":"Voxy","role":"lead","x":200,"y":150,"space":"window_px","mood":"work","color":"#16B9E6"}"##,
        )
        .unwrap();
        ev.gesture = gesture;
        scene.apply_event(ev.normalized().unwrap(), bounds, now);
        scene.cursors.get_mut("a").expect("cursor").gesture_age = age;
        let mut pixels = vec![0u8; 400 * 300 * 4];
        let cursors: Vec<_> = scene.cursors.values().collect();
        let mut canvas = Canvas::new(400, 300, &mut pixels);
        let _ = draw_goop_scene(
            &mut canvas,
            &cursors,
            &scene.skin,
            &scene.sprite_cache,
            1.0,
            1.0,
            &mut |_| 40,
        );
        pixels
    }

    #[test]
    fn gestures_stay_local_and_reduced_motion_keeps_the_body_still() {
        let mut scene = SwarmSceneState::default();
        let event: SwarmCursorEvent = serde_json::from_str(
            r#"{"agent_id":"a","x":200,"y":150,"space":"window_px","mood":"work"}"#,
        )
        .unwrap();
        scene.apply_event(
            event.normalized().unwrap(),
            [0, 0, 400, 300],
            Instant::now(),
        );
        let c = scene.cursors.get_mut("a").unwrap();
        c.wake_pop_age = 10.0;
        for skin in [
            SwarmSkinSpec::voxy_default(),
            SwarmSkinSpec::hexie_preset(),
            SwarmSkinSpec::nody_preset(),
            SwarmSkinSpec::goop_preset(),
        ] {
            for reduced in [false, true] {
                c.reduced_motion = reduced;
                c.gesture = None;
                let sample = |cursor: &ActiveSwarmCursor| {
                    CompanionNode::from_cursor(cursor, &skin, 1.0, false, false, None, None)
                };
                let base = sample(c);
                for g in BuddyGesture::ALL {
                    c.gesture = Some(g);
                    for age in [0.0, 0.1, 0.65, 1.25, 1.6] {
                        c.gesture_age = age;
                        let pose = sample(c);
                        let limit = if reduced || age == 1.6 { 0.0 } else { 12.0 };
                        assert!((pose.cx - base.cx).abs() <= limit);
                        assert!((pose.cy - base.cy).abs() <= limit);
                        if reduced {
                            assert_eq!((pose.stretch, pose.squash), (base.stretch, base.squash));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn pet_gestures_false_disables_gesture_visuals() {
        let base = render_skin(None, 0.0, false);
        for gesture in [
            BuddyGesture::Dash,
            BuddyGesture::Search,
            BuddyGesture::Cheer,
        ] {
            assert_eq!(render_skin(Some(gesture), 0.4, false), base, "{gesture:?}");
            assert_ne!(render_skin(Some(gesture), 0.4, true), base, "{gesture:?}");
        }
    }

    #[test]
    fn love_heart_eyes_respect_pet_gestures_switch() {
        // Both the Fold heart eyes and the classic face heart eyes are part of the pet
        // gesture contract: with pet.gestures=false a Love cue must not alter the face.
        let base_off = render_skin(None, 0.4, false);
        assert_eq!(
            render_skin(Some(BuddyGesture::Love), 0.4, false),
            base_off,
            "Love must not draw heart eyes when pet gestures are disabled"
        );
        assert_ne!(
            render_skin(Some(BuddyGesture::Love), 0.4, true),
            base_off,
            "Love must draw heart eyes when pet gestures are enabled"
        );
    }

    #[test]
    fn every_gesture_renders_at_every_phase_and_work_gestures_change_pixels() {
        let base = render(None, 0.0);
        for gesture in BuddyGesture::ALL {
            for age in [0.0f32, 0.2, 0.5, 0.9, 1.3, 1.59] {
                let frame = render(Some(gesture), age);
                assert_eq!(frame.len(), base.len(), "{gesture:?}@{age}");
            }
        }
        for name in [
            "run", "dash", "brake", "search", "code", "click", "delete", "clean", "tweak",
            "keyframe", "build", "read", "oops", "stretch", "yawn",
        ] {
            let gesture: BuddyGesture = name.parse().unwrap();
            let changed = [0.15f32, 0.4, 0.8]
                .iter()
                .any(|age| render(Some(gesture), *age) != base);
            assert!(changed, "{name} must visibly change the frame");
        }
    }
}

#[cfg(test)]
mod gesture_sheet_dump {
    use super::*;
    use crate::renderer::swarm_cursors::state::SwarmSceneState;
    use agent_buddy_protocol::skin::SwarmCursorEvent;
    use std::time::Instant;

    const CW: usize = 210;
    const CH: usize = 170;

    fn cell(gesture: BuddyGesture, age: f32) -> Vec<u8> {
        let now = Instant::now();
        let bounds = [0, 0, CW as i32, CH as i32];
        let mut scene = SwarmSceneState::default();
        let mut ev: SwarmCursorEvent = serde_json::from_str(&format!(
            r##"{{"agent_id":"a","name":"Voxy","role":"lead","x":{},"y":{},"space":"window_px","mood":"work","color":"#16B9E6"}}"##,
            CW / 2 - 10,
            CH / 2 + 10
        ))
        .unwrap();
        ev.gesture = Some(gesture);
        let left = std::env::var("AGENT_BUDDY_DUMP_LEFT").is_ok();
        ev.look_at = Some(if left {
            [18.0, CH as f64 / 2.0 + 10.0]
        } else {
            [CW as f64 - 18.0, CH as f64 / 2.0 + 10.0]
        });
        scene.apply_event(ev.normalized().unwrap(), bounds, now);
        scene.cursors.get_mut("a").unwrap().gesture_age = age;
        let mut px = vec![0u8; CW * CH * 4];
        let cursors: Vec<_> = scene.cursors.values().collect();
        let mut canvas = Canvas::new(CW as i32, CH as i32, &mut px);
        let _ = draw_goop_scene(
            &mut canvas,
            &cursors,
            &scene.skin,
            &scene.sprite_cache,
            1.0,
            1.0,
            &mut |_| 40,
        );
        px
    }

    /// `AGENT_BUDDY_DUMP_SHEET=<file.png> cargo test dump_gesture_sheet -- --ignored`
    #[test]
    #[ignore]
    fn dump_gesture_sheet() {
        let Ok(path) = std::env::var("AGENT_BUDDY_DUMP_SHEET") else {
            return;
        };
        let names: Vec<&str> = std::env::var("AGENT_BUDDY_DUMP_GESTURES")
            .unwrap_or_else(|_| "dash,brake,run,search,code,click,delete,clean,tweak,keyframe,build,read,oops,stretch,yawn".into())
            .split(',')
            .map(|s| Box::leak(s.to_string().into_boxed_str()) as &str)
            .collect();
        let ages = [0.12f32, 0.35, 0.6, 0.95];
        let (w, h) = (CW * ages.len(), CH * names.len());
        let mut sheet = vec![0u8; w * h * 4];
        for (row, name) in names.iter().enumerate() {
            let g: BuddyGesture = name.parse().unwrap();
            for (col, age) in ages.iter().enumerate() {
                let px = cell(g, *age);
                for y in 0..CH {
                    for x in 0..CW {
                        let s = (y * CW + x) * 4;
                        let d = ((row * CH + y) * w + col * CW + x) * 4;
                        let bg = [24u8, 28, 40];
                        let a = px[s + 3] as f32 / 255.0;
                        for k in 0..3 {
                            sheet[d + k] = (px[s + k] as f32 * a + bg[k] as f32 * (1.0 - a)) as u8;
                        }
                        sheet[d + 3] = 255;
                        if x == 0 || y == 0 {
                            sheet[d..d + 3].copy_from_slice(&[60, 66, 84]);
                        }
                    }
                }
            }
        }
        let file = std::fs::File::create(path).unwrap();
        let mut enc = png::Encoder::new(file, w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&sheet)
            .unwrap();
    }
}
