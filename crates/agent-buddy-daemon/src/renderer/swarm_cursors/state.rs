//! Pure cross-platform 60fps spring-physics, autonomous path/progress ramp,
//! LOD promotion, and 2D anti-collision layout state for parallel Swarm Cursors.
//! Completely decoupled from rendering and input execution.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use agent_buddy_protocol::BuddyGesture;
use agent_buddy_protocol::skin::{
    DEFAULT_CURSOR_TTL_MS, SwarmCursorEffect, SwarmCursorEvent, SwarmCursorImpression,
    SwarmCursorLod, SwarmCursorSpace, SwarmCursorStyle, SwarmCursorTool, SwarmDockMode,
    SwarmGoopCrown, SwarmGoopMood, SwarmOverlaySettings, SwarmSignalSlot, SwarmSkinSpec,
    parse_hex_rgb,
};

use super::BodyForm;
use super::behavior::{CLICK_SECS, ENTER_SECS, PointerCue, RestContext, RestMotion, ScanSweep};
use super::persona::Pose;
use super::sprites::SpriteCache;

/// Frame-rate-independent exponential smoothing factor (`1 - exp(-rate * dt)`).
#[inline]
pub(crate) fn exp_smooth(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt.max(0.0)).exp()
}

/// Visual activity level of the current scene, used to schedule adaptive FPS
/// and skip redundant redraws when the scene is completely static.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MotionDemand {
    Quiescent,
    Ambient,
    Burst,
}

const MAX_TRAIL_POINTS: usize = 14;
const HANDOFF_DURATION_SECS: f32 = 1.65;
const MERGE_DURATION_SECS: f32 = 0.55;
const FADE_OUT_SECS: f32 = 0.45;
/// Seconds a producer gesture keeps animating before the body returns to rest.
pub(crate) const GESTURE_DURATION_SECS: f32 = 1.6;
/// Seconds a speech bubble stays fully visible before it fades.
pub(crate) const BUBBLE_HOLD_SECS: f32 = 3.2;
/// Seconds a speech bubble takes to fade out.
pub(crate) const BUBBLE_FADE_SECS: f32 = 0.5;
/// Seconds of idle time before the companion starts glancing around.
const LOOK_AROUND_AFTER_SECS: f32 = 9.0;
/// Seconds a petting reaction keeps the body happy.
pub(crate) const PETTING_DURATION_SECS: f32 = 1.4;
/// Pointer travel (px/s) inside the body that counts as rubbing / petting.
const PETTING_SPEED_PX: f32 = 55.0;

#[derive(Debug, Clone, Copy)]
pub(crate) struct TrailSample {
    pub x: f32,
    pub y: f32,
    pub age_secs: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PulseWave {
    pub point: [f32; 2],
    pub rect: Option<[f32; 4]>,
    pub cue: Option<PointerCue>,
    pub age_secs: f32,
    started: Instant,
}

impl PulseWave {
    pub fn beat_age(self) -> f32 {
        if self.cue == Some(PointerCue::Double) && self.age_secs >= ENTER_SECS {
            self.age_secs - ENTER_SECS
        } else {
            self.age_secs
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeaderDockSlot {
    pub slot_index: u8,
    pub resting: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct ActiveSwarmCursor {
    pub(super) form: BodyForm,
    form_started: Instant,
    pub form_age: Duration,
    pub reduced_motion: bool,
    pub agent_id: String,
    pub name: String,
    pub role: Option<String>,
    pub rgb: (u8, u8, u8),
    pub tool: SwarmCursorTool,
    pub verb: Option<String>,
    pub detail: Option<String>,
    pub target_progress: Option<f32>,
    pub progress_start: f32,
    pub progress_ramp_elapsed: f32,
    pub progress_ramp_duration: f32,
    pub display_progress: f32,
    pub keys: Vec<String>,

    // Current spring-interpolated overlay-local coordinates
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub target_x: f64,
    pub target_y: f64,

    // Autonomous multi-waypoint motion path in overlay-local pixels
    pub path_points: Vec<[f64; 2]>,
    pub path_elapsed: f32,
    pub path_duration: f32,

    // Optional overlay-local target highlight, zone claim, rubber-band & handoff arc
    pub highlight_rect: Option<[f32; 4]>,
    /// Seconds elapsed since the active `highlight_rect` was acquired or moved (drives 0..180ms lock-in).
    pub highlight_age_secs: f32,
    pub zone_rect: Option<[f32; 4]>,
    pub rubber_band_from: Option<[f32; 2]>,
    pub handoff_from: Option<[f32; 2]>,
    pub handoff_age_secs: f32,

    pub trail: VecDeque<TrailSample>,
    pub pulse: Option<PulseWave>,
    pub pointer_cue: Option<PointerCue>,
    // Keep the edge latched after the visual expires, until the snapshot changes.
    pulse_requested: bool,
    pub last_event_at: Instant,
    pub detail_updated_at: Instant,
    pub ttl: Duration,
    pub lifecycle_bound: bool,
    pub opacity: f32,
    pub detail_opacity: f32,
    pub anim_phase: f32,
    /// Monotonic lifetime clock in seconds for smooth spritesheet atlas frame stepping.
    pub elapsed_secs: f32,

    // Companion physics, skin-driven SubD morphing, expression & DCC signal slot state
    pub mood: SwarmGoopMood,
    pub crown: SwarmGoopCrown,
    pub latch_anchor: Option<[f32; 2]>,
    pub look_at: Option<[f32; 2]>,
    pub goop_radius: f32,
    /// Target radius that `goop_radius` smoothly springs toward for dynamic multi-size hierarchies.
    pub target_radius: f32,
    pub parent_id: Option<String>,
    pub signal: Option<SwarmSignalSlot>,
    /// Live spring-interpolated Subdivision roundness ratio (`0.14` = SubD-0 sharp cube .. `0.74` = SubD-3 soft puff).
    pub subd_ratio: f32,
    pub look_dx: f32,
    pub look_dy: f32,
    pub blink_timer: f32,
    /// Seconds elapsed since entering `Happy` / `Done` celebration (drives Voxy's original hop + voxel confetti!).
    pub celebrate_age: f32,
    /// Seconds elapsed since spawning or snapping awake from `Idle` (drives comic elastic "PON!" pop-in & wide eyes).
    pub wake_pop_age: f32,
    /// Highest dash speed (`px/s`) observed during an ongoing high-speed flight; resets on settle
    /// to trigger the cute `1.18 × 0.85` landing squash.
    pub peak_dash_speed: f32,
    /// Seconds elapsed since settling from a high-speed dash (`< 0.34` drives cute landing squash).
    pub landing_squash_age: f32,
    pub was_tethered: bool,
    pub snap_droplet: Option<[f32; 4]>, // [x, y, radius, age_secs]
    /// Dynamic DPI-aware top-header dock slot (`Some` when perched in titlebar/menubar strip).
    pub dock_slot: Option<HeaderDockSlot>,
    pub perch_y: Option<f32>,
    /// Live human-pointer proximity translucency multiplier (`0.18..=1.0`).
    pub hover_fade: f32,
    /// `Some(age_secs)` while a finished sub-agent is merging (shrinking + gliding) back into its parent.
    pub merge_age: Option<f32>,
    /// `Some(slot)` when a helper sub-agent has no own target and should orbit its parent's work point.
    pub follow_slot: Option<u8>,
    /// Retained through real target interactions, freed when this body retires.
    pub rim_slot: Option<usize>,
    pub on_rim: bool,
    /// Sustained activity visual (`Scan` / `Seek` / `Assemble`) or `None`.
    pub activity: SwarmCursorEffect,
    scan: ScanSweep,
    pub scan_bounds: Option<[f32; 4]>,
    pub scan_progress: Option<f32>,
    pub rest: RestMotion,

    // Autonomous desktop-pet state (sleep, petting, gestures, speech bubbles)
    /// Active one-shot producer gesture and how long it has been playing.
    pub gesture: Option<BuddyGesture>,
    pub gesture_age: f32,
    /// Speech-bubble text plus its own lifetime clock.
    pub bubble: Option<String>,
    pub bubble_age: f32,
    /// Seconds the body has rested without any new producer event.
    pub idle_secs: f32,
    /// `true` while the companion has dozed off after a long idle.
    pub asleep: bool,
    /// Seconds since the human pointer last rubbed the body (drives the petting reaction).
    pub petted_age: f32,
    /// Last sampled pointer position used to detect rubbing motion.
    last_pointer: Option<[f32; 2]>,
    /// Accumulated pointer travel inside the body (decays when the pointer stops).
    petting_travel: f32,
}

#[derive(Debug)]
pub(crate) struct SwarmSceneState {
    pub reduced_motion: bool,
    /// Scoped review may exercise a planned laser while bodies stay still.
    pub review_scan: bool,
    pub is_desktop_stage: bool,
    pub foreground_rect_local: Option<[i32; 4]>,
    pub target_bounds: Option<[i32; 4]>,
    pub exterior_dock: Option<[f64; 2]>,
    pub dpi: u32,
    pub cursors: BTreeMap<String, ActiveSwarmCursor>,
    pub cursor_style: SwarmCursorStyle,
    pub skin: SwarmSkinSpec,
    pub sprite_cache: SpriteCache,
    pub lod_mode: SwarmCursorLod,
    pub dock_mode: SwarmDockMode,
    pub hud_title: Option<String>,
    pub metrics_text: Option<String>,
    pub cursor_scale: f32,
    pub font_scale: f32,
    pub adaptive_resolution: bool,
    pub reference_height: u32,
}

impl Default for SwarmSceneState {
    fn default() -> Self {
        Self {
            reduced_motion: false,
            review_scan: false,
            is_desktop_stage: false,
            foreground_rect_local: None,
            target_bounds: None,
            exterior_dock: None,
            dpi: 96,
            cursors: BTreeMap::new(),
            cursor_style: SwarmCursorStyle::default(),
            skin: SwarmSkinSpec::default(),
            sprite_cache: SpriteCache::default(),
            lod_mode: SwarmCursorLod::default(),
            dock_mode: SwarmDockMode::default(),
            hud_title: None,
            metrics_text: None,
            cursor_scale: 1.0,
            font_scale: 1.0,
            adaptive_resolution: true,
            reference_height: agent_buddy_protocol::skin::DEFAULT_REFERENCE_HEIGHT,
        }
    }
}

/// Compute the target Subdivision corner-roundness ratio (`0.14` = crisp SubD-0 voxel .. `0.74` = plush SubD-3).
pub(crate) fn target_subd_ratio(
    signal: Option<&SwarmSignalSlot>,
    mood: SwarmGoopMood,
    subd_idle: f32,
    subd_work: f32,
) -> f32 {
    if let Some(sig) = signal {
        if let Some(lvl) = sig.subd_level {
            return match lvl {
                0 => 0.14,
                1 => 0.34,
                2 => 0.54,
                _ => 0.74,
            };
        }
        match sig.impression {
            SwarmCursorImpression::Smooth => return 0.76,
            SwarmCursorImpression::Bevel
            | SwarmCursorImpression::Extrude
            | SwarmCursorImpression::Boolean
            | SwarmCursorImpression::Click => return 0.28,
            SwarmCursorImpression::Sculpt | SwarmCursorImpression::Done => {
                return subd_idle.max(0.62);
            }
            SwarmCursorImpression::Type => return 0.24,
            _ => {}
        }
    }
    match mood {
        SwarmGoopMood::Work | SwarmGoopMood::Warn => subd_work,
        _ => subd_idle,
    }
}

/// Compute DPI-aware, caption-button-safe pixel coordinates (`[x, y]`, `latch_anchor`) for
/// header-docked companions so maximizing or resizing a DCC window never drifts Voxy over
/// Shelf/Outliner/Channel Box panels or under Windows `— □ ×` caption controls.
#[must_use]
pub(crate) fn compute_header_dock_px(
    width: i32,
    height: i32,
    dpi: u32,
    is_maximized: bool,
    slot_index: u8,
    resting: bool,
) -> ([f64; 2], [f32; 2]) {
    let dpi_scale = (f32::from(dpi.clamp(96, 384) as u16) / 96.0).clamp(1.0, 4.0);
    let w = (width.max(1)) as f32;
    let h = (height.max(1)) as f32;
    let logical_w = w / dpi_scale;
    // Clear Windows minimize/maximize/close buttons (~142 DIP) + right-corner workspace switcher,
    // compressing gracefully on narrow or split-screen DCC windows (`logical_w < 860`).
    let narrow_t = ((logical_w - 420.0) / 440.0).clamp(0.0, 1.0);
    let right_safe_dip = if is_maximized {
        164.0 + 52.0 * narrow_t
    } else {
        126.0 + 46.0 * narrow_t
    };
    let slot_stride_dip = if is_maximized {
        36.0 + 12.0 * narrow_t
    } else {
        38.0 + 14.0 * narrow_t
    };
    let lead_x = (w - right_safe_dip * dpi_scale).max(w * 0.50);
    let min_x = (38.0 * dpi_scale).min(w * 0.40);
    let max_x = (w - 30.0 * dpi_scale).max(min_x);
    let mut x = (lead_x - f32::from(slot_index) * slot_stride_dip * dpi_scale).clamp(min_x, max_x);
    // Keep additional header-docked companions out of the top-center Dynamic Island lane
    // (`[w*0.5 - island_half .. w*0.5 + island_half]`) by stepping across to the left shoulder.
    let island_half = if logical_w >= 860.0 {
        176.0 * dpi_scale
    } else {
        118.0 * dpi_scale
    };
    let island_left = w * 0.5 - island_half;
    let island_right = w * 0.5 + island_half;
    if slot_index > 0 && x > island_left && x < island_right {
        let skipped = (island_left - 24.0 * dpi_scale)
            - f32::from(slot_index.saturating_sub(1)) * slot_stride_dip * dpi_scale;
        if skipped >= min_x {
            x = skipped;
        }
    }
    // Spec §D: compact ceiling-pod vertical offset when maximized or short window
    let compact_top = is_maximized || (h / dpi_scale) < 560.0;
    let base_y_dip = if compact_top {
        if resting { 18.0 } else { 22.0 }
    } else if resting {
        22.0
    } else {
        28.0
    };
    let y = (base_y_dip * dpi_scale).min((h * 0.18).max(16.0));
    let latch_y = (3.0 * dpi_scale).min(y * 0.4);
    ([f64::from(x), f64::from(y)], [x, latch_y])
}

/// Choose an unobtrusive, collision-aware resting anchor on the Desktop Stage
/// (where there is no host window titlebar), preferring open desktop space beside
/// the foreground window and staying cleanly below top titlebars/tabs/Dynamic Island
/// and well above the bottom taskbar.
#[must_use]
pub(crate) fn compute_smart_desktop_perch(
    width: i32,
    height: i32,
    dpi: u32,
    slot_index: u8,
    foreground_rect_local: Option<[i32; 4]>,
    avoid_point: Option<[f32; 2]>,
) -> [f64; 2] {
    let dpi_scale = (f32::from(dpi.clamp(96, 384) as u16) / 96.0).clamp(1.0, 4.0);
    let w = (width.max(1)) as f32;
    let h = (height.max(1)) as f32;
    let min_x = (48.0 * dpi_scale).min(w * 0.35);
    let max_x = (w - 48.0 * dpi_scale).max(min_x);
    let top_safe = (96.0 * dpi_scale).min(h * 0.30);
    let bottom_safe = (h - 116.0 * dpi_scale).max(top_safe);
    let default_y = (h * 0.20).clamp(top_safe, (210.0 * dpi_scale).min(bottom_safe));
    let side_margin_min = 118.0 * dpi_scale;

    let mut candidates: Vec<([f32; 2], f32)> = Vec::with_capacity(4);

    if let Some([fx, fy, fw, fh]) = foreground_rect_local
        && fw > 80
        && fh > 80
    {
        let fg_left = (fx as f32).clamp(0.0, w);
        let fg_right = ((fx + fw) as f32).clamp(0.0, w);
        let fg_y = (fy as f32 + 112.0 * dpi_scale).clamp(top_safe, bottom_safe);
        let right_free = w - fg_right;
        if right_free >= side_margin_min {
            let rx = (fg_right + (right_free * 0.45).clamp(48.0 * dpi_scale, 96.0 * dpi_scale))
                .clamp(min_x, max_x);
            candidates.push(([rx, fg_y], 100.0 + right_free.min(260.0) * 0.1));
        }
        if fg_left >= side_margin_min {
            let lx = (fg_left - (fg_left * 0.45).clamp(48.0 * dpi_scale, 96.0 * dpi_scale))
                .clamp(min_x, max_x);
            candidates.push(([lx, fg_y], 90.0 + fg_left.min(260.0) * 0.1));
        }
    }

    // Fallback calm floating shoulders below top tabs/Dynamic Island and above center/taskbar.
    let right_shoulder = [(w - 86.0 * dpi_scale).clamp(min_x, max_x), default_y];
    let left_shoulder = [(86.0 * dpi_scale).clamp(min_x, max_x), default_y];
    candidates.push((right_shoulder, 50.0));
    candidates.push((left_shoulder, 40.0));

    let best = candidates
        .into_iter()
        .max_by(|(pa, sa), (pb, sb)| {
            let penalty = |p: [f32; 2]| -> f32 {
                avoid_point.map_or(0.0, |[mx, my]| {
                    let d = (mx - p[0]).hypot(my - p[1]);
                    if d < 120.0 * dpi_scale { 85.0 } else { 0.0 }
                })
            };
            (sa - penalty(*pa)).total_cmp(&(sb - penalty(*pb)))
        })
        .map_or(right_shoulder, |(p, _)| p);

    let y = (best[1] + f32::from(slot_index) * 72.0 * dpi_scale).clamp(top_safe, bottom_safe);
    [f64::from(best[0]), f64::from(y)]
}

/// Keep only the sustained activity visuals; one-shot effects are handled as pulses/trails.
fn sustained_activity(effect: SwarmCursorEffect) -> SwarmCursorEffect {
    match effect {
        SwarmCursorEffect::Seek | SwarmCursorEffect::Assemble => effect,
        _ => SwarmCursorEffect::None,
    }
}

/// Detect normalized top-header perch coordinates (`y <= 0.12 && x >= 0.60`) emitted by
/// `NativeOverlayRenderer` and map them to a discrete `HeaderDockSlot`.
fn infer_header_dock_slot(event: &SwarmCursorEvent) -> Option<HeaderDockSlot> {
    if event.space != SwarmCursorSpace::WindowNormalized
        || !event.path.is_empty()
        || event.highlight_rect.is_some()
        || !(0.60..=0.99).contains(&event.x)
        || !(0.0..=0.125).contains(&event.y)
    {
        return None;
    }
    let resting = event.mood == Some(SwarmGoopMood::Idle) && event.y <= 0.085;
    let slot_index = if resting || event.x >= 0.895 {
        0
    } else {
        (((0.90 - event.x) / 0.04).round().clamp(1.0, 12.0)) as u8
    };
    Some(HeaderDockSlot {
        slot_index,
        resting,
    })
}

/// Resolve an event point from `space` into overlay-local pixels.
pub(crate) fn resolve_point(
    space: SwarmCursorSpace,
    x: f64,
    y: f64,
    overlay_rect: [i32; 4],
) -> (f64, f64) {
    let [left, top, width, height] = overlay_rect;
    let w = f64::from(width.max(1));
    let h = f64::from(height.max(1));
    match space {
        SwarmCursorSpace::WindowNormalized => (x * w, y * h),
        SwarmCursorSpace::WindowPx => (x, y),
        SwarmCursorSpace::ScreenPx => (x - f64::from(left), y - f64::from(top)),
    }
}

pub(crate) fn resolve_rect(
    space: SwarmCursorSpace,
    rect: [f64; 4],
    overlay_rect: [i32; 4],
) -> [f32; 4] {
    let [left, top, width, height] = overlay_rect;
    let w = f64::from(width.max(1));
    let h = f64::from(height.max(1));
    match space {
        SwarmCursorSpace::WindowNormalized => [
            (rect[0] * w) as f32,
            (rect[1] * h) as f32,
            (rect[2] * w) as f32,
            (rect[3] * h) as f32,
        ],
        SwarmCursorSpace::WindowPx => [
            rect[0] as f32,
            rect[1] as f32,
            rect[2] as f32,
            rect[3] as f32,
        ],
        SwarmCursorSpace::ScreenPx => [
            (rect[0] - f64::from(left)) as f32,
            (rect[1] - f64::from(top)) as f32,
            rect[2] as f32,
            rect[3] as f32,
        ],
    }
}

impl SwarmSceneState {
    pub(crate) fn apply_settings(&mut self, settings: SwarmOverlaySettings) {
        let normalized = settings.normalized();
        if normalized.skin.is_some()
            || normalized.skin_name.is_some()
            || normalized.cursor_style.is_some()
        {
            for cursor in self.cursors.values_mut() {
                cursor.form = BodyForm::Skin;
                cursor.form_age = Duration::ZERO;
            }
        }
        if let Some(style) = normalized.cursor_style {
            self.cursor_style = style;
            // Sync built-in preset body shape when style changes without an explicit custom skin
            if normalized.skin.is_none() && normalized.skin_name.is_none() {
                match style {
                    SwarmCursorStyle::Voxy => self.skin = SwarmSkinSpec::voxy_default(),
                    SwarmCursorStyle::Hexie => self.skin = SwarmSkinSpec::hexie_preset(),
                    SwarmCursorStyle::Nody => self.skin = SwarmSkinSpec::nody_preset(),
                    SwarmCursorStyle::Goop => self.skin = SwarmSkinSpec::goop_preset(),
                    SwarmCursorStyle::Classic => {}
                }
            }
        }
        if let Some(skin_name) = normalized.skin_name.as_deref() {
            if let Some(preset) = SwarmSkinSpec::from_preset_name(skin_name) {
                self.skin = preset;
            } else if normalized.skin.is_none()
                && let Ok(loaded) = super::load_skin_spec_source(skin_name)
            {
                self.skin = loaded;
            }
        }
        if let Some(skin) = normalized.skin {
            self.skin = skin;
        }
        self.sprite_cache.sync_for_skin(&self.skin);
        if let Some(lod) = normalized.lod {
            self.lod_mode = lod;
        }
        if let Some(dock) = normalized.dock {
            self.dock_mode = dock;
        }
        if normalized.hud_title.is_some() {
            self.hud_title = normalized.hud_title;
        }
        if normalized.metrics_text.is_some() {
            self.metrics_text = normalized.metrics_text;
        }
        if let Some(cs) = normalized.cursor_scale {
            self.cursor_scale = cs;
        }
        if let Some(fs) = normalized.font_scale {
            self.font_scale = fs;
        }
        if let Some(ar) = normalized.adaptive_resolution {
            self.adaptive_resolution = ar;
        }
        if let Some(rh) = normalized.reference_height {
            self.reference_height = rh;
        }
    }

    /// Resolve effective visual LOD given current active cursor count.
    #[must_use]
    pub(crate) fn effective_lod(&self) -> SwarmCursorLod {
        match self.lod_mode {
            SwarmCursorLod::Auto => {
                let n = self.cursors.len();
                if n <= 4 {
                    SwarmCursorLod::Full
                } else if n <= 9 {
                    SwarmCursorLod::Compact
                } else {
                    SwarmCursorLod::Hive
                }
            }
            explicit => explicit,
        }
    }

    /// Return up to `max_focal` most recently updated active agent IDs.
    #[must_use]
    pub(crate) fn focal_agent_ids(&self, max_focal: usize) -> HashSet<String> {
        let mut ranked: Vec<(&String, Instant)> = self
            .cursors
            .iter()
            .map(|(id, c)| (id, c.detail_updated_at.max(c.last_event_at)))
            .collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        ranked
            .into_iter()
            .take(max_focal)
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub(crate) fn apply_event(
        &mut self,
        event: SwarmCursorEvent,
        overlay_rect: [i32; 4],
        now: Instant,
    ) {
        self.update_body(event, overlay_rect, now, BodyForm::Skin, false);
    }

    fn update_body(
        &mut self,
        mut event: SwarmCursorEvent,
        overlay_rect: [i32; 4],
        now: Instant,
        form: BodyForm,
        planned: bool,
    ) {
        let reduced_motion = self.reduced_motion;
        let suppress_scan = reduced_motion && !(planned && self.review_scan);
        if event.remove {
            let can_merge = !reduced_motion
                && !event.agent_id.starts_with("dispatch-travel-")
                && self
                    .cursors
                    .get(&event.agent_id)
                    .filter(|c| c.form == BodyForm::Skin)
                    .and_then(|c| c.parent_id.as_deref())
                    .is_some_and(|pid| self.cursors.contains_key(pid));
            if can_merge {
                if let Some(c) = self.cursors.get_mut(&event.agent_id)
                    && c.merge_age.is_none()
                {
                    c.merge_age = Some(0.0);
                    c.path_points.clear();
                    c.path_duration = 0.0;
                    c.verb = None;
                    c.detail = None;
                    c.target_progress = None;
                    c.highlight_rect = None;
                }
            } else {
                self.cursors.remove(&event.agent_id);
            }
            return;
        }
        let dock_slot = infer_header_dock_slot(&event);
        if let Some(target) = self.target_bounds {
            super::placement::project_event(&mut event, target);
        }
        // `x = NaN` is a planner sentinel: `y >= 1` = follow parent in orbit slot `y`,
        // `y == 0` = hold the last work position (no jump back to the window header).
        let follow_slot =
            (event.x.is_nan() && event.y >= 1.0).then(|| event.y.clamp(1.0, 10.0) as u8);
        let on_rim = event.x.is_nan() && event.y <= -1.0;
        let hold_position = event.x.is_nan() && event.y == 0.0;
        let mut rim_slot = self.cursors.get(&event.agent_id).and_then(|c| c.rim_slot);
        if on_rim && rim_slot.is_none() {
            let preferred = (-event.y) as usize - 1;
            // First occupant keeps its role's station. Same-role siblings use
            // overflow stations without moving other roles when membership changes.
            rim_slot = std::iter::once(preferred)
                .chain(8..)
                .find(|&n| !self.cursors.values().any(|c| c.rim_slot == Some(n)));
        }
        let parent_pos = event
            .parent_id
            .as_deref()
            .and_then(|pid| self.cursors.get(pid))
            .map(|p| (p.x, p.y));
        let (mut tx, mut ty) = if let Some(slot) = rim_slot.filter(|_| on_rim) {
            let [x, y] = super::placement::peer_station(
                overlay_rect,
                self.target_bounds,
                self.exterior_dock,
                slot,
                self.dpi,
            );
            (x, y)
        } else if follow_slot.is_some() {
            parent_pos.unwrap_or((
                f64::from(overlay_rect[2]) * 0.5,
                f64::from(overlay_rect[3]) * 0.5,
            ))
        } else if hold_position {
            self.cursors
                .get(&event.agent_id)
                .map(|c| (c.target_x, c.target_y))
                .or_else(|| {
                    event
                        .handoff_from
                        .map(|[hx, hy]| resolve_point(event.space, hx, hy, overlay_rect))
                })
                .unwrap_or_else(|| {
                    resolve_point(SwarmCursorSpace::WindowNormalized, 0.50, 0.30, overlay_rect)
                })
        } else {
            resolve_point(event.space, event.x, event.y, overlay_rect)
        };
        let role_hint = event
            .role
            .as_deref()
            .or_else(|| event.signal.as_ref().and_then(|s| s.modifier.as_deref()));
        let imp_override = self.skin.resolve_impression_override(event.signal.as_ref());
        let imp_color_rgb = imp_override
            .and_then(|ov| ov.color.as_deref())
            .and_then(parse_hex_rgb);
        let imp_radius_scale = imp_override.and_then(|ov| ov.radius_scale).unwrap_or(1.0);
        let rgb = if self.cursor_style.uses_sdf_companion() {
            if let Some(explicit_rgb) = event.color.as_deref().and_then(parse_hex_rgb) {
                explicit_rgb
            } else if let Some(override_rgb) = imp_color_rgb {
                override_rgb
            } else {
                self.skin
                    .resolve_agent_rgb(&event.agent_id, None, role_hint)
            }
        } else {
            event.resolved_rgb()
        };
        let name = event.resolved_name().to_owned();
        let ttl = Duration::from_millis(event.ttl_ms.unwrap_or(DEFAULT_CURSOR_TTL_MS));
        let highlight_rect = event
            .highlight_rect
            .map(|r| resolve_rect(event.space, r, overlay_rect));
        // Spec #dcc-ops standoff safety: if exterior right standoff overflows the window edge,
        // flip cleanly to the LEFT outer edge of `highlight_rect` so Voxy stays 100% visible
        // without covering the target center!
        if let Some([hx, hy, _hw, hh]) = highlight_rect
            && !hold_position
            && follow_slot.is_none()
            && dock_slot.is_none()
            && overlay_rect[2] > 120
            && overlay_rect[3] > 120
        {
            let ov_w = f64::from(overlay_rect[2]);
            let ov_h = f64::from(overlay_rect[3]);
            let margin = 44.0;
            if tx > ov_w - margin && f64::from(hx) > margin + 32.0 {
                tx = (f64::from(hx) - 52.0).max(margin);
            } else {
                tx = tx.clamp(margin, (ov_w - margin).max(margin));
            }
            if ty < margin && f64::from(hy + hh) < ov_h - margin {
                ty = (f64::from(hy + hh) + 46.0).min(ov_h - margin);
            } else {
                ty = ty.clamp(margin, (ov_h - margin).max(margin));
            }
        }
        let scan_bounds = self.target_bounds.map(|[x, y, w, h]| {
            [
                (x - overlay_rect[0]) as f32,
                (y - overlay_rect[1]) as f32,
                w as f32,
                h as f32,
            ]
        });
        let zone_rect = event
            .zone_rect
            .map(|r| resolve_rect(event.space, r, overlay_rect));
        if highlight_rect.is_some()
            && dock_slot.is_none()
            && let (Some(target), Some(home)) = (self.target_bounds, self.exterior_dock)
        {
            let left = f64::from(target[0] - overlay_rect[0]);
            let right = left + f64::from(target[2]);
            let right_space = f64::from(overlay_rect[2]) - right;
            if right_space > 0.0 {
                tx = right + right_space * 0.5;
            } else if left > 0.0 {
                tx = left * 0.5;
            } else {
                ty = home[1];
            }
        }
        let rubber_band_from = event.rubber_band_from.map(|[rx, ry]| {
            let (px, py) = resolve_point(event.space, rx, ry, overlay_rect);
            [px as f32, py as f32]
        });
        let handoff_from = event.handoff_from.filter(|_| !on_rim).map(|[hx, hy]| {
            let (px, py) = resolve_point(event.space, hx, hy, overlay_rect);
            [px as f32, py as f32]
        });
        let mut latch_anchor = event.latch_anchor.map(|[lx, ry]| {
            let (px, py) = resolve_point(event.space, lx, ry, overlay_rect);
            [px as f32, py as f32]
        });
        if let Some(slot) = dock_slot {
            if self.is_desktop_stage {
                let [dx, dy] = compute_smart_desktop_perch(
                    overlay_rect[2],
                    overlay_rect[3],
                    self.dpi,
                    slot.slot_index,
                    self.foreground_rect_local,
                    None,
                );
                tx = dx;
                ty = dy;
                latch_anchor = None;
            } else {
                let ([dx, dy], dlatch) = compute_header_dock_px(
                    overlay_rect[2],
                    overlay_rect[3],
                    self.dpi,
                    overlay_rect[2] >= 1800 && overlay_rect[3] >= 1000,
                    slot.slot_index,
                    slot.resting,
                );
                tx = dx;
                ty = dy;
                latch_anchor = Some(dlatch);
                if let Some([x, y]) = self.exterior_dock {
                    tx = x - f64::from(slot.slot_index) * 36.0;
                    ty = y;
                    latch_anchor = None;
                }
            }
        }
        let look_at = event.look_at.map(|[lx, ly]| {
            let (px, py) = resolve_point(event.effective_look_at_space(), lx, ly, overlay_rect);
            [px as f32, py as f32]
        });
        let path_points: Vec<[f64; 2]> = event
            .path
            .iter()
            .map(|&[px, py]| {
                let (rx, ry) = resolve_point(event.space, px, py, overlay_rect);
                [rx, ry]
            })
            .collect();
        let path_duration = event
            .path_duration_ms
            .map_or(0.0, |ms| (ms as f32) / 1000.0);
        let pointer_cue = PointerCue::resolve(
            event.tool,
            event.signal.as_ref().and_then(|s| s.modifier.as_deref()),
            event.signal.as_ref().map(|s| s.impression),
        );
        let pulse_requested = !reduced_motion
            && (event.tool == SwarmCursorTool::Click
                || matches!(
                    event.effect,
                    SwarmCursorEffect::Pulse | SwarmCursorEffect::KeyCombo
                ));
        let new_pulse = |x: f64, y: f64| PulseWave {
            point: look_at.unwrap_or([x as f32, y as f32]),
            rect: highlight_rect,
            cue: pointer_cue,
            age_secs: 0.0,
            started: now,
        };
        let cue_age = event.gesture_age_secs.unwrap_or(0.0).max(0.0);
        event.gesture = event
            .gesture
            .filter(|g| g.is_sustained() || cue_age < GESTURE_DURATION_SECS);
        let progress_ramp_duration = event
            .progress_duration_ms
            .map_or(0.0, |ms| (ms as f32) / 1000.0);

        if let Some(cursor) = self.cursors.get_mut(&event.agent_id) {
            // Snapshot the pre-mutation activity state so an unchanged planned projection can
            // be told apart from a real new cue / work update without waking a sleeping body.
            let trigger_pulse = pulse_requested
                && (!planned
                    || !cursor.pulse_requested
                    || cursor.pointer_cue != pointer_cue
                    || cursor.tool != event.tool
                    || cursor.highlight_rect != highlight_rect
                    || cursor.look_at != look_at
                    || (look_at.is_none()
                        && highlight_rect.is_none()
                        && (cursor.target_x != tx || cursor.target_y != ty)));
            cursor.pulse_requested = pulse_requested;
            cursor.pointer_cue = pointer_cue;
            let prev_gesture = cursor.gesture;
            let prev_tool = cursor.tool;
            let prev_verb = cursor.verb.clone();
            let prev_detail = cursor.detail.clone();
            let prev_mood = cursor.mood;
            cursor.merge_age = None;
            cursor.follow_slot = follow_slot;
            cursor.rim_slot = rim_slot;
            cursor.on_rim = on_rim;
            if on_rim {
                cursor.verb = None;
                cursor.detail = None;
                cursor.look_at = None;
                cursor.handoff_from = None;
            }
            let next_activity = sustained_activity(event.effect);
            if event.effect == SwarmCursorEffect::Scan {
                cursor.scan_bounds = highlight_rect.or(scan_bounds);
            }
            cursor.scan.update(
                event.effect == SwarmCursorEffect::Scan,
                suppress_scan
                    || event.effect != SwarmCursorEffect::Scan
                        && (event.tool != SwarmCursorTool::Pointer
                            || event.effect != SwarmCursorEffect::None),
                now,
            );
            cursor.scan_progress = cursor.scan.progress(now);
            cursor.activity = if cursor.scan_progress.is_some() {
                SwarmCursorEffect::Scan
            } else {
                next_activity
            };
            cursor.name = name;
            if event.role.is_some() {
                cursor.role = event.role;
            }
            if event.color.is_some() || imp_color_rgb.is_some() {
                cursor.rgb = rgb;
            }
            let resetting_to_idle = event.mood == Some(SwarmGoopMood::Idle);
            cursor.tool = event.tool;
            if resetting_to_idle {
                cursor.verb = event.verb;
                cursor.detail = event.detail;
                cursor.detail_opacity = if cursor.detail.is_some() { 1.0 } else { 0.0 };
                cursor.target_progress = event.progress;
                if cursor.target_progress.is_none() {
                    cursor.display_progress = 0.0;
                    cursor.progress_ramp_duration = 0.0;
                }
            } else {
                if event.verb.is_some() {
                    cursor.verb = event.verb;
                }
                if event.detail.is_some() {
                    cursor.detail = event.detail;
                    cursor.detail_updated_at = now;
                    cursor.detail_opacity = 1.0;
                }
                if let Some(target_ramp) = event.progress_target {
                    let start_p = event.progress.unwrap_or(cursor.display_progress);
                    cursor.display_progress = start_p;
                    cursor.progress_start = start_p;
                    cursor.target_progress = Some(target_ramp);
                    cursor.progress_ramp_elapsed = 0.0;
                    cursor.progress_ramp_duration = progress_ramp_duration.max(0.15);
                } else if event.progress.is_some() {
                    cursor.target_progress = event.progress;
                    cursor.progress_ramp_duration = 0.0;
                }
            }
            cursor.keys = event.keys;
            // Desktop-pet expressions: a new gesture restarts its clock; a sleep gesture
            // latches until the producer replaces it or the session goes away.
            if let Some(gesture) = event.gesture {
                cursor.gesture = Some(gesture);
                // The planner sends the cue's current age on every replan. Preserve it so an
                // unrelated snapshot refresh does not restart a gesture from zero; a fresh cue
                // (or a deliberate repeat of the same gesture) arrives with age ~0.
                cursor.gesture_age = cue_age;
                cursor.asleep = gesture == BuddyGesture::Sleep;
                // Restart the entrance pop only for a fresh Wake cue (age ~0). A replan
                // carries the original cue with a later age and must not replay the pop.
                if !reduced_motion && gesture == BuddyGesture::Wake && cue_age < 0.05 {
                    cursor.wake_pop_age = 0.0;
                }
            } else if cursor.gesture.is_some_and(|g| !g.is_sustained())
                && cursor.gesture_age >= GESTURE_DURATION_SECS
            {
                cursor.gesture = None;
            }
            if let Some(text) = event.bubble.clone() {
                // A cue is identified by its producer start (age ~0 on a fresh cue), not by
                // its text: repeating "Ready" must start a fresh bubble even while the first
                // fades, and a replan of an old cue must not revive a bubble already cleared.
                let cue_age = event
                    .bubble_age_secs
                    .or(event.gesture_age_secs)
                    .unwrap_or(0.0)
                    .max(0.0);
                let is_fresh_cue = cue_age < 0.05;
                let is_same_cue = cursor.bubble.as_deref() == Some(text.as_str());
                if is_fresh_cue || !is_same_cue {
                    cursor.bubble_age = cue_age;
                }
                cursor.bubble = Some(text);
            }
            if path_points.len() >= 2 && path_duration > 0.0 {
                cursor.path_points = path_points;
                cursor.path_elapsed = 0.0;
                cursor.path_duration = path_duration;
                cursor.target_x = cursor.path_points[0][0];
                cursor.target_y = cursor.path_points[0][1];
            } else {
                cursor.path_points.clear();
                cursor.path_duration = 0.0;
                cursor.target_x = tx;
                cursor.target_y = ty;
            }
            let highlight_changed = match (cursor.highlight_rect, highlight_rect) {
                (None, Some(_)) => true,
                (Some(prev), Some(next)) => {
                    (prev[0] - next[0]).abs()
                        + (prev[1] - next[1]).abs()
                        + (prev[2] - next[2]).abs()
                        + (prev[3] - next[3]).abs()
                        > 6.0
                }
                _ => false,
            };
            if highlight_changed || (trigger_pulse && highlight_rect.is_some()) {
                cursor.highlight_age_secs = 0.0;
            }
            cursor.highlight_rect = highlight_rect;
            if zone_rect.is_some() {
                cursor.zone_rect = zone_rect;
            }
            cursor.rubber_band_from = rubber_band_from;
            if handoff_from.is_some() {
                cursor.handoff_from = handoff_from;
                cursor.handoff_age_secs = 0.0;
            }
            if let Some(mood) = event.mood {
                if mood == SwarmGoopMood::Happy && cursor.mood != SwarmGoopMood::Happy {
                    cursor.celebrate_age = 0.0;
                }
                if (cursor.mood == SwarmGoopMood::Idle
                    && matches!(mood, SwarmGoopMood::Look | SwarmGoopMood::Work))
                    || (mood == SwarmGoopMood::Look && cursor.mood != SwarmGoopMood::Look)
                {
                    cursor.wake_pop_age = 0.0;
                }
                cursor.mood = mood;
            }
            // Wake and restart the idle clock only on real activity for this companion: a fresh
            // cue, new work, or a status change. An unchanged planned projection of a sleeping
            // body must not wake it or keep resetting its idle timer before it can doze off.
            // This check runs after the mood assignment above so a Work/Look transition counts.
            let fresh_cue = event
                .gesture_age_secs
                .or(event.bubble_age_secs)
                .is_some_and(|age| age.max(0.0) < 0.05);
            let gesture_changed = prev_gesture != cursor.gesture;
            let state_changed = prev_tool != cursor.tool
                || prev_verb.as_deref() != cursor.verb.as_deref()
                || prev_detail.as_deref() != cursor.detail.as_deref()
                || prev_mood != cursor.mood;
            if fresh_cue || gesture_changed || state_changed {
                cursor.idle_secs = 0.0;
                cursor.asleep = false;
            }
            if let Some(crown) = event.crown {
                cursor.crown = crown;
            }
            cursor.dock_slot = dock_slot;
            cursor.perch_y = None;
            cursor.latch_anchor = latch_anchor;
            if planned || look_at.is_some() || dock_slot.is_some() {
                cursor.look_at = look_at;
            }
            if let Some(radius) = event.radius {
                cursor.target_radius = (radius * imp_radius_scale).clamp(9.0, 56.0);
            } else if imp_override.and_then(|ov| ov.radius_scale).is_some() {
                let base = if cursor.parent_id.is_some() {
                    self.skin.swarm_split.sub_agent_radius
                } else {
                    self.skin.swarm_split.mother_radius
                };
                cursor.target_radius = (base * imp_radius_scale).clamp(9.0, 56.0);
            }
            if event.parent_id.is_some() {
                cursor.parent_id = event.parent_id;
            }
            if let Some(sig) = event.signal {
                if sig.impression == SwarmCursorImpression::Done && event.mood.is_none() {
                    if cursor.mood != SwarmGoopMood::Happy {
                        cursor.celebrate_age = 0.0;
                    }
                    cursor.mood = SwarmGoopMood::Happy;
                } else if sig.impression == SwarmCursorImpression::Warn && event.mood.is_none() {
                    cursor.mood = SwarmGoopMood::Warn;
                }
                cursor.signal = Some(sig);
            }
            cursor.last_event_at = now;
            cursor.ttl = ttl;
            cursor.lifecycle_bound = false;
            if cursor.form != form {
                cursor.form_age = Duration::ZERO;
                cursor.form_started = now;
                cursor.form = form;
            }
            if reduced_motion {
                cursor.wake_pop_age = 10.0;
                cursor.celebrate_age = 12.0;
            }
            cursor.reduced_motion = reduced_motion;
            cursor.opacity = 1.0;
            if trigger_pulse {
                cursor.pulse = Some(new_pulse(cursor.target_x, cursor.target_y));
            } else if reduced_motion
                || cursor
                    .highlight_rect
                    .is_some_and(|rect| cursor.pulse.is_some_and(|p| p.rect != Some(rect)))
            {
                cursor.pulse = None;
            }
        } else {
            // When splitting out of a Mother companion (`parent_id`), spawn at Mother's
            // live position so spring + pairwise `smin` physically peels the sub-agent off!
            let parent_origin = event
                .parent_id
                .as_deref()
                .and_then(|pid| self.cursors.get(pid))
                .filter(|_| !on_rim)
                .map(|mother| (mother.x, mother.y));
            let (init_x, init_y, goal_x, goal_y) = if path_points.len() >= 2 && path_duration > 0.0
            {
                let (sx, sy) = parent_origin.unwrap_or((path_points[0][0], path_points[0][1]));
                (sx, sy, path_points[0][0], path_points[0][1])
            } else if let Some((px, py)) = parent_origin {
                (px, py, tx, ty)
            } else if let Some([hx, hy]) = handoff_from {
                let max_x = (overlay_rect[2].max(64) - 24) as f64;
                let max_y = (overlay_rect[3].max(64) - 24) as f64;
                (
                    f64::from(hx).clamp(24.0, max_x),
                    f64::from(hy).clamp(24.0, max_y),
                    tx,
                    ty,
                )
            } else {
                (tx, ty, tx, ty)
            };
            let init_progress = event.progress.unwrap_or(0.0);
            let target_progress = event.progress_target.or(event.progress);
            let ramp_dur = if event.progress_target.is_some() {
                progress_ramp_duration.max(0.15)
            } else {
                0.0
            };
            let default_radius = if event.parent_id.is_some() {
                self.skin.swarm_split.sub_agent_radius
            } else {
                self.skin.swarm_split.mother_radius
            };
            let init_mood =
                event
                    .mood
                    .unwrap_or_else(|| match event.signal.as_ref().map(|s| s.impression) {
                        Some(SwarmCursorImpression::Done) => SwarmGoopMood::Happy,
                        Some(SwarmCursorImpression::Warn) => SwarmGoopMood::Warn,
                        Some(SwarmCursorImpression::Idle) | None => SwarmGoopMood::Idle,
                        Some(_) => SwarmGoopMood::Work,
                    });
            let init_subd = target_subd_ratio(
                event.signal.as_ref(),
                init_mood,
                self.skin.geometry.subd_idle,
                self.skin.geometry.subd_work,
            );
            let base_radius =
                (event.radius.unwrap_or(default_radius) * imp_radius_scale).clamp(9.0, 56.0);
            // Split-out "budding": a child born from its parent starts as a tiny droplet
            // inside the parent body and springs up to full size while flying away.
            let spawn_radius = if parent_origin.is_some() || handoff_from.is_some() {
                base_radius * 0.32
            } else {
                base_radius
            };
            let mut scan = ScanSweep::default();
            scan.update(event.effect == SwarmCursorEffect::Scan, suppress_scan, now);
            self.cursors.insert(
                event.agent_id.clone(),
                ActiveSwarmCursor {
                    form,
                    form_started: now,
                    form_age: Duration::ZERO,
                    reduced_motion,
                    agent_id: event.agent_id,
                    name,
                    role: event.role,
                    rgb,
                    tool: event.tool,
                    verb: event.verb,
                    detail: event.detail,
                    target_progress,
                    progress_start: init_progress,
                    progress_ramp_elapsed: 0.0,
                    progress_ramp_duration: ramp_dur,
                    display_progress: init_progress,
                    keys: event.keys,
                    gesture: event.gesture,
                    gesture_age: cue_age,
                    bubble: event.bubble.clone(),
                    bubble_age: 0.0,
                    idle_secs: 0.0,
                    asleep: event.gesture == Some(BuddyGesture::Sleep),
                    petted_age: 10.0,
                    last_pointer: None,
                    petting_travel: 0.0,
                    x: init_x,
                    y: init_y,
                    vx: 0.0,
                    vy: 0.0,
                    target_x: goal_x,
                    target_y: goal_y,
                    path_points: if path_points.len() >= 2 && path_duration > 0.0 {
                        path_points
                    } else {
                        Vec::new()
                    },
                    path_elapsed: 0.0,
                    path_duration: if path_duration > 0.0 {
                        path_duration
                    } else {
                        0.0
                    },
                    highlight_rect,
                    highlight_age_secs: 0.0,
                    zone_rect,
                    rubber_band_from,
                    handoff_from,
                    handoff_age_secs: 0.0,
                    trail: VecDeque::with_capacity(MAX_TRAIL_POINTS),
                    pulse: pulse_requested.then(|| new_pulse(goal_x, goal_y)),
                    pointer_cue,
                    pulse_requested,
                    last_event_at: now,
                    detail_updated_at: now,
                    ttl,
                    lifecycle_bound: false,
                    opacity: 1.0,
                    detail_opacity: 1.0,
                    anim_phase: 0.0,
                    elapsed_secs: 0.0,
                    mood: init_mood,
                    crown: event.crown.unwrap_or(SwarmGoopCrown::None),
                    latch_anchor,
                    look_at,
                    goop_radius: spawn_radius,
                    target_radius: base_radius,
                    parent_id: event.parent_id,
                    signal: event.signal,
                    subd_ratio: init_subd,
                    look_dx: 0.0,
                    look_dy: 0.15,
                    blink_timer: 0.0,
                    celebrate_age: if reduced_motion { 12.0 } else { 0.0 },
                    wake_pop_age: if reduced_motion { 10.0 } else { 0.0 },
                    peak_dash_speed: 0.0,
                    landing_squash_age: 10.0,
                    was_tethered: latch_anchor.is_some(),
                    snap_droplet: None,
                    dock_slot,
                    perch_y: None,
                    hover_fade: 1.0,
                    merge_age: None,
                    follow_slot,
                    rim_slot,
                    on_rim,
                    activity: if scan.progress(now).is_some() {
                        SwarmCursorEffect::Scan
                    } else {
                        sustained_activity(event.effect)
                    },
                    scan_bounds: highlight_rect.or(scan_bounds),
                    scan_progress: scan.progress(now),
                    scan,
                    rest: RestMotion::default(),
                },
            );
        }
    }

    /// Session-owned companions remain attached until their owner removes them.
    #[cfg(test)]
    pub(crate) fn apply_planned_event(
        &mut self,
        event: SwarmCursorEvent,
        bounds: [i32; 4],
        now: Instant,
    ) {
        self.apply_presented_event(event, bounds, now, BodyForm::Skin);
    }

    pub(super) fn apply_presented_event(
        &mut self,
        event: SwarmCursorEvent,
        bounds: [i32; 4],
        now: Instant,
        form: BodyForm,
    ) {
        let id = event.agent_id.clone();
        let clear_signal = event.signal.is_none();
        let clear_gesture = event.gesture.is_none();
        let clear_bubble = event.bubble.is_none();
        self.update_body(event, bounds, now, form, true);
        if let Some(cursor) = self.cursors.get_mut(&id) {
            cursor.lifecycle_bound = true;
            if clear_signal {
                cursor.signal = None;
            }
            // A planned snapshot is authoritative: an expired cue arrives with no gesture or
            // bubble, so drop the local copy instead of animating a stale expression. Only wake
            // when a real gesture was cleared; an idle body that dozed off on its own has no
            // gesture and must stay asleep across unchanged snapshot projections.
            if clear_gesture && cursor.gesture.take().is_some() {
                cursor.asleep = false;
            }
            if clear_bubble {
                cursor.bubble = None;
                cursor.bubble_age = 0.0;
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.cursors.clear();
    }

    /// Advance autonomous paths, progress ramps, spring physics, trails, pulses, and TTL fade.
    #[allow(dead_code)]
    pub(crate) fn step(&mut self, dt_secs: f32, now: Instant) {
        self.step_interactive(dt_secs, now, None, 96, false, None);
    }

    /// Interactive step that also re-anchors header-docked companions on live window
    /// resize/maximize and ghost-fades/dodges companions when the human cursor approaches.
    pub(crate) fn step_interactive(
        &mut self,
        dt_secs: f32,
        now: Instant,
        overlay_rect: Option<[i32; 4]>,
        dpi: u32,
        is_maximized: bool,
        local_mouse: Option<[f32; 2]>,
    ) {
        self.dpi = dpi;
        let sim_dt = dt_secs.clamp(0.001, 0.25);
        let dt = f64::from(sim_dt);
        let dpi_scale = (f32::from(dpi.clamp(96, 384) as u16) / 96.0).clamp(1.0, 4.0);
        let spring_omega = f64::from(self.skin.motion.spring_omega.clamp(8.0, 48.0));
        let blink_interval = self.skin.motion.blink_interval_secs;
        let pet = self.skin.pet.clone();
        let mut expired = Vec::new();
        let positions: BTreeMap<String, (f64, f64, f32)> = self
            .cursors
            .iter()
            .map(|(id, c)| (id.clone(), (c.x, c.y, c.goop_radius)))
            .collect();

        for (id, cursor) in &mut self.cursors {
            // Keep proximity avoidance and ghosting. A stationed task never
            // treats unrelated pointer travel as its target or a petting cue.
            let task_docked = cursor.on_rim || cursor.dock_slot.is_some_and(|slot| !slot.resting);
            let portrait = matches!(cursor.form, BodyForm::Portrait(_));
            let pointer_reactions = !task_docked && !portrait && !cursor.reduced_motion;
            cursor.form_age = now.saturating_duration_since(cursor.form_started);
            cursor.scan_progress = cursor.scan.progress(now);
            if cursor.activity == SwarmCursorEffect::Scan && cursor.scan_progress.is_none() {
                cursor.activity = SwarmCursorEffect::None;
            }
            cursor.rest.advance(
                RestContext::resolve(
                    cursor.mood,
                    cursor.tool,
                    cursor.activity,
                    cursor.signal.as_ref().map(|signal| signal.impression),
                ),
                sim_dt,
            );
            if !cursor.reduced_motion {
                cursor.anim_phase = (cursor.anim_phase + sim_dt * 3.0) % std::f32::consts::TAU;
                cursor.elapsed_secs += sim_dt;
            }
            cursor.wake_pop_age = if cursor.reduced_motion {
                10.0
            } else {
                (cursor.wake_pop_age + sim_dt).min(10.0)
            };

            // Desktop-pet clocks: gesture, speech bubble, idle / sleep, petting.
            cursor.gesture_age = (cursor.gesture_age + sim_dt).min(60.0);
            cursor.bubble_age = (cursor.bubble_age + sim_dt).min(60.0);
            cursor.petted_age = (cursor.petted_age + sim_dt).min(60.0);
            // Transient expression cleanup applies regardless of autonomous pet behavior:
            // a producer gesture must still stop after its duration when pet.enabled=false.
            if cursor.bubble_age >= BUBBLE_HOLD_SECS + BUBBLE_FADE_SECS {
                cursor.bubble = None;
            }
            if cursor.gesture.is_some_and(|g| !g.is_sustained())
                && cursor.gesture_age >= GESTURE_DURATION_SECS
            {
                cursor.gesture = None;
            }
            if pet.enabled {
                cursor.idle_secs = (cursor.idle_secs + sim_dt).min(3_600.0);
                let resting = cursor.mood == SwarmGoopMood::Idle && cursor.merge_age.is_none();
                if pet.sleep_after_secs > 0.0
                    && resting
                    && cursor.idle_secs >= pet.sleep_after_secs
                    && cursor.gesture.is_none()
                {
                    cursor.asleep = true;
                } else if !resting || cursor.gesture.is_some() {
                    cursor.asleep = false;
                }
                // Petting: rubbing the pointer back and forth across the body.
                if pet.react_to_petting && pointer_reactions {
                    let body_r = cursor.goop_radius * 1.25;
                    let inside = local_mouse.is_some_and(|[mx, my]| {
                        (mx - cursor.x as f32).hypot(my - cursor.y as f32) <= body_r
                    });
                    let travelled = match (local_mouse, cursor.last_pointer) {
                        (Some([mx, my]), Some([px, py])) if inside => (mx - px).hypot(my - py),
                        _ => 0.0,
                    };
                    cursor.last_pointer = local_mouse;
                    cursor.petting_travel =
                        (cursor.petting_travel * (-5.0 * sim_dt).exp() + travelled).min(400.0);
                    if inside && cursor.petting_travel >= PETTING_SPEED_PX * 0.12 {
                        cursor.petted_age = 0.0;
                        cursor.asleep = false;
                        cursor.idle_secs = 0.0;
                    }
                } else {
                    cursor.last_pointer = None;
                }
            }
            if cursor.highlight_rect.is_some() {
                cursor.highlight_age_secs = (cursor.highlight_age_secs + sim_dt).min(10.0);
            } else {
                cursor.highlight_age_secs = 0.0;
            }

            // Merge-back: glide into the parent body, shrink to a droplet, then dissolve.
            if let Some(age) = cursor.merge_age.as_mut() {
                *age += sim_dt;
                let parent = cursor
                    .parent_id
                    .as_deref()
                    .and_then(|pid| positions.get(pid));
                match parent {
                    Some(&(px, py, _)) if *age < MERGE_DURATION_SECS => {
                        cursor.target_x = px;
                        cursor.target_y = py;
                        cursor.dock_slot = None;
                        cursor.target_radius = (cursor.target_radius * 0.3).max(6.0);
                        cursor.last_event_at = now;
                    }
                    _ => {
                        expired.push(id.clone());
                        continue;
                    }
                }
            }

            if cursor.on_rim
                && cursor.merge_age.is_none()
                && let (Some(slot), Some(bounds)) = (cursor.rim_slot, overlay_rect)
            {
                [cursor.target_x, cursor.target_y] = super::placement::peer_station(
                    bounds,
                    self.target_bounds,
                    self.exterior_dock,
                    slot,
                    dpi,
                );
            }
            // Helper sub-agents without their own target orbit the parent's live work point,
            // so the whole team gathers where the operation happens (never parked in the header).
            if cursor.merge_age.is_none()
                && let Some(slot) = cursor.follow_slot
                && let Some(&(px, py, pr)) = cursor
                    .parent_id
                    .as_deref()
                    .and_then(|pid| positions.get(pid))
            {
                const ORBIT_ANGLES_DEG: [f32; 6] = [140.0, 40.0, 195.0, -15.0, 100.0, 80.0];
                let base =
                    ORBIT_ANGLES_DEG[usize::from(slot.saturating_sub(1)) % ORBIT_ANGLES_DEG.len()];
                let wobble = if cursor.reduced_motion {
                    0.0
                } else {
                    (cursor.elapsed_secs * 0.9 + f32::from(slot)).sin() * 6.0
                };
                let ang = (base + wobble).to_radians();
                let dist = f64::from((pr * 2.7).max(34.0) + cursor.goop_radius);
                cursor.target_x = px + f64::from(ang.cos()) * dist;
                cursor.target_y = py + f64::from(ang.sin()) * dist;
                cursor.dock_slot = None;
                cursor.latch_anchor = None;
            }

            // Dynamically re-anchor header-docked companions whenever window bounds / maximize
            // state changes, and politely dodge aside if the human mouse approaches!
            cursor.perch_y = None;
            if let (Some(slot), Some(bounds)) = (cursor.dock_slot, overlay_rect) {
                if self.is_desktop_stage {
                    let [mut dx, dy] = compute_smart_desktop_perch(
                        bounds[2],
                        bounds[3],
                        dpi,
                        slot.slot_index,
                        self.foreground_rect_local,
                        local_mouse,
                    );
                    if !cursor.reduced_motion
                        && let Some([mx, my]) = local_mouse
                    {
                        let dist = (mx - dx as f32).hypot(my - dy as f32);
                        let dodge_r = 92.0 * dpi_scale;
                        if dist < dodge_r {
                            let strength = (1.0 - dist / dodge_r).clamp(0.0, 1.0);
                            let delta_x = mx - dx as f32;
                            let dir = if delta_x.abs() < 10.0 * dpi_scale {
                                if cursor.x >= f64::from(mx) { 1.0 } else { -1.0 }
                            } else if delta_x >= 0.0 {
                                -1.0
                            } else {
                                1.0
                            };
                            let shift = f64::from(dir * strength * 30.0 * dpi_scale);
                            let min_x = f64::from(44.0 * dpi_scale);
                            let max_x = f64::from((bounds[2] as f32 - 44.0 * dpi_scale).max(48.0));
                            dx = (dx + shift).clamp(min_x, max_x);
                        }
                    }
                    cursor.target_x = dx;
                    cursor.target_y = dy;
                    cursor.latch_anchor = None;
                } else {
                    let ([mut dx, dy], mut dlatch) = compute_header_dock_px(
                        bounds[2],
                        bounds[3],
                        dpi,
                        is_maximized,
                        slot.slot_index,
                        slot.resting,
                    );
                    if !cursor.reduced_motion
                        && let Some([mx, my]) = local_mouse
                    {
                        let dist = (mx - dx as f32).hypot(my - dy as f32);
                        let dodge_r = 92.0 * dpi_scale;
                        if dist < dodge_r {
                            let strength = (1.0 - dist / dodge_r).clamp(0.0, 1.0);
                            let delta_x = mx - dx as f32;
                            let dir = if delta_x.abs() < 10.0 * dpi_scale {
                                // Hysteresis deadzone prevents left-right oscillation under RDP mouse jitter
                                if cursor.x >= f64::from(mx) { 1.0 } else { -1.0 }
                            } else if delta_x >= 0.0 {
                                -1.0
                            } else {
                                1.0
                            };
                            let shift = f64::from(dir * strength * 30.0 * dpi_scale);
                            let min_x = f64::from(44.0 * dpi_scale);
                            let max_x = f64::from((bounds[2] as f32 - 40.0 * dpi_scale).max(48.0));
                            dx = (dx + shift).clamp(min_x, max_x);
                            dlatch[0] = dx as f32;
                        }
                    }
                    cursor.target_x = dx;
                    cursor.target_y = dy;
                    cursor.latch_anchor = Some(dlatch);
                    if let Some([x, y]) = self.exterior_dock {
                        cursor.target_x =
                            x - f64::from(slot.slot_index) * 36.0 * f64::from(dpi_scale);
                        cursor.target_y = y;
                        cursor.latch_anchor = None;
                        if let Some(target) = self.target_bounds {
                            let top = (target[1] - bounds[1]) as f32;
                            if y < f64::from(top) {
                                cursor.perch_y = Some(top);
                            }
                        }
                    }
                }
            }

            // Advance autonomous multi-waypoint path if active
            if cursor.path_points.len() >= 2 && cursor.path_duration > 0.0 {
                cursor.path_elapsed = (cursor.path_elapsed + sim_dt).min(cursor.path_duration);
                let frac = (cursor.path_elapsed / cursor.path_duration).clamp(0.0, 1.0);
                // Smoothstep easing for organic human-like glide along path
                let eased = frac * frac * (3.0 - 2.0 * frac);
                let seg_f = eased * ((cursor.path_points.len() - 1) as f32);
                let idx = (seg_f.floor() as usize).min(cursor.path_points.len() - 2);
                let local_t = f64::from(seg_f - (idx as f32));
                let a = cursor.path_points[idx];
                let b = cursor.path_points[idx + 1];
                cursor.target_x = a[0] + (b[0] - a[0]) * local_t;
                cursor.target_y = a[1] + (b[1] - a[1]) * local_t;
                // Keep cursor alive while its autonomous path is actively running
                if cursor.path_elapsed < cursor.path_duration {
                    cursor.last_event_at = now;
                }
            }

            // Critically-damped spring integration (exact analytical step, configurable omega)
            let prev_x = cursor.x;
            let prev_y = cursor.y;
            let exp_factor = (-spring_omega * dt).exp();
            let dx = cursor.x - cursor.target_x;
            let dy = cursor.y - cursor.target_y;
            let new_dx = (dx + (cursor.vx + spring_omega * dx) * dt) * exp_factor;
            let new_dy = (dy + (cursor.vy + spring_omega * dy) * dt) * exp_factor;
            cursor.vx =
                (cursor.vx - spring_omega * (cursor.vx + spring_omega * dx) * dt) * exp_factor;
            cursor.vy =
                (cursor.vy - spring_omega * (cursor.vy + spring_omega * dy) * dt) * exp_factor;
            cursor.x = cursor.target_x + new_dx;
            cursor.y = cursor.target_y + new_dy;
            if cursor.reduced_motion {
                cursor.x = cursor.target_x;
                cursor.y = cursor.target_y;
                cursor.vx = 0.0;
                cursor.vy = 0.0;
                cursor.goop_radius = cursor.target_radius;
            }

            // Track high-speed dash -> settle transition for cute landing squash (`1.18 × 0.85`).
            let step_spd = ((cursor.x - prev_x).hypot(cursor.y - prev_y) as f32) / sim_dt;
            let cur_spd = (cursor.vx as f32)
                .hypot(cursor.vy as f32)
                .max(step_spd * 0.5);
            if cursor.reduced_motion {
                cursor.peak_dash_speed = 0.0;
                cursor.landing_squash_age = 10.0;
            } else if cur_spd > 130.0 {
                cursor.peak_dash_speed = cursor.peak_dash_speed.max(cur_spd);
                cursor.landing_squash_age = 10.0;
            } else if cursor.peak_dash_speed > 130.0 && cur_spd < 85.0 {
                cursor.landing_squash_age = 0.0;
                cursor.peak_dash_speed = 0.0;
            } else if cursor.landing_squash_age < 1.0 {
                cursor.landing_squash_age = (cursor.landing_squash_age + sim_dt).min(10.0);
            }

            // Smooth autonomous progress ramp OR frame-rate-independent exponential progress blend
            if let Some(target_p) = cursor.target_progress {
                if cursor.progress_ramp_duration > 0.0 {
                    cursor.progress_ramp_elapsed =
                        (cursor.progress_ramp_elapsed + sim_dt).min(cursor.progress_ramp_duration);
                    let u = (cursor.progress_ramp_elapsed / cursor.progress_ramp_duration)
                        .clamp(0.0, 1.0);
                    let eased = u * u * (3.0 - 2.0 * u);
                    cursor.display_progress =
                        cursor.progress_start + (target_p - cursor.progress_start) * eased;
                } else {
                    let blend = exp_smooth(12.0, sim_dt);
                    cursor.display_progress += (target_p - cursor.display_progress) * blend;
                }
            }

            // Record motion trail sample when moving noticeably
            let speed_sq = cursor.vx * cursor.vx + cursor.vy * cursor.vy;
            if speed_sq > 600.0 {
                let should_push = cursor.trail.back().is_none_or(|last| {
                    let tx = cursor.x as f32 - last.x;
                    let ty = cursor.y as f32 - last.y;
                    tx * tx + ty * ty >= 30.0
                });
                if should_push {
                    if cursor.trail.len() >= MAX_TRAIL_POINTS {
                        cursor.trail.pop_front();
                    }
                    cursor.trail.push_back(TrailSample {
                        x: cursor.x as f32,
                        y: cursor.y as f32,
                        age_secs: 0.0,
                    });
                }
            }
            for sample in &mut cursor.trail {
                sample.age_secs += sim_dt;
            }
            while cursor.trail.front().is_some_and(|s| s.age_secs > 0.42) {
                cursor.trail.pop_front();
            }

            // Smoothly morph Voxy SubD corner ratio & dynamic radius toward active targets!
            let goal_subd = target_subd_ratio(
                cursor.signal.as_ref(),
                cursor.mood,
                self.skin.geometry.subd_idle,
                self.skin.geometry.subd_work,
            );
            let subd_blend = exp_smooth(10.0, sim_dt);
            cursor.subd_ratio += (goal_subd - cursor.subd_ratio) * subd_blend;
            cursor.goop_radius += (cursor.target_radius - cursor.goop_radius) * subd_blend;
            if cursor.mood == SwarmGoopMood::Happy {
                cursor.celebrate_age = if cursor.reduced_motion {
                    12.0
                } else {
                    (cursor.celebrate_age + sim_dt).min(12.0)
                };
            } else {
                cursor.celebrate_age = 0.0;
            }

            // Advance organic companion eye gaze, natural blink, and edge-peel snap droplet
            if !cursor.reduced_motion && blink_interval > 0.25 {
                cursor.blink_timer = (cursor.blink_timer + sim_dt) % blink_interval;
            } else {
                cursor.blink_timer = 0.0;
            }
            let (goal_lx, goal_ly) = if cursor.asleep {
                // Asleep: eyes closed, head drooping gently.
                (0.0, 0.30)
            } else if cursor.petted_age < PETTING_DURATION_SECS {
                // Being petted: lean into the hand with a blissful squint.
                let lean = (cursor.petted_age * 9.0).sin() * 0.22;
                (lean, -0.10)
            } else if cursor.tool == SwarmCursorTool::Type {
                // Rhythmic slight down-forward gaze while typing into an input field
                let sway = (cursor.anim_phase * 2.4).sin() * 0.26;
                if let Some([lx, ly]) = cursor.look_at {
                    let ddx = lx - cursor.x as f32;
                    let ddy = ly - cursor.y as f32;
                    let len = ddx.hypot(ddy);
                    if len > 12.0 {
                        (ddx / len, (ddy / len).max(0.18))
                    } else {
                        (sway, 0.42)
                    }
                } else {
                    (sway, 0.42)
                }
            } else if let Some([lx, ly]) = cursor.look_at
                && (lx - cursor.x as f32).hypot(ly - cursor.y as f32) > 12.0
            {
                let ddx = lx - cursor.x as f32;
                let ddy = ly - cursor.y as f32;
                let len = ddx.hypot(ddy).max(1.0);
                (ddx / len, ddy / len)
            } else {
                let spd = (cursor.vx as f32).hypot(cursor.vy as f32);
                if spd > 18.0 {
                    ((cursor.vx as f32) / spd, (cursor.vy as f32) / spd)
                } else if pet.gaze_follows_cursor
                    && pointer_reactions
                    && let Some([mx, my]) = local_mouse
                {
                    // Naturally track the live cursor when resting or observing in place!
                    let ddx = mx - cursor.x as f32;
                    let ddy = my - cursor.y as f32;
                    let len = ddx.hypot(ddy);
                    if len > 4.0 {
                        let reach = (len / (160.0 * dpi_scale)).clamp(0.18, 1.0);
                        ((ddx / len) * reach, (ddy / len) * reach)
                    } else {
                        (0.0, 0.08)
                    }
                } else if !cursor.reduced_motion
                    && pet.idle_look_around
                    && cursor.idle_secs > LOOK_AROUND_AFTER_SECS
                {
                    // Bored idle: glance left and right instead of staring ahead.
                    let glance = (cursor.idle_secs * 0.9).sin();
                    let lift = (cursor.idle_secs * 0.37).cos() * 0.18;
                    (glance * 0.62, 0.06 + lift)
                } else {
                    ((cursor.anim_phase * 0.45).sin() * 0.24, 0.12)
                }
            };
            let gaze_blend = if cursor.reduced_motion {
                1.0
            } else {
                exp_smooth(14.0, sim_dt)
            };
            cursor.look_dx += (goal_lx - cursor.look_dx) * gaze_blend;
            cursor.look_dy += (goal_ly - cursor.look_dy) * gaze_blend;

            if let Some([ax, ay]) = cursor.latch_anchor {
                let dist = (cursor.x as f32 - ax).hypot(cursor.y as f32 - ay);
                let snap_threshold = cursor.goop_radius * 4.6;
                let is_tethered = dist < snap_threshold;
                if cursor.was_tethered && !is_tethered {
                    // Just snapped free from window edge: spawn a tiny trailing goo droplet!
                    let mx = ax + (cursor.x as f32 - ax) * 0.58;
                    let my = ay + (cursor.y as f32 - ay) * 0.58;
                    cursor.snap_droplet = Some([mx, my, cursor.goop_radius * 0.24, 0.0]);
                }
                cursor.was_tethered = is_tethered;
            }
            if let Some(ref mut drop) = cursor.snap_droplet {
                drop[3] += sim_dt;
                let drop_blend = exp_smooth(4.0, sim_dt);
                // Gentle drift toward the Goop while shrinking away
                drop[0] += (cursor.x as f32 - drop[0]) * drop_blend;
                drop[1] += (cursor.y as f32 - drop[1]) * drop_blend;
                if drop[3] >= 0.55 {
                    cursor.snap_droplet = None;
                }
            }

            // Wall time prevents suspended windows from replaying a stale impact.
            if let Some(pulse) = &mut cursor.pulse {
                pulse.age_secs = now.saturating_duration_since(pulse.started).as_secs_f32();
                if cursor.reduced_motion || pulse.beat_age() >= CLICK_SECS {
                    cursor.pulse = None;
                }
            }

            // Advance handoff arc fade
            if cursor.handoff_from.is_some() {
                cursor.handoff_age_secs += sim_dt;
                if cursor.handoff_age_secs >= HANDOFF_DURATION_SECS {
                    cursor.handoff_from = None;
                }
            }

            // Auto-fade detail comment gently after 2.6s
            let detail_age = now
                .saturating_duration_since(cursor.detail_updated_at)
                .as_secs_f32();
            cursor.detail_opacity = if detail_age <= 2.6 {
                1.0
            } else {
                (1.0 - (detail_age - 2.6) / 0.6).clamp(0.0, 1.0)
            };

            // Human pointer proximity ghost-fade: gently turn translucent glass (18% alpha)
            // when the user hovers over a header-docked or idle companion (Mode B/C yield).
            // Actively operating agents stay crisp and readable even when CUA places the OS
            // cursor on the exact element they are clicking or dragging!
            let allow_hover_ghost =
                cursor.dock_slot.is_some() || cursor.mood == SwarmGoopMood::Idle;
            let goal_hover_fade = if allow_hover_ghost && let Some([mx, my]) = local_mouse {
                let cx = cursor.x as f32;
                let cy = cursor.y as f32;
                let body_dist = (mx - cx).hypot(my - cy);
                let pill_dx = (mx - cx).abs() - 64.0 * dpi_scale;
                let pill_dy = (my - (cy + 34.0 * dpi_scale)).abs() - 20.0 * dpi_scale;
                let pill_dist = if cursor.mood != SwarmGoopMood::Idle {
                    pill_dx.max(0.0).hypot(pill_dy.max(0.0))
                } else {
                    f32::INFINITY
                };
                let near = body_dist.min(pill_dist);
                let inner_r = 36.0 * dpi_scale;
                let outer_r = 108.0 * dpi_scale;
                if near <= inner_r {
                    0.18
                } else if near < outer_r {
                    let t = (near - inner_r) / (outer_r - inner_r);
                    0.18 + 0.82 * (t * t * (3.0 - 2.0 * t))
                } else {
                    1.0
                }
            } else {
                1.0
            };
            let fade_speed = if goal_hover_fade < cursor.hover_fade {
                18.0
            } else {
                8.0
            };
            cursor.hover_fade +=
                (goal_hover_fade - cursor.hover_fade) * exp_smooth(fade_speed, sim_dt);

            // Cursor TTL fade-out combined with live pointer hover-fade
            let idle = now.saturating_duration_since(cursor.last_event_at);
            let ttl_opacity = if !cursor.lifecycle_bound && idle > cursor.ttl {
                let past = idle.saturating_sub(cursor.ttl).as_secs_f32();
                let op = (1.0 - past / FADE_OUT_SECS).clamp(0.0, 1.0);
                if op <= 0.001 {
                    expired.push(id.clone());
                }
                op
            } else {
                1.0
            };
            cursor.opacity = (ttl_opacity * cursor.hover_fade).clamp(0.0, 1.0);
            if let Some(age) = cursor.merge_age {
                let t = (age / MERGE_DURATION_SECS).clamp(0.0, 1.0);
                cursor.opacity *= 1.0 - t * t;
            }
        }

        for id in expired {
            self.cursors.remove(&id);
        }
    }

    /// Classify the scene's current animation demand so the overlay loop can run
    /// at full smoothness during active motion and throttle or skip frames when idle.
    #[must_use]
    pub(crate) fn motion_demand(
        &self,
        now: Instant,
        has_animated_border: bool,
        motion_sheet_active: bool,
    ) -> MotionDemand {
        if self.cursors.is_empty() {
            return MotionDemand::Quiescent;
        }
        let mut all_settled = true;
        let mut all_static = !has_animated_border;
        for c in self.cursors.values() {
            let one_shot_done = matches!(c.form, BodyForm::Portrait(Pose::Success | Pose::Failed))
                && c.form_age >= Duration::from_secs(2);
            let spring_moving = (c.x - c.target_x).abs() > 0.4
                || (c.y - c.target_y).abs() > 0.4
                || c.vx.abs() > 3.0
                || c.vy.abs() > 3.0;
            let path_active = c.path_points.len() >= 2 && c.path_elapsed < c.path_duration;
            let decorative_fx = !c.reduced_motion
                && (c.pulse.is_some()
                    || !c.trail.is_empty()
                    || c.handoff_from.is_some()
                    || c.snap_droplet.is_some()
                    || c.wake_pop_age < 0.85
                    || c.landing_squash_age < 0.55
                    || c.petted_age < PETTING_DURATION_SECS
                    || (c.highlight_rect.is_some() && c.highlight_age_secs < ENTER_SECS)
                    || (self.skin.pet.gestures && c.gesture.is_some_and(|g| !g.is_sustained()))
                    || (c.mood == SwarmGoopMood::Happy && c.celebrate_age < 2.2));
            // A review laser can be the only moving element. Keep burst
            // demand until its final row has been cleared on the next tick.
            let fx_active = c.merge_age.is_some()
                || c.scan_progress.is_some()
                || decorative_fx
                || c.bubble.is_some()
                || (c.goop_radius - c.target_radius).abs() > 0.25
                || c.target_progress
                    .is_some_and(|p| (p - c.display_progress).abs() > 0.005)
                || (c.hover_fade > 0.19 && c.hover_fade < 0.99)
                || (c.detail_opacity > 0.01 && c.detail_opacity < 0.99)
                || (!c.lifecycle_bound && now.saturating_duration_since(c.last_event_at) > c.ttl);
            let sheet_animating = motion_sheet_active
                && !c.reduced_motion
                && !one_shot_done
                && matches!(c.form, BodyForm::Portrait(_) | BodyForm::Partner(_));
            let active_tool = !c.reduced_motion
                && c.mood != SwarmGoopMood::Idle
                && !matches!(c.tool, SwarmCursorTool::Pointer | SwarmCursorTool::Click);

            if spring_moving || path_active || fx_active || sheet_animating || active_tool {
                return MotionDemand::Burst;
            }
            let body_static = c.reduced_motion || (one_shot_done && !c.asleep);
            if !body_static {
                all_static = false;
            }
            if !body_static && c.follow_slot.is_some() {
                all_settled = false;
            }
        }
        if all_settled && all_static {
            MotionDemand::Quiescent
        } else {
            MotionDemand::Ambient
        }
    }
}

/// Resolve overlapping pill bounding boxes via fast O(N^2) 2D repulsion (4 iterations, < 5us for N<=32).
pub(crate) fn resolve_pill_repulsion(
    rects: &mut [[i32; 4]],
    canvas_w: i32,
    canvas_h: i32,
    pad: i32,
    reserved_right: i32,
) {
    resolve_pill_repulsion_with_obstacles(rects, &[], canvas_w, canvas_h, pad, reserved_right);
}

/// Resolve pill-to-pill AND pill-to-fixed-obstacle (e.g., Dynamic Island / HUD) collisions.
pub(crate) fn resolve_pill_repulsion_with_obstacles(
    rects: &mut [[i32; 4]],
    obstacles: &[[i32; 4]],
    canvas_w: i32,
    canvas_h: i32,
    pad: i32,
    reserved_right: i32,
) {
    let n = rects.len();
    if n == 0 || (n == 1 && obstacles.is_empty()) {
        return;
    }
    let min_x = 10;
    let max_right = (canvas_w - reserved_right - 10).max(200);
    let min_y = if obstacles.is_empty() { 54 } else { 10 };
    let max_bottom = (canvas_h - 16).max(160);

    for _ in 0..4 {
        let mut any_overlap = false;
        // 1. Push pills clear of fixed obstacles (Dynamic Island, HUD pill)
        for rect in rects.iter_mut() {
            for &obs in obstacles {
                if obs[2] <= 0 || obs[3] <= 0 {
                    continue;
                }
                let ox = (rect[0] + rect[2] + pad).min(obs[0] + obs[2] + pad) - rect[0].max(obs[0]);
                let oy = (rect[1] + rect[3] + pad).min(obs[1] + obs[3] + pad) - rect[1].max(obs[1]);
                if ox > 0 && oy > 0 {
                    any_overlap = true;
                    // Prefer pushing below a top obstacle if there is room, else horizontally clear
                    let below_y = obs[1] + obs[3] + pad;
                    if oy <= ox + 20 && below_y + rect[3] <= max_bottom {
                        rect[1] = below_y;
                    } else if rect[0] + rect[2] / 2 < obs[0] + obs[2] / 2 {
                        rect[0] = obs[0] - rect[2] - pad;
                    } else {
                        rect[0] = obs[0] + obs[2] + pad;
                    }
                }
            }
        }
        // 2. Pairwise pill-to-pill repulsion
        for i in 0..n {
            for j in (i + 1)..n {
                let a = rects[i];
                let b = rects[j];
                let ox = (a[0] + a[2] + pad).min(b[0] + b[2] + pad) - a[0].max(b[0]);
                let oy = (a[1] + a[3] + pad).min(b[1] + b[3] + pad) - a[1].max(b[1]);
                if ox > 0 && oy > 0 {
                    any_overlap = true;
                    // Prefer vertical separation to preserve left-to-right 3D alignment
                    if oy <= ox + 28 {
                        let push = (oy + 1) / 2;
                        if a[1] <= b[1] {
                            rects[i][1] -= push;
                            rects[j][1] += push;
                        } else {
                            rects[i][1] += push;
                            rects[j][1] -= push;
                        }
                    } else {
                        let push = (ox + 1) / 2;
                        if a[0] <= b[0] {
                            rects[i][0] -= push;
                            rects[j][0] += push;
                        } else {
                            rects[i][0] += push;
                            rects[j][0] -= push;
                        }
                    }
                }
            }
        }
        for r in rects.iter_mut() {
            r[0] = r[0].clamp(min_x, (max_right - r[2]).max(min_x));
            r[1] = r[1].clamp(min_y, (max_bottom - r[3]).max(min_y));
        }
        if !any_overlap {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_companion_walks_beside_controls_and_returns_to_exterior_home() {
        let now = Instant::now();
        let placement = super::super::placement::Placement::floating(
            [900, 640, 520, 280],
            [0, 0, 2360, 1600],
            96,
        );
        let mut scene = SwarmSceneState {
            target_bounds: Some(placement.target),
            exterior_dock: placement.dock,
            ..Default::default()
        };
        let mut resting = base_event("actor", 0.90, 0.07);
        resting.tool = SwarmCursorTool::Pointer;
        resting.mood = Some(SwarmGoopMood::Idle);
        resting.verb = None;
        resting.detail = None;
        resting.progress = None;
        scene.apply_event(resting.clone(), placement.bounds, now);
        let initial = (scene.cursors["actor"].x, scene.cursors["actor"].y);

        let mut click = base_event("actor", 0.5, 0.6);
        click.tool = SwarmCursorTool::Click;
        click.mood = Some(SwarmGoopMood::Work);
        click.highlight_rect = Some([0.1, 0.5, 0.8, 0.15]);
        scene.apply_event(click, placement.bounds, now + Duration::from_millis(20));
        let destination = scene.cursors["actor"].target_x;
        assert!(destination > f64::from(placement.target_local()[2]));
        scene.step(0.08, now + Duration::from_millis(100));
        let moving = &scene.cursors["actor"];
        assert!(moving.x > initial.0 && moving.x < destination);

        scene.apply_event(resting, placement.bounds, now + Duration::from_millis(300));
        assert_eq!(scene.cursors["actor"].target_x, placement.dock.unwrap()[0]);
        assert_eq!(scene.cursors["actor"].target_y, placement.dock.unwrap()[1]);
    }

    #[test]
    fn session_owned_companion_survives_idle_until_explicit_removal() {
        let now = Instant::now();
        let mut scene = SwarmSceneState::default();
        scene.apply_planned_event(base_event("owned", 0.86, 0.06), [0, 0, 1000, 800], now);
        scene.apply_event(base_event("transient", 0.5, 0.5), [0, 0, 1000, 800], now);
        scene.step(0.016, now + Duration::from_secs(30));
        assert!(scene.cursors.contains_key("owned"));
        assert!(!scene.cursors.contains_key("transient"));
        let mut remove = base_event("owned", 0.86, 0.06);
        remove.remove = true;
        scene.apply_planned_event(remove, [100, 50, 1200, 900], now + Duration::from_secs(30));
        scene.step(1.0, now + Duration::from_secs(31));
        assert!(!scene.cursors.contains_key("owned"));
    }

    #[test]
    fn merging_peer_keeps_its_station_through_a_fast_restart() {
        let now = Instant::now();
        let bounds = [0, 0, 520, 280];
        let mut scene = SwarmSceneState::default();
        let mut first = base_event("a", f64::NAN, -1.0);
        first.parent_id = Some("director".into());
        scene.apply_planned_event(base_event("director", 0.9, 0.075), bounds, now);
        scene.apply_planned_event(first.clone(), bounds, now);
        let reserved = scene.cursors["a"].rim_slot.unwrap();
        let mut removal = first.clone();
        removal.remove = true;
        scene.apply_event(removal, bounds, now);
        assert!(scene.cursors["a"].merge_age.is_some());
        let mut second = first.clone();
        second.agent_id = "b".into();
        scene.apply_planned_event(second, bounds, now);
        scene.apply_planned_event(first, bounds, now);
        assert_eq!(scene.cursors["a"].rim_slot, Some(reserved));
        assert_ne!(scene.cursors["a"].rim_slot, scene.cursors["b"].rim_slot);
    }

    fn base_event(id: &str, x: f64, y: f64) -> SwarmCursorEvent {
        SwarmCursorEvent {
            agent_id: id.into(),
            name: Some(id.into()),
            avatar: None,
            color: Some("#7C5CFF".into()),
            window_handle: None,
            space: SwarmCursorSpace::WindowNormalized,
            x,
            y,
            highlight_rect: None,
            zone_rect: None,
            rubber_band_from: None,
            handoff_from: None,
            role: Some("Sculpt".into()),
            tool: SwarmCursorTool::Brush,
            verb: Some("Smooth".into()),
            detail: Some("Moved to target".into()),
            progress: Some(0.5),
            progress_target: None,
            progress_duration_ms: None,
            path: vec![],
            path_duration_ms: None,
            effect: SwarmCursorEffect::Pulse,
            mood: None,
            crown: None,
            latch_anchor: None,
            look_at: None,
            look_at_space: None,
            radius: None,
            parent_id: None,
            signal: None,
            keys: vec![],
            gesture: None,
            gesture_age_secs: None,
            bubble: None,
            bubble_age_secs: None,
            ttl_ms: Some(3000),
            remove: false,
        }
    }

    #[test]
    fn click_uses_independent_aim_and_replans_do_not_replay_it() {
        let mut scene = SwarmSceneState::default();
        let start = Instant::now();
        let bounds = [100, 80, 800, 600];
        let mut event = base_event("hit", 0.75, 0.25);
        event.tool = SwarmCursorTool::Click;
        event.look_at_space = Some(SwarmCursorSpace::ScreenPx);
        event.look_at = Some([220.0, 140.0]);
        event.signal = Some(agent_buddy_protocol::skin::SwarmSignalSlot {
            impression: SwarmCursorImpression::Click,
            modifier: Some("click.double".into()),
            ..Default::default()
        });
        scene.apply_planned_event(event.clone(), bounds, start);
        let later = start + Duration::from_millis(280);
        scene.apply_planned_event(event.clone(), bounds, later);
        scene.step(0.016, later);
        let pulse = scene.cursors["hit"].pulse.unwrap();
        assert_eq!(pulse.point, [120.0, 60.0]);
        assert_eq!(pulse.cue, Some(PointerCue::Double));
        assert!((pulse.beat_age() - 0.1).abs() < 0.001);
        let settled = start + Duration::from_secs(1);
        scene.step(0.016, settled);
        scene.apply_planned_event(event.clone(), bounds, settled);
        assert!(scene.cursors["hit"].pulse.is_none());
        // A direct input event is a distinct click even at the same point.
        scene.apply_event(event, bounds, settled);
        assert_eq!(scene.cursors["hit"].pulse.unwrap().age_secs, 0.0);
    }

    #[test]
    fn reduced_motion_keeps_pointer_semantics_without_a_wave_or_stale_gesture() {
        let mut scene = SwarmSceneState {
            reduced_motion: true,
            ..Default::default()
        };
        let start = Instant::now();
        let mut event = base_event("hit", 0.5, 0.5);
        event.tool = SwarmCursorTool::Click;
        event.gesture = Some(BuddyGesture::Dash);
        event.gesture_age_secs = Some(GESTURE_DURATION_SECS);
        scene.apply_event(event, [0, 0, 400, 300], start);
        scene.step(0.16, start + Duration::from_millis(160));
        let c = &scene.cursors["hit"];
        assert_eq!(c.pointer_cue, Some(PointerCue::Left));
        assert!(c.pulse.is_none() && c.gesture.is_none());
        assert_eq!(c.anim_phase, 0.0);
    }

    #[test]
    fn fast_capture_keeps_scan_visible_without_delaying_the_operation() {
        let mut scene = SwarmSceneState::default();
        let start = Instant::now();
        let mut event = base_event("scan", 0.8, 0.08);
        event.effect = SwarmCursorEffect::Scan;
        event.tool = SwarmCursorTool::Inspect;
        scene.apply_event(event.clone(), [0, 0, 800, 600], start);
        event.effect = SwarmCursorEffect::None;
        event.tool = SwarmCursorTool::Pointer;
        event.mood = Some(SwarmGoopMood::Happy);
        scene.apply_event(event, [0, 0, 800, 600], start + Duration::from_millis(10));
        assert_eq!(scene.cursors["scan"].activity, SwarmCursorEffect::Scan);
        scene.step(0.016, start + Duration::from_millis(1000));
        assert_eq!(scene.cursors["scan"].activity, SwarmCursorEffect::None);
    }

    #[test]
    fn a_real_click_replaces_the_capture_animation_immediately() {
        let mut scene = SwarmSceneState::default();
        let start = Instant::now();
        let mut event = base_event("scan", 0.8, 0.08);
        event.effect = SwarmCursorEffect::Scan;
        scene.apply_event(event.clone(), [0, 0, 800, 600], start);
        event.effect = SwarmCursorEffect::Pulse;
        event.tool = SwarmCursorTool::Click;
        scene.apply_event(event, [0, 0, 800, 600], start + Duration::from_millis(10));
        assert_eq!(scene.cursors["scan"].activity, SwarmCursorEffect::None);
        assert!(scene.cursors["scan"].pulse.is_some());
    }

    #[test]
    fn sub_agent_splits_from_mother_and_morphs_subd_level() {
        let mut scene = SwarmSceneState::default();
        let rect = [0, 0, 1000, 1000];
        let t0 = Instant::now();
        let mother = base_event("mother_voxy", 0.5, 0.2);
        scene.apply_event(mother, rect, t0);

        let mut child = base_event("voxy_smooth", 0.8, 0.6);
        child.parent_id = Some("mother_voxy".into());
        child.signal = Some(SwarmSignalSlot {
            subd_level: Some(0),
            modifier: Some("bevel".into()),
            wireframe: Some(true),
            ..Default::default()
        });
        scene.apply_event(child, rect, t0 + Duration::from_millis(16));
        let c = scene.cursors.get("voxy_smooth").expect("child spawned");
        // Spawned right at Mother Voxy's coordinates for smooth `smin` split!
        assert!((c.x - 500.0).abs() < 1.0 && (c.y - 200.0).abs() < 1.0);
        assert!((c.target_x - 800.0).abs() < 1.0 && (c.target_y - 600.0).abs() < 1.0);
        assert!(
            c.subd_ratio < 0.20,
            "SubD-0 should start crisp, got {}",
            c.subd_ratio
        );

        // Now send Smooth SubD-3 signal and verify corner ratio smoothly rounds up!
        let mut smooth_upd = base_event("voxy_smooth", 0.8, 0.6);
        smooth_upd.signal = Some(SwarmSignalSlot {
            subd_level: Some(3),
            impression: SwarmCursorImpression::Smooth,
            ..Default::default()
        });
        scene.apply_event(smooth_upd, rect, t0 + Duration::from_millis(32));
        for step in 0..30 {
            scene.step(0.016, t0 + Duration::from_millis(48 + step * 16));
        }
        let c_after = scene.cursors.get("voxy_smooth").expect("child alive");
        assert!(
            c_after.subd_ratio > 0.68,
            "SubD-3 should smooth out, got {}",
            c_after.subd_ratio
        );
    }

    #[test]
    fn spring_converges_smoothly_without_overshoot() {
        let mut scene = SwarmSceneState::default();
        let rect = [0, 0, 1000, 1000];
        let t0 = Instant::now();
        let start = base_event("sculptor", 0.1, 0.1);
        scene.apply_event(start.clone(), rect, t0);
        let mut moved = start;
        moved.x = 0.6;
        moved.y = 0.5;
        moved.progress = Some(0.8);
        scene.apply_event(moved, rect, t0);

        for _ in 0..30 {
            scene.step(1.0 / 60.0, t0);
        }
        let cursor = scene.cursors.get("sculptor").expect("cursor exists");
        assert!((cursor.x - 600.0).abs() < 2.0);
        assert!((cursor.y - 500.0).abs() < 2.0);
        assert!(cursor.display_progress > 0.75);
    }

    #[test]
    fn autonomous_path_and_progress_ramp_and_auto_hive_lod() {
        let mut scene = SwarmSceneState::default();
        let rect = [0, 0, 1000, 1000];
        let t0 = Instant::now();
        for i in 0..14 {
            let mut ev = base_event(&format!("agent_{i:02}"), 0.1, 0.2);
            ev.path = vec![[0.1, 0.2], [0.5, 0.4], [0.8, 0.7]];
            ev.path_duration_ms = Some(500);
            ev.progress = Some(0.1);
            ev.progress_target = Some(0.95);
            ev.progress_duration_ms = Some(500);
            scene.apply_event(ev, rect, t0);
        }
        assert_eq!(scene.effective_lod(), SwarmCursorLod::Hive);
        for _ in 0..45 {
            scene.step(1.0 / 60.0, t0);
        }
        let c = scene.cursors.get("agent_00").expect("agent_00");
        assert!((c.x - 800.0).abs() < 4.0);
        assert!((c.y - 700.0).abs() < 4.0);
        assert!(c.display_progress > 0.94);

        let mut pills = vec![
            [300, 300, 200, 44],
            [320, 310, 200, 44],
            [310, 320, 200, 44],
        ];
        resolve_pill_repulsion(&mut pills, 1920, 1080, 6, 0);
        for i in 0..pills.len() {
            for j in (i + 1)..pills.len() {
                let a = pills[i];
                let b = pills[j];
                let ox = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
                let oy = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
                assert!(
                    ox <= 0 || oy <= 0,
                    "pills should not overlap: {a:?} vs {b:?}"
                );
            }
        }
    }

    #[test]
    fn maximized_header_dock_clears_caption_buttons_and_dodges_human_pointer() {
        let mut scene = SwarmSceneState::default();
        let windowed = [100, 80, 1280, 800];
        let maximized = [0, 0, 2948, 1976];
        let t0 = Instant::now();

        let mut lead = base_event("voxy-lead", 0.90, 0.095);
        lead.mood = Some(SwarmGoopMood::Work);
        lead.verb = Some("busy".into());
        lead.detail = Some("Rigging".into());
        lead.progress = Some(0.5);
        scene.apply_event(lead, windowed, t0);

        // Now maximize the DCC window to 2948x1976 @ 144 DPI (1.5x) without sending any new event!
        scene.step_interactive(0.016, t0, Some(maximized), 144, true, None);
        let c_max = scene.cursors.get("voxy-lead").expect("lead exists");
        // Must NOT drift down to 0.095 * 1976 = 188px; must stay in titlebar strip (< 52px)
        // and clear Windows caption buttons (> 210 DIP * 1.5 = 315px from right edge)!
        assert!(
            c_max.target_y < 52.0,
            "maximized header perch must stay in titlebar strip, got y={}",
            c_max.target_y
        );
        assert!(
            c_max.target_x <= 2948.0 - 310.0 && c_max.target_x > 2400.0,
            "maximized header perch must clear caption buttons without drifting inward, got x={}",
            c_max.target_x
        );
        let unhovered_x = c_max.target_x;
        let unhovered_y = c_max.target_y;

        // Move human mouse cursor directly over the docked companion -> must dodge & ghost-fade!
        for _ in 0..20 {
            scene.step_interactive(
                0.016,
                t0,
                Some(maximized),
                144,
                true,
                Some([unhovered_x as f32 + 4.0, unhovered_y as f32]),
            );
        }
        let c_hover = scene.cursors.get("voxy-lead").expect("lead hovered");
        assert!(
            c_hover.opacity < 0.25,
            "human pointer over companion must ghost-fade opacity (<0.25), got {}",
            c_hover.opacity
        );
        assert!(
            (c_hover.target_x - unhovered_x).abs() > 15.0,
            "header-docked companion must politely dodge human pointer"
        );

        // Transition back to resting Idle -> stale verb/detail/progress must clear cleanly!
        let mut idle_ev = base_event("voxy-lead", 0.93, 0.075);
        idle_ev.mood = Some(SwarmGoopMood::Idle);
        idle_ev.verb = None;
        idle_ev.detail = None;
        idle_ev.progress = None;
        scene.apply_event(idle_ev, maximized, t0);
        let c_idle = scene.cursors.get("voxy-lead").expect("lead idle");
        assert!(c_idle.verb.is_none());
        assert!(c_idle.detail.is_none());
        assert!(c_idle.target_progress.is_none());
    }

    #[test]
    fn a_docked_task_ignores_unrelated_pointer_travel_and_progress_preserves_the_pose_clock() {
        use super::super::persona::Pose;
        let bounds = [0, 0, 1400, 900];
        let now = Instant::now();
        let mut ev = base_event("a", 0.9, 0.08);
        ev.mood = Some(SwarmGoopMood::Work);
        let mut scene = SwarmSceneState::default();
        let form = BodyForm::Portrait(Pose::Thinking);
        scene.apply_presented_event(ev.clone(), bounds, now, form);
        for i in 1..=60 {
            scene.step_interactive(
                0.016,
                now + Duration::from_millis(i * 16),
                Some(bounds),
                96,
                false,
                Some([20.0, 840.0]),
            );
        }
        let c = &scene.cursors["a"];
        assert!(c.dock_slot.is_some());
        assert!(c.look_dx.abs() < 0.3 && c.last_pointer.is_none());
        let age = c.form_age;
        assert_eq!(age, Duration::from_millis(960));
        let now = now + age;
        ev.progress = Some(0.7);
        scene.apply_presented_event(ev.clone(), bounds, now, form);
        assert_eq!(scene.cursors["a"].form_age, age);
        scene.apply_presented_event(
            ev.clone(),
            bounds,
            now,
            BodyForm::Partner(agent_buddy_protocol::ToolKind::Mcp),
        );
        assert_eq!(scene.cursors["a"].form_age, Duration::ZERO);
        scene.apply_event(ev, bounds, now);
        assert_eq!(scene.cursors["a"].form, BodyForm::Skin);
    }

    #[test]
    fn eyes_track_cursor_and_active_operating_agent_stays_crisp_under_cursor() {
        let mut scene = SwarmSceneState::default();
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];
        let mut ev = base_event("blender-agent", 0.5, 0.5);
        ev.mood = Some(SwarmGoopMood::Work);
        ev.look_at = None;
        scene.apply_event(ev, bounds, t0);

        // Mouse to the right-bottom of the active agent: eyes must track toward (+x, +y)
        for _ in 0..20 {
            scene.step_interactive(0.016, t0, Some(bounds), 96, false, Some([850.0, 580.0]));
        }
        let c = scene.cursors.get("blender-agent").expect("active agent");
        assert!(
            c.look_dx > 0.35 && c.look_dy > 0.15,
            "eyes must follow mouse cursor, got look=({}, {})",
            c.look_dx,
            c.look_dy
        );

        // Mouse directly on top of an actively operating non-docked agent: must stay crisp!
        for _ in 0..20 {
            scene.step_interactive(0.016, t0, Some(bounds), 96, false, Some([600.0, 450.0]));
        }
        let c2 = scene.cursors.get("blender-agent").expect("active agent");
        assert!(
            c2.opacity > 0.95,
            "active operating agent must not ghost-fade under CUA cursor, got {}",
            c2.opacity
        );
    }

    #[test]
    fn idle_companion_falls_asleep_and_wakes_on_new_work() {
        let mut scene = SwarmSceneState::default();
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];
        let mut ev = base_event("pet", 0.5, 0.5);
        ev.mood = Some(SwarmGoopMood::Idle);
        scene.apply_event(ev, bounds, t0);
        assert!(!scene.cursors["pet"].asleep, "a fresh idle body is awake");

        // Sleep is opt-out and time-based; drive past the configured threshold.
        let sleep_after = scene.skin.pet.sleep_after_secs;
        assert!(sleep_after > 0.5, "sleeping is enabled by default");
        let steps = ((sleep_after + 1.0) / 0.05).ceil() as usize;
        for _ in 0..steps {
            scene.step_interactive(0.05, t0, Some(bounds), 96, false, None);
        }
        let c = scene.cursors.get("pet").expect("pet");
        assert!(c.asleep, "idle body must doze off after {sleep_after}s");

        // Any producer event wakes it back up.
        let mut work = base_event("pet", 0.5, 0.5);
        work.mood = Some(SwarmGoopMood::Work);
        scene.apply_event(work, bounds, t0);
        assert!(!scene.cursors["pet"].asleep, "new work must wake the body");
    }

    #[test]
    fn sleeping_can_be_disabled_by_the_skin() {
        let mut scene = SwarmSceneState::default();
        let mut skin = SwarmSkinSpec::voxy_default();
        skin.pet.sleep_after_secs = 0.0;
        scene.apply_settings(SwarmOverlaySettings {
            skin: Some(skin),
            ..SwarmOverlaySettings::default()
        });
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];
        let mut ev = base_event("pet", 0.5, 0.5);
        ev.mood = Some(SwarmGoopMood::Idle);
        scene.apply_event(ev, bounds, t0);
        for _ in 0..400 {
            scene.step_interactive(0.05, t0, Some(bounds), 96, false, None);
        }
        assert!(
            !scene.cursors["pet"].asleep,
            "sleep_after_secs = 0 must disable sleeping"
        );
    }

    #[test]
    fn rubbing_the_body_pets_it_and_petting_can_be_disabled() {
        let mut scene = SwarmSceneState::default();
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];
        let mut ev = base_event("pet", 0.5, 0.5);
        ev.mood = Some(SwarmGoopMood::Idle);
        scene.apply_event(ev, bounds, t0);
        let home = [scene.cursors["pet"].x as f32, scene.cursors["pet"].y as f32];

        // Rub the pointer back and forth across the body.
        for i in 0..40 {
            let dx = if i % 2 == 0 { 6.0 } else { -6.0 };
            scene.step_interactive(
                0.016,
                t0,
                Some(bounds),
                96,
                false,
                Some([home[0] + dx, home[1]]),
            );
        }
        let c = scene.cursors.get("pet").expect("pet");
        assert!(
            c.petted_age < PETTING_DURATION_SECS,
            "rubbing the body must register as petting, got age {}",
            c.petted_age
        );

        // With petting disabled the same motion does nothing.
        let mut scene2 = SwarmSceneState::default();
        let mut skin = SwarmSkinSpec::voxy_default();
        skin.pet.react_to_petting = false;
        scene2.apply_settings(SwarmOverlaySettings {
            skin: Some(skin),
            ..SwarmOverlaySettings::default()
        });
        let mut ev2 = base_event("pet", 0.5, 0.5);
        ev2.mood = Some(SwarmGoopMood::Idle);
        scene2.apply_event(ev2, bounds, t0);
        for i in 0..40 {
            let dx = if i % 2 == 0 { 6.0 } else { -6.0 };
            scene2.step_interactive(
                0.016,
                t0,
                Some(bounds),
                96,
                false,
                Some([home[0] + dx, home[1]]),
            );
        }
        assert!(
            scene2.cursors["pet"].petted_age >= PETTING_DURATION_SECS,
            "react_to_petting = false must suppress the reaction"
        );
    }

    #[test]
    fn producer_gesture_plays_then_expires_and_bubble_fades() {
        let mut scene = SwarmSceneState::default();
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];
        let mut ev = base_event("pet", 0.5, 0.5);
        ev.mood = Some(SwarmGoopMood::Idle);
        ev.gesture = Some(BuddyGesture::Wave);
        ev.gesture_age_secs = Some(0.0);
        ev.bubble = Some("hello".into());
        scene.apply_event(ev, bounds, t0);

        let c = scene.cursors.get("pet").expect("pet");
        assert_eq!(c.gesture, Some(BuddyGesture::Wave));
        assert_eq!(c.bubble.as_deref(), Some("hello"));

        // A transient gesture stops after its duration.
        let steps = ((GESTURE_DURATION_SECS + 0.3) / 0.05).ceil() as usize;
        for _ in 0..steps {
            scene.step_interactive(0.05, t0, Some(bounds), 96, false, None);
        }
        assert!(
            scene.cursors["pet"].gesture.is_none(),
            "a transient gesture must expire"
        );

        // The bubble outlives the gesture, then fades and is dropped.
        let steps = ((BUBBLE_HOLD_SECS + BUBBLE_FADE_SECS + 0.3) / 0.05).ceil() as usize;
        for _ in 0..steps {
            scene.step_interactive(0.05, t0, Some(bounds), 96, false, None);
        }
        assert!(
            scene.cursors["pet"].bubble.is_none(),
            "a speech bubble must not stick forever"
        );
    }

    #[test]
    fn repeated_same_text_bubble_starts_fresh_and_old_replan_does_not_revive_it() {
        let mut scene = SwarmSceneState::default();
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];

        // A fresh cue carrying "Ready" starts its bubble at age 0.
        let mut first = base_event("pet", 0.5, 0.5);
        first.bubble = Some("Ready".into());
        first.bubble_age_secs = Some(0.0);
        scene.apply_planned_event(first.clone(), bounds, t0);
        assert_eq!(scene.cursors["pet"].bubble_age, 0.0);

        // Repeating the identical text as a NEW cue (age ~0) must restart the fade clock.
        for _ in 0..20 {
            scene.step_interactive(0.05, t0, Some(bounds), 96, false, None);
        }
        assert!(
            scene.cursors["pet"].bubble_age > 0.5,
            "bubble should be fading"
        );
        let mut second = first.clone();
        second.bubble_age_secs = Some(0.0);
        scene.apply_planned_event(second, bounds, t0);
        assert_eq!(
            scene.cursors["pet"].bubble_age, 0.0,
            "a new cue with identical text must start a fresh bubble"
        );
    }

    #[test]
    fn unchanged_planned_projection_does_not_wake_a_sleeping_companion() {
        let mut scene = SwarmSceneState::default();
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];

        // Put the body to sleep with an idle event, then let it doze off.
        let mut idle = base_event("pet", 0.5, 0.5);
        idle.mood = Some(SwarmGoopMood::Idle);
        idle.tool = SwarmCursorTool::Pointer;
        idle.verb = None;
        idle.detail = None;
        idle.effect = SwarmCursorEffect::None;
        idle.gesture = None;
        idle.gesture_age_secs = None;
        idle.bubble = None;
        scene.apply_planned_event(idle.clone(), bounds, t0);
        let sleep_after = scene.skin.pet.sleep_after_secs;
        let steps = ((sleep_after + 1.0) / 0.05).ceil() as usize;
        for _ in 0..steps {
            scene.step_interactive(0.05, t0, Some(bounds), 96, false, None);
        }
        assert!(scene.cursors["pet"].asleep, "body must doze off while idle");
        assert!(scene.cursors["pet"].idle_secs >= sleep_after);

        // Re-projecting the same snapshot (as happens when a different session emits
        // telemetry) must not wake it or restart its idle clock.
        scene.apply_planned_event(idle, bounds, t0);
        assert!(
            scene.cursors["pet"].asleep,
            "an unchanged planned projection must not wake a sleeping companion"
        );
        assert!(scene.cursors["pet"].idle_secs >= sleep_after);
    }

    #[test]
    fn sustained_sleep_gesture_keeps_playing() {
        let mut scene = SwarmSceneState::default();
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];
        let mut ev = base_event("pet", 0.5, 0.5);
        ev.mood = Some(SwarmGoopMood::Idle);
        ev.gesture = Some(BuddyGesture::Sleep);
        scene.apply_event(ev, bounds, t0);
        for _ in 0..200 {
            scene.step_interactive(0.05, t0, Some(bounds), 96, false, None);
        }
        assert_eq!(
            scene.cursors["pet"].gesture,
            Some(BuddyGesture::Sleep),
            "sleep is a resting state and must not expire on its own"
        );
    }

    #[test]
    fn spring_and_smoothing_converge_consistently_at_low_and_high_fps() {
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];
        let mut fast = SwarmSceneState::default();
        let mut slow = SwarmSceneState::default();

        let mut start = base_event("a", 0.2, 0.2);
        start.mood = Some(SwarmGoopMood::Idle);
        fast.apply_planned_event(start.clone(), bounds, t0);
        slow.apply_planned_event(start, bounds, t0);

        let mut move_ev = base_event("a", 0.8, 0.7);
        move_ev.mood = Some(SwarmGoopMood::Work);
        move_ev.progress = Some(0.0);
        move_ev.progress_target = Some(1.0);
        move_ev.progress_duration_ms = Some(600);
        fast.apply_planned_event(move_ev.clone(), bounds, t0);
        slow.apply_planned_event(move_ev, bounds, t0);

        // Advance both by 0.25s total: 15 steps at 60 FPS vs 3 steps at 12 FPS
        for i in 1..=15 {
            fast.step_interactive(
                1.0 / 60.0,
                t0 + Duration::from_secs_f32(i as f32 / 60.0),
                Some(bounds),
                96,
                false,
                None,
            );
        }
        for i in 1..=3 {
            slow.step_interactive(
                1.0 / 12.0,
                t0 + Duration::from_secs_f32(i as f32 / 12.0),
                Some(bounds),
                96,
                false,
                None,
            );
        }

        let cf = &fast.cursors["a"];
        let cs = &slow.cursors["a"];
        assert!(
            (cf.x - cs.x).abs() < 4.0 && (cf.y - cs.y).abs() < 4.0,
            "spring position must match across 60fps ({:.1},{:.1}) and 12fps ({:.1},{:.1})",
            cf.x,
            cf.y,
            cs.x,
            cs.y
        );
        assert!((cf.display_progress - cs.display_progress).abs() < 0.02);
        assert!((cf.subd_ratio - cs.subd_ratio).abs() < 0.02);
    }

    #[test]
    fn motion_demand_distinguishes_burst_ambient_and_quiescent() {
        let t0 = Instant::now();
        let bounds = [0, 0, 1200, 900];
        let mut scene = SwarmSceneState::default();
        assert_eq!(
            scene.motion_demand(t0, false, false),
            MotionDemand::Quiescent
        );

        let mut ev = base_event("actor", 0.5, 0.5);
        ev.mood = Some(SwarmGoopMood::Idle);
        ev.tool = SwarmCursorTool::Pointer;
        ev.effect = SwarmCursorEffect::None;
        scene.apply_planned_event(ev, bounds, t0);
        // Fresh spawn has wake_pop_age < 0.85 -> Burst
        assert_eq!(scene.motion_demand(t0, false, false), MotionDemand::Burst);

        // Settle transient animations -> Ambient
        for _ in 0..30 {
            scene.step_interactive(
                0.05,
                t0 + Duration::from_secs(2),
                Some(bounds),
                96,
                false,
                None,
            );
        }
        assert_eq!(
            scene.motion_demand(t0 + Duration::from_secs(2), false, false),
            MotionDemand::Ambient
        );

        // Reduced motion settled without animated border -> Quiescent
        scene.cursors.get_mut("actor").unwrap().reduced_motion = true;
        assert_eq!(
            scene.motion_demand(t0 + Duration::from_secs(2), false, false),
            MotionDemand::Quiescent
        );
    }

    #[test]
    fn smart_desktop_perch_picks_open_side_margin_and_avoids_top_bottom_and_pointer() {
        // Foreground app occupies left 1280px of a 1920x1040 desktop work area.
        let fg = Some([0, 0, 1280, 1000]);
        let perch = compute_smart_desktop_perch(1920, 1040, 96, 0, fg, None);
        assert!(
            perch[0] > 1280.0 && perch[0] < 1920.0,
            "expected companion to pick open right margin beside foreground app, got {perch:?}"
        );
        assert!(
            perch[1] >= 96.0 && perch[1] <= 360.0,
            "desktop perch must stay below top bar/Dynamic Island and well above bottom taskbar, got {perch:?}"
        );

        // If the human cursor starts right over that open margin, fall back away from cursor.
        let avoided = compute_smart_desktop_perch(1920, 1040, 96, 0, None, Some([1834.0, 208.0]));
        assert!(
            avoided[0] < 400.0,
            "desktop perch should pick opposite shoulder when pointer is near right shoulder, got {avoided:?}"
        );
    }

    #[test]
    fn header_dock_slots_skip_center_dynamic_island_lane_and_pills_avoid_obstacles() {
        let width = 1280;
        let height = 800;
        let island_left = f64::from(width) * 0.5 - 176.0;
        let island_right = f64::from(width) * 0.5 + 176.0;
        for slot in 0..8u8 {
            let ([x, _], _) = compute_header_dock_px(width, height, 96, true, slot, false);
            assert!(
                !(x > island_left && x < island_right),
                "header slot {slot} must not land inside top-center Dynamic Island lane ({island_left}..{island_right}), got x={x}"
            );
        }

        // Fixed obstacle at top-center representing Dynamic Island
        let obstacle = [480, 12, 320, 48];
        let mut pills = vec![[540, 20, 180, 26]];
        resolve_pill_repulsion_with_obstacles(&mut pills, &[obstacle], width, height, 6, 0);
        let p = pills[0];
        let ox = (p[0] + p[2]).min(obstacle[0] + obstacle[2]) - p[0].max(obstacle[0]);
        let oy = (p[1] + p[3]).min(obstacle[1] + obstacle[3]) - p[1].max(obstacle[1]);
        assert!(
            ox <= 0 || oy <= 0,
            "chip {p:?} must be pushed clear of Dynamic Island obstacle {obstacle:?}"
        );
    }
}
