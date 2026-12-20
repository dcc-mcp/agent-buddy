//! Zero-hardcode dynamic design-token loader & `tiny-skia` vector renderer for the
//! **Fold Clay Dango** (`fold` / 折角粘土团子) character family and declarative FX packs.
//!
//! All silhouettes, colors, proportions, layer orders, and FX recipes are loaded dynamically
//! from `voxy-family.v1.json` and `effects.v1.json` with throttled `mtime` hot-reload (500 ms),
//! compiling SVG paths once into cached `tiny_skia::Path` objects for allocation-free 60 fps
//! compositing onto the Windows premultiplied-BGRA32 overlay canvas.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use super::behavior::RestPose;
use agent_buddy_protocol::skin::{SwarmBodyShape, SwarmGoopMood, SwarmSkinSpec};
use serde::Deserialize;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path as SkiaPath,
    PathBuilder, PixmapMut, Point, SpreadMode, Stroke, Transform,
};

#[cfg(windows)]
use super::canvas::Canvas;

const EMBEDDED_FAMILY_JSON: &str = include_str!("../../../design/voxy-family.v1.json");
const EMBEDDED_EFFECTS_JSON: &str = include_str!("../../../design/effects.v1.json");

const HOT_RELOAD_INTERVAL: Duration = Duration::from_millis(500);
const EMBEDDED_PROBE_INTERVAL: Duration = Duration::from_millis(2_000);
const FX_DESIGN_GRID: f32 = 128.0;

thread_local! {
    /// Reusable scratch buffer for `tiny_skia::PixmapMut` so 60fps rendering avoids per-frame
    /// heap allocations when compositing vector characters & FX onto the overlay surface.
    static PIXMAP_SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

// ---------------------------------------------------------------------------
// JSON Schema Deserialization (voxy-family.v1.json & effects.v1.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoxyFamilyDoc {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub version: String,
    #[serde(default = "default_fold_profile")]
    pub default_profile: String,
    #[serde(default)]
    pub roles: BTreeMap<String, RoleToken>,
    #[serde(default)]
    pub palette: BTreeMap<String, String>,
    #[serde(default)]
    pub paint: PaintSection,
    #[serde(default)]
    pub geometry: GeometrySection,
    #[serde(default)]
    pub motion: MotionSection,
    #[serde(default)]
    pub desk: DeskConfig,
    #[serde(default)]
    pub viewfinder: ViewfinderConfig,
    #[serde(default)]
    pub progress_ring: ProgressRingConfig,
    #[serde(default)]
    pub relay_arc: RelayArcConfig,
    #[serde(default)]
    pub motion_blur: MotionBlurConfig,
    #[serde(default)]
    pub relay_portal: RelayPortalConfig,
    #[serde(default)]
    pub node_wire: NodeWireConfig,
    #[serde(default)]
    pub dynamic_island: DynamicIslandConfig,
}

fn default_fold_profile() -> String {
    "fold".to_owned()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleToken {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub label_en: String,
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub primary: String,
    #[serde(default)]
    pub bevel: String,
    #[serde(default)]
    pub shell: String,
    #[serde(default)]
    pub accessory: String,
    #[serde(default = "default_radius_pt")]
    pub radius_pt: f32,
    #[serde(default = "default_seed_silhouette")]
    pub silhouette: String,
    #[serde(default)]
    pub shape_label: String,
    #[serde(default)]
    pub shape_label_en: String,
}

fn default_radius_pt() -> f32 {
    18.0
}

fn default_seed_silhouette() -> String {
    "seed".to_owned()
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintSection {
    #[serde(default)]
    pub fold: BTreeMap<String, String>,
    #[serde(default)]
    pub classic: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometrySection {
    #[serde(default)]
    pub common: CommonGeometry,
    #[serde(default)]
    pub fold: FoldGeometry,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonGeometry {
    #[serde(default = "default_paw_count")]
    pub paw_count: u8,
    #[serde(default = "default_desk_paw_radius")]
    pub desk_paw_radius_r: f32,
    #[serde(default = "default_active_reach")]
    pub active_reach_r: f32,
}

impl Default for CommonGeometry {
    fn default() -> Self {
        Self {
            paw_count: default_paw_count(),
            desk_paw_radius_r: default_desk_paw_radius(),
            active_reach_r: default_active_reach(),
        }
    }
}

fn default_paw_count() -> u8 {
    2
}
fn default_desk_paw_radius() -> f32 {
    0.24
}
fn default_active_reach() -> f32 {
    1.24
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoldGeometry {
    #[serde(default = "default_outline_w")]
    pub outline_width_r: f32,
    #[serde(default = "default_depth_offset")]
    pub depth_offset_r: [f32; 2],
    #[serde(default = "default_eye_offset")]
    pub eye_offset_r: [f32; 2],
    #[serde(default = "default_eye_radii")]
    pub eye_radii_r: [f32; 2],
    #[serde(default = "default_catchlight_offset")]
    pub catchlight_offset_r: [f32; 2],
    #[serde(default = "default_catchlight_r")]
    pub catchlight_radius_r: f32,
    #[serde(default = "default_mouth_offset")]
    pub mouth_offset_r: [f32; 2],
    #[serde(default = "default_mouth_size")]
    pub mouth_size_r: [f32; 2],
    #[serde(default = "default_cheek_offset")]
    pub cheek_offset_r: [f32; 2],
    #[serde(default = "default_cheek_radii")]
    pub cheek_radii_r: [f32; 2],
    #[serde(default = "default_paw_home")]
    pub paw_home_r: [f32; 2],
    #[serde(default = "default_paw_r")]
    pub paw_radius_r: f32,
    #[serde(default = "default_tab_anchor")]
    pub tab_anchor_r: [f32; 2],
    #[serde(default)]
    pub tab_front: String,
    #[serde(default)]
    pub tab_back: String,
    #[serde(default = "default_tack_center")]
    pub tack_center_r: [f32; 2],
    #[serde(default = "default_tack_side")]
    pub tack_side_r: f32,
    #[serde(default = "default_tack_rot")]
    pub tack_rotation_deg: f32,
    #[serde(default = "default_layer_order")]
    pub layer_order: Vec<String>,
    #[serde(default)]
    pub silhouettes: BTreeMap<String, FoldSilhouetteSpec>,
}

impl Default for FoldGeometry {
    fn default() -> Self {
        Self {
            outline_width_r: default_outline_w(),
            depth_offset_r: default_depth_offset(),
            eye_offset_r: default_eye_offset(),
            eye_radii_r: default_eye_radii(),
            catchlight_offset_r: default_catchlight_offset(),
            catchlight_radius_r: default_catchlight_r(),
            mouth_offset_r: default_mouth_offset(),
            mouth_size_r: default_mouth_size(),
            cheek_offset_r: default_cheek_offset(),
            cheek_radii_r: default_cheek_radii(),
            paw_home_r: default_paw_home(),
            paw_radius_r: default_paw_r(),
            tab_anchor_r: default_tab_anchor(),
            tab_front: String::new(),
            tab_back: String::new(),
            tack_center_r: default_tack_center(),
            tack_side_r: default_tack_side(),
            tack_rotation_deg: default_tack_rot(),
            layer_order: default_layer_order(),
            silhouettes: BTreeMap::new(),
        }
    }
}

fn default_outline_w() -> f32 {
    0.035
}
fn default_depth_offset() -> [f32; 2] {
    [-0.07, 0.08]
}
fn default_eye_offset() -> [f32; 2] {
    [0.29, 0.065]
}
fn default_eye_radii() -> [f32; 2] {
    [0.13, 0.17]
}
fn default_catchlight_offset() -> [f32; 2] {
    [0.035, -0.052]
}
fn default_catchlight_r() -> f32 {
    0.035
}
fn default_mouth_offset() -> [f32; 2] {
    [-0.045, 0.26]
}
fn default_mouth_size() -> [f32; 2] {
    [0.15, 0.065]
}
fn default_cheek_offset() -> [f32; 2] {
    [0.41, 0.255]
}
fn default_cheek_radii() -> [f32; 2] {
    [0.105, 0.055]
}
fn default_paw_home() -> [f32; 2] {
    [1.23, 0.55]
}
fn default_paw_r() -> f32 {
    0.18
}
fn default_tab_anchor() -> [f32; 2] {
    [0.56, -0.67]
}
fn default_tack_center() -> [f32; 2] {
    [-0.05, 0.032]
}
fn default_tack_side() -> f32 {
    0.105
}
fn default_tack_rot() -> f32 {
    -39.0
}
fn default_layer_order() -> Vec<String> {
    [
        "depth",
        "shell",
        "milk_face",
        "collar",
        "cheeks",
        "eyes",
        "catchlights",
        "mouth",
        "tab_back",
        "tab_front",
        "square_tack",
        "paws",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoldSilhouetteSpec {
    pub outline: String,
    #[serde(default)]
    pub face_center_r: [f32; 2],
    #[serde(default = "default_face_radii")]
    pub face_radii_r: [f32; 2],
    #[serde(default = "default_tab_anchor")]
    pub tab_anchor_r: [f32; 2],
    #[serde(default)]
    pub landmark: Option<String>,
}

fn default_face_radii() -> [f32; 2] {
    [0.64, 0.64]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionSection {
    #[serde(default = "default_squash_area_range")]
    pub squash_area_range: [f32; 2],
    #[serde(default = "default_standoff")]
    pub standoff_r: f32,
}

impl Default for MotionSection {
    fn default() -> Self {
        Self {
            squash_area_range: default_squash_area_range(),
            standoff_r: default_standoff(),
        }
    }
}

fn default_squash_area_range() -> [f32; 2] {
    [0.94, 1.06]
}
fn default_standoff() -> f32 {
    1.4
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeskConfig {
    #[serde(default = "default_desk_enabled")]
    pub enabled: bool,
    #[serde(default = "default_desk_keyboard_w_r")]
    pub keyboard_width_r: f32,
    #[serde(default = "default_desk_keyboard_h_r")]
    pub keyboard_height_r: f32,
    #[serde(default = "default_desk_mouse_w_r")]
    pub mouse_width_r: f32,
    #[serde(default = "default_desk_mouse_h_r")]
    pub mouse_height_r: f32,
    #[serde(default = "default_desk_surface_color")]
    pub surface_color: String,
    #[serde(default = "default_desk_key_color")]
    pub key_color: String,
    #[serde(default = "default_desk_key_active_alpha")]
    pub key_active_alpha: f32,
    #[serde(default = "default_desk_ink_color")]
    pub ink_color: String,
    #[serde(default = "default_desk_ink_width_px")]
    pub ink_width_px: f32,
    #[serde(default = "default_desk_paw_radius")]
    pub paw_radius_r: f32,
    #[serde(default = "default_desk_paw_ink_width_px")]
    pub paw_ink_width_px: f32,
    #[serde(default = "default_desk_mouse_side")]
    pub mouse_side_front_view: String,
}

impl Default for DeskConfig {
    fn default() -> Self {
        Self {
            enabled: default_desk_enabled(),
            keyboard_width_r: default_desk_keyboard_w_r(),
            keyboard_height_r: default_desk_keyboard_h_r(),
            mouse_width_r: default_desk_mouse_w_r(),
            mouse_height_r: default_desk_mouse_h_r(),
            surface_color: default_desk_surface_color(),
            key_color: default_desk_key_color(),
            key_active_alpha: default_desk_key_active_alpha(),
            ink_color: default_desk_ink_color(),
            ink_width_px: default_desk_ink_width_px(),
            paw_radius_r: default_desk_paw_radius(),
            paw_ink_width_px: default_desk_paw_ink_width_px(),
            mouse_side_front_view: default_desk_mouse_side(),
        }
    }
}

fn default_desk_enabled() -> bool {
    true
}
fn default_desk_keyboard_w_r() -> f32 {
    2.75
}
fn default_desk_keyboard_h_r() -> f32 {
    1.12
}
fn default_desk_mouse_w_r() -> f32 {
    0.72
}
fn default_desk_mouse_h_r() -> f32 {
    0.96
}
fn default_desk_surface_color() -> String {
    "#FFF8E8".to_owned()
}
fn default_desk_key_color() -> String {
    "#E5DCCB".to_owned()
}
fn default_desk_key_active_alpha() -> f32 {
    0.94
}
fn default_desk_ink_color() -> String {
    "#392735".to_owned()
}
fn default_desk_ink_width_px() -> f32 {
    2.2
}
fn default_desk_paw_ink_width_px() -> f32 {
    2.0
}
fn default_desk_mouse_side() -> String {
    "viewer_left".to_owned()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewfinderConfig {
    #[serde(default = "default_vf_stroke_px")]
    pub stroke_px: f32,
    #[serde(default = "default_vf_arm_len_px")]
    pub arm_length_px: f32,
    #[serde(default = "default_vf_dot_radius_px")]
    pub dot_radius_px: f32,
    #[serde(default)]
    pub show_perimeter: bool,
    #[serde(default = "default_vf_leader_alpha")]
    pub leader_line_alpha: f32,
}

impl Default for ViewfinderConfig {
    fn default() -> Self {
        Self {
            stroke_px: default_vf_stroke_px(),
            arm_length_px: default_vf_arm_len_px(),
            dot_radius_px: default_vf_dot_radius_px(),
            show_perimeter: false,
            leader_line_alpha: default_vf_leader_alpha(),
        }
    }
}

fn default_vf_stroke_px() -> f32 {
    2.0
}
fn default_vf_arm_len_px() -> f32 {
    16.0
}
fn default_vf_dot_radius_px() -> f32 {
    2.2
}
fn default_vf_leader_alpha() -> f32 {
    0.42
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressRingConfig {
    #[serde(default = "default_pr_radius_mul")]
    pub radius_mul: f32,
    #[serde(default = "default_pr_stroke_px")]
    pub stroke_px: f32,
    #[serde(default = "default_pr_track_alpha")]
    pub track_alpha: f32,
    #[serde(default = "default_pr_card_min_w")]
    pub card_min_width_px: f32,
}

impl Default for ProgressRingConfig {
    fn default() -> Self {
        Self {
            radius_mul: default_pr_radius_mul(),
            stroke_px: default_pr_stroke_px(),
            track_alpha: default_pr_track_alpha(),
            card_min_width_px: default_pr_card_min_w(),
        }
    }
}

fn default_pr_radius_mul() -> f32 {
    1.62
}
fn default_pr_stroke_px() -> f32 {
    3.4
}
fn default_pr_track_alpha() -> f32 {
    0.24
}
fn default_pr_card_min_w() -> f32 {
    176.0
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayArcConfig {
    #[serde(default = "default_ra_stroke_max_px")]
    pub stroke_max_px: f32,
    #[serde(default = "default_ra_glow_alpha")]
    pub glow_alpha: f32,
    #[serde(default = "default_ra_trail_steps")]
    pub trail_steps: usize,
    #[serde(default = "default_ra_badge_radius_px")]
    pub badge_radius_px: f32,
}

impl Default for RelayArcConfig {
    fn default() -> Self {
        Self {
            stroke_max_px: default_ra_stroke_max_px(),
            glow_alpha: default_ra_glow_alpha(),
            trail_steps: default_ra_trail_steps(),
            badge_radius_px: default_ra_badge_radius_px(),
        }
    }
}

fn default_ra_stroke_max_px() -> f32 {
    4.2
}
fn default_ra_glow_alpha() -> f32 {
    0.34
}
fn default_ra_trail_steps() -> usize {
    28
}
fn default_ra_badge_radius_px() -> f32 {
    11.5
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionBlurConfig {
    #[serde(default = "default_mb_enabled")]
    pub enabled: bool,
    #[serde(default = "default_mb_afterimage_count")]
    pub afterimage_count: usize,
    #[serde(default = "default_mb_stretch_factor")]
    pub stretch_factor: f32,
    #[serde(default = "default_mb_squash_factor")]
    pub squash_factor: f32,
    #[serde(default = "default_mb_afterimage_alpha")]
    pub afterimage_alpha: f32,
    #[serde(default = "default_mb_wind_streaks")]
    pub wind_streaks: usize,
    #[serde(default)]
    pub show_tether_line: bool,
}

impl Default for MotionBlurConfig {
    fn default() -> Self {
        Self {
            enabled: default_mb_enabled(),
            afterimage_count: default_mb_afterimage_count(),
            stretch_factor: default_mb_stretch_factor(),
            squash_factor: default_mb_squash_factor(),
            afterimage_alpha: default_mb_afterimage_alpha(),
            wind_streaks: default_mb_wind_streaks(),
            show_tether_line: false,
        }
    }
}

fn default_mb_enabled() -> bool {
    true
}
fn default_mb_afterimage_count() -> usize {
    4
}
fn default_mb_stretch_factor() -> f32 {
    1.48
}
fn default_mb_squash_factor() -> f32 {
    0.72
}
fn default_mb_afterimage_alpha() -> f32 {
    0.42
}
fn default_mb_wind_streaks() -> usize {
    3
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayPortalConfig {
    #[serde(default = "default_rp_portal_radius_r")]
    pub portal_radius_r: f32,
    #[serde(default = "default_rp_afterimage_count")]
    pub afterimage_count: usize,
    #[serde(default = "default_rp_sparkle_count")]
    pub sparkle_count: usize,
    #[serde(default)]
    pub show_long_arc: bool,
}

impl Default for RelayPortalConfig {
    fn default() -> Self {
        Self {
            portal_radius_r: default_rp_portal_radius_r(),
            afterimage_count: default_rp_afterimage_count(),
            sparkle_count: default_rp_sparkle_count(),
            show_long_arc: false,
        }
    }
}

fn default_rp_portal_radius_r() -> f32 {
    1.15
}
fn default_rp_afterimage_count() -> usize {
    3
}
fn default_rp_sparkle_count() -> usize {
    4
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeWireConfig {
    #[serde(default = "default_nw_enabled")]
    pub enabled: bool,
    #[serde(default = "default_nw_catenary_sag_px")]
    pub catenary_sag_px: f32,
    #[serde(default = "default_nw_socket_radius_px")]
    pub socket_radius_px: f32,
    #[serde(default = "default_nw_stroke_px")]
    pub stroke_px: f32,
    #[serde(default = "default_nw_pulse_count")]
    pub pulse_count: usize,
    #[serde(default = "default_nw_show_pinch_paws")]
    pub show_pinch_paws: bool,
}

impl Default for NodeWireConfig {
    fn default() -> Self {
        Self {
            enabled: default_nw_enabled(),
            catenary_sag_px: default_nw_catenary_sag_px(),
            socket_radius_px: default_nw_socket_radius_px(),
            stroke_px: default_nw_stroke_px(),
            pulse_count: default_nw_pulse_count(),
            show_pinch_paws: default_nw_show_pinch_paws(),
        }
    }
}

fn default_nw_enabled() -> bool {
    true
}
fn default_nw_catenary_sag_px() -> f32 {
    28.0
}
fn default_nw_socket_radius_px() -> f32 {
    7.5
}
fn default_nw_stroke_px() -> f32 {
    3.0
}
fn default_nw_pulse_count() -> usize {
    3
}
fn default_nw_show_pinch_paws() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DynamicIslandConfig {
    #[serde(default = "default_di_enabled")]
    pub enabled: bool,
    #[serde(default = "default_di_top_margin_px")]
    pub top_margin_px: f32,
    #[serde(default = "default_di_compact_width_px")]
    pub compact_width_px: f32,
    #[serde(default = "default_di_expanded_width_px")]
    pub expanded_width_px: f32,
    #[serde(default = "default_di_pill_height_px")]
    pub pill_height_px: f32,
    #[serde(default = "default_di_corner_radius_px")]
    pub corner_radius_px: f32,
    #[serde(default)]
    pub show_inline_workstation_card: bool,
    /// Where the Dynamic Island may appear:
    /// - `"global_only"`: only on the Desktop Stage (never per-window)
    /// - `"global_or_maximized"` (default): Desktop Stage OR a single maximized app window
    ///   (never on tiled 2x2 quadrants or floating utility windows like Notepad)
    /// - `"all"`: legacy opt-in allowing any window
    #[serde(default = "default_di_scope")]
    pub scope: String,
    /// Which high-level event classes earn a Dynamic Island (`orchestration`, `long_progress`,
    /// `timeline_scrub`, `warn`, `all`). Local interactions (`Type`, `Click`/`Viewfinder`,
    /// `NodeWire`, `Relay`, `Gizmo`, `Inspect`) use their own dedicated local visual cues.
    #[serde(default = "default_di_triggers")]
    pub triggers: Vec<String>,
}

impl Default for DynamicIslandConfig {
    fn default() -> Self {
        Self {
            enabled: default_di_enabled(),
            top_margin_px: default_di_top_margin_px(),
            compact_width_px: default_di_compact_width_px(),
            expanded_width_px: default_di_expanded_width_px(),
            pill_height_px: default_di_pill_height_px(),
            corner_radius_px: default_di_corner_radius_px(),
            show_inline_workstation_card: false,
            scope: default_di_scope(),
            triggers: default_di_triggers(),
        }
    }
}

impl DynamicIslandConfig {
    /// Whether this overlay surface is permitted to render a Dynamic Island.
    #[must_use]
    pub fn allows_surface(&self, is_desktop_stage: bool, is_maximized: bool) -> bool {
        if !self.enabled {
            return false;
        }
        match self.scope.trim().to_ascii_lowercase().as_str() {
            "global_only" | "desktop_only" => is_desktop_stage,
            "all" | "any" => true,
            _ => is_desktop_stage || is_maximized,
        }
    }

    /// Whether a specific high-level trigger category is enabled in JSON policy.
    #[must_use]
    pub fn has_trigger(&self, name: &str) -> bool {
        self.triggers
            .iter()
            .any(|t| t.eq_ignore_ascii_case("all") || t.eq_ignore_ascii_case(name))
    }
}

fn default_di_enabled() -> bool {
    true
}
fn default_di_top_margin_px() -> f32 {
    14.0
}
fn default_di_compact_width_px() -> f32 {
    168.0
}
fn default_di_expanded_width_px() -> f32 {
    310.0
}
fn default_di_pill_height_px() -> f32 {
    42.0
}
fn default_di_corner_radius_px() -> f32 {
    21.0
}
fn default_di_scope() -> String {
    "global_or_maximized".to_owned()
}
fn default_di_triggers() -> Vec<String> {
    vec![
        "orchestration".to_owned(),
        "long_progress".to_owned(),
        "timeline_scrub".to_owned(),
        "warn".to_owned(),
    ]
}

// --- effects.v1.json ---

#[derive(Debug, Clone, Deserialize)]
pub struct EffectsPackDoc {
    #[serde(default = "default_fx_ver")]
    pub version: u32,
    #[serde(default)]
    pub effects: Vec<EffectRecipeDoc>,
}

fn default_fx_ver() -> u32 {
    1
}

#[derive(Debug, Clone, Deserialize)]
pub struct EffectRecipeDoc {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub gate: String,
    #[serde(default = "default_fx_anchor")]
    pub anchor: [f32; 2],
    #[serde(default)]
    pub frames: Vec<Vec<FxPrimitiveDoc>>,
}

fn default_fx_anchor() -> [f32; 2] {
    [0.5, 0.5]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FxPrimitiveDoc {
    Path {
        #[serde(default)]
        commands: Vec<Vec<serde_json::Value>>,
        #[serde(default)]
        d: Option<String>,
        #[serde(default)]
        fill: Option<String>,
        #[serde(default)]
        stroke: Option<String>,
        #[serde(default = "default_stroke_w")]
        width: f32,
        #[serde(default = "default_one")]
        opacity: f32,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        #[serde(default)]
        stroke: Option<String>,
        #[serde(default = "default_stroke_w")]
        width: f32,
        #[serde(default = "default_one")]
        opacity: f32,
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
        #[serde(default)]
        fill: Option<String>,
        #[serde(default)]
        stroke: Option<String>,
        #[serde(default = "default_stroke_w")]
        width: f32,
        #[serde(default = "default_one")]
        opacity: f32,
    },
}

fn default_stroke_w() -> f32 {
    2.0
}
fn default_one() -> f32 {
    1.0
}

// ---------------------------------------------------------------------------
// Compiled Runtime Pack (Pre-parsed `tiny_skia::Path`s for 60fps rendering)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CompiledSilhouette {
    pub id: String,
    pub path: SkiaPath,
    pub face_center_r: [f32; 2],
    pub face_radii_r: [f32; 2],
    pub tab_anchor_r: [f32; 2],
}

#[derive(Debug, Clone)]
pub struct CompiledFxPrimitive {
    pub path: SkiaPath,
    pub fill: Option<String>,
    pub stroke: Option<String>,
    pub width: f32,
    pub opacity: f32,
}

#[derive(Debug, Clone)]
pub struct CompiledFxRecipe {
    pub id: String,
    pub gate: String,
    pub anchor: [f32; 2],
    pub frames: Vec<Vec<CompiledFxPrimitive>>,
}

/// Pre-resolved Fold Clay Dango palette for one role (zero per-frame hex parsing or map lookups).
#[derive(Debug, Clone, Copy)]
pub struct ResolvedFoldColors {
    pub ink: (u8, u8, u8),
    pub milk: (u8, u8, u8),
    pub seed_fill: (u8, u8, u8),
    pub seed_depth: (u8, u8, u8),
    pub shell_fill: (u8, u8, u8),
    pub shell_edge: (u8, u8, u8),
    pub depth: (u8, u8, u8),
    pub eye: (u8, u8, u8),
    pub cheek: (u8, u8, u8),
    pub tab_face: (u8, u8, u8),
    pub tab_back: (u8, u8, u8),
    pub tack: (u8, u8, u8),
    pub paw: (u8, u8, u8),
    pub catchlight: (u8, u8, u8),
    pub complete_role_hex: bool,
}

#[derive(Debug, Clone)]
pub struct CompiledDesignPack {
    pub family: VoxyFamilyDoc,
    pub silhouettes: BTreeMap<String, CompiledSilhouette>,
    pub tab_front: Option<SkiaPath>,
    pub tab_back: Option<SkiaPath>,
    pub unit_circle: SkiaPath,
    pub effects: BTreeMap<String, CompiledFxRecipe>,
    pub palette_rgb: BTreeMap<String, (u8, u8, u8)>,
    pub fold_colors_by_role: BTreeMap<String, ResolvedFoldColors>,
    pub default_fold_colors: ResolvedFoldColors,
    pub family_source: Option<PathBuf>,
    pub effects_source: Option<PathBuf>,
}

impl CompiledDesignPack {
    pub fn compile(
        family_json: &str,
        effects_json: &str,
        family_source: Option<PathBuf>,
        effects_source: Option<PathBuf>,
    ) -> Result<Self, String> {
        let family: VoxyFamilyDoc = serde_json::from_str(family_json)
            .map_err(|e| format!("parse voxy-family.v1.json: {e}"))?;
        let effects_doc: EffectsPackDoc = serde_json::from_str(effects_json)
            .map_err(|e| format!("parse effects.v1.json: {e}"))?;

        let mut palette_rgb = BTreeMap::new();
        for (k, v) in &family.palette {
            if let Some(rgb) = parse_hex_color(v) {
                palette_rgb.insert(k.clone(), rgb);
            }
        }

        let mut silhouettes = BTreeMap::new();
        for (name, spec) in &family.geometry.fold.silhouettes {
            let path = parse_svg_path(&spec.outline)
                .map_err(|e| format!("parse fold silhouette '{name}': {e}"))?;
            silhouettes.insert(
                name.clone(),
                CompiledSilhouette {
                    id: name.clone(),
                    path,
                    face_center_r: spec.face_center_r,
                    face_radii_r: spec.face_radii_r,
                    tab_anchor_r: spec.tab_anchor_r,
                },
            );
        }

        let tab_front = if family.geometry.fold.tab_front.trim().is_empty() {
            None
        } else {
            Some(
                parse_svg_path(&family.geometry.fold.tab_front)
                    .map_err(|e| format!("parse fold tabFront: {e}"))?,
            )
        };
        let tab_back = if family.geometry.fold.tab_back.trim().is_empty() {
            None
        } else {
            Some(
                parse_svg_path(&family.geometry.fold.tab_back)
                    .map_err(|e| format!("parse fold tabBack: {e}"))?,
            )
        };

        let mut effects = BTreeMap::new();
        for fx in &effects_doc.effects {
            let mut compiled_frames = Vec::with_capacity(fx.frames.len());
            for (fi, frame) in fx.frames.iter().enumerate() {
                let mut prims = Vec::with_capacity(frame.len());
                for (pi, prim) in frame.iter().enumerate() {
                    let compiled = compile_fx_primitive(prim)
                        .map_err(|e| format!("parse fx '{}' frame[{fi}] prim[{pi}]: {e}", fx.id))?;
                    prims.push(compiled);
                }
                compiled_frames.push(prims);
            }
            effects.insert(
                fx.id.clone(),
                CompiledFxRecipe {
                    id: fx.id.clone(),
                    gate: fx.gate.clone(),
                    anchor: fx.anchor,
                    frames: compiled_frames,
                },
            );
        }

        let unit_circle =
            PathBuilder::from_circle(0.0, 0.0, 1.0).expect("unit circle path must be valid");
        let mut pack = Self {
            family,
            silhouettes,
            tab_front,
            tab_back,
            unit_circle,
            effects,
            palette_rgb,
            fold_colors_by_role: BTreeMap::new(),
            default_fold_colors: ResolvedFoldColors {
                ink: (57, 39, 53),
                milk: (255, 246, 229),
                seed_fill: (255, 246, 229),
                seed_depth: (57, 39, 53),
                shell_fill: (188, 232, 241),
                shell_edge: (22, 185, 230),
                depth: (14, 132, 238),
                eye: (57, 39, 53),
                cheek: (239, 174, 170),
                tab_face: (98, 198, 210),
                tab_back: (70, 87, 133),
                tack: (233, 173, 85),
                paw: (255, 254, 248),
                catchlight: (255, 255, 255),
                complete_role_hex: false,
            },
            family_source,
            effects_source,
        };
        let role_keys: Vec<String> = pack.family.roles.keys().cloned().collect();
        for key in role_keys {
            if let Some(tok) = pack.family.roles.get(&key).cloned() {
                let colors = pack.compute_fold_colors(Some(&tok), None);
                pack.fold_colors_by_role.insert(key, colors);
            }
        }
        pack.default_fold_colors = pack
            .fold_colors_by_role
            .get("lead")
            .copied()
            .unwrap_or_else(|| pack.compute_fold_colors(None, None));
        Ok(pack)
    }

    fn compute_fold_colors(
        &self,
        role_tok: Option<&RoleToken>,
        override_primary: Option<(u8, u8, u8)>,
    ) -> ResolvedFoldColors {
        let complete_role_hex = role_tok.is_some_and(|r| {
            parse_hex_color(&r.primary).is_some()
                && parse_hex_color(&r.bevel).is_some()
                && parse_hex_color(&r.shell).is_some()
        });
        ResolvedFoldColors {
            ink: self.resolve_color_token("contour", role_tok, override_primary),
            milk: self.resolve_color_token("face", role_tok, override_primary),
            seed_fill: self.resolve_color_token("seedFill", role_tok, override_primary),
            seed_depth: self.resolve_color_token("seedDepth", role_tok, override_primary),
            shell_fill: self.resolve_color_token("shellFill", role_tok, override_primary),
            shell_edge: self.resolve_color_token("shellEdge", role_tok, override_primary),
            depth: self.resolve_color_token("depth", role_tok, override_primary),
            eye: self.resolve_color_token("eye", role_tok, override_primary),
            cheek: self.resolve_color_token("cheek", role_tok, override_primary),
            tab_face: self.resolve_color_token("foldFace", role_tok, override_primary),
            tab_back: self.resolve_color_token("foldReverse", role_tok, override_primary),
            tack: self.resolve_color_token("foldFastener", role_tok, override_primary),
            paw: self.resolve_color_token("paw", role_tok, override_primary),
            catchlight: self.resolve_color_token("catchlight", role_tok, override_primary),
            complete_role_hex,
        }
    }

    #[inline]
    fn resolve_fold_colors_fast(
        &self,
        role: Option<&str>,
        role_tok: Option<&RoleToken>,
        override_primary: Option<(u8, u8, u8)>,
    ) -> ResolvedFoldColors {
        let cached = if let Some(raw) = role.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(&c) = self.fold_colors_by_role.get(raw) {
                Some(c)
            } else if raw.bytes().any(|b| b.is_ascii_uppercase()) {
                let lower = raw.to_ascii_lowercase();
                self.fold_colors_by_role.get(&lower).copied()
            } else {
                None
            }
        } else {
            None
        }
        .unwrap_or(self.default_fold_colors);

        if cached.complete_role_hex || override_primary.is_none() {
            cached
        } else {
            self.compute_fold_colors(role_tok, override_primary)
        }
    }

    /// Resolve a role key (`"lead"`, `"model"`, ...) dynamically from `voxy-family.v1.json`.
    pub fn resolve_role(&self, role: Option<&str>) -> Option<&RoleToken> {
        if let Some(raw) = role.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(tok) = self.family.roles.get(raw) {
                return Some(tok);
            }
            if raw.bytes().any(|b| b.is_ascii_uppercase()) {
                let lower = raw.to_ascii_lowercase();
                if let Some(tok) = self.family.roles.get(&lower) {
                    return Some(tok);
                }
            }
        }
        self.family.roles.get("lead")
    }

    /// Resolve any color token (`"$primary"`, `"role.shell"`, `"milk"`, `"#10B981"`) dynamically.
    pub fn resolve_color_token(
        &self,
        token: &str,
        role: Option<&RoleToken>,
        override_primary: Option<(u8, u8, u8)>,
    ) -> (u8, u8, u8) {
        let trimmed = token.trim();
        if let Some(hex) = parse_hex_color(trimmed) {
            return hex;
        }
        let clean = trimmed.strip_prefix('$').unwrap_or(trimmed);
        // Check `paint.fold` indirection (e.g. `shellFill` -> `role.shell`)
        if let Some(mapped) = self.family.paint.fold.get(clean)
            && mapped != clean
        {
            return self.resolve_color_token(mapped, role, override_primary);
        }
        let milk = self
            .palette_rgb
            .get("milk")
            .copied()
            .unwrap_or((255, 246, 229));
        let fallback_primary = override_primary
            .or_else(|| role.and_then(|r| parse_hex_color(&r.primary)))
            .unwrap_or((22, 185, 230));
        match clean {
            "primary" | "role.primary" => {
                if let Some(r) = role
                    && let Some(rgb) = parse_hex_color(&r.primary)
                {
                    return rgb;
                }
                fallback_primary
            }
            "bevel" | "role.bevel" => {
                if let Some(r) = role
                    && let Some(rgb) = parse_hex_color(&r.bevel)
                {
                    return rgb;
                }
                darken_rgb(fallback_primary, 0.70)
            }
            "shell" | "role.shell" => {
                if let Some(r) = role
                    && let Some(rgb) = parse_hex_color(&r.shell)
                {
                    return rgb;
                }
                blend_rgb(fallback_primary, milk, 0.62)
            }
            other => {
                if let Some(&rgb) = self.palette_rgb.get(other) {
                    return rgb;
                }
                // Case-insensitive palette lookup
                let lower = other.to_ascii_lowercase();
                if let Some((_, &rgb)) = self
                    .palette_rgb
                    .iter()
                    .find(|(k, _)| k.to_ascii_lowercase() == lower)
                {
                    return rgb;
                }
                fallback_primary
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Dynamic Config Resolution & Throttled Hot-Reload Registry
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

fn read_file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some(FileStamp {
        path: path.to_path_buf(),
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn resolve_design_file(env_key: &str, filename: &str) -> Option<PathBuf> {
    // 1. Explicit env var override
    if let Some(val) = agent_buddy_protocol::config_env(env_key) {
        let p = PathBuf::from(val);
        if p.is_file() {
            return Some(p);
        }
    }
    // 2. User runtime dir: ~/.dcc-mcp/design/<filename>
    if let Some(home) = user_home_dir() {
        let p = home.join(".dcc-mcp").join("design").join(filename);
        if p.is_file() {
            return Some(p);
        }
    }
    // 3. Executable sibling: <exe_dir>/assets/design/<filename>
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let p = dir.join("assets").join("design").join(filename);
        if p.is_file() {
            return Some(p);
        }
    }
    // 4. Current working directory: ./assets/design/<filename>
    let cwd_p = PathBuf::from("assets").join("design").join(filename);
    if cwd_p.is_file() {
        return Some(cwd_p);
    }
    None
}

/// Active companion character profile from `AGENT_BUDDY_PROFILE`.
/// Defaults to **`"fold"`** (the Clay Dango family); set `AGENT_BUDDY_PROFILE=classic` to switch
/// back to classic SubD cube Voxy anytime without recompiling.
#[must_use]
pub fn active_profile_name() -> String {
    match agent_buddy_protocol::config_env("AGENT_BUDDY_PROFILE") {
        Some(raw) => {
            let trimmed = raw.trim().to_ascii_lowercase();
            if trimmed.is_empty() {
                "fold".to_owned()
            } else {
                trimmed
            }
        }
        None => "fold".to_owned(),
    }
}

/// Return `true` when the active skin & runtime profile select the data-driven `fold` Clay Dango.
#[must_use]
pub fn is_fold_profile_active(skin: &SwarmSkinSpec) -> bool {
    if skin.body_shape != SwarmBodyShape::VoxySubd {
        return false;
    }
    let skin_id_l = skin.id.to_ascii_lowercase();
    if skin_id_l.contains("classic") {
        return false;
    }
    if skin_id_l.contains("fold") || skin_id_l.contains("dango") {
        return true;
    }
    active_profile_name() == "fold"
}

pub struct DesignPackRegistry {
    explicit_family_path: Option<PathBuf>,
    explicit_effects_path: Option<PathBuf>,
    family_stamp: Option<FileStamp>,
    effects_stamp: Option<FileStamp>,
    last_checked: Instant,
    pack: Arc<CompiledDesignPack>,
}

impl DesignPackRegistry {
    pub fn new() -> Self {
        Self::new_with_explicit_paths(None, None)
    }

    pub fn new_with_explicit_paths(
        explicit_family_path: Option<PathBuf>,
        explicit_effects_path: Option<PathBuf>,
    ) -> Self {
        let (pack, family_stamp, effects_stamp) = Self::load_current(
            explicit_family_path.as_deref(),
            explicit_effects_path.as_deref(),
        );
        Self {
            explicit_family_path,
            explicit_effects_path,
            family_stamp,
            effects_stamp,
            last_checked: Instant::now(),
            pack: Arc::new(pack),
        }
    }

    fn load_current(
        explicit_family: Option<&Path>,
        explicit_effects: Option<&Path>,
    ) -> (CompiledDesignPack, Option<FileStamp>, Option<FileStamp>) {
        let fam_path = explicit_family
            .filter(|p| p.is_file())
            .map(Path::to_path_buf)
            .or_else(|| resolve_design_file("AGENT_BUDDY_FAMILY_PATH", "voxy-family.v1.json"));
        let fx_path = explicit_effects
            .filter(|p| p.is_file())
            .map(Path::to_path_buf)
            .or_else(|| resolve_design_file("AGENT_BUDDY_EFFECTS_PATH", "effects.v1.json"));

        let fam_stamp = fam_path.as_deref().and_then(read_file_stamp);
        let fx_stamp = fx_path.as_deref().and_then(read_file_stamp);

        let fam_text = fam_path
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok());
        let fx_text = fx_path
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok());

        let compiled = CompiledDesignPack::compile(
            fam_text.as_deref().unwrap_or(EMBEDDED_FAMILY_JSON),
            fx_text.as_deref().unwrap_or(EMBEDDED_EFFECTS_JSON),
            fam_text.as_ref().and(fam_path),
            fx_text.as_ref().and(fx_path),
        )
        .unwrap_or_else(|err| {
            tracing::warn!(error = %err, "failed to compile external design pack; using embedded fallback");
            CompiledDesignPack::compile(EMBEDDED_FAMILY_JSON, EMBEDDED_EFFECTS_JSON, None, None)
                .expect("embedded design JSON assets must be valid")
        });

        (compiled, fam_stamp, fx_stamp)
    }

    /// Return the current compiled design pack, checking file `mtime` at most once per 500 ms
    /// when external design overrides are active (or every 2 s when using embedded defaults).
    pub fn get_or_reload(&mut self) -> Arc<CompiledDesignPack> {
        let now = Instant::now();
        let interval = if self.family_stamp.is_some()
            || self.effects_stamp.is_some()
            || self.explicit_family_path.is_some()
            || self.explicit_effects_path.is_some()
        {
            HOT_RELOAD_INTERVAL
        } else {
            EMBEDDED_PROBE_INTERVAL
        };
        if now.duration_since(self.last_checked) >= interval {
            self.refresh_if_changed(now);
        }
        Arc::clone(&self.pack)
    }

    /// Immediately probe file `mtime` & size and hot-reload if changed (used by tests & timers).
    pub fn refresh_if_changed(&mut self, now: Instant) -> bool {
        self.last_checked = now;
        let fam_path = self
            .explicit_family_path
            .as_deref()
            .filter(|p| p.is_file())
            .map(Path::to_path_buf)
            .or_else(|| resolve_design_file("AGENT_BUDDY_FAMILY_PATH", "voxy-family.v1.json"));
        let fx_path = self
            .explicit_effects_path
            .as_deref()
            .filter(|p| p.is_file())
            .map(Path::to_path_buf)
            .or_else(|| resolve_design_file("AGENT_BUDDY_EFFECTS_PATH", "effects.v1.json"));

        let new_fam_stamp = fam_path.as_deref().and_then(read_file_stamp);
        let new_fx_stamp = fx_path.as_deref().and_then(read_file_stamp);

        if new_fam_stamp == self.family_stamp && new_fx_stamp == self.effects_stamp {
            return false;
        }

        let fam_text = fam_path
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok());
        let fx_text = fx_path
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok());

        match CompiledDesignPack::compile(
            fam_text.as_deref().unwrap_or(EMBEDDED_FAMILY_JSON),
            fx_text.as_deref().unwrap_or(EMBEDDED_EFFECTS_JSON),
            fam_text.as_ref().and(fam_path),
            fx_text.as_ref().and(fx_path),
        ) {
            Ok(compiled) => {
                self.pack = Arc::new(compiled);
                self.family_stamp = new_fam_stamp;
                self.effects_stamp = new_fx_stamp;
                tracing::debug!("hot-reloaded Voxy design pack");
                true
            }
            Err(err) => {
                tracing::warn!(error = %err, "ignoring invalid hot-reloaded design JSON");
                false
            }
        }
    }
}

impl Default for DesignPackRegistry {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL_REGISTRY: OnceLock<Mutex<DesignPackRegistry>> = OnceLock::new();

/// Fetch the live, hot-reloading compiled design pack.
pub fn current_design_pack() -> Arc<CompiledDesignPack> {
    let mutex = GLOBAL_REGISTRY.get_or_init(|| Mutex::new(DesignPackRegistry::new()));
    match mutex.lock() {
        Ok(mut guard) => guard.get_or_reload(),
        Err(poisoned) => poisoned.into_inner().get_or_reload(),
    }
}

// ---------------------------------------------------------------------------
// Standard SVG Path Parser (M, L, Q, C, Z + lowercase relative) -> tiny_skia::Path
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct PathTokenCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PathTokenCursor<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    fn skip_sep(&mut self) {
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek_byte(&mut self) -> Option<u8> {
        self.skip_sep();
        self.bytes.get(self.pos).copied()
    }

    fn next_number(&mut self) -> Result<f32, String> {
        self.skip_sep();
        let start = self.pos;
        if self.pos < self.bytes.len()
            && (self.bytes[self.pos] == b'+' || self.bytes[self.pos] == b'-')
        {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            saw_digit = true;
            self.pos += 1;
        }
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
            self.pos += 1;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                saw_digit = true;
                self.pos += 1;
            }
        }
        if saw_digit
            && self.pos < self.bytes.len()
            && (self.bytes[self.pos] == b'e' || self.bytes[self.pos] == b'E')
        {
            let exp_start = self.pos;
            self.pos += 1;
            if self.pos < self.bytes.len()
                && (self.bytes[self.pos] == b'+' || self.bytes[self.pos] == b'-')
            {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                exp_digits = true;
                self.pos += 1;
            }
            if !exp_digits {
                self.pos = exp_start;
            }
        }
        if !saw_digit {
            return Err(format!("expected number at byte offset {start}"));
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|e| format!("invalid utf8 number: {e}"))?;
        slice
            .parse::<f32>()
            .map_err(|e| format!("parse float '{slice}': {e}"))
    }
}

/// Parse an SVG path string containing `M`, `L`, `Q`, `C`, `Z` (and relative lowercase variants)
/// into a `tiny_skia::Path`.
pub fn parse_svg_path(d: &str) -> Result<SkiaPath, String> {
    let mut cur = PathTokenCursor::new(d);
    let mut pb = PathBuilder::new();
    let mut cmd: Option<u8> = None;
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    let mut sx = 0.0f32;
    let mut sy = 0.0f32;

    while let Some(b) = cur.peek_byte() {
        if b.is_ascii_alphabetic() {
            cmd = Some(b);
            cur.pos += 1;
            if b == b'Z' || b == b'z' {
                pb.close();
                cx = sx;
                cy = sy;
                cmd = None;
                continue;
            }
        }
        let active =
            cmd.ok_or_else(|| format!("unexpected token '{}' without command", b as char))?;
        match active {
            b'M' => {
                let x = cur.next_number()?;
                let y = cur.next_number()?;
                pb.move_to(x, y);
                cx = x;
                cy = y;
                sx = x;
                sy = y;
                cmd = Some(b'L');
            }
            b'm' => {
                let dx = cur.next_number()?;
                let dy = cur.next_number()?;
                cx += dx;
                cy += dy;
                pb.move_to(cx, cy);
                sx = cx;
                sy = cy;
                cmd = Some(b'l');
            }
            b'L' => {
                let x = cur.next_number()?;
                let y = cur.next_number()?;
                pb.line_to(x, y);
                cx = x;
                cy = y;
            }
            b'l' => {
                let dx = cur.next_number()?;
                let dy = cur.next_number()?;
                cx += dx;
                cy += dy;
                pb.line_to(cx, cy);
            }
            b'Q' => {
                let x1 = cur.next_number()?;
                let y1 = cur.next_number()?;
                let x = cur.next_number()?;
                let y = cur.next_number()?;
                pb.quad_to(x1, y1, x, y);
                cx = x;
                cy = y;
            }
            b'q' => {
                let dx1 = cur.next_number()?;
                let dy1 = cur.next_number()?;
                let dx = cur.next_number()?;
                let dy = cur.next_number()?;
                pb.quad_to(cx + dx1, cy + dy1, cx + dx, cy + dy);
                cx += dx;
                cy += dy;
            }
            b'C' => {
                let x1 = cur.next_number()?;
                let y1 = cur.next_number()?;
                let x2 = cur.next_number()?;
                let y2 = cur.next_number()?;
                let x = cur.next_number()?;
                let y = cur.next_number()?;
                pb.cubic_to(x1, y1, x2, y2, x, y);
                cx = x;
                cy = y;
            }
            b'c' => {
                let dx1 = cur.next_number()?;
                let dy1 = cur.next_number()?;
                let dx2 = cur.next_number()?;
                let dy2 = cur.next_number()?;
                let dx = cur.next_number()?;
                let dy = cur.next_number()?;
                pb.cubic_to(cx + dx1, cy + dy1, cx + dx2, cy + dy2, cx + dx, cy + dy);
                cx += dx;
                cy += dy;
            }
            other => {
                return Err(format!("unsupported SVG path command '{}'", other as char));
            }
        }
    }

    pb.finish()
        .ok_or_else(|| "SVG path produced an empty tiny-skia Path".to_owned())
}

fn val_f32(arr: &[serde_json::Value], idx: usize) -> Result<f32, String> {
    arr.get(idx)
        .and_then(serde_json::Value::as_f64)
        .map(|v| v as f32)
        .ok_or_else(|| format!("missing numeric arg at index {idx}"))
}

/// Parse `effects.v1.json` structured command tuples (`[["M", x, y], ["Q", ...], ["Z"]]`).
pub fn parse_fx_commands(commands: &[Vec<serde_json::Value>]) -> Result<SkiaPath, String> {
    let mut pb = PathBuilder::new();
    for seg in commands {
        let op = seg
            .first()
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "FX command tuple missing opcode".to_owned())?;
        match op {
            "M" => pb.move_to(val_f32(seg, 1)?, val_f32(seg, 2)?),
            "L" => pb.line_to(val_f32(seg, 1)?, val_f32(seg, 2)?),
            "Q" => pb.quad_to(
                val_f32(seg, 1)?,
                val_f32(seg, 2)?,
                val_f32(seg, 3)?,
                val_f32(seg, 4)?,
            ),
            "C" => pb.cubic_to(
                val_f32(seg, 1)?,
                val_f32(seg, 2)?,
                val_f32(seg, 3)?,
                val_f32(seg, 4)?,
                val_f32(seg, 5)?,
                val_f32(seg, 6)?,
            ),
            "Z" | "z" => pb.close(),
            other => return Err(format!("unsupported FX command '{other}'")),
        }
    }
    pb.finish()
        .ok_or_else(|| "FX commands produced an empty tiny-skia Path".to_owned())
}

fn compile_fx_primitive(prim: &FxPrimitiveDoc) -> Result<CompiledFxPrimitive, String> {
    match prim {
        FxPrimitiveDoc::Path {
            commands,
            d,
            fill,
            stroke,
            width,
            opacity,
        } => {
            let path = if let Some(d_str) = d.as_deref().filter(|s| !s.trim().is_empty()) {
                parse_svg_path(d_str)?
            } else {
                parse_fx_commands(commands)?
            };
            Ok(CompiledFxPrimitive {
                path,
                fill: fill.clone(),
                stroke: stroke.clone(),
                width: *width,
                opacity: opacity.clamp(0.0, 1.0),
            })
        }
        FxPrimitiveDoc::Line {
            x1,
            y1,
            x2,
            y2,
            stroke,
            width,
            opacity,
        } => {
            let mut pb = PathBuilder::new();
            pb.move_to(*x1, *y1);
            pb.line_to(*x2, *y2);
            let path = pb
                .finish()
                .ok_or_else(|| "FX line produced empty path".to_owned())?;
            Ok(CompiledFxPrimitive {
                path,
                fill: None,
                stroke: stroke.clone(),
                width: *width,
                opacity: opacity.clamp(0.0, 1.0),
            })
        }
        FxPrimitiveDoc::Circle {
            cx,
            cy,
            r,
            fill,
            stroke,
            width,
            opacity,
        } => {
            let path = PathBuilder::from_circle(*cx, *cy, (*r).max(0.1))
                .ok_or_else(|| "FX circle produced empty path".to_owned())?;
            Ok(CompiledFxPrimitive {
                path,
                fill: fill.clone(),
                stroke: stroke.clone(),
                width: *width,
                opacity: opacity.clamp(0.0, 1.0),
            })
        }
    }
}

// ---------------------------------------------------------------------------
// Color Helpers & Premultiplied RGBA <-> BGRA Compositing
// ---------------------------------------------------------------------------

pub fn parse_hex_color(raw: &str) -> Option<(u8, u8, u8)> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some((r, g, b))
    } else if hex.len() == 3 {
        let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
        Some((r, g, b))
    } else {
        None
    }
}

#[inline]
fn blend_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let u = t.clamp(0.0, 1.0);
    (
        (f32::from(a.0) * (1.0 - u) + f32::from(b.0) * u).round() as u8,
        (f32::from(a.1) * (1.0 - u) + f32::from(b.1) * u).round() as u8,
        (f32::from(a.2) * (1.0 - u) + f32::from(b.2) * u).round() as u8,
    )
}

#[inline]
fn darken_rgb(rgb: (u8, u8, u8), factor: f32) -> (u8, u8, u8) {
    let f = factor.clamp(0.0, 1.0);
    (
        (f32::from(rgb.0) * f).round() as u8,
        (f32::from(rgb.1) * f).round() as u8,
        (f32::from(rgb.2) * f).round() as u8,
    )
}

#[inline]
fn paint_rgba(rgb: (u8, u8, u8), alpha: f32) -> Paint<'static> {
    let mut paint = Paint::default();
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    paint.set_color(Color::from_rgba8(rgb.0, rgb.1, rgb.2, a));
    paint.anti_alias = true;
    paint
}

#[inline]
fn round_stroke(width: f32) -> Stroke {
    Stroke {
        width: width.max(0.5),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

fn ellipse_path(cx: f32, cy: f32, rx: f32, ry: f32) -> Option<SkiaPath> {
    if rx <= 1e-4 || ry <= 1e-4 {
        return None;
    }
    let rect = tiny_skia::Rect::from_ltrb(cx - rx, cy - ry, cx + rx, cy + ry)?;
    PathBuilder::from_oval(rect)
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<SkiaPath> {
    if w <= 1e-3 || h <= 1e-3 {
        return None;
    }
    let rad = r.clamp(0.0, (w * 0.5).min(h * 0.5));
    if rad <= 1e-3 {
        let rect = tiny_skia::Rect::from_xywh(x, y, w, h)?;
        return Some(PathBuilder::from_rect(rect));
    }
    let k = 0.552_284_8 * rad;
    let x0 = x;
    let y0 = y;
    let x1 = x + w;
    let y1 = y + h;
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
    pb.close();
    pb.finish()
}

/// Composite a `tiny-skia` premultiplied-RGBA32 buffer onto a Windows premultiplied-BGRA32
/// surface using exact Porter-Duff `SrcOver`, keeping all color channels <= alpha.
#[allow(clippy::too_many_arguments)]
pub fn composite_premul_rgba_onto_bgra(
    dst_bgra: &mut [u8],
    dst_w: i32,
    dst_h: i32,
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    dst_x: i32,
    dst_y: i32,
) {
    let sw = src_w as i32;
    let sh = src_h as i32;
    let x_start = 0.max(-dst_x);
    let y_start = 0.max(-dst_y);
    let x_end = sw.min(dst_w - dst_x);
    let y_end = sh.min(dst_h - dst_y);
    if x_end <= x_start || y_end <= y_start {
        return;
    }

    let span_w = (x_end - x_start) as usize;
    let sw_u = sw as usize;
    let dw_u = dst_w as usize;
    let sx_off = x_start as usize;
    let dx_off = (dst_x + x_start) as usize;

    #[inline]
    fn blend_one(spx: [u8; 4], dpx: &mut [u8; 4]) {
        let sa = spx[3];
        if sa == 0 {
            return;
        }
        let sr = spx[0];
        let sg = spx[1];
        let sb = spx[2];
        if sa == 255 || dpx[3] == 0 {
            dpx[0] = sb;
            dpx[1] = sg;
            dpx[2] = sr;
            dpx[3] = sa;
        } else {
            let inv = u32::from(255 - sa);
            let out_a = (u32::from(sa) + (u32::from(dpx[3]) * inv + 127) / 255).min(255) as u8;
            let out_b =
                (u32::from(sb) + (u32::from(dpx[0]) * inv + 127) / 255).min(u32::from(out_a)) as u8;
            let out_g =
                (u32::from(sg) + (u32::from(dpx[1]) * inv + 127) / 255).min(u32::from(out_a)) as u8;
            let out_r =
                (u32::from(sr) + (u32::from(dpx[2]) * inv + 127) / 255).min(u32::from(out_a)) as u8;
            dpx[0] = out_b;
            dpx[1] = out_g;
            dpx[2] = out_r;
            dpx[3] = out_a;
        }
    }

    for sy in y_start..y_end {
        let dy = dst_y + sy;
        let src_start = ((sy as usize) * sw_u + sx_off) * 4;
        let dst_start = ((dy as usize) * dw_u + dx_off) * 4;
        let src_row = &src_rgba[src_start..src_start + span_w * 4];
        let dst_row = &mut dst_bgra[dst_start..dst_start + span_w * 4];
        #[cfg(target_endian = "little")]
        {
            let (s_pairs, s_tail) = src_row.as_chunks::<8>();
            let (d_pairs, d_tail) = dst_row.as_chunks_mut::<8>();
            for (sp, dp) in s_pairs.iter().zip(d_pairs.iter_mut()) {
                let word = u64::from_le_bytes(*sp);
                if (word & 0xFF00_0000_FF00_0000) == 0 {
                    continue;
                }
                if (word & 0xFF00_0000) != 0 {
                    let mut d0 = [dp[0], dp[1], dp[2], dp[3]];
                    blend_one([sp[0], sp[1], sp[2], sp[3]], &mut d0);
                    dp[0..4].copy_from_slice(&d0);
                }
                if (word & 0xFF00_0000_0000_0000) != 0 {
                    let mut d1 = [dp[4], dp[5], dp[6], dp[7]];
                    blend_one([sp[4], sp[5], sp[6], sp[7]], &mut d1);
                    dp[4..8].copy_from_slice(&d1);
                }
            }
            if s_tail.len() >= 4 && s_tail[3] != 0 {
                let mut d = [d_tail[0], d_tail[1], d_tail[2], d_tail[3]];
                blend_one([s_tail[0], s_tail[1], s_tail[2], s_tail[3]], &mut d);
                d_tail[0..4].copy_from_slice(&d);
            }
        }
        #[cfg(not(target_endian = "little"))]
        for (spx, dpx) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            blend_one(*spx, dpx);
        }
    }
}

/// Helper that executes a `tiny_skia::PixmapMut` draw closure inside a clipped local tile
/// backed by thread-local scratch memory, then composites the tile onto the BGRA32 target.
#[allow(clippy::too_many_arguments)]
pub fn with_local_pixmap_onto_bgra<F>(
    dst_bgra: &mut [u8],
    dst_w: i32,
    dst_h: i32,
    bbox_x0: i32,
    bbox_y0: i32,
    bbox_x1: i32,
    bbox_y1: i32,
    draw: F,
) -> Option<[i32; 4]>
where
    F: FnOnce(&mut PixmapMut<'_>, f32, f32),
{
    let x0 = bbox_x0.clamp(0, dst_w);
    let y0 = bbox_y0.clamp(0, dst_h);
    let x1 = bbox_x1.clamp(0, dst_w);
    let y1 = bbox_y1.clamp(0, dst_h);
    let w = x1 - x0;
    let h = y1 - y0;
    if w <= 0 || h <= 0 {
        return None;
    }
    let byte_len = (w as usize) * (h as usize) * 4;
    PIXMAP_SCRATCH.with(|cell| {
        let mut buf = cell.borrow_mut();
        if buf.len() < byte_len {
            buf.resize(byte_len, 0);
        }
        let slice = &mut buf[..byte_len];
        slice.fill(0);
        if let Some(mut pixmap) = PixmapMut::from_bytes(slice, w as u32, h as u32) {
            draw(&mut pixmap, x0 as f32, y0 as f32);
        }
        composite_premul_rgba_onto_bgra(dst_bgra, dst_w, dst_h, slice, w as u32, h as u32, x0, y0);
    });
    Some([x0, y0, x1, y1])
}

#[cfg(windows)]
fn with_local_pixmap_onto_canvas<F>(
    canvas: &mut Canvas<'_>,
    bbox_x0: i32,
    bbox_y0: i32,
    bbox_x1: i32,
    bbox_y1: i32,
    draw: F,
) where
    F: FnOnce(&mut PixmapMut<'_>, f32, f32),
{
    let w = canvas.width;
    let h = canvas.height;
    if let Some([x0, y0, x1, y1]) = with_local_pixmap_onto_bgra(
        canvas.pixels,
        w,
        h,
        bbox_x0,
        bbox_y0,
        bbox_x1,
        bbox_y1,
        draw,
    ) {
        canvas.mark_dirty(x0, y0, x1, y1);
    }
}

// ---------------------------------------------------------------------------
// Data-Driven `fold` (折角粘土团子) Clay Character Renderer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct FoldDangoRenderParams<'a> {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub role: Option<&'a str>,
    pub override_primary_rgb: Option<(u8, u8, u8)>,
    pub opacity: f32,
    pub scale: f32,
    pub mood: SwarmGoopMood,
    pub look_dx: f32,
    pub look_dy: f32,
    pub gaze_strength: f32,
    pub blink: bool,
    pub anim_phase: f32,
    pub elapsed_secs: f32,
    pub celebrate_age: f32,
    pub wake_pop_age: f32,
    pub vx: f32,
    pub vy: f32,
    pub is_typing: bool,
    pub is_acting: bool,
    pub is_docked: bool,
    pub is_kneading_progress: bool,
    pub pulse_impact: f32,
    pub reach_target: Option<[f32; 2]>,
    pub typing_tail: Option<[f32; 2]>,
    pub desk_keyboard_pos: Option<[f32; 2]>,
    pub desk_mouse_pos: Option<[f32; 2]>,
    pub landing_squash_age: f32,
    pub desk_mouse_cue: Option<MouseActionCue>,
    /// Render the expression-specific heart eyes while a `Love` cue plays.
    pub love: bool,
    /// Seconds since the current `Love` cue started, for the heart beat pulse.
    pub love_age_secs: f32,
}

/// Compute area-conserving clay squash-and-stretch (`scale_x * scale_y ≈ 1.0`, within
/// `voxy-family.v1.json`'s `motion.squashAreaRange`).
pub fn compute_clay_squash_stretch(
    pack: &CompiledDesignPack,
    params: &FoldDangoRenderParams<'_>,
) -> (f32, f32) {
    let mut sx = 1.0f32;
    let mut sy = 1.0f32;

    // 1. Subtle living clay breath
    let breath = 1.0 + 0.022 * (params.anim_phase * 1.4).sin();
    sx *= breath;
    sy /= breath;

    // 2. Velocity-driven directional squish/stretch
    let spd = params.vx.hypot(params.vy);
    if spd > 22.0 {
        let vel_amt = ((spd - 22.0) / 520.0).clamp(0.0, 0.16);
        let horiz_bias = (params.vx.abs() - params.vy.abs()) / spd;
        let v_ratio = 1.0 + horiz_bias * vel_amt;
        sx *= v_ratio;
        sy /= v_ratio;
    }

    // 3. Playful typing tap rhythm squish
    if params.is_typing {
        let tap_sq = (params.anim_phase * 10.4).sin() * 0.055;
        sx *= 1.0 + tap_sq;
        sy /= 1.0 + tap_sq;
    }

    // 3b. Gentle rhythmic clay kneading squash-stretch while working a long-running task
    if params.is_kneading_progress {
        let knead =
            (params.anim_phase * 4.4).sin() * 0.068 + (params.anim_phase * 8.8 + 0.6).sin() * 0.022;
        sx *= 1.0 + knead;
        sy /= 1.0 + knead;
    }

    // 4. Tactile click/action impact squish
    if params.pulse_impact > 0.01 {
        let imp = params.pulse_impact.clamp(0.0, 1.0) * 0.13;
        sx *= 1.0 + imp;
        sy /= 1.0 + imp;
    }

    // 5. Excited/Done bounce
    if params.mood == SwarmGoopMood::Happy {
        let bounce = (params.celebrate_age * 8.5).sin() * (-params.celebrate_age * 1.35).exp();
        let b_ratio = 1.0 + bounce * 0.12;
        sy *= b_ratio;
        sx /= b_ratio;
    }

    // 6. Elastic wake-up pop-in squish
    if params.wake_pop_age < 0.42 {
        let t = (params.wake_pop_age / 0.42).clamp(0.0, 1.0);
        let wave = (-t * 4.8).exp() * (t * std::f32::consts::TAU * 1.15).cos();
        let w_ratio = 1.0 + wave * 0.14;
        sx *= w_ratio;
        sy /= w_ratio;
    }

    // 7. Cute landing squash (`1.18 × 0.85`) as high-speed dash velocity settles
    if params.landing_squash_age < 0.34 {
        let t = (params.landing_squash_age / 0.34).clamp(0.0, 1.0);
        let env = (1.0 - t).powf(1.25) * (t * std::f32::consts::PI * 1.65).cos();
        sx *= 1.0 + 0.18 * env;
        sy *= 1.0 - 0.15 * env;
    }

    sx = sx.clamp(0.84, 1.20);
    sy = sy.clamp(0.84, 1.20);

    // Enforce area conservation within `motion.squashAreaRange` (`[0.94, 1.06]`)
    let [min_a, max_a] = pack.family.motion.squash_area_range;
    let area = sx * sy;
    if area < min_a || area > max_a {
        let target = area.clamp(min_a, max_a);
        let fix = (target / area).sqrt();
        sx *= fix;
        sy *= fix;
    }
    (sx, sy)
}

/// Render a data-driven **Fold Clay Dango** directly into a `tiny_skia::PixmapMut`
/// where `(origin_x, origin_y)` is the top-left world coordinate of the pixmap tile.
pub fn render_fold_dango_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    params: &FoldDangoRenderParams<'_>,
) {
    draw_fold_pose(
        pack,
        pixmap,
        origin_x,
        origin_y,
        params,
        RestPose::default(),
    );
}

fn draw_fold_pose(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    params: &FoldDangoRenderParams<'_>,
    pose: RestPose,
) {
    let r = params.radius;
    let op = params.opacity.clamp(0.0, 1.0);
    if r < 2.0 || op <= 0.02 {
        return;
    }

    let fold = &pack.family.geometry.fold;
    let role_tok = pack.resolve_role(params.role);
    let sil_key = role_tok.map_or("seed", |rt| rt.silhouette.as_str());
    let Some(sil) = pack
        .silhouettes
        .get(sil_key)
        .or_else(|| pack.silhouettes.get("seed"))
    else {
        return;
    };
    let is_seed = sil.id == "seed";

    let (sx, sy) = compute_clay_squash_stretch(pack, params);
    let local_cx = params.cx - origin_x;
    let local_cy = params.cy - origin_y;

    // World-space transform for body-local unit `r` coordinates.
    // While dashing fast, apply directional elongation along flight angle `theta = atan2(vy, vx)`
    // (`R(theta) * S(stretch, squash) * R(-theta)`) so the clay body streaks forward cleanly
    // while keeping the face and temple fold upright!
    let spd = params.vx.hypot(params.vy);
    let mb = &pack.family.motion_blur;
    let body_xf = if mb.enabled && spd > 95.0 {
        let dash_t = ((spd - 95.0) / 240.0).clamp(0.0, 1.0);
        let theta_deg = params.vy.atan2(params.vx).to_degrees();
        let dash_stretch = 1.0 + (mb.stretch_factor.clamp(1.0, 2.2) - 1.0) * 0.56 * dash_t;
        let dash_squash = 1.0 - (1.0 - mb.squash_factor.clamp(0.45, 1.0)) * 0.56 * dash_t;
        Transform::from_translate(local_cx, local_cy)
            .pre_rotate(theta_deg)
            .pre_scale(dash_stretch, dash_squash)
            .pre_rotate(-theta_deg)
            .pre_scale(r * sx, r * sy)
    } else {
        Transform::from_translate(local_cx, local_cy)
            .pre_rotate(pose.tilt)
            .pre_scale(r * sx / (1.0 + pose.stretch), r * sy * (1.0 + pose.stretch))
    };
    let contour_w = (fold.outline_width_r * r).clamp(1.15 * params.scale, 3.2 * params.scale);

    // Use pre-resolved per-role paint palette (0 hex parses / 0 BTreeMap lookups on steady frames).
    let colors = pack.resolve_fold_colors_fast(params.role, role_tok, params.override_primary_rgb);
    let ink_rgb = colors.ink;
    let milk_rgb = colors.milk;
    let seed_fill_rgb = colors.seed_fill;
    let seed_depth_rgb = colors.seed_depth;
    let shell_fill_rgb = colors.shell_fill;
    let shell_edge_rgb = colors.shell_edge;
    let depth_rgb = colors.depth;
    let eye_rgb = colors.eye;
    let cheek_rgb = colors.cheek;
    let tab_face_rgb = colors.tab_face;
    let tab_back_rgb = colors.tab_back;
    let tack_rgb = colors.tack;
    let paw_rgb = colors.paw;
    let catchlight_rgb = colors.catchlight;

    // Gaze shift kept cleanly inside the milk face; NEVER mirrors the face or temple fold!
    let gaze_mul = params.gaze_strength.clamp(0.0, 1.5);
    let gx = (params.look_dx * 0.12 * gaze_mul).clamp(-0.14, 0.14);
    let gy = (params.look_dy * 0.095 * gaze_mul).clamp(-0.11, 0.11);
    let face_cx = sil.face_center_r[0];
    let face_cy = sil.face_center_r[1];

    let tab_anchor = sil.tab_anchor_r;
    let tab_xf = body_xf.pre_translate(tab_anchor[0], tab_anchor[1]);

    // Walk `geometry.fold.layerOrder` verbatim so JSON controls draw order!
    for layer in &fold.layer_order {
        match layer.as_str() {
            "depth" => {
                let d_xf = body_xf.pre_translate(fold.depth_offset_r[0], fold.depth_offset_r[1]);
                if is_seed {
                    pixmap.fill_path(
                        &sil.path,
                        &paint_rgba(seed_depth_rgb, op * 0.90),
                        FillRule::Winding,
                        d_xf,
                        None,
                    );
                } else if let Some(p) = sil.path.clone().transform(d_xf) {
                    pixmap.fill_path(
                        &p,
                        &paint_rgba(depth_rgb, op),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                    pixmap.stroke_path(
                        &p,
                        &paint_rgba(ink_rgb, op),
                        &round_stroke(contour_w * 0.92),
                        Transform::identity(),
                        None,
                    );
                }
            }
            "shell" => {
                if let Some(p) = sil.path.clone().transform(body_xf) {
                    let fill_col = if is_seed {
                        seed_fill_rgb
                    } else {
                        shell_fill_rgb
                    };
                    pixmap.fill_path(
                        &p,
                        &paint_rgba(fill_col, op),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                    if !is_seed {
                        // Crisp role-hue rim highlight (`shellEdge`) under the ink contour
                        pixmap.stroke_path(
                            &p,
                            &paint_rgba(shell_edge_rgb, op * 0.85),
                            &round_stroke(contour_w * 1.65),
                            Transform::identity(),
                            None,
                        );
                    }
                    pixmap.stroke_path(
                        &p,
                        &paint_rgba(ink_rgb, op),
                        &round_stroke(contour_w),
                        Transform::identity(),
                        None,
                    );
                }
            }
            "milk_face" => {
                // Spec placement rule: "Fill the seed once in milk; do not draw a second face oval on it."
                if !is_seed
                    && let Some(oval) =
                        ellipse_path(face_cx, face_cy, sil.face_radii_r[0], sil.face_radii_r[1])
                    && let Some(p) = oval.transform(body_xf)
                {
                    pixmap.fill_path(
                        &p,
                        &paint_rgba(milk_rgb, op),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                    pixmap.stroke_path(
                        &p,
                        &paint_rgba(ink_rgb, op * 0.45),
                        &round_stroke((contour_w * 0.55).max(0.8)),
                        Transform::identity(),
                        None,
                    );
                }
            }
            "collar" => {
                // Optional ambient collar slot reserved per `voxy-family.v1.json` wardrobe rules.
            }
            "cheeks" => {
                let cheek_alpha = match params.mood {
                    SwarmGoopMood::Happy | SwarmGoopMood::Shy => op * 0.96,
                    SwarmGoopMood::Warn => op * 0.45,
                    _ => op * 0.80,
                };
                let paint = paint_rgba(cheek_rgb, cheek_alpha);
                for side in [-1.0f32, 1.0] {
                    let cx_u = face_cx + gx * 0.55 + side * fold.cheek_offset_r[0];
                    let cy_u = face_cy + gy * 0.55 + fold.cheek_offset_r[1];
                    let xf = body_xf
                        .pre_translate(cx_u, cy_u)
                        .pre_scale(fold.cheek_radii_r[0], fold.cheek_radii_r[1]);
                    pixmap.fill_path(&pack.unit_circle, &paint, FillRule::Winding, xf, None);
                }
            }
            "eyes" => {
                let eye_paint = paint_rgba(eye_rgb, op);
                let eye_stroke = round_stroke((contour_w * 1.15).max(1.4 * params.scale));
                for side in [-1.0f32, 1.0] {
                    let ex_u = face_cx + gx + side * fold.eye_offset_r[0];
                    let ey_u = face_cy + gy + fold.eye_offset_r[1];
                    if params.love {
                        // Love cue: pulsing heart eyes, drawn as two lobes and a tapered tip in
                        // the fold face's own coordinate space so the default profile gets a
                        // Love-specific result distinct from the classic renderer.
                        let hs = fold.eye_radii_r[0] * 1.15;
                        let beat = 1.0 + 0.14 * (params.love_age_secs * 10.0).sin().abs();
                        let heart = paint_rgba((251, 113, 133), op);
                        for lobe in [-1.0f32, 1.0] {
                            if let Some(circle) = PathBuilder::from_circle(
                                ex_u + lobe * hs * 0.5 * beat,
                                ey_u - hs * 0.12,
                                hs * 0.62 * beat,
                            ) && let Some(p) = circle.transform(body_xf)
                            {
                                pixmap.fill_path(
                                    &p,
                                    &heart,
                                    FillRule::Winding,
                                    Transform::identity(),
                                    None,
                                );
                            }
                        }
                        let mut tip = PathBuilder::new();
                        tip.move_to(ex_u - hs * 1.12 * beat, ey_u + hs * 0.12);
                        tip.line_to(ex_u, ey_u + hs * 1.35 * beat);
                        tip.line_to(ex_u + hs * 1.12 * beat, ey_u + hs * 0.12);
                        tip.close();
                        if let Some(p) = tip.finish().and_then(|p| p.transform(body_xf)) {
                            pixmap.fill_path(
                                &p,
                                &heart,
                                FillRule::Winding,
                                Transform::identity(),
                                None,
                            );
                        }
                    } else if params.mood == SwarmGoopMood::Happy {
                        let ew = fold.eye_radii_r[0] * 1.25;
                        let eh = fold.eye_radii_r[1] * 0.72;
                        let mut pb = PathBuilder::new();
                        pb.move_to(ex_u - ew, ey_u + eh * 0.35);
                        pb.quad_to(ex_u, ey_u - eh * 1.05, ex_u + ew, ey_u + eh * 0.35);
                        if let Some(arc) = pb.finish().and_then(|p| p.transform(body_xf)) {
                            pixmap.stroke_path(
                                &arc,
                                &eye_paint,
                                &eye_stroke,
                                Transform::identity(),
                                None,
                            );
                        }
                    } else if params.mood == SwarmGoopMood::Blink || params.blink {
                        let ew = fold.eye_radii_r[0] * 1.15;
                        let mut pb = PathBuilder::new();
                        pb.move_to(ex_u - ew, ey_u);
                        pb.line_to(ex_u + ew, ey_u);
                        if let Some(line) = pb.finish().and_then(|p| p.transform(body_xf)) {
                            pixmap.stroke_path(
                                &line,
                                &eye_paint,
                                &eye_stroke,
                                Transform::identity(),
                                None,
                            );
                        }
                    } else {
                        let scale_e = if params.mood == SwarmGoopMood::Warn {
                            1.14
                        } else {
                            1.0
                        };
                        let xf = body_xf.pre_translate(ex_u, ey_u).pre_scale(
                            fold.eye_radii_r[0] * scale_e,
                            fold.eye_radii_r[1] * scale_e,
                        );
                        pixmap.fill_path(
                            &pack.unit_circle,
                            &eye_paint,
                            FillRule::Winding,
                            xf,
                            None,
                        );
                    }
                }
            }
            "catchlights"
                if !params.love
                    && !matches!(params.mood, SwarmGoopMood::Happy | SwarmGoopMood::Blink)
                    && !params.blink =>
            {
                let gl_paint = paint_rgba(catchlight_rgb, op);
                let cr = fold.catchlight_radius_r;
                for side in [-1.0f32, 1.0] {
                    let ex_u = face_cx + gx + side * fold.eye_offset_r[0];
                    let ey_u = face_cy + gy + fold.eye_offset_r[1];
                    let cx_u = ex_u + fold.catchlight_offset_r[0] + params.look_dx * 0.022;
                    let cy_u = ey_u + fold.catchlight_offset_r[1] + params.look_dy * 0.018;
                    let xf = body_xf.pre_translate(cx_u, cy_u).pre_scale(cr, cr);
                    pixmap.fill_path(&pack.unit_circle, &gl_paint, FillRule::Winding, xf, None);
                }
            }
            "mouth" => {
                let mx_u = face_cx + gx * 0.55 + fold.mouth_offset_r[0];
                let my_u = face_cy + gy * 0.55 + fold.mouth_offset_r[1];
                let mw = fold.mouth_size_r[0];
                let mh = fold.mouth_size_r[1];
                let m_paint = paint_rgba(ink_rgb, op);
                let m_stroke = round_stroke((contour_w * 0.95).max(1.15 * params.scale));
                match params.mood {
                    SwarmGoopMood::Happy => {
                        let mut pb = PathBuilder::new();
                        pb.move_to(mx_u - mw * 0.62, my_u - mh * 0.15);
                        pb.quad_to(mx_u, my_u + mh * 1.45, mx_u + mw * 0.62, my_u - mh * 0.15);
                        if let Some(p) = pb.finish().and_then(|p| p.transform(body_xf)) {
                            pixmap.stroke_path(
                                &p,
                                &m_paint,
                                &m_stroke,
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                    SwarmGoopMood::Work | SwarmGoopMood::Look => {
                        // Focused compact dot / mini o-mouth during Busy/Search
                        let mr = (mh * 0.72).max(0.036);
                        let xf = body_xf
                            .pre_translate(mx_u, my_u + mh * 0.15)
                            .pre_scale(mr, mr);
                        pixmap.fill_path(&pack.unit_circle, &m_paint, FillRule::Winding, xf, None);
                    }
                    SwarmGoopMood::Warn | SwarmGoopMood::Shy => {
                        // Surprised / curious `O` mouth on Warn / Connecting
                        if let Some(oval) =
                            ellipse_path(mx_u, my_u + mh * 0.15, mw * 0.36, mh * 1.10)
                            && let Some(p) = oval.transform(body_xf)
                        {
                            pixmap.stroke_path(
                                &p,
                                &m_paint,
                                &m_stroke,
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                    SwarmGoopMood::Idle | SwarmGoopMood::Blink => {
                        let mut pb = PathBuilder::new();
                        pb.move_to(mx_u - mw * 0.50, my_u);
                        pb.quad_to(mx_u, my_u + mh * 0.95, mx_u + mw * 0.50, my_u - mh * 0.10);
                        if let Some(p) = pb.finish().and_then(|p| p.transform(body_xf)) {
                            pixmap.stroke_path(
                                &p,
                                &m_paint,
                                &m_stroke,
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                }
            }
            "tab_back" => {
                if let Some(tb) = pack.tab_back.as_ref()
                    && let Some(p) = tb.clone().transform(tab_xf)
                {
                    pixmap.fill_path(
                        &p,
                        &paint_rgba(tab_back_rgb, op),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                    pixmap.stroke_path(
                        &p,
                        &paint_rgba(ink_rgb, op),
                        &round_stroke((contour_w * 0.85).max(1.0)),
                        Transform::identity(),
                        None,
                    );
                }
            }
            "tab_front" => {
                if let Some(tf) = pack.tab_front.as_ref()
                    && let Some(p) = tf.clone().transform(tab_xf)
                {
                    pixmap.fill_path(
                        &p,
                        &paint_rgba(tab_face_rgb, op),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                    pixmap.stroke_path(
                        &p,
                        &paint_rgba(ink_rgb, op),
                        &round_stroke((contour_w * 0.88).max(1.05)),
                        Transform::identity(),
                        None,
                    );
                }
            }
            // Spec smallSize: omit the tack before losing the fold at micro icon sizes
            "square_tack" if r >= 9.0 => {
                let half = fold.tack_side_r * 0.5;
                if let Some(rect) = tiny_skia::Rect::from_ltrb(-half, -half, half, half) {
                    let sq = PathBuilder::from_rect(rect);
                    let tack_xf = tab_xf
                        .pre_translate(fold.tack_center_r[0], fold.tack_center_r[1])
                        .pre_rotate(fold.tack_rotation_deg);
                    if let Some(p) = sq.transform(tack_xf) {
                        pixmap.fill_path(
                            &p,
                            &paint_rgba(tack_rgb, op),
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                        pixmap.stroke_path(
                            &p,
                            &paint_rgba(ink_rgb, op),
                            &round_stroke((contour_w * 0.72).max(0.85)),
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
            "paws" => {
                render_fold_paws_pixmap(
                    pack, pixmap, origin_x, origin_y, params, role_tok, paw_rgb, ink_rgb,
                    contour_w, pose,
                );
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_fold_paws_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    params: &FoldDangoRenderParams<'_>,
    role_tok: Option<&RoleToken>,
    paw_rgb: (u8, u8, u8),
    ink_rgb: (u8, u8, u8),
    contour_w: f32,
    pose: RestPose,
) {
    let fold = &pack.family.geometry.fold;
    let desk = &pack.family.desk;
    let r = params.radius;
    let op = params.opacity.clamp(0.0, 1.0);
    let on_desk = params.desk_keyboard_pos.is_some() || params.desk_mouse_pos.is_some();
    let paw_r = if on_desk {
        (desk.paw_radius_r * r).max(3.8 * params.scale)
    } else {
        (fold.paw_radius_r * r).max(2.9 * params.scale)
    };
    let paw_ink_w = if on_desk {
        (desk.paw_ink_width_px * params.scale).max(1.6 * params.scale)
    } else {
        (contour_w * 0.95).max(1.15 * params.scale)
    };
    let local_cx = params.cx - origin_x;
    let local_cy = params.cy - origin_y;
    let spd = params.vx.hypot(params.vy);
    let home_x = fold.paw_home_r[0] * r * if params.is_docked { 1.04 } else { 1.0 };
    let home_y = fold.paw_home_r[1] * r;

    for (idx, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let mut px = local_cx + side * home_x;
        let mut py = local_cy + home_y;
        let mut smear_angle = 0.0f32;
        let mut smear_strength = 0.0f32;

        if params.is_typing {
            // Playful alternating taps directly onto the Operator Desk mini comic keyboard
            // (falling back to compact lower taps if desk keyboard is disabled).
            let phase = params.anim_phase * 6.0 + (idx as f32) * std::f32::consts::PI;
            let tap = phase.sin();
            let strike = tap.max(0.0);
            if let Some([kb_x, kb_y]) = params.desk_keyboard_pos {
                let lkx = kb_x - origin_x;
                let lky = kb_y - origin_y;
                let kb_w = (r * desk.keyboard_width_r).max(46.0 * params.scale);
                let kb_h = (r * desk.keyboard_height_r).max(20.0 * params.scale);
                let key_drift_x =
                    ((params.anim_phase * 2.1 + idx as f32 * 1.7).sin()) * kb_w * 0.13;
                px = lkx + side * (kb_w * 0.22) + key_drift_x;
                py = lky - kb_h * 0.20 + strike * (kb_h * 0.30) - (1.0 - strike) * (kb_h * 0.24);
                smear_angle = if tap > 0.0 {
                    -std::f32::consts::FRAC_PI_2
                } else {
                    std::f32::consts::FRAC_PI_2
                };
                smear_strength = (0.52 + 0.48 * tap.abs()).clamp(0.0, 1.0);
            } else if let Some([tx, ty]) = params.typing_tail {
                let ltx = tx - origin_x;
                let lty = ty - origin_y;
                let dx = ltx - local_cx;
                let dy = lty - local_cy;
                let dist = dx.hypot(dy).max(1.0);
                let max_r = (r * 2.25).min(dist);
                let base_x = local_cx + (dx / dist) * max_r * 0.72 + side * paw_r * 1.15;
                let base_y = local_cy + (dy / dist) * max_r * 0.72 + r * 0.25;
                px = base_x + phase.cos() * paw_r * 0.32;
                py = base_y + strike * (3.2 * params.scale) - (1.0 - strike) * (2.6 * params.scale);
                smear_angle = (-dy).atan2(-dx);
                smear_strength = (0.45 + 0.55 * tap.abs()).clamp(0.0, 1.0);
            } else {
                px = local_cx + side * (r * 0.68) + phase.cos() * r * 0.09;
                py = local_cy + r * (0.68 + strike * 0.22 - (1.0 - strike) * 0.16);
                smear_angle = if tap > 0.0 {
                    -std::f32::consts::FRAC_PI_2
                } else {
                    std::f32::consts::FRAC_PI_2
                };
                smear_strength = (0.45 + 0.55 * tap.abs()).clamp(0.0, 1.0);
            }
        } else if let Some([mx, my]) = params.desk_mouse_pos {
            // Operator Desk Mouse Mode: mouse-side paw rests clearly atop the enlarged mini-mouse
            // with distinct motion per action cue (Click press-down / Orbit roll / Scrub glide),
            // while the far paw either reaches toward the active target or balances!
            let lmx = mx - origin_x;
            let lmy = my - origin_y;
            let mw = (r * desk.mouse_width_r).max(16.0 * params.scale);
            let mh = (r * desk.mouse_height_r).max(22.0 * params.scale);
            let mouse_paw_idx = if lmx <= local_cx { 0usize } else { 1usize };
            if idx == mouse_paw_idx {
                match params.desk_mouse_cue.unwrap_or(MouseActionCue::Click) {
                    MouseActionCue::Click => {
                        let beat = (params.anim_phase * 4.8).sin().max(0.0);
                        let press = params.pulse_impact.max(beat * 0.85);
                        let click_dip = press * (3.8 * params.scale);
                        // Sit unmistakably over the left mouse button and press down!
                        px = lmx - mw * 0.22;
                        py = lmy - mh * 0.30 - paw_r * 0.22 + click_dip;
                        smear_angle = std::f32::consts::FRAC_PI_2;
                        smear_strength = (press * 0.72).clamp(0.0, 0.82);
                    }
                    MouseActionCue::OrbitRotate => {
                        let roll = (params.anim_phase * 3.4).sin();
                        px = lmx + roll * (mw * 0.14);
                        py = lmy - mh * 0.24 - paw_r * 0.12 + (roll.abs() * 1.4 * params.scale);
                        smear_angle = if roll >= 0.0 {
                            0.0
                        } else {
                            std::f32::consts::PI
                        };
                        smear_strength = 0.42;
                    }
                    MouseActionCue::TimelineScrub => {
                        let scrub_vel = (params.anim_phase * 3.0).cos();
                        px = lmx;
                        py = lmy - mh * 0.22 - paw_r * 0.10;
                        smear_angle = if scrub_vel >= 0.0 {
                            0.0
                        } else {
                            std::f32::consts::PI
                        };
                        smear_strength = (0.35 + 0.45 * scrub_vel.abs()).clamp(0.0, 0.80);
                    }
                }
            } else if params.is_acting
                && let Some([tx, ty]) = params.reach_target
            {
                let ltx = tx - origin_x;
                let lty = ty - origin_y;
                let dx = ltx - local_cx;
                let dy = lty - local_cy;
                let dist = dx.hypot(dy).max(1.0);
                let max_reach = (r * pack.family.geometry.common.active_reach_r * 1.75).min(dist);
                let bob = (params.anim_phase * 3.8).sin() * 0.06;
                px = local_cx + (dx / dist) * max_reach * (1.0 + bob);
                py = local_cy + (dy / dist) * max_reach * (1.0 + bob);
                smear_angle = dy.atan2(dx);
                smear_strength = 0.68;
            } else {
                py += (params.anim_phase * 1.1 + idx as f32 * 0.9).sin() * r * 0.06;
            }
        } else if params.is_kneading_progress {
            // Rhythmic alternating clay kneading motion while processing a long-running task
            let phase = params.anim_phase * 4.4 + (idx as f32) * std::f32::consts::PI;
            px = local_cx + side * (r * 0.92 + phase.cos() * r * 0.12);
            py = local_cy + r * (0.48 + phase.sin() * 0.16);
        } else if params.is_acting
            && let Some([tx, ty]) = params.reach_target
        {
            let ltx = tx - origin_x;
            let lty = ty - origin_y;
            let near_side = if local_cx >= ltx { 0usize } else { 1usize };
            if idx == near_side {
                let dx = ltx - local_cx;
                let dy = lty - local_cy;
                let dist = dx.hypot(dy).max(1.0);
                let max_reach = (r * pack.family.geometry.common.active_reach_r * 1.95).min(dist);
                let bob = (params.anim_phase * 3.8).sin() * 0.06;
                px = local_cx + (dx / dist) * max_reach * (1.0 + bob);
                py = local_cy + (dy / dist) * max_reach * (1.0 + bob);
                smear_angle = dy.atan2(dx);
                smear_strength = 0.78;
            } else {
                py += (params.anim_phase * 1.1 + idx as f32 * 0.9).sin() * r * 0.06;
            }
        } else if spd > 42.0 {
            let ux = params.vx / spd;
            let uy = params.vy / spd;
            px -= ux * r * 0.18;
            py -= uy * r * 0.18;
            smear_angle = uy.atan2(ux);
            smear_strength = ((spd - 42.0) / 420.0).clamp(0.25, 0.92);
        } else if params.mood == SwarmGoopMood::Happy {
            py =
                local_cy - r * 0.10 - (params.anim_phase * 2.8 + idx as f32).sin().abs() * r * 0.24;
            smear_angle = -std::f32::consts::FRAC_PI_2;
            smear_strength = 0.42;
        } else {
            py += (params.anim_phase * 1.0 + idx as f32 * 0.9).sin() * r * 0.06;
        }

        px += pose.paws[idx][0] * r;
        py += pose.paws[idx][1] * r;
        if let Some(edge) = pose.ledge_y {
            // Keep one paw on the physical rim while the other waves, taps or stretches.
            let lift = if idx == 0 {
                0.0
            } else {
                pose.paws[idx][1].min(0.0) * r
            };
            py = edge - origin_y + lift;
            smear_strength = 0.0;
        }

        // Data-driven `paw-smear` crescent from `effects.v1.json` during active reach/strike!
        if smear_strength > 0.22 {
            let frame_idx = ((params.elapsed_secs * 10.0) as usize) % 3;
            let smear_size = (paw_r * 5.4).max(18.0 * params.scale);
            let _ = render_fx_recipe_pixmap(
                pack,
                pixmap,
                "paw-smear",
                px,
                py,
                smear_size,
                frame_idx,
                role_tok.map(|_| params.role.unwrap_or("lead")),
                params.override_primary_rgb,
                smear_angle,
                false,
                op * smear_strength * 0.88,
            );
        }

        // Detached white circle paw (`#FFFEF8` + `#392735` ink outline)
        let sh_xf = Transform::from_translate(px + paw_r * 0.08, py + paw_r * 0.60)
            .pre_scale(paw_r * 0.62, paw_r * 0.62);
        pixmap.fill_path(
            &pack.unit_circle,
            &paint_rgba(ink_rgb, op * 0.18),
            FillRule::Winding,
            sh_xf,
            None,
        );
        if let Some(circle) = PathBuilder::from_circle(px, py, paw_r) {
            pixmap.fill_path(
                &circle,
                &paint_rgba(paw_rgb, op),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            pixmap.stroke_path(
                &circle,
                &paint_rgba(ink_rgb, op),
                &round_stroke(paw_ink_w),
                Transform::identity(),
                None,
            );
        }
    }
}

/// Render a **Fold Clay Dango** onto the Windows premultiplied-BGRA32 `Canvas`.
#[cfg(windows)]
#[allow(dead_code)]
pub(crate) fn render_fold_dango(
    canvas: &mut Canvas<'_>,
    params: &FoldDangoRenderParams<'_>,
    pose: RestPose,
) {
    let pack = current_design_pack();
    render_fold_dango_with_pack(canvas, &pack, params, pose);
}

#[cfg(windows)]
pub(crate) fn render_fold_dango_with_pack(
    canvas: &mut Canvas<'_>,
    pack: &CompiledDesignPack,
    params: &FoldDangoRenderParams<'_>,
    pose: RestPose,
) {
    let r = params.radius;
    if r < 2.0 || params.opacity <= 0.02 {
        return;
    }
    let spd = params.vx.hypot(params.vy);
    let calm_body = spd <= 42.0
        && !params.is_typing
        && !params.is_acting
        && !params.is_kneading_progress
        && params.mood != SwarmGoopMood::Happy
        && params.reach_target.is_none()
        && params.typing_tail.is_none()
        && params.desk_keyboard_pos.is_none()
        && params.desk_mouse_pos.is_none();
    let pad = if calm_body {
        (r * 2.15 + 12.0 * params.scale).ceil()
    } else {
        (r * 3.05 + 22.0 * params.scale).ceil()
    };
    let mut x0 = params.cx - pad;
    let mut y0 = params.cy - pad;
    let mut x1 = params.cx + pad;
    let mut y1 = params.cy + pad;
    if let Some([tx, ty]) = params.reach_target {
        let d = (tx - params.cx).hypot(ty - params.cy);
        let reach_pad = (r * 2.8).min(d) + r * 1.1;
        x0 = x0.min(params.cx - reach_pad);
        y0 = y0.min(params.cy - reach_pad);
        x1 = x1.max(params.cx + reach_pad);
        y1 = y1.max(params.cy + reach_pad);
    }
    if let Some([tx, ty]) = params.typing_tail {
        let tail_pad = r * 1.4 + 18.0 * params.scale;
        x0 = x0.min(tx - tail_pad);
        y0 = y0.min(ty - tail_pad);
        x1 = x1.max(tx + tail_pad);
        y1 = y1.max(ty + tail_pad);
    }
    if let Some([kx, ky]) = params.desk_keyboard_pos {
        let kb_pad = r * 2.4 + 20.0 * params.scale;
        x0 = x0.min(kx - kb_pad);
        y0 = y0.min(ky - kb_pad);
        x1 = x1.max(kx + kb_pad);
        y1 = y1.max(ky + kb_pad);
    }
    if let Some([mx, my]) = params.desk_mouse_pos {
        let m_pad = r * 1.8 + 20.0 * params.scale;
        x0 = x0.min(mx - m_pad);
        y0 = y0.min(my - m_pad);
        x1 = x1.max(mx + m_pad);
        y1 = y1.max(my + m_pad);
    }
    with_local_pixmap_onto_canvas(
        canvas,
        x0.floor() as i32,
        y0.floor() as i32,
        x1.ceil() as i32,
        y1.ceil() as i32,
        |pixmap, ox, oy| draw_fold_pose(pack, pixmap, ox, oy, params, pose),
    );
}

/// Build a sleek tapered anime wind-streak wisp polygon starting at `(head_x, head_y)` and
/// trailing back along `(-ux, -uy)` for `length` pixels with maximum half-width `max_hw`.
fn tapered_wind_wisp_path(
    head_x: f32,
    head_y: f32,
    ux: f32,
    uy: f32,
    length: f32,
    max_hw: f32,
) -> Option<SkiaPath> {
    if length < 3.0 || max_hw < 0.4 {
        return None;
    }
    let nx = -uy;
    let ny = ux;
    let p_head = (head_x, head_y);
    let p_sw = (head_x - ux * (length * 0.22), head_y - uy * (length * 0.22));
    let p_mid = (head_x - ux * (length * 0.56), head_y - uy * (length * 0.56));
    let p_tail = (head_x - ux * length, head_y - uy * length);

    let mut pb = PathBuilder::new();
    pb.move_to(p_head.0, p_head.1);
    pb.quad_to(
        p_sw.0 + nx * max_hw,
        p_sw.1 + ny * max_hw,
        p_mid.0 + nx * (max_hw * 0.52),
        p_mid.1 + ny * (max_hw * 0.52),
    );
    pb.line_to(p_tail.0, p_tail.1);
    pb.line_to(
        p_mid.0 - nx * (max_hw * 0.52),
        p_mid.1 - ny * (max_hw * 0.52),
    );
    pb.quad_to(
        p_sw.0 - nx * max_hw,
        p_sw.1 - ny * max_hw,
        p_head.0,
        p_head.1,
    );
    pb.close();
    pb.finish()
}

/// Render **High-Speed Comic Motion-Blur Dash** (`tiny-skia`) behind a fast-moving Dango:
/// 3-4 stepped stretched clay afterimage ghosts trailing along `-u` (`-0.65r`, `-1.35r`, `-2.15r`,
/// `-3.0r`) with smoothly decaying alpha (`0.42 → 0.26 → 0.14 → 0.06`) in the agent's role
/// shell/primary hue, plus 2-3 crisp tapered anime wind-streak wisps flanking the streaking body!
#[allow(clippy::too_many_arguments)]
pub fn render_motion_blur_dash_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    cx: f32,
    cy: f32,
    radius: f32,
    vx: f32,
    vy: f32,
    role: Option<&str>,
    override_primary_rgb: Option<(u8, u8, u8)>,
    scale: f32,
    opacity: f32,
) -> bool {
    let mb = &pack.family.motion_blur;
    let op = opacity.clamp(0.0, 1.0);
    let spd = vx.hypot(vy);
    if !mb.enabled || radius < 4.0 || op <= 0.02 || spd <= 95.0 {
        return false;
    }

    let role_tok = pack.resolve_role(role);
    let sil_key = role_tok.map_or("seed", |rt| rt.silhouette.as_str());
    let Some(sil) = pack
        .silhouettes
        .get(sil_key)
        .or_else(|| pack.silhouettes.get("seed"))
    else {
        return false;
    };

    let ux = vx / spd;
    let uy = vy / spd;
    let nx = -uy;
    let ny = ux;
    let theta_deg = uy.atan2(ux).to_degrees();
    let dash_t = ((spd - 95.0) / 240.0).clamp(0.24, 1.0);
    let lx = cx - origin_x;
    let ly = cy - origin_y;

    let shell_rgb = pack.resolve_color_token("shellFill", role_tok, override_primary_rgb);
    let primary_rgb = pack.resolve_color_token("primary", role_tok, override_primary_rgb);
    let ice_rgb = pack.resolve_color_token("classicEye", role_tok, override_primary_rgb);

    // 1. Stepped motion-blur clay afterimage ghosts trailing behind along `-u` (farthest -> closest)
    let count = mb.afterimage_count.clamp(1, 6);
    const OFFSETS_R: [f32; 4] = [0.65, 1.35, 2.15, 3.00];
    const ALPHA_RATIOS: [f32; 4] = [1.0, 0.26 / 0.42, 0.14 / 0.42, 0.06 / 0.42];
    let base_alpha = mb.afterimage_alpha.clamp(0.05, 0.85);
    let stretch_f = mb.stretch_factor.clamp(1.0, 2.2);
    let squash_f = mb.squash_factor.clamp(0.45, 1.0);

    let mut drew_any = false;
    for i in (0..count).rev() {
        let off_r = if i < OFFSETS_R.len() {
            OFFSETS_R[i]
        } else {
            3.0 + 0.85 * ((i - 3) as f32)
        };
        let alpha_ratio = if i < ALPHA_RATIOS.len() {
            ALPHA_RATIOS[i]
        } else {
            (0.06 / 0.42) * 0.65f32.powi((i - 3) as i32)
        };
        let ghost_alpha = (base_alpha * alpha_ratio * dash_t * op).clamp(0.0, 0.92);
        if ghost_alpha <= 0.01 {
            continue;
        }
        let frac = if count > 1 {
            (i as f32) / ((count - 1) as f32)
        } else {
            0.0
        };
        let gx = lx - ux * (radius * off_r);
        let gy = ly - uy * (radius * off_r);
        let g_scale = (1.0 - 0.055 * (i as f32)).max(0.70);
        let g_stretch = 1.0 + (stretch_f - 1.0) * (0.82 + 0.24 * frac) * dash_t;
        let g_squash = 1.0 - (1.0 - squash_f) * (0.82 + 0.22 * frac) * dash_t;

        let ghost_xf = Transform::from_translate(gx, gy)
            .pre_rotate(theta_deg)
            .pre_scale(radius * g_stretch * g_scale, radius * g_squash * g_scale)
            .pre_rotate(-theta_deg);
        let ghost_rgb = blend_rgb(shell_rgb, primary_rgb, 0.35 + 0.45 * frac);
        if i < 2 {
            if let Some(p) = sil.path.clone().transform(ghost_xf) {
                pixmap.fill_path(
                    &p,
                    &paint_rgba(ghost_rgb, ghost_alpha),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                pixmap.stroke_path(
                    &p,
                    &paint_rgba(primary_rgb, ghost_alpha * 0.72),
                    &round_stroke((1.35 * scale).max(1.0)),
                    Transform::identity(),
                    None,
                );
                drew_any = true;
            }
        } else {
            pixmap.fill_path(
                &sil.path,
                &paint_rgba(ghost_rgb, ghost_alpha),
                FillRule::Winding,
                ghost_xf,
                None,
            );
            drew_any = true;
        }
    }

    // 2. Crisp tapered anime wind-streak wisps flanking the streaking clay body
    let wisp_count = mb.wind_streaks.min(6);
    const FLANK_SPECS: [(f32, f32, f32, f32); 6] = [
        // (lateral_r, forward_start_r, length_r, half_width_r)
        (-1.02, 0.22, 3.25, 0.105),
        (1.02, 0.14, 3.05, 0.100),
        (-0.34, -0.35, 3.65, 0.082),
        (0.38, -0.45, 3.30, 0.075),
        (-1.38, -0.20, 2.55, 0.070),
        (1.38, -0.26, 2.45, 0.070),
    ];
    for &(lat_r, fwd_r, len_r, hw_r) in FLANK_SPECS.iter().take(wisp_count) {
        let hx = lx + ux * (radius * fwd_r) + nx * (radius * lat_r);
        let hy = ly + uy * (radius * fwd_r) + ny * (radius * lat_r);
        let len = (radius * len_r * (0.72 + 0.38 * dash_t)).max(16.0 * scale);
        let max_hw = (radius * hw_r).clamp(1.3 * scale, 4.2 * scale);
        if let Some(wisp) = tapered_wind_wisp_path(hx, hy, ux, uy, len, max_hw) {
            let tail_x = hx - ux * len;
            let tail_y = hy - uy * len;
            let lead_rgb = if lat_r.abs() > 0.8 {
                (255, 255, 255)
            } else {
                ice_rgb
            };
            let w_op = (dash_t * op).clamp(0.0, 1.0);
            if let Some(grad) = LinearGradient::new(
                Point::from_xy(hx, hy),
                Point::from_xy(tail_x, tail_y),
                vec![
                    GradientStop::new(
                        0.0,
                        Color::from_rgba8(lead_rgb.0, lead_rgb.1, lead_rgb.2, (238.0 * w_op) as u8),
                    ),
                    GradientStop::new(
                        0.42,
                        Color::from_rgba8(
                            primary_rgb.0,
                            primary_rgb.1,
                            primary_rgb.2,
                            (185.0 * w_op) as u8,
                        ),
                    ),
                    GradientStop::new(
                        1.0,
                        Color::from_rgba8(primary_rgb.0, primary_rgb.1, primary_rgb.2, 0),
                    ),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let paint = Paint {
                    shader: grad,
                    anti_alias: true,
                    ..Paint::default()
                };
                pixmap.fill_path(
                    &wisp,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            } else {
                pixmap.fill_path(
                    &wisp,
                    &paint_rgba(lead_rgb, 0.78 * w_op),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            drew_any = true;
        }
    }

    drew_any
}

/// Render **High-Speed Comic Motion-Blur Dash** onto the Windows premultiplied-BGRA32 `Canvas`.
#[cfg(windows)]
#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn render_motion_blur_dash(
    canvas: &mut Canvas<'_>,
    cx: f32,
    cy: f32,
    radius: f32,
    vx: f32,
    vy: f32,
    role: Option<&str>,
    override_primary_rgb: Option<(u8, u8, u8)>,
    scale: f32,
    opacity: f32,
) -> bool {
    let pack = current_design_pack();
    render_motion_blur_dash_with_pack(
        canvas,
        &pack,
        cx,
        cy,
        radius,
        vx,
        vy,
        role,
        override_primary_rgb,
        scale,
        opacity,
    )
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_motion_blur_dash_with_pack(
    canvas: &mut Canvas<'_>,
    pack: &CompiledDesignPack,
    cx: f32,
    cy: f32,
    radius: f32,
    vx: f32,
    vy: f32,
    role: Option<&str>,
    override_primary_rgb: Option<(u8, u8, u8)>,
    scale: f32,
    opacity: f32,
) -> bool {
    let spd = vx.hypot(vy);
    if !pack.family.motion_blur.enabled || radius < 4.0 || opacity <= 0.02 || spd <= 95.0 {
        return false;
    }
    let ux = vx / spd;
    let uy = vy / spd;
    let max_trail = radius * (3.85 + pack.family.motion_blur.stretch_factor * 0.9);
    let tail_x = cx - ux * max_trail;
    let tail_y = cy - uy * max_trail;
    let pad = (radius * 2.1 + 16.0 * scale).ceil();
    let x0 = cx.min(tail_x) - pad;
    let y0 = cy.min(tail_y) - pad;
    let x1 = cx.max(tail_x) + pad;
    let y1 = cy.max(tail_y) + pad;

    let mut rendered = false;
    with_local_pixmap_onto_canvas(
        canvas,
        x0.floor() as i32,
        y0.floor() as i32,
        x1.ceil() as i32,
        y1.ceil() as i32,
        |pixmap, ox, oy| {
            rendered = render_motion_blur_dash_pixmap(
                pack,
                pixmap,
                ox,
                oy,
                cx,
                cy,
                radius,
                vx,
                vy,
                role,
                override_primary_rgb,
                scale,
                opacity,
            );
        },
    );
    rendered
}

// ---------------------------------------------------------------------------
// Data-Driven Declarative FX Renderer (`effects.v1.json`)
// ---------------------------------------------------------------------------

/// Render a declarative FX recipe from `effects.v1.json` directly into a `tiny_skia::PixmapMut`.
/// Returns `true` if the recipe existed and rendered at least one primitive.
#[allow(clippy::too_many_arguments)]
pub fn render_fx_recipe_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    fx_id: &str,
    local_x: f32,
    local_y: f32,
    size_px: f32,
    frame_idx: usize,
    role: Option<&str>,
    override_primary: Option<(u8, u8, u8)>,
    rotation_rad: f32,
    flip_x: bool,
    opacity: f32,
) -> bool {
    let op = opacity.clamp(0.0, 1.0);
    if size_px <= 1.0 || op <= 0.01 {
        return false;
    }
    let Some(recipe) = pack.effects.get(fx_id) else {
        return false;
    };
    if recipe.frames.is_empty() {
        return false;
    }
    let frame = &recipe.frames[frame_idx % recipe.frames.len()];
    let role_tok = pack.resolve_role(role);
    let scale = size_px / FX_DESIGN_GRID;
    let ax = recipe.anchor[0] * FX_DESIGN_GRID;
    let ay = recipe.anchor[1] * FX_DESIGN_GRID;

    let mut xf = Transform::from_translate(local_x, local_y);
    if rotation_rad.abs() > 1e-4 {
        xf = xf.pre_rotate(rotation_rad.to_degrees());
    }
    let sx = if flip_x { -scale } else { scale };
    xf = xf.pre_scale(sx, scale).pre_translate(-ax, -ay);

    let mut drew_any = false;
    for prim in frame {
        let eff_op = op * prim.opacity;
        if eff_op <= 0.01 {
            continue;
        }
        let Some(tpath) = prim.path.clone().transform(xf) else {
            continue;
        };
        if let Some(fill_tok) = prim.fill.as_deref() {
            let rgb = pack.resolve_color_token(fill_tok, role_tok, override_primary);
            pixmap.fill_path(
                &tpath,
                &paint_rgba(rgb, eff_op),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            drew_any = true;
        }
        if let Some(stroke_tok) = prim.stroke.as_deref() {
            let rgb = pack.resolve_color_token(stroke_tok, role_tok, override_primary);
            let sw = (prim.width * scale).max(0.9);
            pixmap.stroke_path(
                &tpath,
                &paint_rgba(rgb, eff_op),
                &round_stroke(sw),
                Transform::identity(),
                None,
            );
            drew_any = true;
        }
    }
    drew_any
}

/// Render a declarative `effects.v1.json` FX recipe onto the overlay `Canvas`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_fx_recipe(
    canvas: &mut Canvas<'_>,
    fx_id: &str,
    world_x: f32,
    world_y: f32,
    size_px: f32,
    frame_idx: usize,
    role: Option<&str>,
    override_primary: Option<(u8, u8, u8)>,
    rotation_rad: f32,
    flip_x: bool,
    opacity: f32,
) -> bool {
    let pack = current_design_pack();
    render_fx_recipe_with_pack(
        canvas,
        &pack,
        fx_id,
        world_x,
        world_y,
        size_px,
        frame_idx,
        role,
        override_primary,
        rotation_rad,
        flip_x,
        opacity,
    )
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_fx_recipe_with_pack(
    canvas: &mut Canvas<'_>,
    pack: &CompiledDesignPack,
    fx_id: &str,
    world_x: f32,
    world_y: f32,
    size_px: f32,
    frame_idx: usize,
    role: Option<&str>,
    override_primary: Option<(u8, u8, u8)>,
    rotation_rad: f32,
    flip_x: bool,
    opacity: f32,
) -> bool {
    if !pack.effects.contains_key(fx_id) || size_px <= 1.0 || opacity <= 0.01 {
        return false;
    }
    let pad = (size_px * 1.25).ceil();
    let mut rendered = false;
    with_local_pixmap_onto_canvas(
        canvas,
        (world_x - pad).floor() as i32,
        (world_y - pad).floor() as i32,
        (world_x + pad).ceil() as i32,
        (world_y + pad).ceil() as i32,
        |pixmap, ox, oy| {
            rendered = render_fx_recipe_pixmap(
                pack,
                pixmap,
                fx_id,
                world_x - ox,
                world_y - oy,
                size_px,
                frame_idx,
                role,
                override_primary,
                rotation_rad,
                flip_x,
                opacity,
            );
        },
    );
    rendered
}

// ---------------------------------------------------------------------------
// Tail-Append Caret & Elastic Parabolic Bezier Output Arc (`tiny-skia`)
// ---------------------------------------------------------------------------

/// Draw a compact, zero-box role-hue breathing vertical caret pill (3px × 28px scaled) at the
/// active typing tail, plus an emerald `#10B981` radial completion ripple + `✓` sparkle on save
/// chords (`Ctrl+S` / `Cmd+S`), using `tiny-skia`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_typing_tail_caret(
    canvas: &mut Canvas<'_>,
    tail_x: f32,
    tail_cy: f32,
    role: Option<&str>,
    rgb: (u8, u8, u8),
    is_save_chord: bool,
    is_verified: bool,
    anim_phase: f32,
    elapsed_secs: f32,
    scale: f32,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    if op <= 0.02 {
        return;
    }
    let pack = current_design_pack();
    let emerald = pack.resolve_color_token("success", None, None);
    let accent = if is_save_chord || is_verified {
        emerald
    } else {
        rgb
    };
    let caret_w = (3.0 * scale).clamp(2.4, 5.0);
    let caret_h = (28.0 * scale).clamp(18.0, 42.0);
    let breath = 0.48 + 0.52 * (0.5 + 0.5 * (anim_phase * 2.8).sin());

    let pad = (if is_save_chord || is_verified {
        44.0
    } else {
        26.0
    } * scale)
        .ceil();

    with_local_pixmap_onto_canvas(
        canvas,
        (tail_x - pad).floor() as i32,
        (tail_cy - pad).floor() as i32,
        (tail_x + pad).ceil() as i32,
        (tail_cy + pad).ceil() as i32,
        |pixmap, ox, oy| {
            let lx = tail_x - ox;
            let ly = tail_cy - oy;

            if is_save_chord || is_verified {
                // Clean emerald radial completion ripple(s) right at the typing tail (ZERO full-row box!)
                let wave1 = (elapsed_secs * 1.55).fract();
                let wave2 = (wave1 + 0.5).fract();
                for (wave, alpha_mul) in [(wave1, 0.85f32), (wave2, 0.55f32)] {
                    let rr = (6.0 + wave * 24.0) * scale;
                    let wa = ((1.0 - wave).powf(1.15) * alpha_mul * op).clamp(0.0, 1.0);
                    if let Some(ring) = PathBuilder::from_circle(lx, ly, rr) {
                        pixmap.stroke_path(
                            &ring,
                            &paint_rgba(emerald, wa),
                            &round_stroke((2.4 * (1.0 - wave * 0.45) * scale).max(1.2)),
                            Transform::identity(),
                            None,
                        );
                    }
                }
                // Soft emerald glow core
                if let Some(glow) = PathBuilder::from_circle(lx, ly, 12.0 * scale) {
                    pixmap.fill_path(
                        &glow,
                        &paint_rgba(emerald, op * 0.24),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                // Crisp `verified-check` badge/sparkle right beside the typing tail
                let frame = if is_verified {
                    2
                } else {
                    ((elapsed_secs * 6.0) as usize) % 3
                };
                let _ = render_fx_recipe_pixmap(
                    &pack,
                    pixmap,
                    "verified-check",
                    lx + 3.0 * scale,
                    ly - 2.0 * scale,
                    36.0 * scale,
                    frame,
                    role,
                    Some(emerald),
                    0.0,
                    false,
                    op,
                );
            }

            // Soft glowing pill aura behind the compact 3px x 28px vertical caret
            if let Some(aura) = rounded_rect_path(
                lx - caret_w * 1.35,
                ly - caret_h * 0.5 - 2.0 * scale,
                caret_w * 2.7,
                caret_h + 4.0 * scale,
                caret_w * 1.35,
            ) {
                pixmap.fill_path(
                    &aura,
                    &paint_rgba(accent, op * breath * 0.28),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            // Crisp 3px x 28px glowing pill vertical caret bar
            if let Some(pill) = rounded_rect_path(
                lx - caret_w * 0.5,
                ly - caret_h * 0.5,
                caret_w,
                caret_h,
                caret_w * 0.5,
            ) {
                pixmap.fill_path(
                    &pill,
                    &paint_rgba(accent, op * (0.62 + 0.38 * breath)),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            // Subtle bright inner core specular highlight
            if let Some(core) = rounded_rect_path(
                lx - caret_w * 0.22,
                ly - caret_h * 0.38,
                (caret_w * 0.44).max(1.0),
                caret_h * 0.76,
                caret_w * 0.22,
            ) {
                pixmap.fill_path(
                    &core,
                    &paint_rgba((255, 255, 255), op * breath * 0.58),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        },
    );
}

/// Draw a smooth, anti-aliased `tiny-skia` elastic parabolic Bezier output arc (with gradient
/// speed-tail & subtle comic burst ticks) launching from the typing tail `(start_x, start_y)`
/// up/outward to the floating keycap `(end_x, end_y)`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_typing_output_arc(
    canvas: &mut Canvas<'_>,
    start_x: f32,
    start_y: f32,
    end_x: f32,
    end_y: f32,
    role: Option<&str>,
    rgb: (u8, u8, u8),
    is_save_chord: bool,
    launch_progress: f32,
    elapsed_secs: f32,
    scale: f32,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    if op <= 0.03 {
        return;
    }
    let pack = current_design_pack();
    let accent = if is_save_chord {
        pack.resolve_color_token("success", None, None)
    } else {
        rgb
    };
    let ink = pack.resolve_color_token("contour", None, None);

    let mid_x = (start_x + end_x) * 0.5 - (end_x - start_x).signum() * 8.0 * scale;
    let lift = ((end_x - start_x).hypot(end_y - start_y) * 0.38).clamp(18.0 * scale, 56.0 * scale);
    let ctrl_y = start_y.min(end_y) - lift;

    let pad = (28.0 * scale).ceil();
    let min_x = start_x.min(end_x).min(mid_x) - pad;
    let max_x = start_x.max(end_x).max(mid_x) + pad;
    let min_y = start_y.min(end_y).min(ctrl_y) - pad;
    let max_y = start_y.max(end_y).max(ctrl_y) + pad;

    with_local_pixmap_onto_canvas(
        canvas,
        min_x.floor() as i32,
        min_y.floor() as i32,
        max_x.ceil() as i32,
        max_y.ceil() as i32,
        |pixmap, ox, oy| {
            let sx = start_x - ox;
            let sy = start_y - oy;
            let cx = mid_x - ox;
            let cy = ctrl_y - oy;
            let ex = end_x - ox;
            let ey = end_y - oy;

            let mut pb = PathBuilder::new();
            pb.move_to(sx, sy);
            pb.quad_to(cx, cy, ex, ey);
            if let Some(arc_path) = pb.finish() {
                // Soft outer gradient speed-tail glow
                if let Some(grad) = LinearGradient::new(
                    Point::from_xy(sx, sy),
                    Point::from_xy(ex, ey),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(accent.0, accent.1, accent.2, 0)),
                        GradientStop::new(
                            0.45,
                            Color::from_rgba8(accent.0, accent.1, accent.2, (110.0 * op) as u8),
                        ),
                        GradientStop::new(
                            1.0,
                            Color::from_rgba8(accent.0, accent.1, accent.2, (220.0 * op) as u8),
                        ),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let mut glow_paint = Paint {
                        shader: grad,
                        anti_alias: true,
                        ..Paint::default()
                    };
                    pixmap.stroke_path(
                        &arc_path,
                        &glow_paint,
                        &round_stroke((6.0 * scale).max(4.0)),
                        Transform::identity(),
                        None,
                    );
                    glow_paint.anti_alias = true;
                }

                // Crisp main elastic gradient ribbon
                if let Some(grad) = LinearGradient::new(
                    Point::from_xy(sx, sy),
                    Point::from_xy(ex, ey),
                    vec![
                        GradientStop::new(
                            0.0,
                            Color::from_rgba8(accent.0, accent.1, accent.2, (28.0 * op) as u8),
                        ),
                        GradientStop::new(
                            0.65,
                            Color::from_rgba8(accent.0, accent.1, accent.2, (238.0 * op) as u8),
                        ),
                        GradientStop::new(
                            1.0,
                            Color::from_rgba8(255, 255, 255, (245.0 * op) as u8),
                        ),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let paint = Paint {
                        shader: grad,
                        anti_alias: true,
                        ..Paint::default()
                    };
                    pixmap.stroke_path(
                        &arc_path,
                        &paint,
                        &round_stroke((2.4 * scale).max(1.7)),
                        Transform::identity(),
                        None,
                    );
                }
            }

            // Declarative `key-impact` comic burst ticks right at the typing tail launch origin!
            if launch_progress < 0.55 {
                let burst_fade = (1.0 - launch_progress / 0.55).clamp(0.0, 1.0);
                let frame = ((elapsed_secs * 9.0) as usize) % 3;
                let _ = render_fx_recipe_pixmap(
                    &pack,
                    pixmap,
                    "key-impact",
                    sx,
                    sy,
                    (28.0 * scale).max(20.0),
                    frame,
                    role,
                    Some(accent),
                    0.0,
                    false,
                    op * burst_fade * 0.92,
                );
            }

            // 3 tiny crisp comic burst ticks near the upper launch bend
            let tick_t = 0.25f32;
            let u = 1.0 - tick_t;
            let tx = u * u * sx + 2.0 * u * tick_t * cx + tick_t * tick_t * ex;
            let ty = u * u * sy + 2.0 * u * tick_t * cy + tick_t * tick_t * ey;
            for (ang_deg, len) in [(-135.0f32, 6.0f32), (-95.0, 7.5), (-50.0, 5.5)] {
                let rad = ang_deg.to_radians();
                let mut tb = PathBuilder::new();
                tb.move_to(tx + rad.cos() * 4.0 * scale, ty + rad.sin() * 4.0 * scale);
                tb.line_to(
                    tx + rad.cos() * (4.0 + len) * scale,
                    ty + rad.sin() * (4.0 + len) * scale,
                );
                if let Some(tp) = tb.finish() {
                    pixmap.stroke_path(
                        &tp,
                        &paint_rgba(ink, op * 0.65),
                        &round_stroke((2.1 * scale).max(1.5)),
                        Transform::identity(),
                        None,
                    );
                    pixmap.stroke_path(
                        &tp,
                        &paint_rgba(accent, op * 0.92),
                        &round_stroke((1.2 * scale).max(1.0)),
                        Transform::identity(),
                        None,
                    );
                }
            }
        },
    );
}

// ---------------------------------------------------------------------------
// Operator Desk (Mini Comic Keyboard & Mouse), Studio Viewfinder,
// Dango Radial Progress Ring + Work-Station Card, and Meteor Relay Arc
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseActiveButton {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseActionCue {
    /// Left mouse button glows + 2 crisp concentric click-wave arcs `((` pulsing outward.
    Click,
    /// Glowing scroll wheel + clear curved bidirectional rotation/scroll arrows `↻` hugging the mouse.
    OrbitRotate,
    /// Horizontal glide motion-blur ticks `« »` beside the mouse + glowing scroll wheel.
    TimelineScrub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayAssetKind {
    Cube,
    Crystal,
    MaterialOrb,
}

impl RelayAssetKind {
    pub fn from_modifier(modifier: &str) -> Self {
        let m = modifier.to_ascii_lowercase();
        if m.contains("mat")
            || m.contains("shader")
            || m.contains("orb")
            || m.contains("tex")
            || m.contains("lookdev")
            || m.contains("pbr")
        {
            Self::MaterialOrb
        } else if m.contains("crystal")
            || m.contains("shard")
            || m.contains("vfx")
            || m.contains("fx")
            || m.contains("sim")
            || m.contains("rig")
            || m.contains("joint")
        {
            Self::Crystal
        } else {
            Self::Cube
        }
    }
}

/// Build a softly rounded 2.5D perspective trapezoid path centered at `(cx, cy)`.
fn rounded_trapezoid_path(
    cx: f32,
    cy: f32,
    top_w: f32,
    bot_w: f32,
    h: f32,
    corner_r: f32,
) -> Option<SkiaPath> {
    if top_w <= 1.0 || bot_w <= 1.0 || h <= 1.0 {
        return None;
    }
    let y0 = cy - h * 0.5;
    let y1 = cy + h * 0.5;
    let tl = (cx - top_w * 0.5, y0);
    let tr = (cx + top_w * 0.5, y0);
    let br = (cx + bot_w * 0.5, y1);
    let bl = (cx - bot_w * 0.5, y1);
    let r = corner_r.clamp(0.5, (top_w.min(bot_w) * 0.25).min(h * 0.42));

    let lerp_pt = |a: (f32, f32), b: (f32, f32), dist: f32| -> (f32, f32) {
        let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-4);
        let t = (dist / len).clamp(0.0, 0.45);
        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
    };

    let p0 = lerp_pt(tl, tr, r);
    let p1 = lerp_pt(tr, tl, r);
    let p2 = lerp_pt(tr, br, r);
    let p3 = lerp_pt(br, tr, r);
    let p4 = lerp_pt(br, bl, r);
    let p5 = lerp_pt(bl, br, r);
    let p6 = lerp_pt(bl, tl, r);
    let p7 = lerp_pt(tl, bl, r);

    let mut pb = PathBuilder::new();
    pb.move_to(p0.0, p0.1);
    pb.line_to(p1.0, p1.1);
    pb.quad_to(tr.0, tr.1, p2.0, p2.1);
    pb.line_to(p3.0, p3.1);
    pb.quad_to(br.0, br.1, p4.0, p4.1);
    pb.line_to(p5.0, p5.1);
    pb.quad_to(bl.0, bl.1, p6.0, p6.1);
    pb.line_to(p7.0, p7.1);
    pb.quad_to(tl.0, tl.1, p0.0, p0.1);
    pb.close();
    pb.finish()
}

/// Compute a safe screen-space center `(kb_x, kb_y)` for the Operator Desk mini comic keyboard
/// directly beneath/in front of the Fold Clay Dango (`cy + r * 0.92`), avoiding the typing tail
/// and keeping clear of window edges and the bottom IME candidate strip.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_operator_desk_keyboard_pos(
    pack: &CompiledDesignPack,
    dango_cx: f32,
    dango_cy: f32,
    radius: f32,
    typing_tail: Option<[f32; 2]>,
    canvas_w: f32,
    canvas_h: f32,
    scale: f32,
) -> Option<[f32; 2]> {
    let desk = &pack.family.desk;
    if !desk.enabled || radius < 4.0 {
        return None;
    }
    let kb_w = (radius * desk.keyboard_width_r).max(46.0 * scale);
    let kb_h = (radius * desk.keyboard_height_r).max(20.0 * scale);
    let mut kx = dango_cx;
    let mut ky = dango_cy + radius * 1.04;

    // Safe standoff from active typing tail so the keyboard never occludes typed text
    if let Some([tx, ty]) = typing_tail {
        let overlap_x = (tx - kx).abs() < kb_w * 0.62 + 12.0 * scale;
        let overlap_y = (ty - ky).abs() < kb_h * 0.72 + 14.0 * scale;
        if overlap_x && overlap_y {
            let push_dir = if dango_cx >= tx { 1.0f32 } else { -1.0f32 };
            kx += push_dir * (kb_w * 0.32);
            if dango_cy <= ty {
                ky = dango_cy + radius * 0.76;
            }
        }
    }

    let min_x = kb_w * 0.5 + 8.0 * scale;
    let max_x = (canvas_w - kb_w * 0.5 - 8.0 * scale).max(min_x);
    let min_y = kb_h * 0.5 + 8.0 * scale;
    // Keep clear of bottom Windows IME candidate bar margin
    let max_y = (canvas_h - kb_h * 0.5 - 38.0 * scale).max(min_y);
    Some([kx.clamp(min_x, max_x), ky.clamp(min_y, max_y)])
}

/// Compute a safe screen-space center `(mx, my)` for the Operator Desk mini comic mouse tucked
/// cleanly beside the Fold Clay Dango (viewer-left by default per Spec Chapter 10 `#desk`).
#[must_use]
pub fn compute_operator_desk_mouse_pos(
    pack: &CompiledDesignPack,
    dango_cx: f32,
    dango_cy: f32,
    radius: f32,
    canvas_w: f32,
    canvas_h: f32,
    scale: f32,
) -> Option<[f32; 2]> {
    let desk = &pack.family.desk;
    if !desk.enabled || radius < 4.0 {
        return None;
    }
    let mw = (radius * desk.mouse_width_r).max(16.0 * scale);
    let mh = (radius * desk.mouse_height_r).max(22.0 * scale);
    let preferred_side = if desk
        .mouse_side_front_view
        .eq_ignore_ascii_case("viewer_right")
    {
        1.0f32
    } else {
        -1.0f32
    };
    let offset_x = radius * 1.36 + mw * 0.46;
    let mut mx = dango_cx + preferred_side * offset_x;
    if mx - mw * 0.5 < 8.0 * scale {
        mx = dango_cx + offset_x;
    } else if mx + mw * 0.5 > canvas_w - 8.0 * scale {
        mx = dango_cx - offset_x;
    }
    let my = (dango_cy + radius * 0.52).clamp(
        mh * 0.5 + 8.0 * scale,
        (canvas_h - mh * 0.5 - 12.0 * scale).max(mh * 0.5 + 8.0 * scale),
    );
    let min_x = mw * 0.5 + 6.0 * scale;
    let max_x = (canvas_w - mw * 0.5 - 6.0 * scale).max(min_x);
    Some([mx.clamp(min_x, max_x), my])
}

/// Render the 2.5D tilted trapezoidal cream comic Operator Desk keyboard into a `tiny_skia::PixmapMut`.
#[allow(clippy::too_many_arguments)]
pub fn render_operator_desk_keyboard_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    center_x: f32,
    center_y: f32,
    radius: f32,
    role_rgb: (u8, u8, u8),
    anim_phase: f32,
    scale: f32,
    opacity: f32,
) {
    let desk = &pack.family.desk;
    let op = opacity.clamp(0.0, 1.0);
    if !desk.enabled || radius < 4.0 || op <= 0.02 {
        return;
    }
    let surface_rgb = parse_hex_color(&desk.surface_color).unwrap_or((255, 248, 232));
    let key_rgb = parse_hex_color(&desk.key_color).unwrap_or((229, 220, 203));
    let ink_rgb = parse_hex_color(&desk.ink_color).unwrap_or((57, 39, 53));
    let lip_rgb = darken_rgb(surface_rgb, 0.86);
    let active_alpha = desk.key_active_alpha.clamp(0.1, 1.0);

    let kb_w = (radius * desk.keyboard_width_r).max(46.0 * scale);
    let kb_h = (radius * desk.keyboard_height_r).max(20.0 * scale);
    let top_w = kb_w * 0.87;
    let bot_w = kb_w;
    let lx = center_x - origin_x;
    let ly = center_y - origin_y;
    let corner_r = (kb_h * 0.22).clamp(3.6 * scale, 8.5 * scale);
    let ink_w = (desk.ink_width_px * scale).max(1.75);

    // 1. Subtle soft drop shadow underneath chassis
    if let Some(sh) = rounded_trapezoid_path(
        lx + 1.4 * scale,
        ly + 3.8 * scale,
        top_w,
        bot_w,
        kb_h,
        corner_r,
    ) {
        pixmap.fill_path(
            &sh,
            &paint_rgba(ink_rgb, op * 0.20),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 2. 2.5D extruded cream base lip
    let lip_dy = (3.2 * scale).max(2.2);
    if let Some(lip) = rounded_trapezoid_path(lx, ly + lip_dy, top_w, bot_w, kb_h, corner_r) {
        pixmap.fill_path(
            &lip,
            &paint_rgba(lip_rgb, op),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &lip,
            &paint_rgba(ink_rgb, op),
            &round_stroke(ink_w),
            Transform::identity(),
            None,
        );
    }

    // 3. Main cream trapezoidal deck
    if let Some(body) = rounded_trapezoid_path(lx, ly, top_w, bot_w, kb_h, corner_r) {
        pixmap.fill_path(
            &body,
            &paint_rgba(surface_rgb, op),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &body,
            &paint_rgba(ink_rgb, op),
            &round_stroke(ink_w),
            Transform::identity(),
            None,
        );
    }

    // 4. Three neat rows of higher-contrast keycap slots + bottom spacebar row
    let inner_top = ly - kb_h * 0.42;
    let inner_h = kb_h * 0.84;
    let row_gap = (1.9 * scale).max(1.2);
    let row_h = ((inner_h - row_gap * 3.0) / 4.0).max(2.6);
    let key_r = (row_h * 0.28).clamp(1.0, 2.8 * scale);

    // Beat-driven active key indices (1-2 keys illuminate brightly in role hue with `\ | /` click sparks)
    let beat = ((anim_phase * 6.0 / std::f32::consts::PI).floor() as i64).unsigned_abs() as usize;
    let active_left_row = (beat / 2) % 3;
    let active_left_col = (beat * 3 + 1) % 3;
    let active_right_row = (beat + 1) % 3;
    let active_right_col = 3 + ((beat * 2) % 3);
    let left_wave = (anim_phase * 6.0).sin();
    let right_wave = (anim_phase * 6.0 + std::f32::consts::PI).sin();
    let left_down = left_wave > 0.05;
    let right_down = right_wave > 0.05;
    let space_active = beat.is_multiple_of(5);
    let mut active_sparks: Vec<(f32, f32, f32)> = Vec::new();

    let row_counts = [7usize, 6usize, 6usize];
    for (row_idx, &cols) in row_counts.iter().enumerate() {
        let ry = inner_top + (row_idx as f32) * (row_h + row_gap);
        let v = ((ry + row_h * 0.5) - (ly - kb_h * 0.5)) / kb_h;
        let row_span = (top_w + (bot_w - top_w) * v.clamp(0.0, 1.0)) * 0.87;
        let col_gap = (1.75 * scale).max(1.1);
        let kw = ((row_span - col_gap * ((cols - 1) as f32)) / (cols as f32)).max(2.6);
        let row_x0 = lx - row_span * 0.5;

        for col in 0..cols {
            let kx = row_x0 + (col as f32) * (kw + col_gap);
            let is_left_hit = left_down && row_idx == active_left_row && col == active_left_col;
            let is_right_hit = right_down && row_idx == active_right_row && col == active_right_col;
            let is_active = is_left_hit || is_right_hit;
            let press_y = if is_active { 0.85 * scale } else { 0.0 };
            if let Some(kp) = rounded_rect_path(kx, ry + press_y, kw, row_h, key_r) {
                if is_active {
                    // Subtle luminous role-hue halo behind pressed keycap
                    if let Some(glow) = rounded_rect_path(
                        kx - 1.4 * scale,
                        ry + press_y - 1.4 * scale,
                        kw + 2.8 * scale,
                        row_h + 2.8 * scale,
                        key_r + 1.2 * scale,
                    ) {
                        pixmap.fill_path(
                            &glow,
                            &paint_rgba(role_rgb, op * 0.38),
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                }
                let fill = if is_active {
                    paint_rgba(role_rgb, op * active_alpha)
                } else {
                    paint_rgba(key_rgb, op)
                };
                pixmap.fill_path(&kp, &fill, FillRule::Winding, Transform::identity(), None);
                // Crisp subtle white top highlight on the illuminated active keycap
                if is_active
                    && let Some(hi) = rounded_rect_path(
                        kx + kw * 0.14,
                        ry + press_y + (row_h * 0.12).max(0.7),
                        kw * 0.72,
                        (row_h * 0.30).max(1.2),
                        (row_h * 0.14).max(0.5),
                    )
                {
                    pixmap.fill_path(
                        &hi,
                        &paint_rgba((255, 255, 255), op * 0.62),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                pixmap.stroke_path(
                    &kp,
                    &paint_rgba(ink_rgb, op * if is_active { 0.96 } else { 0.56 }),
                    &round_stroke(if is_active {
                        (1.25 * scale).max(0.95)
                    } else {
                        (0.95 * scale).max(0.75)
                    }),
                    Transform::identity(),
                    None,
                );
                if is_active {
                    let strength =
                        if is_left_hit { left_wave } else { right_wave }.clamp(0.25, 1.0);
                    active_sparks.push((kx + kw * 0.5, ry + press_y - 1.0 * scale, strength));
                }
            }
        }
    }

    // Bottom row: wide spacebar flanked by left/right modifier keys
    let sp_ry = inner_top + 3.0 * (row_h + row_gap);
    let sp_v = ((sp_ry + row_h * 0.5) - (ly - kb_h * 0.5)) / kb_h;
    let sp_span = (top_w + (bot_w - top_w) * sp_v.clamp(0.0, 1.0)) * 0.87;
    let sp_gap = (2.0 * scale).max(1.2);
    let mod_w = sp_span * 0.19;
    let bar_w = (sp_span - mod_w * 2.0 - sp_gap * 2.0).max(10.0);
    let sp_x0 = lx - sp_span * 0.5;
    let bottom_keys = [
        (sp_x0, mod_w, false),
        (sp_x0 + mod_w + sp_gap, bar_w, space_active),
        (sp_x0 + mod_w + sp_gap + bar_w + sp_gap, mod_w, false),
    ];
    for (bx, bw, active) in bottom_keys {
        let press_y = if active { 0.85 * scale } else { 0.0 };
        if let Some(kp) = rounded_rect_path(bx, sp_ry + press_y, bw, row_h, key_r) {
            let fill = if active {
                paint_rgba(role_rgb, op * active_alpha)
            } else {
                paint_rgba(key_rgb, op)
            };
            pixmap.fill_path(&kp, &fill, FillRule::Winding, Transform::identity(), None);
            if active
                && let Some(hi) = rounded_rect_path(
                    bx + bw * 0.12,
                    sp_ry + press_y + (row_h * 0.12).max(0.7),
                    bw * 0.76,
                    (row_h * 0.30).max(1.2),
                    (row_h * 0.14).max(0.5),
                )
            {
                pixmap.fill_path(
                    &hi,
                    &paint_rgba((255, 255, 255), op * 0.60),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            pixmap.stroke_path(
                &kp,
                &paint_rgba(ink_rgb, op * if active { 0.96 } else { 0.58 }),
                &round_stroke((1.0 * scale).max(0.8)),
                Transform::identity(),
                None,
            );
            if active {
                active_sparks.push((bx + bw * 0.5, sp_ry + press_y - 1.0 * scale, 0.85));
            }
        }
    }

    // 5. Crisp tiny comic click-sparks (`\ | /`) popping directly above each pressed keycap!
    for (sx, sy, strength) in active_sparks {
        let spark_op = (op * (0.65 + 0.35 * strength)).clamp(0.0, 1.0);
        let r0 = (2.2 * scale).max(1.6);
        let r1 = ((6.8 + 2.8 * strength) * scale).max(5.0);
        for (ang_deg, col) in [
            (-126.0f32, role_rgb),
            (-90.0, (255, 255, 255)),
            (-54.0, role_rgb),
        ] {
            let rad = ang_deg.to_radians();
            let mut pb = PathBuilder::new();
            pb.move_to(sx + rad.cos() * r0, sy + rad.sin() * r0);
            pb.line_to(sx + rad.cos() * r1, sy + rad.sin() * r1);
            if let Some(sp) = pb.finish() {
                pixmap.stroke_path(
                    &sp,
                    &paint_rgba(ink_rgb, spark_op * 0.82),
                    &round_stroke((2.8 * scale).max(2.0)),
                    Transform::identity(),
                    None,
                );
                pixmap.stroke_path(
                    &sp,
                    &paint_rgba(col, spark_op * 0.98),
                    &round_stroke((1.55 * scale).max(1.2)),
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}

/// Render the Operator Desk mini comic keyboard onto the Windows overlay `Canvas`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_operator_desk_keyboard(
    canvas: &mut Canvas<'_>,
    center_x: f32,
    center_y: f32,
    radius: f32,
    role_rgb: (u8, u8, u8),
    anim_phase: f32,
    scale: f32,
    opacity: f32,
) {
    let pack = current_design_pack();
    if !pack.family.desk.enabled || radius < 4.0 || opacity <= 0.02 {
        return;
    }
    let kb_w = (radius * pack.family.desk.keyboard_width_r).max(46.0 * scale);
    let kb_h = (radius * pack.family.desk.keyboard_height_r).max(20.0 * scale);
    let pad_x = (14.0 * scale).ceil();
    let pad_top = (22.0 * scale).ceil();
    let pad_bot = (12.0 * scale).ceil();
    with_local_pixmap_onto_canvas(
        canvas,
        (center_x - kb_w * 0.5 - pad_x).floor() as i32,
        (center_y - kb_h * 0.5 - pad_top).floor() as i32,
        (center_x + kb_w * 0.5 + pad_x).ceil() as i32,
        (center_y + kb_h * 0.5 + pad_bot).ceil() as i32,
        |pixmap, ox, oy| {
            render_operator_desk_keyboard_pixmap(
                &pack, pixmap, ox, oy, center_x, center_y, radius, role_rgb, anim_phase, scale,
                opacity,
            );
        },
    );
}

/// Helper that draws a small filled comic arrowhead at `(tip_x, tip_y)` pointing along `(ux, uy)`.
#[allow(clippy::too_many_arguments)]
fn draw_tiny_arrowhead_pixmap(
    pixmap: &mut PixmapMut<'_>,
    tip_x: f32,
    tip_y: f32,
    ux: f32,
    uy: f32,
    size: f32,
    fill_rgb: (u8, u8, u8),
    ink_rgb: (u8, u8, u8),
    scale: f32,
    op: f32,
) {
    let nx = -uy;
    let ny = ux;
    let bx = tip_x - ux * size;
    let by = tip_y - uy * size;
    let wing = size * 0.58;
    let mut pb = PathBuilder::new();
    pb.move_to(tip_x, tip_y);
    pb.line_to(bx + nx * wing, by + ny * wing);
    pb.line_to(bx - nx * wing, by - ny * wing);
    pb.close();
    if let Some(tri) = pb.finish() {
        pixmap.fill_path(
            &tri,
            &paint_rgba(fill_rgb, op),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &tri,
            &paint_rgba(ink_rgb, op * 0.92),
            &round_stroke((1.2 * scale).max(0.95)),
            Transform::identity(),
            None,
        );
    }
}

/// Render the enlarged Operator Desk rounded cream comic mini-mouse + crystal-clear action cues
/// (`Click` concentric wave arcs `((`, `OrbitRotate` curved bidirectional rotation arrows `↻`,
/// or `TimelineScrub` horizontal glide ticks `« »`) into a `tiny_skia::PixmapMut`.
#[allow(clippy::too_many_arguments)]
pub fn render_operator_desk_mouse_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    center_x: f32,
    center_y: f32,
    radius: f32,
    role_rgb: (u8, u8, u8),
    active_button: MouseActiveButton,
    action_cue: MouseActionCue,
    click_ripple: f32,
    anim_phase: f32,
    scale: f32,
    opacity: f32,
) {
    let desk = &pack.family.desk;
    let op = opacity.clamp(0.0, 1.0);
    if !desk.enabled || radius < 4.0 || op <= 0.02 {
        return;
    }
    let surface_rgb = parse_hex_color(&desk.surface_color).unwrap_or((255, 248, 232));
    let palm_shade_rgb = parse_hex_color(&desk.key_color).unwrap_or((229, 220, 203));
    let ink_rgb = parse_hex_color(&desk.ink_color).unwrap_or((57, 39, 53));
    let active_alpha = desk.key_active_alpha.clamp(0.1, 1.0);

    let mw = (radius * desk.mouse_width_r).max(16.0 * scale);
    let mh = (radius * desk.mouse_height_r).max(22.0 * scale);
    let lx = center_x - origin_x;
    let ly = center_y - origin_y;
    let x0 = lx - mw * 0.5;
    let y0 = ly - mh * 0.5;
    let rad = (mw * 0.48).min(mh * 0.46);
    let ink_w = (desk.ink_width_px * scale).max(1.75);
    let seam_y = ly - mh * 0.06;

    // 1. Soft drop shadow
    if let Some(sh) = rounded_rect_path(x0 + 1.6 * scale, y0 + 3.0 * scale, mw, mh, rad) {
        pixmap.fill_path(
            &sh,
            &paint_rgba(ink_rgb, op * 0.22),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 2. Cream rounded comic mouse shell + subtle lower palm shade for tactile depth
    if let Some(body) = rounded_rect_path(x0, y0, mw, mh, rad) {
        pixmap.fill_path(
            &body,
            &paint_rgba(surface_rgb, op),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(palm) = rounded_rect_path(
        x0 + 1.4 * scale,
        seam_y + 1.0 * scale,
        (mw - 2.8 * scale).max(4.0),
        (y0 + mh - seam_y - 2.2 * scale).max(4.0),
        (rad * 0.88).max(2.0),
    ) {
        pixmap.fill_path(
            &palm,
            &paint_rgba(palm_shade_rgb, op * 0.55),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 3. Active button highlight tint in vibrant role hue
    match active_button {
        MouseActiveButton::Left => {
            let mut pb = PathBuilder::new();
            let top_r = rad.min(mw * 0.48);
            pb.move_to(lx, y0 + ink_w * 0.30);
            pb.line_to(lx, seam_y);
            pb.line_to(x0 + ink_w * 0.30, seam_y);
            pb.line_to(x0 + ink_w * 0.30, y0 + top_r);
            pb.quad_to(
                x0 + ink_w * 0.30,
                y0 + ink_w * 0.30,
                x0 + top_r,
                y0 + ink_w * 0.30,
            );
            pb.close();
            if let Some(btn) = pb.finish() {
                pixmap.fill_path(
                    &btn,
                    &paint_rgba(role_rgb, op * active_alpha * 0.92),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            // Crisp specular top highlight glint on the active left mouse button
            if let Some(glint) = ellipse_path(
                lx - mw * 0.25,
                y0 + mh * 0.16,
                (mw * 0.12).max(1.8 * scale),
                (mh * 0.065).max(1.2 * scale),
            ) {
                pixmap.fill_path(
                    &glint,
                    &paint_rgba((255, 255, 255), op * 0.72),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        MouseActiveButton::Right => {
            let mut pb = PathBuilder::new();
            let top_r = rad.min(mw * 0.48);
            let x1 = x0 + mw - ink_w * 0.30;
            pb.move_to(lx, y0 + ink_w * 0.30);
            pb.line_to(x1 - top_r + ink_w * 0.30, y0 + ink_w * 0.30);
            pb.quad_to(x1, y0 + ink_w * 0.30, x1, y0 + top_r);
            pb.line_to(x1, seam_y);
            pb.line_to(lx, seam_y);
            pb.close();
            if let Some(btn) = pb.finish() {
                pixmap.fill_path(
                    &btn,
                    &paint_rgba(role_rgb, op * active_alpha * 0.92),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        MouseActiveButton::Middle => {
            if let Some(glow) =
                PathBuilder::from_circle(lx, y0 + mh * 0.25, (mw * 0.38).max(5.5 * scale))
            {
                pixmap.fill_path(
                    &glow,
                    &paint_rgba(role_rgb, op * active_alpha * 0.48),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }

    // 4. Divider seams + bold crisp comic ink outline (`2.2px`)
    let mut seams = PathBuilder::new();
    seams.move_to(x0 + 1.0 * scale, seam_y);
    seams.line_to(x0 + mw - 1.0 * scale, seam_y);
    seams.move_to(lx, y0 + 1.0 * scale);
    seams.line_to(lx, seam_y);
    if let Some(sp) = seams.finish() {
        pixmap.stroke_path(
            &sp,
            &paint_rgba(ink_rgb, op * 0.90),
            &round_stroke((1.35 * scale).max(1.1)),
            Transform::identity(),
            None,
        );
    }

    if let Some(body) = rounded_rect_path(x0, y0, mw, mh, rad) {
        pixmap.stroke_path(
            &body,
            &paint_rgba(ink_rgb, op),
            &round_stroke(ink_w),
            Transform::identity(),
            None,
        );
    }

    // 5. Distinct scroll wheel pill (bright vibrant role hue + animated scroll notch when Middle/Orbit/Scrub)
    let wheel_active = active_button == MouseActiveButton::Middle
        || matches!(
            action_cue,
            MouseActionCue::OrbitRotate | MouseActionCue::TimelineScrub
        );
    let wh_w = (mw * 0.23).clamp(3.4 * scale, 7.0 * scale);
    let wh_h = (mh * 0.25).clamp(5.8 * scale, 11.5 * scale);
    let wh_y = y0 + mh * 0.12;
    if let Some(wheel) = rounded_rect_path(lx - wh_w * 0.5, wh_y, wh_w, wh_h, wh_w * 0.5) {
        let wheel_rgb = if wheel_active { role_rgb } else { ink_rgb };
        pixmap.fill_path(
            &wheel,
            &paint_rgba(wheel_rgb, op * 0.98),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &wheel,
            &paint_rgba(ink_rgb, op),
            &round_stroke((1.25 * scale).max(1.0)),
            Transform::identity(),
            None,
        );
        if wheel_active {
            // Animated luminous scroll notch traveling along the wheel pill
            let notch_t = 0.22 + 0.56 * (0.5 + 0.5 * (anim_phase * 4.5).sin());
            if let Some(notch) =
                PathBuilder::from_circle(lx, wh_y + wh_h * notch_t, (wh_w * 0.28).max(1.1 * scale))
            {
                pixmap.fill_path(
                    &notch,
                    &paint_rgba((255, 255, 255), op * 0.96),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }

    // 6. Distinct, Crystal-Clear Mouse Action Cues!
    match action_cue {
        MouseActionCue::Click => {
            // 2 crisp concentric click-wave arcs `((` pulsing outward from the left mouse button!
            let rip = if click_ripple > 0.01 {
                click_ripple.clamp(0.0, 1.0)
            } else {
                (anim_phase * 0.48).fract()
            };
            let arc_cx = x0 + mw * 0.16;
            let arc_cy = y0 + mh * 0.22;
            let start_ang = 135.0f32.to_radians();
            let sweep_ang = 98.0f32.to_radians();
            for (wave, base_mul, span_mul, w_mul, a_mul) in [
                (rip, 0.36f32, 0.42f32, 2.25f32, 0.98f32),
                ((rip + 0.48).fract(), 0.50, 0.46, 1.75, 0.80),
            ] {
                let rr = (mw * (base_mul + wave * span_mul)).max(5.5 * scale);
                let wa = ((1.0 - wave).powf(0.85) * a_mul * op).clamp(0.0, 1.0);
                if wa > 0.04
                    && let Some(arc) = circular_arc_path(arc_cx, arc_cy, rr, start_ang, sweep_ang)
                {
                    pixmap.stroke_path(
                        &arc,
                        &paint_rgba(ink_rgb, wa * 0.78),
                        &round_stroke((w_mul + 1.4) * scale),
                        Transform::identity(),
                        None,
                    );
                    pixmap.stroke_path(
                        &arc,
                        &paint_rgba(role_rgb, wa),
                        &round_stroke((w_mul * scale).max(1.4)),
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
        MouseActionCue::OrbitRotate => {
            // Clear curved bidirectional rotation/scroll arrows (`↻` / `↺`) hugging the top & side of the mini mouse!
            let spin = (anim_phase * 1.4).sin() * 0.22;
            let ring_cx = lx;
            let ring_cy = ly - mh * 0.08;
            let ring_r = (mw * 0.68).max(mh * 0.56) + 3.5 * scale;
            let arc_w = (2.15 * scale).max(1.65);
            let head_sz = (5.4 * scale).max(4.4);
            let arcs = [
                // Upper curved clockwise arrow (`↻`) hugging the top of the mouse
                (-146.0f32.to_radians() + spin, 108.0f32.to_radians(), true),
                // Outer-left counter-balanced curved arrow hugging the side
                (148.0f32.to_radians() + spin, 64.0f32.to_radians(), false),
            ];
            for (start_a, sweep_a, head_at_end) in arcs {
                if let Some(arc) = circular_arc_path(ring_cx, ring_cy, ring_r, start_a, sweep_a) {
                    pixmap.stroke_path(
                        &arc,
                        &paint_rgba(ink_rgb, op * 0.84),
                        &round_stroke(arc_w + 1.6 * scale),
                        Transform::identity(),
                        None,
                    );
                    pixmap.stroke_path(
                        &arc,
                        &paint_rgba(role_rgb, op * 0.98),
                        &round_stroke(arc_w),
                        Transform::identity(),
                        None,
                    );
                    let tip_ang = if head_at_end {
                        start_a + sweep_a
                    } else {
                        start_a
                    };
                    let dir_sign = if head_at_end { 1.0f32 } else { -1.0f32 };
                    let tip_x = ring_cx + tip_ang.cos() * ring_r;
                    let tip_y = ring_cy + tip_ang.sin() * ring_r;
                    let tang_x = -tip_ang.sin() * dir_sign;
                    let tang_y = tip_ang.cos() * dir_sign;
                    draw_tiny_arrowhead_pixmap(
                        pixmap, tip_x, tip_y, tang_x, tang_y, head_sz, role_rgb, ink_rgb, scale, op,
                    );
                }
            }
        }
        MouseActionCue::TimelineScrub => {
            // Horizontal glide motion-blur ticks & crisp chevrons (`« »`) flanking both sides of the mouse!
            let dir_pulse = (anim_phase * 3.0).cos();
            let chev_h = (5.2 * scale).max(4.2);
            let chev_w = (3.8 * scale).max(3.0);
            let stroke_w = (2.0 * scale).max(1.5);
            for side in [-1.0f32, 1.0f32] {
                let side_boost =
                    if (side > 0.0 && dir_pulse >= 0.0) || (side < 0.0 && dir_pulse < 0.0) {
                        1.0f32
                    } else {
                        0.58f32
                    };
                let c_op = (op * side_boost).clamp(0.0, 1.0);
                // Double chevron (`«` on left, `»` on right)
                for k in 0..2usize {
                    let bx = lx + side * (mw * 0.5 + (5.2 + (k as f32) * 4.8) * scale);
                    let by = ly - mh * 0.04;
                    let mut pb = PathBuilder::new();
                    pb.move_to(bx - side * chev_w, by - chev_h * 0.5);
                    pb.line_to(bx, by);
                    pb.line_to(bx - side * chev_w, by + chev_h * 0.5);
                    if let Some(cp) = pb.finish() {
                        pixmap.stroke_path(
                            &cp,
                            &paint_rgba(ink_rgb, c_op * 0.84),
                            &round_stroke(stroke_w + 1.4 * scale),
                            Transform::identity(),
                            None,
                        );
                        pixmap.stroke_path(
                            &cp,
                            &paint_rgba(role_rgb, c_op * 0.98),
                            &round_stroke(stroke_w),
                            Transform::identity(),
                            None,
                        );
                    }
                }
                // 2 short horizontal motion-blur glide ticks above & below the chevron
                for dy in [-mh * 0.24, mh * 0.20] {
                    let tx0 = lx + side * (mw * 0.5 + 3.5 * scale);
                    let tx1 = tx0 + side * (8.5 * scale);
                    let ty = ly + dy;
                    let mut tb = PathBuilder::new();
                    tb.move_to(tx0, ty);
                    tb.line_to(tx1, ty);
                    if let Some(tp) = tb.finish() {
                        pixmap.stroke_path(
                            &tp,
                            &paint_rgba(role_rgb, c_op * 0.72),
                            &round_stroke((1.5 * scale).max(1.1)),
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
        }
    }
}

/// Render the enlarged Operator Desk mini comic mouse + action cues onto the Windows overlay `Canvas`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_operator_desk_mouse(
    canvas: &mut Canvas<'_>,
    center_x: f32,
    center_y: f32,
    radius: f32,
    role_rgb: (u8, u8, u8),
    active_button: MouseActiveButton,
    action_cue: MouseActionCue,
    click_ripple: f32,
    anim_phase: f32,
    scale: f32,
    opacity: f32,
) {
    let pack = current_design_pack();
    if !pack.family.desk.enabled || radius < 4.0 || opacity <= 0.02 {
        return;
    }
    let mw = (radius * pack.family.desk.mouse_width_r).max(16.0 * scale);
    let mh = (radius * pack.family.desk.mouse_height_r).max(22.0 * scale);
    let pad = (mw * 1.18 + 20.0 * scale).ceil();
    with_local_pixmap_onto_canvas(
        canvas,
        (center_x - mw * 0.5 - pad).floor() as i32,
        (center_y - mh * 0.5 - pad).floor() as i32,
        (center_x + mw * 0.5 + pad).ceil() as i32,
        (center_y + mh * 0.5 + pad).ceil() as i32,
        |pixmap, ox, oy| {
            render_operator_desk_mouse_pixmap(
                &pack,
                pixmap,
                ox,
                oy,
                center_x,
                center_y,
                radius,
                role_rgb,
                active_button,
                action_cue,
                click_ripple,
                anim_phase,
                scale,
                opacity,
            );
        },
    );
}

/// Helper that strokes one delicate rounded Studio Viewfinder corner pin + optional exterior
/// registration dot into a `PixmapMut`.
#[allow(clippy::too_many_arguments)]
fn draw_viewfinder_corner_pin(
    pixmap: &mut PixmapMut<'_>,
    cx: f32,
    cy: f32,
    sx: f32,
    sy: f32,
    arm: f32,
    corner_r: f32,
    stroke_w: f32,
    dot_r: f32,
    draw_dot: bool,
    role_rgb: (u8, u8, u8),
    shadow_rgb: (u8, u8, u8),
    scale: f32,
    op: f32,
) {
    let r = corner_r.clamp(0.5, arm * 0.38);
    let mut pb = PathBuilder::new();
    pb.move_to(cx + sx * arm, cy);
    pb.line_to(cx + sx * r, cy);
    pb.quad_to(cx, cy, cx, cy + sy * r);
    pb.line_to(cx, cy + sy * arm);
    if let Some(pin) = pb.finish() {
        // Subtle dark soft shadow backing for razor-sharp contrast on light & dark viewports
        if let Some(shadow_pin) = pin
            .clone()
            .transform(Transform::from_translate(0.55 * scale, 0.85 * scale))
        {
            pixmap.stroke_path(
                &shadow_pin,
                &paint_rgba(shadow_rgb, op * 0.48),
                &round_stroke(stroke_w + 1.5 * scale),
                Transform::identity(),
                None,
            );
        }
        pixmap.stroke_path(
            &pin,
            &paint_rgba(role_rgb, op * 0.96),
            &round_stroke(stroke_w),
            Transform::identity(),
            None,
        );
    }

    if draw_dot && dot_r > 0.4 {
        let dot_off = dot_r + 3.4 * scale;
        let dx = cx - sx * dot_off;
        let dy = cy - sy * dot_off;
        if let Some(bg) = PathBuilder::from_circle(dx, dy, dot_r + 0.9 * scale) {
            pixmap.fill_path(
                &bg,
                &paint_rgba(shadow_rgb, op * 0.52),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if let Some(dot) = PathBuilder::from_circle(dx, dy, dot_r) {
            pixmap.fill_path(
                &dot,
                &paint_rgba(role_rgb, op * 0.96),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

/// Render the ultra-crisp **Studio Viewfinder** (4 delicate rounded short corner pins + 2 exterior
/// registration dots, strictly ZERO interior paint!) into a `tiny_skia::PixmapMut`.
#[allow(clippy::too_many_arguments)]
pub fn render_studio_viewfinder_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    rect: [f32; 4],
    role_rgb: (u8, u8, u8),
    scale: f32,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    let [rx, ry, rw, rh] = rect;
    if rw < 6.0 || rh < 6.0 || op <= 0.02 {
        return;
    }
    let vf = &pack.family.viewfinder;
    let stroke_w = (vf.stroke_px * scale).max(1.25);
    let arm = (vf.arm_length_px * scale)
        .min(rw * 0.24)
        .min(rh * 0.24)
        .max(8.0 * scale);
    let dot_r = (vf.dot_radius_px * scale).max(1.5);
    let corner_r = (3.6 * scale).min(arm * 0.30);
    let shadow_rgb = (15u8, 23u8, 42u8);

    let x = rx - origin_x;
    let y = ry - origin_y;

    if vf.show_perimeter
        && let Some(perim) = rounded_rect_path(x, y, rw, rh, corner_r)
    {
        pixmap.stroke_path(
            &perim,
            &paint_rgba(role_rgb, op * 0.35),
            &round_stroke((1.0 * scale).max(0.8)),
            Transform::identity(),
            None,
        );
    }

    let corners = [
        (x, y, 1.0f32, 1.0f32, true),       // top-left + registration dot
        (x + rw, y, -1.0, 1.0, false),      // top-right
        (x, y + rh, 1.0, -1.0, false),      // bottom-left
        (x + rw, y + rh, -1.0, -1.0, true), // bottom-right + registration dot
    ];
    for (cx, cy, sx, sy, draw_dot) in corners {
        draw_viewfinder_corner_pin(
            pixmap, cx, cy, sx, sy, arm, corner_r, stroke_w, dot_r, draw_dot, role_rgb, shadow_rgb,
            scale, op,
        );
    }
}

/// Render the ultra-crisp **Studio Viewfinder** + optional whisper-thin dashed leader line onto
/// the Windows overlay `Canvas` using tiny per-corner tiles (strictly 0 interior pixels touched!).
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_studio_viewfinder(
    canvas: &mut Canvas<'_>,
    rect: [f32; 4],
    role_rgb: (u8, u8, u8),
    leader_line: Option<([f32; 2], [f32; 2])>,
    scale: f32,
    opacity: f32,
) {
    let pack = current_design_pack();
    let op = opacity.clamp(0.0, 1.0);
    let [rx, ry, rw, rh] = rect;
    if rw < 6.0 || rh < 6.0 || op <= 0.02 {
        return;
    }
    let vf = &pack.family.viewfinder;
    let stroke_w = (vf.stroke_px * scale).max(1.25);
    let arm = (vf.arm_length_px * scale)
        .min(rw * 0.24)
        .min(rh * 0.24)
        .max(8.0 * scale);
    let dot_r = (vf.dot_radius_px * scale).max(1.5);
    let corner_r = (3.6 * scale).min(arm * 0.30);
    let shadow_rgb = (15u8, 23u8, 42u8);

    if vf.show_perimeter {
        let pad = (dot_r + 12.0 * scale).ceil();
        with_local_pixmap_onto_canvas(
            canvas,
            (rx - pad).floor() as i32,
            (ry - pad).floor() as i32,
            (rx + rw + pad).ceil() as i32,
            (ry + rh + pad).ceil() as i32,
            |pixmap, ox, oy| {
                render_studio_viewfinder_pixmap(&pack, pixmap, ox, oy, rect, role_rgb, scale, op);
            },
        );
    } else {
        // Render each corner pin in a tiny local tile so interior pixels are NEVER touched!
        let outer_pad = (dot_r * 2.0 + 9.0 * scale).ceil();
        let inner_pad = (arm + stroke_w + 4.0 * scale).ceil();
        let corners = [
            (rx, ry, 1.0f32, 1.0f32, true),
            (rx + rw, ry, -1.0, 1.0, false),
            (rx, ry + rh, 1.0, -1.0, false),
            (rx + rw, ry + rh, -1.0, -1.0, true),
        ];
        for (cx, cy, sx, sy, draw_dot) in corners {
            let x0 = if sx > 0.0 {
                cx - outer_pad
            } else {
                cx - inner_pad
            };
            let x1 = if sx > 0.0 {
                cx + inner_pad
            } else {
                cx + outer_pad
            };
            let y0 = if sy > 0.0 {
                cy - outer_pad
            } else {
                cy - inner_pad
            };
            let y1 = if sy > 0.0 {
                cy + inner_pad
            } else {
                cy + outer_pad
            };
            with_local_pixmap_onto_canvas(
                canvas,
                x0.floor() as i32,
                y0.floor() as i32,
                x1.ceil() as i32,
                y1.ceil() as i32,
                |pixmap, ox, oy| {
                    draw_viewfinder_corner_pin(
                        pixmap,
                        cx - ox,
                        cy - oy,
                        sx,
                        sy,
                        arm,
                        corner_r,
                        stroke_w,
                        dot_r,
                        draw_dot,
                        role_rgb,
                        shadow_rgb,
                        scale,
                        op,
                    );
                },
            );
        }
    }

    // Whisper-thin dashed leader line connecting exterior intent badge -> Dango
    if let Some(([x0, y0], [x1, y1])) = leader_line
        && vf.leader_line_alpha > 0.01
    {
        let dist = (x1 - x0).hypot(y1 - y0);
        if dist > 14.0 * scale {
            let pad = (6.0 * scale).ceil();
            let alpha = (vf.leader_line_alpha * op).clamp(0.0, 1.0);
            with_local_pixmap_onto_canvas(
                canvas,
                (x0.min(x1) - pad).floor() as i32,
                (y0.min(y1) - pad).floor() as i32,
                (x0.max(x1) + pad).ceil() as i32,
                (y0.max(y1) + pad).ceil() as i32,
                |pixmap, ox, oy| {
                    let mut pb = PathBuilder::new();
                    pb.move_to(x0 - ox, y0 - oy);
                    pb.line_to(x1 - ox, y1 - oy);
                    if let Some(lp) = pb.finish() {
                        let stroke = Stroke {
                            width: (1.25 * scale).max(1.0),
                            line_cap: LineCap::Round,
                            dash: tiny_skia::StrokeDash::new(vec![4.0 * scale, 4.5 * scale], 0.0),
                            ..Stroke::default()
                        };
                        pixmap.stroke_path(
                            &lp,
                            &paint_rgba(role_rgb, alpha),
                            &stroke,
                            Transform::identity(),
                            None,
                        );
                    }
                },
            );
        }
    }
}

/// Build a smooth circular arc path centered at `(cx, cy)` starting at `start_angle` sweeping
/// clockwise by `sweep_angle` radians.
fn circular_arc_path(
    cx: f32,
    cy: f32,
    radius: f32,
    start_angle: f32,
    sweep_angle: f32,
) -> Option<SkiaPath> {
    if radius <= 0.5 || sweep_angle.abs() <= 1e-4 {
        return None;
    }
    let steps = ((sweep_angle.abs() / std::f32::consts::TAU) * 64.0)
        .ceil()
        .clamp(6.0, 96.0) as usize;
    let mut pb = PathBuilder::new();
    let x0 = cx + start_angle.cos() * radius;
    let y0 = cy + start_angle.sin() * radius;
    pb.move_to(x0, y0);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let ang = start_angle + sweep_angle * t;
        pb.line_to(cx + ang.cos() * radius, cy + ang.sin() * radius);
    }
    pb.finish()
}

/// Render the **Dango Radial Progress Ring** (soft dark circular track + smooth anti-aliased
/// role-hue arc sweeping clockwise from `-90°` + bright luminous comet tip dot) into a `PixmapMut`.
#[allow(clippy::too_many_arguments)]
pub fn render_dango_progress_ring_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    center_x: f32,
    center_y: f32,
    body_radius: f32,
    progress: f32,
    role_rgb: (u8, u8, u8),
    scale: f32,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    let frac = progress.clamp(0.0, 1.0);
    if body_radius < 4.0 || op <= 0.02 {
        return;
    }
    let pr = &pack.family.progress_ring;
    let ring_r = (body_radius * pr.radius_mul).max(body_radius + 8.0 * scale);
    let stroke_w = (pr.stroke_px * scale).max(2.2);
    let track_alpha = pr.track_alpha.clamp(0.05, 0.85);
    let lx = center_x - origin_x;
    let ly = center_y - origin_y;

    // 1. Subtle, airy organic breathing clay energy halo track (no heavy dark slab!)
    if let Some(track) = PathBuilder::from_circle(lx, ly, ring_r) {
        pixmap.stroke_path(
            &track,
            &paint_rgba(role_rgb, op * (track_alpha * 0.72).clamp(0.10, 0.24)),
            &round_stroke(stroke_w * 1.45),
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &track,
            &paint_rgba((255, 248, 232), op * (track_alpha * 0.85).clamp(0.12, 0.28)),
            &round_stroke((stroke_w * 0.42).max(1.1)),
            Transform::identity(),
            None,
        );
    }

    if frac <= 0.005 {
        return;
    }

    // 2. Gentle organic breathing clay energy arc sweeping from -90° clockwise by `frac * 360°`
    let start_ang = -std::f32::consts::FRAC_PI_2;
    let sweep_ang = frac * std::f32::consts::TAU;
    let clay_hue = blend_rgb(role_rgb, (255, 248, 232), 0.16);
    if let Some(arc) = circular_arc_path(lx, ly, ring_r, start_ang, sweep_ang) {
        // Airy ethereal outer bloom
        pixmap.stroke_path(
            &arc,
            &paint_rgba(role_rgb, op * 0.20),
            &round_stroke(stroke_w * 2.25),
            Transform::identity(),
            None,
        );
        // Smooth organic luminous clay energy ribbon
        pixmap.stroke_path(
            &arc,
            &paint_rgba(clay_hue, op * 0.82),
            &round_stroke((stroke_w * 0.88).max(2.0)),
            Transform::identity(),
            None,
        );
    }

    // Leading-edge warm cream highlight filament (last 34% of active arc)
    let lead_sweep = (sweep_ang * 0.34).min(1.15);
    if let Some(lead_arc) = circular_arc_path(
        lx,
        ly,
        ring_r,
        start_ang + sweep_ang - lead_sweep,
        lead_sweep,
    ) {
        pixmap.stroke_path(
            &lead_arc,
            &paint_rgba((255, 248, 232), op * 0.50),
            &round_stroke((stroke_w * 0.38).max(1.0)),
            Transform::identity(),
            None,
        );
    }

    // 3. Soft glowing clay pearl bead at leading arc endpoint
    let tip_ang = start_ang + sweep_ang;
    let tx = lx + tip_ang.cos() * ring_r;
    let ty = ly + tip_ang.sin() * ring_r;
    if let Some(bloom) = PathBuilder::from_circle(tx, ty, stroke_w * 1.65) {
        pixmap.fill_path(
            &bloom,
            &paint_rgba(role_rgb, op * 0.28),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(mid) = PathBuilder::from_circle(tx, ty, stroke_w * 0.86) {
        pixmap.fill_path(
            &mid,
            &paint_rgba(blend_rgb(role_rgb, (255, 248, 232), 0.58), op * 0.86),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(core) = PathBuilder::from_circle(tx, ty, (stroke_w * 0.48).max(1.5 * scale)) {
        pixmap.fill_path(
            &core,
            &paint_rgba((255, 254, 248), op * 0.96),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// Render the **Dango Radial Progress Ring** onto the Windows overlay `Canvas`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_dango_progress_ring(
    canvas: &mut Canvas<'_>,
    center_x: f32,
    center_y: f32,
    body_radius: f32,
    progress: f32,
    role_rgb: (u8, u8, u8),
    scale: f32,
    opacity: f32,
) {
    let pack = current_design_pack();
    let op = opacity.clamp(0.0, 1.0);
    if body_radius < 4.0 || op <= 0.02 {
        return;
    }
    let pr = &pack.family.progress_ring;
    let ring_r = (body_radius * pr.radius_mul).max(body_radius + 8.0 * scale);
    let pad = (ring_r + pr.stroke_px * 3.0 * scale + 8.0 * scale).ceil();
    with_local_pixmap_onto_canvas(
        canvas,
        (center_x - pad).floor() as i32,
        (center_y - pad).floor() as i32,
        (center_x + pad).ceil() as i32,
        (center_y + pad).ceil() as i32,
        |pixmap, ox, oy| {
            render_dango_progress_ring_pixmap(
                &pack,
                pixmap,
                ox,
                oy,
                center_x,
                center_y,
                body_radius,
                progress,
                role_rgb,
                scale,
                op,
            );
        },
    );
}

/// Render the sleek 2-line dark glass **Work-Station Card** backdrop + horizontal gradient
/// progress bar into a `tiny_skia::PixmapMut`.
#[allow(clippy::too_many_arguments)]
pub fn render_workstation_card_pixmap(
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    card_rect: [f32; 4],
    bar_rect: [f32; 4],
    progress: f32,
    role_rgb: (u8, u8, u8),
    fscale: f32,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    let [cx, cy, cw, ch] = card_rect;
    let [bx, by, bw, bh] = bar_rect;
    if cw < 24.0 || ch < 18.0 || op <= 0.02 {
        return;
    }
    let lx = cx - origin_x;
    let ly = cy - origin_y;
    let rad = (9.5 * fscale).min(ch * 0.42);

    // 1. Soft dark elevation drop shadow
    if let Some(sh) = rounded_rect_path(lx, ly + 2.5 * fscale, cw, ch, rad) {
        pixmap.fill_path(
            &sh,
            &paint_rgba((6, 10, 16), op * 0.34),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 2. `#161D28` 90% translucent dark glass body + 1.5px role-hue border
    if let Some(bg) = rounded_rect_path(lx, ly, cw, ch, rad) {
        pixmap.fill_path(
            &bg,
            &paint_rgba((22, 29, 40), op * 0.90),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &bg,
            &paint_rgba(role_rgb, op * 0.92),
            &round_stroke((1.5 * fscale).max(1.2)),
            Transform::identity(),
            None,
        );
    }

    // 3. Subtle top inner glass specular line
    let mut top_hi = PathBuilder::new();
    top_hi.move_to(lx + rad, ly + 1.2 * fscale);
    top_hi.line_to(lx + cw - rad, ly + 1.2 * fscale);
    if let Some(hi_p) = top_hi.finish() {
        pixmap.stroke_path(
            &hi_p,
            &paint_rgba((255, 255, 255), op * 0.14),
            &round_stroke((1.0 * fscale).max(0.8)),
            Transform::identity(),
            None,
        );
    }

    // 4. Line 2 sleek horizontal progress bar (`4px` rounded dark track + role-hue gradient fill)
    let lbx = bx - origin_x;
    let lby = by - origin_y;
    let bar_rad = (bh * 0.5).max(1.5);
    if let Some(track) = rounded_rect_path(lbx, lby, bw, bh, bar_rad) {
        pixmap.fill_path(
            &track,
            &paint_rgba((10, 14, 22), op * 0.88),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let fill_w = (bw * progress.clamp(0.0, 1.0)).max(0.0);
    if fill_w >= 2.0
        && let Some(fill_path) = rounded_rect_path(lbx, lby, fill_w, bh, bar_rad)
    {
        let start_col = darken_rgb(role_rgb, 0.78);
        let tip_col = blend_rgb(role_rgb, (255, 255, 255), 0.42);
        if let Some(grad) = LinearGradient::new(
            Point::from_xy(lbx, lby),
            Point::from_xy(lbx + fill_w, lby),
            vec![
                GradientStop::new(
                    0.0,
                    Color::from_rgba8(start_col.0, start_col.1, start_col.2, (245.0 * op) as u8),
                ),
                GradientStop::new(
                    0.75,
                    Color::from_rgba8(role_rgb.0, role_rgb.1, role_rgb.2, (252.0 * op) as u8),
                ),
                GradientStop::new(
                    1.0,
                    Color::from_rgba8(tip_col.0, tip_col.1, tip_col.2, (255.0 * op) as u8),
                ),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let paint = Paint {
                shader: grad,
                anti_alias: true,
                ..Paint::default()
            };
            pixmap.fill_path(
                &fill_path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        } else {
            pixmap.fill_path(
                &fill_path,
                &paint_rgba(role_rgb, op),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

/// Render the sleek 2-line **Work-Station Card** onto the Windows overlay `Canvas`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_workstation_card(
    canvas: &mut Canvas<'_>,
    card_rect: [f32; 4],
    bar_rect: [f32; 4],
    progress: f32,
    role_rgb: (u8, u8, u8),
    fscale: f32,
    opacity: f32,
) {
    let [cx, cy, cw, ch] = card_rect;
    let pad = (8.0 * fscale).ceil();
    with_local_pixmap_onto_canvas(
        canvas,
        (cx - pad).floor() as i32,
        (cy - pad).floor() as i32,
        (cx + cw + pad).ceil() as i32,
        (cy + ch + pad).ceil() as i32,
        |pixmap, ox, oy| {
            render_workstation_card_pixmap(
                pixmap, ox, oy, card_rect, bar_rect, progress, role_rgb, fscale, opacity,
            );
        },
    );
}

/// Build a closed tapered ribbon polygon along a quadratic Bezier `(p0, ctrl, p1)` for `t in t_start..=t_end`.
#[allow(clippy::too_many_arguments)]
fn tapered_quad_ribbon_path(
    p0: (f32, f32),
    ctrl: (f32, f32),
    p1: (f32, f32),
    t_start: f32,
    t_end: f32,
    steps: usize,
    half_w_min: f32,
    half_w_max: f32,
) -> Option<SkiaPath> {
    let n = steps.clamp(4, 96);
    let eval = |t: f32| -> (f32, f32) {
        let u = 1.0 - t;
        (
            u * u * p0.0 + 2.0 * u * t * ctrl.0 + t * t * p1.0,
            u * u * p0.1 + 2.0 * u * t * ctrl.1 + t * t * p1.1,
        )
    };
    let deriv = |t: f32| -> (f32, f32) {
        let u = 1.0 - t;
        (
            2.0 * u * (ctrl.0 - p0.0) + 2.0 * t * (p1.0 - ctrl.0),
            2.0 * u * (ctrl.1 - p0.1) + 2.0 * t * (p1.1 - ctrl.1),
        )
    };

    let mut left_pts = Vec::with_capacity(n + 1);
    let mut right_pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let frac = i as f32 / n as f32;
        let t = t_start + (t_end - t_start) * frac;
        let (px, py) = eval(t);
        let (dx, dy) = deriv(t);
        let len = dx.hypot(dy).max(1e-4);
        let nx = -dy / len;
        let ny = dx / len;
        // Smooth taper: thin tail -> full body -> slight round tip taper at very end
        let shape = frac.powf(0.85) * (1.0 - 0.18 * (frac - 0.85).max(0.0) / 0.15);
        let hw = half_w_min + (half_w_max - half_w_min) * shape.clamp(0.0, 1.0);
        left_pts.push((px + nx * hw, py + ny * hw));
        right_pts.push((px - nx * hw, py - ny * hw));
    }

    let mut pb = PathBuilder::new();
    pb.move_to(left_pts[0].0, left_pts[0].1);
    for &(x, y) in &left_pts[1..] {
        pb.line_to(x, y);
    }
    for &(x, y) in right_pts.iter().rev() {
        pb.line_to(x, y);
    }
    pb.close();
    pb.finish()
}

/// Render the upgraded **`tiny-skia` Meteor Relay Handoff Arc** into a `tiny_skia::PixmapMut`:
/// soft origin pulse ring -> wide outer glow ribbon -> smoothly tapered vibrant role-hue ribbon ->
/// crisp ice-white inner core highlight -> tilted glowing miniature asset icon (isometric clay cube
/// / crystal shard / glossy PBR material orb) riding smoothly along the tangent with 3 comic speed
/// lines -> elastic landing ripple ring!
#[allow(clippy::too_many_arguments)]
pub fn render_relay_meteor_arc_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    start: [f32; 2],
    end: [f32; 2],
    role_rgb: (u8, u8, u8),
    asset_kind: RelayAssetKind,
    elapsed_secs: f32,
    scale: f32,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    if op <= 0.02 {
        return;
    }
    let ra = &pack.family.relay_arc;
    let ink_rgb = pack.resolve_color_token("contour", None, None);
    let ice_rgb = pack.resolve_color_token("classicEye", None, None);

    let sx = start[0] - origin_x;
    let sy = start[1] - origin_y;
    let ex = end[0] - origin_x;
    let ey = end[1] - origin_y;
    let dist = (ex - sx).hypot(ey - sy).max(24.0);
    let lift = (dist * 0.24).clamp(24.0 * scale, 104.0 * scale);
    let cx = (sx + ex) * 0.5;
    let cy = sy.min(ey) - lift;

    let stroke_max = (ra.stroke_max_px * scale).max(2.2);
    let glow_alpha = ra.glow_alpha.clamp(0.05, 0.85);
    let steps = ra.trail_steps.clamp(10, 64);
    let badge_r = (ra.badge_radius_px * scale).max(8.5);

    let eval_bezier = |t: f32| -> (f32, f32) {
        let u = 1.0 - t;
        (
            u * u * sx + 2.0 * u * t * cx + t * t * ex,
            u * u * sy + 2.0 * u * t * cy + t * t * ey,
        )
    };

    // 1. Soft origin pulse ring at `(sx, sy)`
    let origin_wave = (elapsed_secs * 1.35).fract();
    let origin_r = (4.5 + origin_wave * 15.0) * scale;
    let origin_a = ((1.0 - origin_wave).powf(1.2) * op * 0.72).clamp(0.0, 1.0);
    if let Some(ring) = PathBuilder::from_circle(sx, sy, origin_r) {
        pixmap.stroke_path(
            &ring,
            &paint_rgba(role_rgb, origin_a),
            &round_stroke((1.8 * scale).max(1.2)),
            Transform::identity(),
            None,
        );
    }
    if let Some(dot) = PathBuilder::from_circle(sx, sy, (3.4 * scale).max(2.5)) {
        pixmap.fill_path(
            &dot,
            &paint_rgba(role_rgb, op * 0.85),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(core) = PathBuilder::from_circle(sx, sy, (1.6 * scale).max(1.2)) {
        pixmap.fill_path(
            &core,
            &paint_rgba((255, 255, 255), op * 0.92),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 2. Wide outer glow Bezier ribbon
    let mut pb_arc = PathBuilder::new();
    pb_arc.move_to(sx, sy);
    pb_arc.quad_to(cx, cy, ex, ey);
    if let Some(arc_path) = pb_arc.finish()
        && let Some(grad) = LinearGradient::new(
            Point::from_xy(sx, sy),
            Point::from_xy(ex, ey),
            vec![
                GradientStop::new(
                    0.0,
                    Color::from_rgba8(role_rgb.0, role_rgb.1, role_rgb.2, 0),
                ),
                GradientStop::new(
                    0.45,
                    Color::from_rgba8(
                        role_rgb.0,
                        role_rgb.1,
                        role_rgb.2,
                        (255.0 * glow_alpha * 0.75 * op) as u8,
                    ),
                ),
                GradientStop::new(
                    1.0,
                    Color::from_rgba8(
                        role_rgb.0,
                        role_rgb.1,
                        role_rgb.2,
                        (255.0 * glow_alpha * op) as u8,
                    ),
                ),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
    {
        let paint = Paint {
            shader: grad,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.stroke_path(
            &arc_path,
            &paint,
            &round_stroke(stroke_max * 2.55),
            Transform::identity(),
            None,
        );
    }

    // 3. Smoothly tapered vibrant role-hue ribbon (true filled Bezier comet polygon!)
    if let Some(ribbon) = tapered_quad_ribbon_path(
        (sx, sy),
        (cx, cy),
        (ex, ey),
        0.0,
        1.0,
        steps,
        (stroke_max * 0.14).max(0.5),
        stroke_max * 0.55,
    ) {
        let hi_rgb = blend_rgb(role_rgb, (255, 255, 255), 0.25);
        if let Some(grad) = LinearGradient::new(
            Point::from_xy(sx, sy),
            Point::from_xy(ex, ey),
            vec![
                GradientStop::new(
                    0.0,
                    Color::from_rgba8(role_rgb.0, role_rgb.1, role_rgb.2, (46.0 * op) as u8),
                ),
                GradientStop::new(
                    0.60,
                    Color::from_rgba8(role_rgb.0, role_rgb.1, role_rgb.2, (238.0 * op) as u8),
                ),
                GradientStop::new(
                    1.0,
                    Color::from_rgba8(hi_rgb.0, hi_rgb.1, hi_rgb.2, (250.0 * op) as u8),
                ),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let paint = Paint {
                shader: grad,
                anti_alias: true,
                ..Paint::default()
            };
            pixmap.fill_path(
                &ribbon,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // 4. Crisp ice-white inner core highlight ribbon
    if let Some(core_ribbon) = tapered_quad_ribbon_path(
        (sx, sy),
        (cx, cy),
        (ex, ey),
        0.24,
        1.0,
        steps,
        0.35,
        (stroke_max * 0.21).max(0.85),
    ) && let Some(grad) = LinearGradient::new(
        Point::from_xy(sx, sy),
        Point::from_xy(ex, ey),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(ice_rgb.0, ice_rgb.1, ice_rgb.2, 0)),
            GradientStop::new(
                0.55,
                Color::from_rgba8(ice_rgb.0, ice_rgb.1, ice_rgb.2, (205.0 * op) as u8),
            ),
            GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, (242.0 * op) as u8)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint {
            shader: grad,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_path(
            &core_ribbon,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 5. Elastic landing ripple ring at `(ex, ey)`
    let raw_t = (elapsed_secs * 0.85).fract();
    let land_wave = ((raw_t - 0.55).rem_euclid(1.0) / 0.45).clamp(0.0, 1.0);
    let land_r = (6.0 + land_wave * 20.0) * scale;
    let land_a = ((1.0 - land_wave).powf(1.25) * op * 0.78).clamp(0.0, 1.0);
    if let Some(ring) = PathBuilder::from_circle(ex, ey, land_r) {
        pixmap.stroke_path(
            &ring,
            &paint_rgba(role_rgb, land_a),
            &round_stroke((2.1 * (1.0 - land_wave * 0.4) * scale).max(1.1)),
            Transform::identity(),
            None,
        );
    }
    let land_r2 = (4.0 + ((land_wave + 0.45) % 1.0) * 14.0) * scale;
    let land_a2 = ((1.0 - ((land_wave + 0.45) % 1.0)) * op * 0.42).clamp(0.0, 1.0);
    if let Some(ring2) = PathBuilder::from_circle(ex, ey, land_r2) {
        pixmap.stroke_path(
            &ring2,
            &paint_rgba(ice_rgb, land_a2),
            &round_stroke((1.3 * scale).max(0.9)),
            Transform::identity(),
            None,
        );
    }

    // 6. Tilted glowing miniature asset icon riding smoothly along tangent + 3 comic speed lines!
    let badge_t = 0.20 + 0.66 * (raw_t * raw_t * (3.0 - 2.0 * raw_t));
    let (bx, by) = eval_bezier(badge_t);
    let (p_back_x, p_back_y) = eval_bezier((badge_t - 0.06).max(0.0));
    let tdx = bx - p_back_x;
    let tdy = by - p_back_y;
    let tlen = tdx.hypot(tdy).max(1e-4);
    let ux = tdx / tlen;
    let uy = tdy / tlen;
    let nx = -uy;
    let ny = ux;

    // 3 crisp comic speed lines trailing behind the asset icon
    for (idx, lat) in [-0.82f32, 0.0, 0.82].into_iter().enumerate() {
        let len = badge_r * if idx == 1 { 2.35 } else { 1.7 };
        let l0x = bx - ux * (badge_r * 1.12) + nx * (lat * badge_r * 0.68);
        let l0y = by - uy * (badge_r * 1.12) + ny * (lat * badge_r * 0.68);
        let l1x = l0x - ux * len;
        let l1y = l0y - uy * len;
        let mut lb = PathBuilder::new();
        lb.move_to(l0x, l0y);
        lb.line_to(l1x, l1y);
        if let Some(lp) = lb.finish() {
            let col = if idx == 1 { (255, 255, 255) } else { role_rgb };
            pixmap.stroke_path(
                &lp,
                &paint_rgba(col, op * 0.90),
                &round_stroke((1.75 * scale).max(1.2)),
                Transform::identity(),
                None,
            );
        }
    }

    // Soft outer glow halo behind payload icon
    if let Some(halo) = PathBuilder::from_circle(bx, by, badge_r * 1.56) {
        pixmap.fill_path(
            &halo,
            &paint_rgba(role_rgb, op * glow_alpha * 1.05),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    let tilt_deg = (tdy.atan2(tdx).to_degrees() * 0.35).clamp(-26.0, 26.0);
    draw_relay_asset_icon_pixmap(
        pixmap, bx, by, badge_r, tilt_deg, 1.0, 1.0, role_rgb, ink_rgb, ice_rgb, asset_kind, scale,
        op,
    );
}

/// Shared crisp miniature asset badge renderer (`Cube` / `Crystal` / `MaterialOrb`) supporting
/// directional stretch/shrink and translucent afterimage ghosts.
#[allow(clippy::too_many_arguments)]
fn draw_relay_asset_icon_pixmap(
    pixmap: &mut PixmapMut<'_>,
    bx: f32,
    by: f32,
    badge_r: f32,
    tilt_deg: f32,
    scale_x: f32,
    scale_y: f32,
    role_rgb: (u8, u8, u8),
    ink_rgb: (u8, u8, u8),
    ice_rgb: (u8, u8, u8),
    asset_kind: RelayAssetKind,
    scale: f32,
    op: f32,
) {
    if badge_r <= 0.8 || op <= 0.01 || scale_x.abs() <= 0.02 || scale_y.abs() <= 0.02 {
        return;
    }
    let icon_xf = Transform::from_translate(bx, by)
        .pre_rotate(tilt_deg)
        .pre_scale(scale_x, scale_y);
    let outline_w = (1.55 * scale).max(1.15);

    match asset_kind {
        RelayAssetKind::MaterialOrb => {
            if let Some(orb) = PathBuilder::from_circle(0.0, 0.0, badge_r)
                && let Some(p) = orb.transform(icon_xf)
            {
                let lit = blend_rgb(role_rgb, (255, 255, 255), 0.45);
                let deep = darken_rgb(role_rgb, 0.56);
                if let Some(grad) = LinearGradient::new(
                    Point::from_xy(bx - badge_r * 0.65, by - badge_r * 0.65),
                    Point::from_xy(bx + badge_r * 0.75, by + badge_r * 0.75),
                    vec![
                        GradientStop::new(
                            0.0,
                            Color::from_rgba8(lit.0, lit.1, lit.2, (252.0 * op) as u8),
                        ),
                        GradientStop::new(
                            0.55,
                            Color::from_rgba8(
                                role_rgb.0,
                                role_rgb.1,
                                role_rgb.2,
                                (252.0 * op) as u8,
                            ),
                        ),
                        GradientStop::new(
                            1.0,
                            Color::from_rgba8(deep.0, deep.1, deep.2, (252.0 * op) as u8),
                        ),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let paint = Paint {
                        shader: grad,
                        anti_alias: true,
                        ..Paint::default()
                    };
                    pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
                }
                if let Some(spec1) = ellipse_path(
                    -badge_r * 0.28,
                    -badge_r * 0.30,
                    badge_r * 0.36,
                    badge_r * 0.24,
                ) && let Some(sp) = spec1.transform(icon_xf)
                {
                    pixmap.fill_path(
                        &sp,
                        &paint_rgba(ice_rgb, op * 0.78),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                if let Some(spec2) =
                    PathBuilder::from_circle(-badge_r * 0.34, -badge_r * 0.36, badge_r * 0.16)
                    && let Some(sp) = spec2.transform(icon_xf)
                {
                    pixmap.fill_path(
                        &sp,
                        &paint_rgba((255, 255, 255), op * 0.98),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                pixmap.stroke_path(
                    &p,
                    &paint_rgba(ink_rgb, op),
                    &round_stroke(outline_w),
                    Transform::identity(),
                    None,
                );
            }
        }
        RelayAssetKind::Crystal => {
            let w = badge_r * 0.74;
            let h = badge_r * 1.14;
            let top_col = blend_rgb(role_rgb, (255, 255, 255), 0.42);
            let deep_col = darken_rgb(role_rgb, 0.65);

            let mut lf = PathBuilder::new();
            lf.move_to(0.0, -h);
            lf.line_to(0.0, h);
            lf.line_to(-w, 0.0);
            lf.close();
            if let Some(p) = lf.finish().and_then(|p| p.transform(icon_xf)) {
                pixmap.fill_path(
                    &p,
                    &paint_rgba(top_col, op * 0.96),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                pixmap.stroke_path(
                    &p,
                    &paint_rgba(ink_rgb, op),
                    &round_stroke(outline_w * 0.85),
                    Transform::identity(),
                    None,
                );
            }

            let mut rf = PathBuilder::new();
            rf.move_to(0.0, -h);
            rf.line_to(w, 0.0);
            rf.line_to(0.0, h);
            rf.close();
            if let Some(p) = rf.finish().and_then(|p| p.transform(icon_xf)) {
                pixmap.fill_path(
                    &p,
                    &paint_rgba(deep_col, op * 0.96),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                pixmap.stroke_path(
                    &p,
                    &paint_rgba(ink_rgb, op),
                    &round_stroke(outline_w * 0.85),
                    Transform::identity(),
                    None,
                );
            }

            let mut glint = PathBuilder::new();
            glint.move_to(-w * 0.35, -h * 0.20);
            glint.line_to(0.0, -h * 0.72);
            if let Some(p) = glint.finish().and_then(|p| p.transform(icon_xf)) {
                pixmap.stroke_path(
                    &p,
                    &paint_rgba((255, 255, 255), op * 0.90),
                    &round_stroke((1.25 * scale).max(1.0)),
                    Transform::identity(),
                    None,
                );
            }
        }
        RelayAssetKind::Cube => {
            let dx = badge_r * 0.86;
            let dy = badge_r * 0.48;
            let top_col = blend_rgb(role_rgb, (255, 255, 255), 0.34);
            let left_col = role_rgb;
            let right_col = darken_rgb(role_rgb, 0.68);
            let faces = [
                (
                    [(0.0, -badge_r), (dx, -dy), (0.0, 0.0), (-dx, -dy)],
                    top_col,
                ),
                (
                    [(-dx, -dy), (0.0, 0.0), (0.0, badge_r), (-dx, dy)],
                    left_col,
                ),
                ([(dx, -dy), (dx, dy), (0.0, badge_r), (0.0, 0.0)], right_col),
            ];
            for (pts, col) in faces {
                let mut fb = PathBuilder::new();
                fb.move_to(pts[0].0, pts[0].1);
                fb.line_to(pts[1].0, pts[1].1);
                fb.line_to(pts[2].0, pts[2].1);
                fb.line_to(pts[3].0, pts[3].1);
                fb.close();
                if let Some(p) = fb.finish().and_then(|p| p.transform(icon_xf)) {
                    pixmap.fill_path(
                        &p,
                        &paint_rgba(col, op * 0.98),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                    pixmap.stroke_path(
                        &p,
                        &paint_rgba(ink_rgb, op),
                        &round_stroke(outline_w * 0.85),
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
    }
}

/// Draw a crisp 4-point twinkling comic diamond sparkle into a `PixmapMut`.
fn draw_four_point_sparkle_pixmap(
    pixmap: &mut PixmapMut<'_>,
    cx: f32,
    cy: f32,
    r: f32,
    rgb: (u8, u8, u8),
    op: f32,
) {
    if r <= 0.6 || op <= 0.02 {
        return;
    }
    let inner = r * 0.30;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - r);
    pb.quad_to(cx + inner * 0.5, cy - inner * 0.5, cx + r, cy);
    pb.quad_to(cx + inner * 0.5, cy + inner * 0.5, cx, cy + r);
    pb.quad_to(cx - inner * 0.5, cy + inner * 0.5, cx - r, cy);
    pb.quad_to(cx - inner * 0.5, cy - inner * 0.5, cx, cy - r);
    pb.close();
    if let Some(star) = pb.finish() {
        pixmap.fill_path(
            &star,
            &paint_rgba(rgb, op),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// Compute a safe, compact screen-space center `[portal_x, portal_y]` for the **Comic Pack-Pop &
/// Portal Warp** right beside the Dango (`cx + 2.35 * r`, `cy - 0.35 * r`, flipping left if near
/// the right edge and clamped inside the screen).
#[must_use]
pub fn compute_relay_portal_pos(
    pack: &CompiledDesignPack,
    dango_cx: f32,
    dango_cy: f32,
    radius: f32,
    canvas_w: f32,
    canvas_h: f32,
    scale: f32,
) -> [f32; 2] {
    let portal_r = (radius * pack.family.relay_portal.portal_radius_r).max(16.0 * scale);
    let offset_x = radius * 2.35;
    let mut px = dango_cx + offset_x;
    if px + portal_r + 14.0 * scale > canvas_w && dango_cx - offset_x - portal_r > 12.0 * scale {
        px = dango_cx - offset_x;
    }
    let min_x = portal_r + 14.0 * scale;
    let max_x = (canvas_w - portal_r - 14.0 * scale).max(min_x);
    let min_y = portal_r + 30.0 * scale;
    let max_y = (canvas_h - portal_r - 14.0 * scale).max(min_y);
    let py = (dango_cy - radius * 0.35).clamp(min_y, max_y);
    [px.clamp(min_x, max_x), py]
}

/// Render the compact, tactile **Comic Pack-Pop & Portal Warp** (`Relay` — ZERO long cross-screen
/// wire!) into a `tiny_skia::PixmapMut`:
/// - Sleek glowing circular Portal Warp Ring (2 concentric anti-aliased role-hue rings + subtle
///   inner rotating swirl/glow + 4 small twinkling corner sparkles) right beside the Dango;
/// - Miniature asset badge (`Cube` / `Crystal` / `MaterialOrb`) popping out from the Dango's two
///   white circle paws, streaking with 3 short motion-blur afterimage ghosts directly into the
///   portal ring with a crisp elastic shrink-pop & radial ring pulse!
#[allow(clippy::too_many_arguments)]
pub fn render_relay_portal_handoff_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    dango_cx: f32,
    dango_cy: f32,
    portal_pos: [f32; 2],
    radius: f32,
    role_rgb: (u8, u8, u8),
    asset_kind: RelayAssetKind,
    elapsed_secs: f32,
    scale: f32,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    if radius < 4.0 || op <= 0.02 {
        return;
    }
    let rp = &pack.family.relay_portal;
    let ink_rgb = pack.resolve_color_token("contour", None, None);
    let ice_rgb = pack.resolve_color_token("classicEye", None, None);
    let light_rgb = blend_rgb(role_rgb, (255, 255, 255), 0.48);
    let deep_rgb = darken_rgb(role_rgb, 0.36);

    let px = portal_pos[0] - origin_x;
    let py = portal_pos[1] - origin_y;
    let dcx = dango_cx - origin_x;
    let dcy = dango_cy - origin_y;
    let dir_x = if px >= dcx { 1.0f32 } else { -1.0f32 };

    let portal_r = (radius * rp.portal_radius_r).max(16.0 * scale);
    let badge_r = (radius * 0.44).clamp(8.5 * scale, 14.5 * scale);

    // Cycle: 0.00..0.18 paw pop-out -> 0.18..0.72 streak into portal -> 0.72..1.00 shrink-pop & ring pulse
    let cycle = (elapsed_secs * 0.92).fract();
    let impact_t = if cycle >= 0.70 {
        ((cycle - 0.70) / 0.30).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let impact_boost = if cycle >= 0.70 {
        (1.0 - impact_t).powf(1.2)
    } else {
        0.0
    };
    let ring_breath = 1.0 + 0.045 * (elapsed_secs * 4.2).sin() + 0.09 * impact_boost;
    let eff_pr = portal_r * ring_breath;

    // 1. Subtle dark-glass portal aperture + inner role-hue glow
    if let Some(outer_glow) = PathBuilder::from_circle(px, py, eff_pr * 1.24) {
        pixmap.fill_path(
            &outer_glow,
            &paint_rgba(role_rgb, op * (0.16 + 0.14 * impact_boost)),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(aperture) = PathBuilder::from_circle(px, py, eff_pr * 0.94) {
        pixmap.fill_path(
            &aperture,
            &paint_rgba((16, 22, 36), op * 0.44),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.fill_path(
            &aperture,
            &paint_rgba(deep_rgb, op * 0.30),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 2. Subtle rotating inner portal swirl arcs
    let swirl_rot = elapsed_secs * 2.6;
    for (k, (r_mul, sweep_deg, col)) in [
        (0.56f32, 118.0f32, ice_rgb),
        (0.42, 102.0, light_rgb),
        (0.28, 125.0, (255, 255, 255)),
    ]
    .into_iter()
    .enumerate()
    {
        let start_a = swirl_rot * (1.0 + 0.25 * (k as f32)) + (k as f32) * 2.15;
        if let Some(arc) =
            circular_arc_path(px, py, eff_pr * r_mul, start_a, sweep_deg.to_radians())
        {
            pixmap.stroke_path(
                &arc,
                &paint_rgba(col, op * (0.48 + 0.24 * impact_boost)),
                &round_stroke(((1.8 - 0.3 * (k as f32)) * scale).max(1.0)),
                Transform::identity(),
                None,
            );
        }
    }

    // 3. Two concentric `tiny-skia` anti-aliased glowing role-hue Portal Warp Rings
    if let Some(outer_ring) = PathBuilder::from_circle(px, py, eff_pr) {
        pixmap.stroke_path(
            &outer_ring,
            &paint_rgba(role_rgb, op * 0.34),
            &round_stroke((5.2 * scale).max(3.6)),
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &outer_ring,
            &paint_rgba(ink_rgb, op * 0.72),
            &round_stroke((3.4 * scale).max(2.4)),
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &outer_ring,
            &paint_rgba(role_rgb, op * 0.96),
            &round_stroke((2.2 * scale).max(1.6)),
            Transform::identity(),
            None,
        );
    }
    if let Some(inner_ring) = PathBuilder::from_circle(px, py, eff_pr * 0.74) {
        pixmap.stroke_path(
            &inner_ring,
            &paint_rgba(light_rgb, op * (0.78 + 0.20 * impact_boost)),
            &round_stroke((1.55 * scale).max(1.15)),
            Transform::identity(),
            None,
        );
    }

    // 4. Radial warp pulse ring expanding crisply as the asset pops into the portal
    if cycle >= 0.70 {
        let pulse_r = portal_r * (0.88 + 0.62 * impact_t);
        let pulse_a = ((1.0 - impact_t).powf(1.15) * op * 0.90).clamp(0.0, 1.0);
        if let Some(pring) = PathBuilder::from_circle(px, py, pulse_r) {
            pixmap.stroke_path(
                &pring,
                &paint_rgba(role_rgb, pulse_a),
                &round_stroke(((2.5 * (1.0 - impact_t * 0.45)) * scale).max(1.1)),
                Transform::identity(),
                None,
            );
        }
        let pulse_r2 = portal_r * (0.72 + 0.44 * impact_t);
        if let Some(pring2) = PathBuilder::from_circle(px, py, pulse_r2) {
            pixmap.stroke_path(
                &pring2,
                &paint_rgba((255, 255, 255), pulse_a * 0.72),
                &round_stroke((1.35 * scale).max(0.95)),
                Transform::identity(),
                None,
            );
        }
    }

    // 5. Four small twinkling corner sparkles around the portal ring
    let sparkles = rp.sparkle_count.min(8);
    for i in 0..sparkles {
        let base_ang = (i as f32) * (std::f32::consts::TAU / (sparkles.max(1) as f32))
            + std::f32::consts::FRAC_PI_4;
        let ang = base_ang + elapsed_secs * 0.55;
        let tw = 0.55 + 0.45 * (elapsed_secs * 5.2 + (i as f32) * 1.6).sin().abs();
        let dist = eff_pr * (1.18 + 0.10 * impact_boost);
        let sx = px + ang.cos() * dist;
        let sy = py + ang.sin() * dist;
        let sr = ((3.4 + 2.2 * tw + 1.4 * impact_boost) * scale).max(2.4);
        let scol = if i % 2 == 0 {
            (255, 255, 255)
        } else {
            light_rgb
        };
        draw_four_point_sparkle_pixmap(
            pixmap,
            sx,
            sy,
            sr,
            scol,
            (op * (0.65 + 0.35 * tw)).min(1.0),
        );
    }

    // 6. Miniature asset badge popping from Dango's paws -> 3 short motion-blur ghosts -> portal warp!
    let paw_x = dcx + dir_x * (radius * 0.64);
    let paw_y = dcy + radius * 0.26;
    let hop_lift = (radius * 0.44).max(10.0 * scale);
    let ctrl_x = (paw_x + px) * 0.5;
    let ctrl_y = paw_y.min(py) - hop_lift;
    let eval_hop = |t: f32| -> (f32, f32) {
        let u = 1.0 - t;
        (
            u * u * paw_x + 2.0 * u * t * ctrl_x + t * t * px,
            u * u * paw_y + 2.0 * u * t * ctrl_y + t * t * py,
        )
    };

    if cycle < 0.86 {
        let (path_t, asset_scale, stretch_amt) = if cycle < 0.18 {
            // Elastic paw pop-out
            let u = (cycle / 0.18).clamp(0.0, 1.0);
            let sc =
                0.35 + 0.80 * (1.0 - (1.0 - u).powi(3)) + 0.14 * (u * std::f32::consts::PI).sin();
            (u * 0.08, sc, 0.0)
        } else if cycle < 0.70 {
            // Short brisk streak into the portal ring
            let u = ((cycle - 0.18) / 0.52).clamp(0.0, 1.0);
            let eased = u * u * (3.0 - 2.0 * u);
            (0.08 + 0.92 * eased, 1.0, (u * std::f32::consts::PI).sin())
        } else {
            // Crisp elastic shrink-pop directly inside the portal center!
            let u = ((cycle - 0.70) / 0.16).clamp(0.0, 1.0);
            let sc = if u < 0.30 {
                1.0 + 0.20 * (u / 0.30)
            } else {
                (1.20 * (1.0 - (u - 0.30) / 0.70)).max(0.0)
            };
            (1.0, sc, 0.0)
        };

        let (ax, ay) = eval_hop(path_t);
        let (prev_x, prev_y) = eval_hop((path_t - 0.08).max(0.0));
        let tdx = ax - prev_x;
        let tdy = ay - prev_y;
        let tilt_deg = if tdx.hypot(tdy) > 0.5 {
            (tdy.atan2(tdx).to_degrees() * 0.35).clamp(-26.0, 26.0)
        } else {
            dir_x * 10.0
        };

        // 3 short motion-blur afterimage ghosts trailing along the paw-to-portal trajectory!
        let ghost_count = rp.afterimage_count.min(5);
        if (0.14..0.76).contains(&cycle) && ghost_count > 0 {
            for g in (1..=ghost_count).rev() {
                let lag = (g as f32) * 0.095;
                let gt = (path_t - lag).max(0.0);
                if (path_t - gt) < 0.02 {
                    continue;
                }
                let (gx, gy) = eval_hop(gt);
                let ga = (0.42 * (1.0 - (g as f32 - 0.5) / (ghost_count as f32 + 0.6)) * op)
                    .clamp(0.06, 0.46);
                let g_sc = (asset_scale * (1.0 - 0.10 * (g as f32))).max(0.35);
                draw_relay_asset_icon_pixmap(
                    pixmap,
                    gx,
                    gy,
                    badge_r * g_sc,
                    tilt_deg,
                    1.0 + 0.22 * stretch_amt,
                    1.0 - 0.14 * stretch_amt,
                    role_rgb,
                    ink_rgb,
                    ice_rgb,
                    asset_kind,
                    scale,
                    ga,
                );
            }
        }

        // Main miniature asset badge
        if asset_scale > 0.06 {
            if let Some(halo) = PathBuilder::from_circle(ax, ay, badge_r * asset_scale * 1.48) {
                pixmap.fill_path(
                    &halo,
                    &paint_rgba(role_rgb, op * 0.28),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            draw_relay_asset_icon_pixmap(
                pixmap,
                ax,
                ay,
                badge_r * asset_scale,
                tilt_deg,
                1.0 + 0.18 * stretch_amt,
                1.0 - 0.12 * stretch_amt,
                role_rgb,
                ink_rgb,
                ice_rgb,
                asset_kind,
                scale,
                op,
            );
        }
    }
}

/// Render the compact, tactile **Comic Pack-Pop & Portal Warp** onto the Windows overlay `Canvas`.
/// Returns `(portal_x, portal_y, portal_r)` for placing the clean dark-glass pill right above the portal.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_relay_portal_handoff(
    canvas: &mut Canvas<'_>,
    dango_cx: f32,
    dango_cy: f32,
    radius: f32,
    role_rgb: (u8, u8, u8),
    asset_kind: RelayAssetKind,
    elapsed_secs: f32,
    scale: f32,
    opacity: f32,
) -> (f32, f32, f32) {
    let pack = current_design_pack();
    let portal_pos = compute_relay_portal_pos(
        &pack,
        dango_cx,
        dango_cy,
        radius,
        canvas.width as f32,
        canvas.height as f32,
        scale,
    );
    let portal_r = (radius * pack.family.relay_portal.portal_radius_r).max(16.0 * scale);
    if opacity <= 0.02 || radius < 4.0 {
        return (portal_pos[0], portal_pos[1], portal_r);
    }

    let pad = (portal_r * 1.85 + 24.0 * scale).ceil();
    let x0 = dango_cx.min(portal_pos[0]) - pad;
    let y0 = dango_cy.min(portal_pos[1]) - pad;
    let x1 = dango_cx.max(portal_pos[0]) + pad;
    let y1 = dango_cy.max(portal_pos[1]) + pad;

    with_local_pixmap_onto_canvas(
        canvas,
        x0.floor() as i32,
        y0.floor() as i32,
        x1.ceil() as i32,
        y1.ceil() as i32,
        |pixmap, ox, oy| {
            render_relay_portal_handoff_pixmap(
                &pack,
                pixmap,
                ox,
                oy,
                dango_cx,
                dango_cy,
                portal_pos,
                radius,
                role_rgb,
                asset_kind,
                elapsed_secs,
                scale,
                opacity,
            );
        },
    );
    (portal_pos[0], portal_pos[1], portal_r)
}

/// Render the upgraded **`tiny-skia` Meteor Relay Handoff Arc** onto the Windows overlay `Canvas`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_relay_meteor_arc(
    canvas: &mut Canvas<'_>,
    start: [f32; 2],
    end: [f32; 2],
    role_rgb: (u8, u8, u8),
    asset_kind: RelayAssetKind,
    elapsed_secs: f32,
    scale: f32,
    opacity: f32,
) -> (f32, f32) {
    let pack = current_design_pack();
    let dist = (end[0] - start[0]).hypot(end[1] - start[1]).max(24.0);
    let lift = (dist * 0.24).clamp(24.0 * scale, 104.0 * scale);
    let ctrl_x = (start[0] + end[0]) * 0.5;
    let ctrl_y = start[1].min(end[1]) - lift;
    let apex_x = 0.25 * start[0] + 0.5 * ctrl_x + 0.25 * end[0];
    let apex_y = 0.25 * start[1] + 0.5 * ctrl_y + 0.25 * end[1];

    if opacity <= 0.02 {
        return (apex_x, apex_y);
    }
    let pad = (pack.family.relay_arc.badge_radius_px * 3.0 * scale + 28.0 * scale).ceil();
    let x0 = start[0].min(end[0]).min(ctrl_x) - pad;
    let y0 = start[1].min(end[1]).min(ctrl_y) - pad;
    let x1 = start[0].max(end[0]).max(ctrl_x) + pad;
    let y1 = start[1].max(end[1]).max(ctrl_y) + pad;

    with_local_pixmap_onto_canvas(
        canvas,
        x0.floor() as i32,
        y0.floor() as i32,
        x1.ceil() as i32,
        y1.ceil() as i32,
        |pixmap, ox, oy| {
            render_relay_meteor_arc_pixmap(
                &pack,
                pixmap,
                ox,
                oy,
                start,
                end,
                role_rgb,
                asset_kind,
                elapsed_secs,
                scale,
                opacity,
            );
        },
    );
    (apex_x, apex_y)
}

// ---------------------------------------------------------------------------
// Upgraded Dual-Paw Catenary NodeWire (Houdini / Nuke / ComfyUI / UE Blueprint)
// ---------------------------------------------------------------------------

#[inline]
fn eval_cubic_bezier(
    p0: (f32, f32),
    c1: (f32, f32),
    c2: (f32, f32),
    p3: (f32, f32),
    u: f32,
) -> (f32, f32) {
    let t = u.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let inv2 = inv * inv;
    let t2 = t * t;
    (
        inv2 * inv * p0.0 + 3.0 * inv2 * t * c1.0 + 3.0 * inv * t2 * c2.0 + t2 * t * p3.0,
        inv2 * inv * p0.1 + 3.0 * inv2 * t * c1.1 + 3.0 * inv * t2 * c2.1 + t2 * t * p3.1,
    )
}

#[inline]
fn deriv_cubic_bezier(
    p0: (f32, f32),
    c1: (f32, f32),
    c2: (f32, f32),
    p3: (f32, f32),
    u: f32,
) -> (f32, f32) {
    let t = u.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    (
        3.0 * inv * inv * (c1.0 - p0.0)
            + 6.0 * inv * t * (c2.0 - c1.0)
            + 3.0 * t * t * (p3.0 - c2.0),
        3.0 * inv * inv * (c1.1 - p0.1)
            + 6.0 * inv * t * (c2.1 - c1.1)
            + 3.0 * t * t * (p3.1 - c2.1),
    )
}

/// Draw a tactile detached white circle paw (`#FFFEF8` + `#392735` ink outline) with gentle
/// cel-shade warmth and catchlight, optionally squashed slightly along a pinch/pull axis.
#[allow(clippy::too_many_arguments)]
fn draw_detached_wire_paw(
    pixmap: &mut PixmapMut<'_>,
    cx: f32,
    cy: f32,
    radius: f32,
    dir_x: f32,
    dir_y: f32,
    squash: f32,
    scale: f32,
    op: f32,
) {
    let paw_fill = (255u8, 254u8, 248u8); // #FFFEF8
    let ink = (57u8, 39u8, 53u8); // #392735
    let shade = (232u8, 224u8, 214u8);
    let r = radius.max(3.5);
    let rx = r * (1.0 + squash * 0.14);
    let ry = r * (1.0 - squash * 0.12).max(0.74);
    let ang_deg = dir_y.atan2(dir_x).to_degrees();
    let xform = Transform::from_rotate(ang_deg).post_translate(cx, cy);

    // Soft contact shadow directly underneath paw
    if let Some(sh) = ellipse_path(0.0, 1.6 * scale, rx * 1.04, ry * 1.02) {
        pixmap.fill_path(
            &sh,
            &paint_rgba((15, 23, 42), op * 0.24),
            FillRule::Winding,
            xform,
            None,
        );
    }
    if let Some(body) = ellipse_path(0.0, 0.0, rx, ry) {
        pixmap.fill_path(
            &body,
            &paint_rgba(paw_fill, op * 0.99),
            FillRule::Winding,
            xform,
            None,
        );
        // Subtle lower-edge clay crescent shade
        if let Some(low) = ellipse_path(rx * 0.12, ry * 0.26, rx * 0.64, ry * 0.44) {
            pixmap.fill_path(
                &low,
                &paint_rgba(shade, op * 0.34),
                FillRule::Winding,
                xform,
                None,
            );
        }
        // Crisp `#392735` ink outline
        pixmap.stroke_path(
            &body,
            &paint_rgba(ink, op * 0.96),
            &round_stroke((1.9 * scale).max(1.5)),
            xform,
            None,
        );
    }
    // Warm white top-left catchlight
    if let Some(hi) = PathBuilder::from_circle(cx - r * 0.28, cy - r * 0.28, (r * 0.24).max(1.1)) {
        pixmap.fill_path(
            &hi,
            &paint_rgba((255, 255, 255), op * 0.92),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// Render the upgraded **Dual-Paw Catenary NodeWire** (`Houdini / Nuke / ComfyUI / UE Blueprint`)
/// into a `tiny_skia::PixmapMut`:
/// - Source output socket: glowing role-hue socket halo + crisp `#FFF8E8` core ring pinched by white circle Paw #1;
/// - Physical catenary-sagging `tiny-skia` cubic Bezier wire with outer glow + crisp role-hue cable + sliding energy pulses;
/// - Target input socket magnifying & pulsing as wire approaches;
/// - Pulling Paw #2 grasping the live wire tip with a short crescent motion smear behind it;
/// - On snap/connect (`connect_t >= 0.88`): crisp `node-snap` magnetic starburst + subtle horizontal cook-sweep shimmer above the target node!
#[allow(clippy::too_many_arguments)]
pub fn render_dual_paw_node_wire_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    src: [f32; 2],
    dst: [f32; 2],
    connect_t: f32,
    role_rgb: (u8, u8, u8),
    anim_phase: f32,
    scale: f32,
    opacity: f32,
) {
    let nw = &pack.family.node_wire;
    let op = opacity.clamp(0.0, 1.0);
    if !nw.enabled || op <= 0.02 {
        return;
    }

    let p0 = (src[0] - origin_x, src[1] - origin_y);
    let p_target = (dst[0] - origin_x, dst[1] - origin_y);
    let full_dx = p_target.0 - p0.0;
    let full_dy = p_target.1 - p0.1;
    let full_dist = full_dx.hypot(full_dy).max(1.0);
    let t = connect_t.clamp(0.05, 1.0);
    let snapped = t >= 0.88;
    let snap_u = if snapped {
        ((t - 0.88) / 0.12).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // Live pulled wire tip smoothly glides from source socket toward target socket, then magnetically snaps!
    let tip_u = if snapped {
        1.0
    } else {
        let u = (t / 0.88).clamp(0.08, 1.0);
        // Smooth ease-out pull curve
        1.0 - (1.0 - u).powi(2) * 0.55 - (1.0 - u) * 0.45
    };
    let p_tip = (p0.0 + full_dx * tip_u, p0.1 + full_dy * tip_u);
    let wire_dx = p_tip.0 - p0.0;
    let wire_dy = p_tip.1 - p0.1;
    let wire_dist = wire_dx.hypot(wire_dy).max(1.0);

    // Physical catenary downward gravity droop scaled by span distance
    let dist_factor = (wire_dist / 220.0).clamp(0.35, 1.85);
    let snap_tauten = 1.0 - 0.14 * snap_u;
    let sag = (nw.catenary_sag_px * scale * dist_factor * snap_tauten).max(6.0 * scale);
    let c1 = (p0.0 + wire_dx * 0.30, p0.1 + wire_dy * 0.16 + sag);
    let c2 = (p0.0 + wire_dx * 0.70, p0.1 + wire_dy * 0.84 + sag);

    let socket_r = (nw.socket_radius_px * scale).max(4.5);
    let stroke_w = (nw.stroke_px * scale).max(1.8);
    let cream = (255u8, 248u8, 232u8); // #FFF8E8
    let ink = (57u8, 39u8, 53u8); // #392735
    let bright_hue = blend_rgb(role_rgb, (255, 255, 255), 0.48);

    // 1. Target input socket (magnifies & pulses brightly as live wire approaches!)
    let approach = ((t - 0.25) / 0.63).clamp(0.0, 1.0);
    let target_pulse = 0.5 + 0.5 * (anim_phase * 6.2).sin();
    let target_r = socket_r
        * (1.0
            + 0.34 * approach
            + 0.12 * approach * target_pulse
            + if snapped { 0.12 } else { 0.0 });
    // Magnetic outer attraction halo
    if let Some(halo) =
        PathBuilder::from_circle(p_target.0, p_target.1, target_r * (1.85 + 0.25 * approach))
    {
        pixmap.fill_path(
            &halo,
            &paint_rgba(role_rgb, op * (0.14 + 0.24 * approach)),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if approach > 0.15
        && let Some(mag_ring) = PathBuilder::from_circle(
            p_target.0,
            p_target.1,
            target_r * (1.38 + 0.22 * (1.0 - target_pulse)),
        )
    {
        pixmap.stroke_path(
            &mag_ring,
            &paint_rgba(bright_hue, op * (0.35 + 0.45 * approach)),
            &round_stroke((1.5 * scale).max(1.1)),
            Transform::identity(),
            None,
        );
    }
    if let Some(sock) = PathBuilder::from_circle(p_target.0, p_target.1, target_r) {
        pixmap.fill_path(
            &sock,
            &paint_rgba(role_rgb, op * 0.94),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &sock,
            &paint_rgba(ink, op * 0.92),
            &round_stroke((1.6 * scale).max(1.2)),
            Transform::identity(),
            None,
        );
    }
    if let Some(core) = PathBuilder::from_circle(p_target.0, p_target.1, target_r * 0.52) {
        pixmap.stroke_path(
            &core,
            &paint_rgba(cream, op * 0.98),
            &round_stroke((1.9 * scale).max(1.3)),
            Transform::identity(),
            None,
        );
    }

    // 2. Physical catenary-sagging `tiny-skia` Bezier wire
    let mut wire_pb = PathBuilder::new();
    wire_pb.move_to(p0.0, p0.1);
    wire_pb.cubic_to(c1.0, c1.1, c2.0, c2.1, p_tip.0, p_tip.1);
    if let Some(wire_path) = wire_pb.finish() {
        // Outer soft role-hue glow
        pixmap.stroke_path(
            &wire_path,
            &paint_rgba(role_rgb, op * 0.24),
            &round_stroke(stroke_w * 3.15),
            Transform::identity(),
            None,
        );
        // Subtle dark ink silhouette rim for light/dark DCC graph contrast
        pixmap.stroke_path(
            &wire_path,
            &paint_rgba(ink, op * 0.46),
            &round_stroke(stroke_w + 2.2 * scale),
            Transform::identity(),
            None,
        );
        // Crisp main role-hue cable
        pixmap.stroke_path(
            &wire_path,
            &paint_rgba(role_rgb, op * 0.96),
            &round_stroke(stroke_w),
            Transform::identity(),
            None,
        );
        // Inner luminous highlight filament
        pixmap.stroke_path(
            &wire_path,
            &paint_rgba(blend_rgb(role_rgb, cream, 0.55), op * 0.54),
            &round_stroke((stroke_w * 0.36).max(1.0)),
            Transform::identity(),
            None,
        );
    }

    // 3. Sliding bright luminous energy pulses travelling from source socket toward target socket
    let pulse_count = nw.pulse_count.clamp(1, 12);
    for i in 0..pulse_count {
        let u = (anim_phase * 0.58 + (i as f32) / (pulse_count as f32)).fract();
        let edge_fade = (u * 6.0).min(1.0) * ((1.0 - u) * 6.0).min(1.0);
        if edge_fade <= 0.05 {
            continue;
        }
        let (px, py) = eval_cubic_bezier(p0, c1, c2, p_tip, u);
        let (tx, ty) = deriv_cubic_bezier(p0, c1, c2, p_tip, u);
        let tlen = tx.hypot(ty).max(1e-4);
        let ux = tx / tlen;
        let uy = ty / tlen;

        // Soft glowing energy halo around pulse
        if let Some(glow) = PathBuilder::from_circle(px, py, stroke_w * 2.2) {
            pixmap.fill_path(
                &glow,
                &paint_rgba(bright_hue, op * 0.36 * edge_fade),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        // Elongated luminous energy streak along the wire tangent
        let tail_len = (stroke_w * 3.2).max(6.5 * scale);
        let mut streak = PathBuilder::new();
        streak.move_to(px - ux * tail_len, py - uy * tail_len);
        streak.line_to(px + ux * (stroke_w * 0.8), py + uy * (stroke_w * 0.8));
        if let Some(sp) = streak.finish() {
            pixmap.stroke_path(
                &sp,
                &paint_rgba(cream, op * 0.90 * edge_fade),
                &round_stroke((stroke_w * 0.88).max(1.6)),
                Transform::identity(),
                None,
            );
        }
        if let Some(dot) = PathBuilder::from_circle(px, py, (stroke_w * 0.72).max(1.8 * scale)) {
            pixmap.fill_path(
                &dot,
                &paint_rgba((255, 255, 255), op * 0.98 * edge_fade),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // 4. Source output socket: bright glowing role-hue socket halo + crisp `#FFF8E8` core ring
    let src_pulse = 0.5 + 0.5 * (anim_phase * 4.5).sin();
    if let Some(src_halo) =
        PathBuilder::from_circle(p0.0, p0.1, socket_r * (1.92 + 0.16 * src_pulse))
    {
        pixmap.fill_path(
            &src_halo,
            &paint_rgba(role_rgb, op * 0.28),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(src_sock) = PathBuilder::from_circle(p0.0, p0.1, socket_r) {
        pixmap.fill_path(
            &src_sock,
            &paint_rgba(role_rgb, op * 0.96),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &src_sock,
            &paint_rgba(ink, op * 0.94),
            &round_stroke((1.6 * scale).max(1.2)),
            Transform::identity(),
            None,
        );
    }
    if let Some(src_core) = PathBuilder::from_circle(p0.0, p0.1, socket_r * 0.54) {
        pixmap.stroke_path(
            &src_core,
            &paint_rgba(cream, op * 0.98),
            &round_stroke((2.0 * scale).max(1.3)),
            Transform::identity(),
            None,
        );
    }

    // 5. Dual Detached White Circle Paws (`#FFFEF8` + `#392735` ink outline)
    if nw.show_pinch_paws {
        let paw_r = (socket_r * 0.92).clamp(5.5 * scale, 11.5 * scale);
        // Paw #1: pinching the source output socket on the outer side of the wire exit
        let (out_tx, out_ty) = deriv_cubic_bezier(p0, c1, c2, p_tip, 0.04);
        let out_len = out_tx.hypot(out_ty).max(1e-4);
        let out_ux = out_tx / out_len;
        let out_uy = out_ty / out_len;
        let paw1_x = p0.0 - out_ux * (socket_r * 0.72) - out_uy * (socket_r * 0.42);
        let paw1_y = p0.1 - out_uy * (socket_r * 0.72) + out_ux * (socket_r * 0.42);
        draw_detached_wire_paw(
            pixmap, paw1_x, paw1_y, paw_r, out_ux, out_uy, 0.25, scale, op,
        );

        // Paw #2: pulling the live wire tip into the target socket (with a short crescent motion smear behind it!)
        let (tip_tx, tip_ty) = deriv_cubic_bezier(p0, c1, c2, p_tip, 0.96);
        let tip_len = tip_tx.hypot(tip_ty).max(1e-4);
        let tip_ux = tip_tx / tip_len;
        let tip_uy = tip_ty / tip_len;
        let perp_x = -tip_uy;
        let perp_y = tip_ux;

        // Short crescent smear trailing behind Pulling Paw #2 while dragging (`fade` relaxes after snap)
        let smear_alpha = if snapped {
            (1.0 - snap_u * 1.4).max(0.0)
        } else {
            0.85
        };
        if smear_alpha > 0.05 && full_dist > 20.0 {
            let sm_len = (paw_r * 2.4).min(wire_dist * 0.35);
            let tail_x = p_tip.0 - tip_ux * sm_len;
            let tail_y = p_tip.1 - tip_uy * sm_len;
            let mid_x = p_tip.0 - tip_ux * (sm_len * 0.45);
            let mid_y = p_tip.1 - tip_uy * (sm_len * 0.45);
            let arc_off = paw_r * 0.72;
            let mut sm_pb = PathBuilder::new();
            sm_pb.move_to(
                p_tip.0 + perp_x * (paw_r * 0.45),
                p_tip.1 + perp_y * (paw_r * 0.45),
            );
            sm_pb.quad_to(
                mid_x + perp_x * arc_off,
                mid_y + perp_y * arc_off,
                tail_x,
                tail_y,
            );
            sm_pb.quad_to(
                mid_x + perp_x * (arc_off * 0.15),
                mid_y + perp_y * (arc_off * 0.15),
                p_tip.0 - perp_x * (paw_r * 0.28),
                p_tip.1 - perp_y * (paw_r * 0.28),
            );
            sm_pb.close();
            if let Some(sm_path) = sm_pb.finish() {
                pixmap.fill_path(
                    &sm_path,
                    &paint_rgba((255, 254, 248), op * 0.72 * smear_alpha),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                pixmap.stroke_path(
                    &sm_path,
                    &paint_rgba(role_rgb, op * 0.55 * smear_alpha),
                    &round_stroke((1.3 * scale).max(1.0)),
                    Transform::identity(),
                    None,
                );
            }
        }

        // Pulling Paw #2 sits visibly right on the live wire tip (slightly offset on the outer shoulder)
        let paw2_x = p_tip.0 + tip_ux * (socket_r * 0.42) + perp_x * (socket_r * 0.52);
        let paw2_y = p_tip.1 + tip_uy * (socket_r * 0.42) + perp_y * (socket_r * 0.52);
        draw_detached_wire_paw(
            pixmap,
            paw2_x,
            paw2_y,
            paw_r * (1.04 + 0.08 * (1.0 - snap_u)),
            tip_ux,
            tip_uy,
            if snapped { 0.42 } else { 0.22 },
            scale,
            op,
        );
    }

    // 6. Magnetic `node-snap` starburst + subtle horizontal cook-sweep shimmer above target node (`t >= 0.88`)
    if snapped {
        let burst_pop = (snap_u * std::f32::consts::PI).sin().max(0.32);
        let ring_r = target_r * (1.45 + 1.35 * snap_u);
        if let Some(ring) = PathBuilder::from_circle(p_target.0, p_target.1, ring_r) {
            pixmap.stroke_path(
                &ring,
                &paint_rgba(bright_hue, op * (0.85 * (1.0 - 0.55 * snap_u))),
                &round_stroke((2.4 * scale * (1.0 - 0.35 * snap_u)).max(1.2)),
                Transform::identity(),
                None,
            );
        }

        // Crisp 8-ray alternating `node-snap` magnetic starburst
        let rays = 8usize;
        for i in 0..rays {
            let ang = (i as f32 / rays as f32) * std::f32::consts::TAU + 0.22;
            let long = i % 2 == 0;
            let r_in = target_r * (1.18 + 0.22 * snap_u);
            let r_out = target_r * (if long { 2.65 } else { 2.05 } + 0.55 * snap_u);
            let mut ray_pb = PathBuilder::new();
            ray_pb.move_to(p_target.0 + ang.cos() * r_in, p_target.1 + ang.sin() * r_in);
            ray_pb.line_to(
                p_target.0 + ang.cos() * r_out,
                p_target.1 + ang.sin() * r_out,
            );
            if let Some(rp) = ray_pb.finish() {
                pixmap.stroke_path(
                    &rp,
                    &paint_rgba(role_rgb, op * 0.42 * burst_pop),
                    &round_stroke((3.6 * scale).max(2.4)),
                    Transform::identity(),
                    None,
                );
                pixmap.stroke_path(
                    &rp,
                    &paint_rgba(if long { cream } else { bright_hue }, op * 0.96 * burst_pop),
                    &round_stroke((if long { 2.0 } else { 1.5 } * scale).max(1.2)),
                    Transform::identity(),
                    None,
                );
            }
        }

        // Subtle horizontal cook-sweep shimmer right above the target node
        let bar_w = (76.0 * scale).max(48.0);
        let bar_h = (4.2 * scale).clamp(3.0, 6.0);
        let bar_x = p_target.0 - bar_w * 0.5;
        let bar_y = p_target.1 - target_r * 2.55 - bar_h;
        let sweep = (anim_phase * 1.45).fract();
        if let Some(track) = rounded_rect_path(bar_x, bar_y, bar_w, bar_h, bar_h * 0.5) {
            pixmap.fill_path(
                &track,
                &paint_rgba(role_rgb, op * 0.20),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            if let Some(grad) = LinearGradient::new(
                Point::from_xy(bar_x, bar_y),
                Point::from_xy(bar_x + bar_w, bar_y),
                vec![
                    GradientStop::new(
                        0.0,
                        Color::from_rgba8(role_rgb.0, role_rgb.1, role_rgb.2, 0),
                    ),
                    GradientStop::new(
                        (sweep - 0.22).clamp(0.02, 0.94),
                        Color::from_rgba8(role_rgb.0, role_rgb.1, role_rgb.2, (165.0 * op) as u8),
                    ),
                    GradientStop::new(
                        sweep.clamp(0.05, 0.97),
                        Color::from_rgba8(cream.0, cream.1, cream.2, (238.0 * op) as u8),
                    ),
                    GradientStop::new(
                        (sweep + 0.22).clamp(0.08, 0.99),
                        Color::from_rgba8(role_rgb.0, role_rgb.1, role_rgb.2, (120.0 * op) as u8),
                    ),
                    GradientStop::new(
                        1.0,
                        Color::from_rgba8(role_rgb.0, role_rgb.1, role_rgb.2, 0),
                    ),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let paint = Paint {
                    shader: grad,
                    anti_alias: true,
                    ..Paint::default()
                };
                pixmap.fill_path(
                    &track,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}

/// Render the upgraded **Dual-Paw Catenary NodeWire** onto the Windows overlay `Canvas`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_dual_paw_node_wire(
    canvas: &mut Canvas<'_>,
    src: [f32; 2],
    dst: [f32; 2],
    connect_t: f32,
    role_rgb: (u8, u8, u8),
    anim_phase: f32,
    scale: f32,
    opacity: f32,
) {
    let pack = current_design_pack();
    let nw = &pack.family.node_wire;
    if !nw.enabled || opacity <= 0.02 {
        return;
    }
    let dist = (dst[0] - src[0]).hypot(dst[1] - src[1]).max(1.0);
    let max_sag = (nw.catenary_sag_px * scale * (dist / 220.0).clamp(0.35, 1.85)).max(8.0 * scale);
    let pad = (nw.socket_radius_px * 4.2 * scale + 44.0 * scale).ceil();
    let x0 = src[0].min(dst[0]) - pad;
    let y0 = src[1].min(dst[1]) - pad;
    let x1 = src[0].max(dst[0]) + pad;
    let y1 = src[1].max(dst[1]) + max_sag + pad;

    with_local_pixmap_onto_canvas(
        canvas,
        x0.floor() as i32,
        y0.floor() as i32,
        x1.ceil() as i32,
        y1.ceil() as i32,
        |pixmap, ox, oy| {
            render_dual_paw_node_wire_pixmap(
                &pack, pixmap, ox, oy, src, dst, connect_t, role_rgb, anim_phase, scale, opacity,
            );
        },
    );
}

// ---------------------------------------------------------------------------
// Dynamic Island (`灵动岛`) Top-Center Floating Capsule + Micro-Ring Gauge
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct DynamicIslandRenderParams {
    pub center_x: f32,
    pub top_y: f32,
    pub width_px: f32,
    pub progress: Option<f32>,
    pub done: bool,
    pub role_rgb: (u8, u8, u8),
    pub anim_phase: f32,
    pub scale: f32,
    pub opacity: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct DynamicIslandSlotRects {
    /// Full capsule `[x, y, w, h]`.
    pub capsule_rect: [f32; 4],
    /// Center humanized phrase slot `[left, top, right, bottom]`.
    pub title_rect: [i32; 4],
    /// Optional right-slot percentage readout `[left, top, right, bottom]` beside the micro-ring gauge.
    pub pct_rect: Option<[i32; 4]>,
    /// Optional center `(cx, cy)` and radius `r` of the circular micro-ring progress gauge.
    pub ring_center_and_r: Option<(f32, f32, f32)>,
}

/// Compute pixel-exact Dynamic Island capsule & text slot geometry for both `tiny-skia` vector
/// rendering and GDI/cached text layout compositing.
pub fn compute_dynamic_island_slots(
    pack: &CompiledDesignPack,
    center_x: f32,
    top_y: f32,
    width_px: f32,
    has_progress: bool,
    scale: f32,
) -> DynamicIslandSlotRects {
    let di = &pack.family.dynamic_island;
    let s = scale.clamp(0.55, 3.5);
    let h = (di.pill_height_px * s).max(28.0);
    let w = width_px.max(96.0 * s);
    let x = center_x - w * 0.5;
    let y = top_y;

    let left_slot_w = 46.0 * s;
    let ring_r = (11.0 * s).min((h * 0.5) - 4.0 * s).max(7.5);
    let (right_slot_w, pct_rect, ring_center_and_r) = if has_progress {
        let ring_cx = x + w - 12.0 * s - ring_r;
        let ring_cy = y + h * 0.5;
        let pct_w = 34.0 * s;
        let pct_right = (ring_cx - ring_r - 4.0 * s).round() as i32;
        let pct_left = (pct_right as f32 - pct_w).round() as i32;
        (
            12.0 * s + ring_r * 2.0 + 4.0 * s + pct_w + 6.0 * s,
            Some([
                pct_left,
                (y + 4.0 * s).round() as i32,
                pct_right + 4,
                (y + h - 4.0 * s).round() as i32,
            ]),
            Some((ring_cx, ring_cy, ring_r)),
        )
    } else {
        (16.0 * s, None, None)
    };

    let title_left = (x + left_slot_w).round() as i32;
    let title_right = (x + w - right_slot_w).max(x + left_slot_w + 24.0).round() as i32;
    DynamicIslandSlotRects {
        capsule_rect: [x, y, w, h],
        title_rect: [
            title_left,
            (y + 4.0 * s).round() as i32,
            title_right,
            (y + h - 4.0 * s).round() as i32,
        ],
        pct_rect,
        ring_center_and_r,
    }
}

/// Render the top-center floating **Dynamic Island (`灵动岛`)** matte-obsidian capsule into a
/// `tiny_skia::PixmapMut`:
/// - Sleek matte-obsidian `#111620` (`94%` opacity) capsule with soft drop shadow & subtle `1.4px`
///   role-hue rim shimmer;
/// - Left slot: tiny miniature Clay Dango dot next to 3 animated mini role-hue waveform pills
///   (when busy/playing) OR crisp emerald `✓` check badge (when done);
/// - Right slot (when `progress` is active): sleek compact circular micro-ring gauge (`r = 11px`,
///   anti-aliased `tiny-skia` sweeping arc + luminous comet tip).
pub fn render_dynamic_island_pixmap(
    pack: &CompiledDesignPack,
    pixmap: &mut PixmapMut<'_>,
    origin_x: f32,
    origin_y: f32,
    params: &DynamicIslandRenderParams,
) {
    let di = &pack.family.dynamic_island;
    let op = params.opacity.clamp(0.0, 1.0);
    if !di.enabled || op <= 0.02 || params.width_px < 48.0 {
        return;
    }

    let s = params.scale.clamp(0.55, 3.5);
    let slots = compute_dynamic_island_slots(
        pack,
        params.center_x,
        params.top_y,
        params.width_px,
        params.progress.is_some(),
        s,
    );
    let [cx, cy, cw, ch] = slots.capsule_rect;
    let lx = cx - origin_x;
    let ly = cy - origin_y;
    let rad = (di.corner_radius_px * s).min(ch * 0.5).min(cw * 0.5);
    let accent_rgb = if params.done {
        (16u8, 185u8, 129u8) // crisp emerald #10B981
    } else {
        params.role_rgb
    };
    let shimmer_hi = blend_rgb(accent_rgb, (255, 255, 255), 0.58);

    // 1. Soft compact drop shadow (keeps footprint tight directly beneath capsule)
    if let Some(sh_outer) = rounded_rect_path(lx, ly + 2.4 * s, cw, ch, rad) {
        pixmap.fill_path(
            &sh_outer,
            &paint_rgba((4, 7, 14), op * 0.24),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(sh_inner) = rounded_rect_path(lx, ly + 1.2 * s, cw, ch, rad) {
        pixmap.fill_path(
            &sh_inner,
            &paint_rgba((4, 7, 14), op * 0.30),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 2. Matte-obsidian `#111620` capsule (`94%` opacity) with subtle vertical studio sheen
    if let Some(capsule) = rounded_rect_path(lx, ly, cw, ch, rad) {
        if let Some(bg_grad) = LinearGradient::new(
            Point::from_xy(lx, ly),
            Point::from_xy(lx, ly + ch),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(24, 31, 46, (240.0 * op) as u8)),
                GradientStop::new(0.45, Color::from_rgba8(17, 22, 32, (240.0 * op) as u8)),
                GradientStop::new(1.0, Color::from_rgba8(13, 17, 26, (242.0 * op) as u8)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let paint = Paint {
                shader: bg_grad,
                anti_alias: true,
                ..Paint::default()
            };
            pixmap.fill_path(
                &capsule,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        } else {
            pixmap.fill_path(
                &capsule,
                &paint_rgba((17, 22, 32), op * 0.94),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }

        // Subtle `1.4px` role-hue rim + travelling shimmer highlight
        let rim_w = (1.4 * s).max(1.15);
        pixmap.stroke_path(
            &capsule,
            &paint_rgba(accent_rgb, op * 0.44),
            &round_stroke(rim_w),
            Transform::identity(),
            None,
        );
        let sweep = (params.anim_phase * 0.35).fract();
        let p_a = (sweep - 0.24).clamp(0.01, 0.92);
        let p_b = sweep.clamp(0.04, 0.96);
        let p_c = (sweep + 0.24).clamp(0.08, 0.99);
        if let Some(rim_grad) = LinearGradient::new(
            Point::from_xy(lx, ly),
            Point::from_xy(lx + cw, ly + ch * 0.25),
            vec![
                GradientStop::new(
                    0.0,
                    Color::from_rgba8(accent_rgb.0, accent_rgb.1, accent_rgb.2, (70.0 * op) as u8),
                ),
                GradientStop::new(
                    p_a,
                    Color::from_rgba8(accent_rgb.0, accent_rgb.1, accent_rgb.2, (135.0 * op) as u8),
                ),
                GradientStop::new(
                    p_b,
                    Color::from_rgba8(shimmer_hi.0, shimmer_hi.1, shimmer_hi.2, (232.0 * op) as u8),
                ),
                GradientStop::new(
                    p_c,
                    Color::from_rgba8(accent_rgb.0, accent_rgb.1, accent_rgb.2, (125.0 * op) as u8),
                ),
                GradientStop::new(
                    1.0,
                    Color::from_rgba8(accent_rgb.0, accent_rgb.1, accent_rgb.2, (70.0 * op) as u8),
                ),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let rim_paint = Paint {
                shader: rim_grad,
                anti_alias: true,
                ..Paint::default()
            };
            pixmap.stroke_path(
                &capsule,
                &rim_paint,
                &round_stroke(rim_w),
                Transform::identity(),
                None,
            );
        }
    }

    // Subtle inner top specular glass hairline
    let mut hi_pb = PathBuilder::new();
    hi_pb.move_to(lx + rad, ly + 1.3 * s);
    hi_pb.line_to(lx + cw - rad, ly + 1.3 * s);
    if let Some(hi_p) = hi_pb.finish() {
        pixmap.stroke_path(
            &hi_p,
            &paint_rgba((255, 255, 255), op * 0.13),
            &round_stroke((0.9 * s).max(0.7)),
            Transform::identity(),
            None,
        );
    }

    // 3. Left Slot: tiny miniature Clay Dango dot + animated waveform bars (or emerald `✓` check when done)
    let mid_y = ly + ch * 0.5;
    let dango_x = lx + 15.0 * s;
    let dango_r = (4.8 * s).max(3.4);
    if let Some(dot_glow) = PathBuilder::from_circle(dango_x, mid_y, dango_r * 1.72) {
        pixmap.fill_path(
            &dot_glow,
            &paint_rgba(accent_rgb, op * 0.28),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(dot_body) = PathBuilder::from_circle(dango_x, mid_y, dango_r) {
        pixmap.fill_path(
            &dot_body,
            &paint_rgba((255, 246, 229), op * 0.98), // #FFF6E5 warm clay milk
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &dot_body,
            &paint_rgba(accent_rgb, op * 0.92),
            &round_stroke((1.25 * s).max(1.0)),
            Transform::identity(),
            None,
        );
    }
    if let Some(dot_hi) = PathBuilder::from_circle(
        dango_x - dango_r * 0.28,
        mid_y - dango_r * 0.28,
        (dango_r * 0.26).max(0.9),
    ) {
        pixmap.fill_path(
            &dot_hi,
            &paint_rgba((255, 255, 255), op * 0.94),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    let ind_x = lx + 31.0 * s;
    if params.done {
        // Crisp emerald `✓` check badge
        let badge_r = (7.2 * s).max(5.2);
        if let Some(glow) = PathBuilder::from_circle(ind_x, mid_y, badge_r * 1.32) {
            pixmap.fill_path(
                &glow,
                &paint_rgba((16, 185, 129), op * 0.24),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if let Some(disc) = PathBuilder::from_circle(ind_x, mid_y, badge_r) {
            pixmap.fill_path(
                &disc,
                &paint_rgba((16, 185, 129), op * 0.92),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        let mut chk = PathBuilder::new();
        chk.move_to(ind_x - 3.3 * s, mid_y + 0.2 * s);
        chk.line_to(ind_x - 0.8 * s, mid_y + 2.8 * s);
        chk.line_to(ind_x + 3.6 * s, mid_y - 2.6 * s);
        if let Some(chk_p) = chk.finish() {
            pixmap.stroke_path(
                &chk_p,
                &paint_rgba((248, 255, 252), op * 0.98),
                &round_stroke((1.85 * s).max(1.4)),
                Transform::identity(),
                None,
            );
        }
    } else {
        // 3 gentle pulsing vertical mini role-hue waveform pills
        let bar_w = (2.5 * s).max(1.8);
        let spacing = 4.4 * s;
        let wave_col = blend_rgb(accent_rgb, (255, 255, 255), 0.20);
        for i in 0..3usize {
            let phase = params.anim_phase * 5.2 + (i as f32) * 1.18;
            let amp = 0.5 + 0.5 * phase.sin();
            let base_min = if i == 1 { 7.5 } else { 5.2 };
            let bar_h = ((base_min + amp * 9.2) * s).min(ch * 0.52);
            let bx = ind_x + ((i as f32) - 1.0) * spacing - bar_w * 0.5;
            let by = mid_y - bar_h * 0.5;
            if let Some(bar_p) = rounded_rect_path(bx, by, bar_w, bar_h, bar_w * 0.5) {
                pixmap.fill_path(
                    &bar_p,
                    &paint_rgba(wave_col, op * (0.76 + 0.22 * amp)),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }

    // 4. Right Slot (when `progress` is active): compact circular micro-ring gauge (`r = 11px`)
    if let (Some(progress), Some((rcx_abs, rcy_abs, ring_r))) =
        (params.progress, slots.ring_center_and_r)
    {
        let frac = progress.clamp(0.0, 1.0);
        let rcx = rcx_abs - origin_x;
        let rcy = rcy_abs - origin_y;
        let ring_stroke = (2.4 * s).max(1.8);

        // Soft dark inner well + subtle translucent circular track
        if let Some(well) = PathBuilder::from_circle(rcx, rcy, ring_r) {
            pixmap.fill_path(
                &well,
                &paint_rgba((9, 13, 21), op * 0.72),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            pixmap.stroke_path(
                &well,
                &paint_rgba((255, 255, 255), op * 0.16),
                &round_stroke(ring_stroke),
                Transform::identity(),
                None,
            );
        }

        if frac > 0.005 {
            let start_ang = -std::f32::consts::FRAC_PI_2;
            let sweep_ang = frac * std::f32::consts::TAU;
            if let Some(arc) = circular_arc_path(rcx, rcy, ring_r, start_ang, sweep_ang) {
                pixmap.stroke_path(
                    &arc,
                    &paint_rgba(accent_rgb, op * 0.28),
                    &round_stroke(ring_stroke * 2.1),
                    Transform::identity(),
                    None,
                );
                pixmap.stroke_path(
                    &arc,
                    &paint_rgba(blend_rgb(accent_rgb, (255, 255, 255), 0.16), op * 0.98),
                    &round_stroke(ring_stroke),
                    Transform::identity(),
                    None,
                );
            }
            // Bright luminous spark dot at leading arc tip
            let tip_ang = start_ang + sweep_ang;
            let tx = rcx + tip_ang.cos() * ring_r;
            let ty = rcy + tip_ang.sin() * ring_r;
            if let Some(spark) = PathBuilder::from_circle(tx, ty, (ring_stroke * 0.65).max(1.3)) {
                pixmap.fill_path(
                    &spark,
                    &paint_rgba((255, 255, 255), op * 0.98),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}

/// Render the top-center floating **Dynamic Island (`灵动岛`)** onto the Windows overlay `Canvas`.
#[cfg(windows)]
#[allow(dead_code)]
pub(crate) fn render_dynamic_island(
    canvas: &mut Canvas<'_>,
    params: &DynamicIslandRenderParams,
) -> Option<DynamicIslandSlotRects> {
    let pack = current_design_pack();
    render_dynamic_island_with_pack(canvas, &pack, params)
}

#[cfg(windows)]
pub(crate) fn render_dynamic_island_with_pack(
    canvas: &mut Canvas<'_>,
    pack: &CompiledDesignPack,
    params: &DynamicIslandRenderParams,
) -> Option<DynamicIslandSlotRects> {
    let di = &pack.family.dynamic_island;
    if !di.enabled || params.opacity <= 0.02 || params.width_px < 48.0 {
        return None;
    }
    let s = params.scale.clamp(0.55, 3.5);
    let slots = compute_dynamic_island_slots(
        pack,
        params.center_x,
        params.top_y,
        params.width_px,
        params.progress.is_some(),
        s,
    );
    let [cx, cy, cw, ch] = slots.capsule_rect;
    let pad_x = (6.0 * s).ceil();
    let pad_top = (4.0 * s).ceil();
    let pad_bot = (4.0 * s).ceil();
    with_local_pixmap_onto_canvas(
        canvas,
        (cx - pad_x).floor() as i32,
        (cy - pad_top).floor() as i32,
        (cx + cw + pad_x).ceil() as i32,
        (cy + ch + pad_bot).ceil() as i32,
        |pixmap, ox, oy| {
            render_dynamic_island_pixmap(pack, pixmap, ox, oy, params);
        },
    );
    Some(slots)
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::NativeOverlayRenderer;
    use agent_buddy_protocol::BuddyStatus;

    #[test]
    fn packaged_design_defaults_match_workspace_assets() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/design");
        if assets.is_dir() {
            for (name, embedded) in [
                ("voxy-family.v1.json", EMBEDDED_FAMILY_JSON),
                ("effects.v1.json", EMBEDDED_EFFECTS_JSON),
            ] {
                assert_eq!(
                    std::fs::read_to_string(assets.join(name)).unwrap(),
                    embedded,
                    "stale packaged {name}"
                );
            }
        }
    }

    #[test]
    fn all_eight_fold_silhouettes_and_all_effects_parse_and_render_non_transparent_pixels() {
        let pack =
            CompiledDesignPack::compile(EMBEDDED_FAMILY_JSON, EMBEDDED_EFFECTS_JSON, None, None)
                .expect("embedded design JSONs must compile");

        let expected_silhouettes = [
            "seed",
            "topology_cube",
            "joint_bean",
            "brush_drop",
            "frame_diamond",
            "detent_wheel",
            "light_drop",
            "folded_strip",
        ];
        assert_eq!(pack.silhouettes.len(), expected_silhouettes.len());

        let expected_roles = [
            "lead", "model", "rig", "skin", "anim", "param", "lookdev", "code",
        ];
        for role in expected_roles {
            let tok = pack
                .family
                .roles
                .get(role)
                .unwrap_or_else(|| panic!("missing role {role}"));
            let sil = pack
                .silhouettes
                .get(&tok.silhouette)
                .unwrap_or_else(|| panic!("missing silhouette {}", tok.silhouette));
            let b = sil.path.bounds();
            assert!(
                b.width() > 0.5 && b.height() > 0.5,
                "silhouette {} had degenerate bounds {:?}",
                sil.id,
                b
            );

            let mut bgra = vec![0u8; 160 * 160 * 4];
            let params = FoldDangoRenderParams {
                cx: 80.0,
                cy: 80.0,
                radius: 26.0,
                role: Some(role),
                override_primary_rgb: None,
                opacity: 1.0,
                scale: 1.0,
                mood: SwarmGoopMood::Work,
                look_dx: 0.35,
                look_dy: -0.15,
                gaze_strength: 1.0,
                blink: false,
                anim_phase: 1.2,
                elapsed_secs: 0.5,
                celebrate_age: 0.0,
                wake_pop_age: 1.0,
                vx: 90.0,
                vy: -20.0,
                is_typing: false,
                is_acting: true,
                is_docked: false,
                is_kneading_progress: false,
                pulse_impact: 0.3,
                reach_target: Some([120.0, 90.0]),
                typing_tail: None,
                desk_keyboard_pos: None,
                desk_mouse_pos: None,
                landing_squash_age: 10.0,
                desk_mouse_cue: None,
                love: false,
                love_age_secs: 0.0,
            };
            let (sx, sy) = compute_clay_squash_stretch(&pack, &params);
            let area = sx * sy;
            assert!(
                (0.94..=1.06).contains(&area),
                "clay squash-stretch must conserve area within [0.94, 1.06], got {area}"
            );

            let _ = with_local_pixmap_onto_bgra(
                &mut bgra,
                160,
                160,
                0,
                0,
                160,
                160,
                |pixmap, ox, oy| render_fold_dango_pixmap(&pack, pixmap, ox, oy, &params),
            );
            let non_transparent = bgra
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 20)
                .count();
            assert!(
                non_transparent > 1200,
                "role '{role}' silhouette '{}' rendered too few pixels: {non_transparent}",
                sil.id
            );
        }

        // Verify EVERY single effect recipe and every frame in `effects.v1.json` renders non-empty pixels
        let expected_fx = [
            "paw-smear",
            "key-impact",
            "selection-corners",
            "axis-ghost",
            "joint-arc",
            "node-snap",
            "verified-check",
            "attention",
        ];
        for fx_id in expected_fx {
            let fx = pack
                .effects
                .get(fx_id)
                .unwrap_or_else(|| panic!("missing fx recipe {fx_id}"));
            assert!(
                !fx.frames.is_empty(),
                "fx recipe {fx_id} must have at least one frame"
            );
            for frame_idx in 0..fx.frames.len() {
                let mut bgra = vec![0u8; 160 * 160 * 4];
                let mut drew = false;
                let _ = with_local_pixmap_onto_bgra(
                    &mut bgra,
                    160,
                    160,
                    0,
                    0,
                    160,
                    160,
                    |pixmap, _, _| {
                        drew = render_fx_recipe_pixmap(
                            &pack,
                            pixmap,
                            fx_id,
                            80.0,
                            80.0,
                            96.0,
                            frame_idx,
                            Some("model"),
                            None,
                            0.0,
                            false,
                            1.0,
                        );
                    },
                );
                assert!(drew, "fx {fx_id} frame {frame_idx} did not draw");
                let non_transparent = bgra
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|px| px[3] > 15)
                    .count();
                assert!(
                    non_transparent > 50,
                    "fx '{fx_id}' frame {frame_idx} rendered too few pixels: {non_transparent}"
                );
            }
        }
    }

    #[test]
    fn external_json_override_and_hot_reload_dynamically_update_rendered_colors() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "agent-buddy-hot-reload-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let fam_path = tmp_dir.join("voxy-family.v1.json");
        let fx_path = tmp_dir.join("effects.v1.json");

        // Write initial JSON with default milk color `#FFF6E5`
        std::fs::write(&fam_path, EMBEDDED_FAMILY_JSON).expect("write initial family");
        std::fs::write(&fx_path, EMBEDDED_EFFECTS_JSON).expect("write initial effects");

        let mut registry = DesignPackRegistry::new_with_explicit_paths(
            Some(fam_path.clone()),
            Some(fx_path.clone()),
        );
        let pack_v1 = registry.get_or_reload();
        assert_eq!(pack_v1.family_source.as_deref(), Some(fam_path.as_path()));
        let milk_v1 = pack_v1.resolve_color_token("seedFill", None, None);
        assert_eq!(milk_v1, (0xFF, 0xF6, 0xE5));

        // Render center pixel before hot-reload
        let render_center = |pack: &CompiledDesignPack| -> [u8; 4] {
            let mut bgra = vec![0u8; 120 * 120 * 4];
            let params = FoldDangoRenderParams {
                cx: 60.0,
                cy: 60.0,
                radius: 30.0,
                role: Some("lead"),
                override_primary_rgb: None,
                opacity: 1.0,
                scale: 1.0,
                mood: SwarmGoopMood::Idle,
                look_dx: 0.0,
                look_dy: 0.0,
                gaze_strength: 0.0,
                blink: false,
                anim_phase: 0.0,
                elapsed_secs: 0.0,
                celebrate_age: 0.0,
                wake_pop_age: 2.0,
                vx: 0.0,
                vy: 0.0,
                is_typing: false,
                is_acting: false,
                is_docked: false,
                is_kneading_progress: false,
                pulse_impact: 0.0,
                reach_target: None,
                typing_tail: None,
                desk_keyboard_pos: None,
                desk_mouse_pos: None,
                landing_squash_age: 10.0,
                desk_mouse_cue: None,
                love: false,
                love_age_secs: 0.0,
            };
            let _ = with_local_pixmap_onto_bgra(
                &mut bgra,
                120,
                120,
                0,
                0,
                120,
                120,
                |pixmap, ox, oy| render_fold_dango_pixmap(pack, pixmap, ox, oy, &params),
            );
            // Sample forehead above the eyes: (60, 42)
            let idx = (42 * 120 + 60) * 4;
            [bgra[idx], bgra[idx + 1], bgra[idx + 2], bgra[idx + 3]]
        };

        let px_v1 = render_center(&pack_v1);
        assert!(
            px_v1[3] > 240,
            "expected opaque forehead pixel before reload"
        );
        // BGRA: R=px[2], G=px[1], B=px[0] -> warm milk has R > 240
        assert!(px_v1[2] > 240 && px_v1[1] > 235 && px_v1[0] > 215);

        // Mutate external JSON file dynamically: recolor `milk` -> vibrant lime `#33FF44` + add padding whitespace so length changes
        let modified_json = EMBEDDED_FAMILY_JSON.replace("\"#FFF6E5\"", "\"#33FF44\"") + "\n   ";
        std::fs::write(&fam_path, modified_json).expect("write hot-reloaded family");

        assert!(
            registry.refresh_if_changed(Instant::now()),
            "expected hot-reload to detect external JSON modification"
        );
        let pack_v2 = registry.get_or_reload();
        assert_eq!(
            pack_v2.resolve_color_token("seedFill", None, None),
            (0x33, 0xFF, 0x44)
        );
        let px_v2 = render_center(&pack_v2);
        // BGRA: G=px[1] should now dominate R=px[2] and B=px[0]!
        assert!(
            px_v2[1] > 230 && px_v2[2] < 80 && px_v2[0] < 90,
            "hot-reloaded forehead pixel should reflect new #33FF44 color in BGRA, got {px_v2:?}"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn internal_rpc_silencer_blocks_background_polling_while_preserving_user_labels() {
        for noisy in [
            "call_batch",
            "list_windows",
            "get_window_state",
            "get_scene_info",
            "ping",
            "health",
            "maya_info",
            "gate_status",
            "gate_check",
            "dcc.a1b2c3d4.get_scene_info",
            "cua.list_windows",
            "gateway_info",
            "blender_info",
        ] {
            assert!(
                NativeOverlayRenderer::is_silent_background_rpc(noisy),
                "expected '{noisy}' to be silenced as background RPC polling"
            );
            assert_eq!(
                NativeOverlayRenderer::humanize_detail_verb(None, Some(noisy), BuddyStatus::Busy),
                None,
                "expected '{noisy}' detail verb to be suppressed"
            );
        }

        // Pure ASCII snake_case technical action identifiers must never appear verbatim with `_`
        let exec = NativeOverlayRenderer::humanize_detail_verb(
            None,
            Some("execute_python"),
            BuddyStatus::Busy,
        );
        assert!(
            exec.as_deref().is_some_and(|s| !s.contains('_')),
            "expected snake_case action to be humanized without underscores, got {exec:?}"
        );
        let foo =
            NativeOverlayRenderer::humanize_detail_verb(None, Some("foo_bar"), BuddyStatus::Busy);
        assert!(
            foo.as_deref().is_some_and(|s| !s.contains('_')),
            "expected foo_bar to never render verbatim with underscores, got {foo:?}"
        );

        // Natural Chinese and English user labels must be preserved untouched!
        for natural in [
            "正在调整灯光",
            "调整角色蒙皮权重",
            "Editing hero shader",
            "Ctrl+S",
            "SubD Level 2",
        ] {
            assert!(
                !NativeOverlayRenderer::is_silent_background_rpc(natural),
                "natural user label '{natural}' must NOT be silenced"
            );
            assert_eq!(
                NativeOverlayRenderer::humanize_detail_verb(None, Some(natural), BuddyStatus::Busy)
                    .as_deref(),
                Some(natural)
            );
        }
    }

    #[test]
    fn desk_viewfinder_progress_ring_and_relay_arc_tokens_parse_default_and_hot_reload() {
        // 1. Embedded voxy-family.v1.json parses exact configured token values
        let pack =
            CompiledDesignPack::compile(EMBEDDED_FAMILY_JSON, EMBEDDED_EFFECTS_JSON, None, None)
                .expect("embedded family JSON must compile");
        assert!(pack.family.desk.enabled);
        assert!((pack.family.desk.keyboard_width_r - 2.75).abs() < 1e-4);
        assert!((pack.family.desk.keyboard_height_r - 1.12).abs() < 1e-4);
        assert!((pack.family.desk.mouse_width_r - 0.72).abs() < 1e-4);
        assert!((pack.family.desk.mouse_height_r - 0.96).abs() < 1e-4);
        assert_eq!(pack.family.desk.surface_color, "#FFF8E8");
        assert_eq!(pack.family.desk.key_color, "#E5DCCB");
        assert!((pack.family.desk.key_active_alpha - 0.94).abs() < 1e-4);
        assert_eq!(pack.family.desk.ink_color, "#392735");
        assert!((pack.family.desk.ink_width_px - 2.2).abs() < 1e-4);
        assert!((pack.family.desk.paw_radius_r - 0.24).abs() < 1e-4);
        assert!((pack.family.desk.paw_ink_width_px - 2.0).abs() < 1e-4);

        assert!(pack.family.motion_blur.enabled);
        assert_eq!(pack.family.motion_blur.afterimage_count, 4);
        assert!((pack.family.motion_blur.stretch_factor - 1.48).abs() < 1e-4);
        assert!((pack.family.motion_blur.squash_factor - 0.72).abs() < 1e-4);
        assert!((pack.family.motion_blur.afterimage_alpha - 0.42).abs() < 1e-4);
        assert_eq!(pack.family.motion_blur.wind_streaks, 3);
        assert!(!pack.family.motion_blur.show_tether_line);

        assert!((pack.family.relay_portal.portal_radius_r - 1.15).abs() < 1e-4);
        assert_eq!(pack.family.relay_portal.afterimage_count, 3);
        assert_eq!(pack.family.relay_portal.sparkle_count, 4);
        assert!(!pack.family.relay_portal.show_long_arc);

        assert!((pack.family.viewfinder.stroke_px - 2.0).abs() < 1e-4);
        assert!((pack.family.viewfinder.arm_length_px - 16.0).abs() < 1e-4);
        assert!((pack.family.viewfinder.dot_radius_px - 2.2).abs() < 1e-4);
        assert!(!pack.family.viewfinder.show_perimeter);
        assert!((pack.family.viewfinder.leader_line_alpha - 0.42).abs() < 1e-4);

        assert!((pack.family.progress_ring.radius_mul - 1.62).abs() < 1e-4);
        assert!((pack.family.progress_ring.stroke_px - 3.4).abs() < 1e-4);
        assert!((pack.family.progress_ring.track_alpha - 0.24).abs() < 1e-4);
        assert!((pack.family.progress_ring.card_min_width_px - 176.0).abs() < 1e-4);

        assert!((pack.family.relay_arc.stroke_max_px - 4.2).abs() < 1e-4);
        assert!((pack.family.relay_arc.glow_alpha - 0.34).abs() < 1e-4);
        assert_eq!(pack.family.relay_arc.trail_steps, 28);
        assert!((pack.family.relay_arc.badge_radius_px - 11.5).abs() < 1e-4);

        assert!(pack.family.node_wire.enabled);
        assert!((pack.family.node_wire.catenary_sag_px - 28.0).abs() < 1e-4);
        assert!((pack.family.node_wire.socket_radius_px - 7.5).abs() < 1e-4);
        assert!((pack.family.node_wire.stroke_px - 3.0).abs() < 1e-4);
        assert_eq!(pack.family.node_wire.pulse_count, 3);
        assert!(pack.family.node_wire.show_pinch_paws);

        assert!(pack.family.dynamic_island.enabled);
        assert!((pack.family.dynamic_island.top_margin_px - 14.0).abs() < 1e-4);
        assert!((pack.family.dynamic_island.compact_width_px - 168.0).abs() < 1e-4);
        assert!((pack.family.dynamic_island.expanded_width_px - 310.0).abs() < 1e-4);
        assert!((pack.family.dynamic_island.pill_height_px - 42.0).abs() < 1e-4);
        assert!((pack.family.dynamic_island.corner_radius_px - 21.0).abs() < 1e-4);
        assert!(!pack.family.dynamic_island.show_inline_workstation_card);

        // 2. Backward compatibility: minimal JSON omitting all sections uses #[serde(default)]
        let minimal =
            CompiledDesignPack::compile("{}", r#"{"version":1,"effects":[]}"#, None, None)
                .expect("minimal JSON must deserialize with serde defaults");
        assert!(minimal.family.desk.enabled);
        assert!((minimal.family.desk.keyboard_width_r - 2.75).abs() < 1e-4);
        assert!((minimal.family.desk.mouse_width_r - 0.72).abs() < 1e-4);
        assert!(minimal.family.motion_blur.enabled);
        assert_eq!(minimal.family.motion_blur.afterimage_count, 4);
        assert!(!minimal.family.motion_blur.show_tether_line);
        assert!((minimal.family.relay_portal.portal_radius_r - 1.15).abs() < 1e-4);
        assert!(!minimal.family.relay_portal.show_long_arc);
        assert!(!minimal.family.viewfinder.show_perimeter);
        assert!((minimal.family.progress_ring.radius_mul - 1.62).abs() < 1e-4);
        assert_eq!(minimal.family.relay_arc.trail_steps, 28);
        assert!(minimal.family.node_wire.enabled);
        assert!((minimal.family.node_wire.catenary_sag_px - 28.0).abs() < 1e-4);
        assert_eq!(minimal.family.node_wire.pulse_count, 3);
        assert!(minimal.family.node_wire.show_pinch_paws);
        assert!(minimal.family.dynamic_island.enabled);
        assert!((minimal.family.dynamic_island.compact_width_px - 168.0).abs() < 1e-4);
        assert!((minimal.family.dynamic_island.expanded_width_px - 310.0).abs() < 1e-4);
        assert!(!minimal.family.dynamic_island.show_inline_workstation_card);

        // 3. Hot-reload updates desk/motionBlur/relayPortal/viewfinder/progressRing/relayArc/nodeWire/dynamicIsland tokens live
        let tmp_dir = std::env::temp_dir().join(format!(
            "agent-buddy-tokens-reload-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let fam_path = tmp_dir.join("voxy-family.v1.json");
        let fx_path = tmp_dir.join("effects.v1.json");
        std::fs::write(&fam_path, EMBEDDED_FAMILY_JSON).unwrap();
        std::fs::write(&fx_path, EMBEDDED_EFFECTS_JSON).unwrap();
        let mut reg = DesignPackRegistry::new_with_explicit_paths(
            Some(fam_path.clone()),
            Some(fx_path.clone()),
        );
        let updated = EMBEDDED_FAMILY_JSON
            .replace("\"armLengthPx\": 16.0", "\"armLengthPx\": 22.0")
            .replace("\"radiusMul\": 1.62", "\"radiusMul\": 1.85")
            .replace("\"trailSteps\": 28", "\"trailSteps\": 36")
            .replace("\"keyboardWidthR\": 2.75", "\"keyboardWidthR\": 3.45")
            .replace("\"stretchFactor\": 1.48", "\"stretchFactor\": 1.62")
            .replace("\"portalRadiusR\": 1.15", "\"portalRadiusR\": 1.35")
            .replace("\"catenarySagPx\": 28.0", "\"catenarySagPx\": 36.0")
            .replace("\"pulseCount\": 3", "\"pulseCount\": 5")
            .replace("\"expandedWidthPx\": 310.0", "\"expandedWidthPx\": 348.0")
            .replace(
                "\"showInlineWorkstationCard\": false",
                "\"showInlineWorkstationCard\": true",
            )
            + "\n ";
        std::fs::write(&fam_path, updated).unwrap();
        assert!(reg.refresh_if_changed(Instant::now()));
        let reloaded = reg.get_or_reload();
        assert!((reloaded.family.viewfinder.arm_length_px - 22.0).abs() < 1e-4);
        assert!((reloaded.family.progress_ring.radius_mul - 1.85).abs() < 1e-4);
        assert_eq!(reloaded.family.relay_arc.trail_steps, 36);
        assert!((reloaded.family.desk.keyboard_width_r - 3.45).abs() < 1e-4);
        assert!((reloaded.family.motion_blur.stretch_factor - 1.62).abs() < 1e-4);
        assert!((reloaded.family.relay_portal.portal_radius_r - 1.35).abs() < 1e-4);
        assert!((reloaded.family.node_wire.catenary_sag_px - 36.0).abs() < 1e-4);
        assert_eq!(reloaded.family.node_wire.pulse_count, 5);
        assert!((reloaded.family.dynamic_island.expanded_width_px - 348.0).abs() < 1e-4);
        assert!(reloaded.family.dynamic_island.show_inline_workstation_card);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn tiny_skia_desk_viewfinder_progress_ring_and_relay_meteor_render_cleanly() {
        let pack =
            CompiledDesignPack::compile(EMBEDDED_FAMILY_JSON, EMBEDDED_EFFECTS_JSON, None, None)
                .expect("embedded pack");
        let count_opaque = |buf: &[u8]| -> usize {
            buf.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 20)
                .count()
        };

        // 1. Operator Desk mini comic keyboard
        let mut kb_buf = vec![0u8; 200 * 140 * 4];
        let _ = with_local_pixmap_onto_bgra(&mut kb_buf, 200, 140, 0, 0, 200, 140, |pm, ox, oy| {
            render_operator_desk_keyboard_pixmap(
                &pack,
                pm,
                ox,
                oy,
                100.0,
                70.0,
                26.0,
                (236, 72, 153),
                1.35,
                1.0,
                1.0,
            );
        });
        assert!(
            count_opaque(&kb_buf) > 900,
            "expected crisp non-transparent pixels for Operator Desk keyboard, got {}",
            count_opaque(&kb_buf)
        );

        // 2. Enlarged Operator Desk mini comic mouse across all 3 action cues (Click / OrbitRotate / TimelineScrub)
        for (btn, cue) in [
            (MouseActiveButton::Left, MouseActionCue::Click),
            (MouseActiveButton::Middle, MouseActionCue::OrbitRotate),
            (MouseActiveButton::Middle, MouseActionCue::TimelineScrub),
            (MouseActiveButton::Right, MouseActionCue::Click),
        ] {
            let mut m_buf = vec![0u8; 160 * 160 * 4];
            let _ =
                with_local_pixmap_onto_bgra(&mut m_buf, 160, 160, 0, 0, 160, 160, |pm, ox, oy| {
                    render_operator_desk_mouse_pixmap(
                        &pack,
                        pm,
                        ox,
                        oy,
                        80.0,
                        80.0,
                        26.0,
                        (59, 130, 246),
                        btn,
                        cue,
                        0.45,
                        1.2,
                        1.0,
                        1.0,
                    );
                });
            assert!(
                count_opaque(&m_buf) > 500,
                "expected crisp Operator Desk mouse pixels ({btn:?}/{cue:?}), got {}",
                count_opaque(&m_buf)
            );
        }

        // 3. Studio Viewfinder: crisp corner pins + registration dots, strictly ZERO interior paint!
        let mut vf_buf = vec![0u8; 260 * 220 * 4];
        let vf_rect = [40.0, 30.0, 180.0, 160.0];
        let _ = with_local_pixmap_onto_bgra(&mut vf_buf, 260, 220, 0, 0, 260, 220, |pm, ox, oy| {
            render_studio_viewfinder_pixmap(&pack, pm, ox, oy, vf_rect, (22, 185, 230), 1.0, 1.0);
        });
        assert!(
            count_opaque(&vf_buf) > 180,
            "expected crisp Studio Viewfinder corner pins + dots, got {}",
            count_opaque(&vf_buf)
        );
        // Assert strictly ZERO interior paint across the entire inner 140x120 region!
        let mut interior_painted = 0usize;
        for y in 52..170 {
            for x in 62..200 {
                if vf_buf[(y * 260 + x) * 4 + 3] != 0 {
                    interior_painted += 1;
                }
            }
        }
        assert_eq!(
            interior_painted, 0,
            "Studio Viewfinder must paint strictly 0 interior pixels"
        );
        // Assert no closed perimeter line along top-mid edge `(130, 30)`!
        assert_eq!(
            vf_buf[(30 * 260 + 130) * 4 + 3],
            0,
            "Studio Viewfinder must NOT draw a closed 4-edge perimeter box by default"
        );

        // 4. Dango Radial Progress Ring + Work-Station Card
        let mut pr_buf = vec![0u8; 200 * 200 * 4];
        let _ = with_local_pixmap_onto_bgra(&mut pr_buf, 200, 200, 0, 0, 200, 200, |pm, ox, oy| {
            render_dango_progress_ring_pixmap(
                &pack,
                pm,
                ox,
                oy,
                100.0,
                100.0,
                24.0,
                0.68,
                (16, 185, 129),
                1.0,
                1.0,
            );
        });
        assert!(
            count_opaque(&pr_buf) > 700,
            "expected smooth radial progress ring + comet tip pixels, got {}",
            count_opaque(&pr_buf)
        );

        let mut card_buf = vec![0u8; 240 * 80 * 4];
        let _ = with_local_pixmap_onto_bgra(&mut card_buf, 240, 80, 0, 0, 240, 80, |pm, ox, oy| {
            render_workstation_card_pixmap(
                pm,
                ox,
                oy,
                [12.0, 14.0, 186.0, 44.0],
                [22.0, 44.0, 126.0, 4.0],
                0.68,
                (16, 185, 129),
                1.0,
                1.0,
            );
        });
        assert!(
            count_opaque(&card_buf) > 4000,
            "expected sleek 2-line Work-Station Card pixels, got {}",
            count_opaque(&card_buf)
        );

        // 5. Meteor Relay Handoff Arc across all 3 miniature asset icons (Cube / Crystal / MaterialOrb)
        for kind in [
            RelayAssetKind::Cube,
            RelayAssetKind::Crystal,
            RelayAssetKind::MaterialOrb,
        ] {
            let mut relay_buf = vec![0u8; 320 * 220 * 4];
            let _ = with_local_pixmap_onto_bgra(
                &mut relay_buf,
                320,
                220,
                0,
                0,
                320,
                220,
                |pm, ox, oy| {
                    render_relay_meteor_arc_pixmap(
                        &pack,
                        pm,
                        ox,
                        oy,
                        [30.0, 150.0],
                        [280.0, 140.0],
                        (249, 115, 22),
                        kind,
                        0.42,
                        1.0,
                        1.0,
                    );
                },
            );
            assert!(
                count_opaque(&relay_buf) > 900,
                "expected smooth Meteor Relay arc pixels for {kind:?}, got {}",
                count_opaque(&relay_buf)
            );
        }
    }

    #[test]
    fn motion_blur_dash_and_portal_pop_handoff_render_stretched_ghosts_and_compact_portal() {
        let pack =
            CompiledDesignPack::compile(EMBEDDED_FAMILY_JSON, EMBEDDED_EFFECTS_JSON, None, None)
                .expect("embedded pack");
        let count_alpha_gt =
            |buf: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize, thr: u8| -> usize {
                let mut n = 0usize;
                for y in y0..y1 {
                    for x in x0..x1 {
                        if buf[(y * w + x) * 4 + 3] > thr {
                            n += 1;
                        }
                    }
                }
                n
            };

        // 1. High-Speed Comic Motion-Blur Dash moving right (+vx = 520, vy = 0) at (220, 100):
        //    stretched clay afterimage ghosts + wind streaks MUST trail behind on the left (x < 200)!
        let mut dash_buf = vec![0u8; 300 * 200 * 4];
        let mut drew = false;
        let _ =
            with_local_pixmap_onto_bgra(&mut dash_buf, 300, 200, 0, 0, 300, 200, |pm, ox, oy| {
                drew = render_motion_blur_dash_pixmap(
                    &pack,
                    pm,
                    ox,
                    oy,
                    220.0,
                    100.0,
                    24.0,
                    520.0,
                    0.0,
                    Some("model"),
                    Some((59, 130, 246)),
                    1.0,
                    1.0,
                );
            });
        assert!(
            drew,
            "expected motion-blur dash to draw above speed threshold"
        );
        let trailing_ghosts = count_alpha_gt(&dash_buf, 300, 110, 205, 65, 135, 10);
        assert!(
            trailing_ghosts > 900,
            "expected stretched motion-blur clay afterimages trailing behind -u, got {trailing_ghosts}"
        );
        // Far ahead of the moving body (`x in 255..295`) must remain completely clean!
        let ahead_pixels = count_alpha_gt(&dash_buf, 300, 255, 295, 50, 150, 5);
        assert_eq!(
            ahead_pixels, 0,
            "motion-blur dash must trail behind velocity vector, not paint far ahead"
        );

        // Verify cute landing squash (`1.18 x 0.85`) when `landing_squash_age == 0.0`
        let land_params = FoldDangoRenderParams {
            cx: 100.0,
            cy: 100.0,
            radius: 24.0,
            role: Some("model"),
            override_primary_rgb: None,
            opacity: 1.0,
            scale: 1.0,
            mood: SwarmGoopMood::Work,
            look_dx: 0.0,
            look_dy: 0.0,
            gaze_strength: 1.0,
            blink: false,
            anim_phase: 0.0,
            elapsed_secs: 0.5,
            celebrate_age: 0.0,
            wake_pop_age: 2.0,
            vx: 0.0,
            vy: 0.0,
            is_typing: false,
            is_acting: false,
            is_docked: false,
            is_kneading_progress: false,
            pulse_impact: 0.0,
            reach_target: None,
            typing_tail: None,
            desk_keyboard_pos: None,
            desk_mouse_pos: None,
            landing_squash_age: 0.0,
            desk_mouse_cue: None,
            love: false,
            love_age_secs: 0.0,
        };
        let (lsx, lsy) = compute_clay_squash_stretch(&pack, &land_params);
        assert!(
            lsx > 1.14 && lsy < 0.88,
            "expected cute ~1.18x0.85 landing squash on settle, got ({lsx:.3}, {lsy:.3})"
        );

        // 2. Tactile Portal-Pop Export / Handoff right beside Dango across all 3 asset badges
        for kind in [
            RelayAssetKind::Cube,
            RelayAssetKind::Crystal,
            RelayAssetKind::MaterialOrb,
        ] {
            let mut portal_buf = vec![0u8; 320 * 220 * 4];
            let portal_pos = compute_relay_portal_pos(&pack, 140.0, 120.0, 24.0, 320.0, 220.0, 1.0);
            assert!(
                (portal_pos[0] - (140.0 + 2.35 * 24.0)).abs() < 1.0,
                "expected compact portal right beside Dango at cx + 2.35r, got {portal_pos:?}"
            );
            let _ = with_local_pixmap_onto_bgra(
                &mut portal_buf,
                320,
                220,
                0,
                0,
                320,
                220,
                |pm, ox, oy| {
                    render_relay_portal_handoff_pixmap(
                        &pack,
                        pm,
                        ox,
                        oy,
                        140.0,
                        120.0,
                        portal_pos,
                        24.0,
                        (249, 115, 22),
                        kind,
                        0.45,
                        1.0,
                        1.0,
                    );
                },
            );
            let portal_px = count_alpha_gt(&portal_buf, 320, 130, 260, 60, 180, 18);
            assert!(
                portal_px > 700,
                "expected glowing portal warp rings + asset ghosts for {kind:?}, got {portal_px}"
            );
            // Far left of viewport (`x < 80`) must have strictly 0 pixels (ZERO long cross-screen wire!)
            let far_left_px = count_alpha_gt(&portal_buf, 320, 0, 80, 0, 220, 5);
            assert_eq!(
                far_left_px, 0,
                "Portal-Pop handoff must NOT draw any long cross-screen wire"
            );
        }
    }

    #[test]
    fn dual_paw_node_wire_renders_sockets_catenary_sag_paws_and_snap_starburst() {
        let pack =
            CompiledDesignPack::compile(EMBEDDED_FAMILY_JSON, EMBEDDED_EFFECTS_JSON, None, None)
                .expect("embedded pack");
        let count_box =
            |buf: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize, thr: u8| -> usize {
                let mut n = 0usize;
                for y in y0..y1 {
                    for x in x0..x1 {
                        if buf[(y * w + x) * 4 + 3] > thr {
                            n += 1;
                        }
                    }
                }
                n
            };

        // 1. Mid-drag (`connect_t = 0.56`): source socket + Paw #1, sagging wire + pulses, pulling Paw #2, target socket
        let mut drag_buf = vec![0u8; 420 * 220 * 4];
        let _ =
            with_local_pixmap_onto_bgra(&mut drag_buf, 420, 220, 0, 0, 420, 220, |pm, ox, oy| {
                render_dual_paw_node_wire_pixmap(
                    &pack,
                    pm,
                    ox,
                    oy,
                    [70.0, 95.0],
                    [350.0, 95.0],
                    0.56,
                    (245, 158, 11),
                    0.75,
                    1.0,
                    1.0,
                );
            });
        // Source output socket + pinching Paw #1 around `(70, 95)`
        let src_px = count_box(&drag_buf, 420, 48, 92, 74, 116, 40);
        assert!(
            src_px > 320,
            "expected source socket + pinching Paw #1 pixels, got {src_px}"
        );
        // Target input socket around `(350, 95)`
        let dst_px = count_box(&drag_buf, 420, 326, 374, 72, 118, 30);
        assert!(
            dst_px > 260,
            "expected magnifying target socket pixels around (350, 95), got {dst_px}"
        );
        // Catenary sagging wire body hangs below y=95 along x in 120..220 (`y in 102..145`)
        let mid_sag_px = count_box(&drag_buf, 420, 120, 220, 102, 145, 35);
        assert!(
            mid_sag_px > 200,
            "expected catenary downward-sagging Bezier wire + energy pulses, got {mid_sag_px}"
        );
        // Cook-sweep shimmer bar above target node (`y in 55..74`) must NOT appear before snap (`t < 0.88`)!
        let pre_snap_cook = count_box(&drag_buf, 420, 315, 385, 55, 72, 20);
        assert_eq!(
            pre_snap_cook, 0,
            "cook-sweep shimmer above target node must only trigger on snap (t >= 0.88), got {pre_snap_cook}"
        );

        // 2. Snap / connect (`connect_t = 0.94`): triggers crisp magnetic starburst + cook-sweep shimmer above target!
        let mut snap_buf = vec![0u8; 420 * 220 * 4];
        let _ =
            with_local_pixmap_onto_bgra(&mut snap_buf, 420, 220, 0, 0, 420, 220, |pm, ox, oy| {
                render_dual_paw_node_wire_pixmap(
                    &pack,
                    pm,
                    ox,
                    oy,
                    [70.0, 95.0],
                    [350.0, 95.0],
                    0.94,
                    (245, 158, 11),
                    1.15,
                    1.0,
                    1.0,
                );
            });
        // Full-span catenary midpoint (`x = 210`) droops downward cleanly (`y in 110..155`)
        let full_sag_px = count_box(&snap_buf, 420, 185, 235, 110, 155, 35);
        assert!(
            full_sag_px > 140,
            "expected full-span catenary droop pixels at midpoint, got {full_sag_px}"
        );
        // Magnetic starburst + cook-sweep shimmer above target socket `(350, 95)` (`y in 55..76`)
        let post_snap_burst = count_box(&snap_buf, 420, 312, 388, 55, 76, 20);
        assert!(
            post_snap_burst > 140,
            "expected node-snap magnetic starburst + horizontal cook-sweep shimmer above target node, got {post_snap_burst}"
        );
    }

    #[test]
    fn dynamic_island_renders_compact_expanded_done_and_micro_ring_gauge() {
        let pack =
            CompiledDesignPack::compile(EMBEDDED_FAMILY_JSON, EMBEDDED_EFFECTS_JSON, None, None)
                .expect("embedded pack");
        let count_alpha_gt =
            |buf: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize, thr: u8| -> usize {
                let mut n = 0usize;
                for y in y0..y1 {
                    for x in x0..x1 {
                        if buf[(y * w + x) * 4 + 3] > thr {
                            n += 1;
                        }
                    }
                }
                n
            };

        // 1. Compact capsule (168px wide, no progress, animated waveform bars on left slot)
        let mut compact_buf = vec![0u8; 400 * 90 * 4];
        let compact_params = DynamicIslandRenderParams {
            center_x: 200.0,
            top_y: 14.0,
            width_px: pack.family.dynamic_island.compact_width_px,
            progress: None,
            done: false,
            role_rgb: (22, 185, 230),
            anim_phase: 0.9,
            scale: 1.0,
            opacity: 1.0,
        };
        let _ =
            with_local_pixmap_onto_bgra(&mut compact_buf, 400, 90, 0, 0, 400, 90, |pm, ox, oy| {
                render_dynamic_island_pixmap(&pack, pm, ox, oy, &compact_params);
            });
        let compact_px = count_alpha_gt(&compact_buf, 400, 110, 290, 12, 62, 180);
        assert!(
            compact_px > 5200,
            "expected sleek compact Dynamic Island capsule pixels, got {compact_px}"
        );
        // Outside compact width (`x < 105` or `x > 295`) must be completely clear!
        assert_eq!(count_alpha_gt(&compact_buf, 400, 0, 105, 0, 90, 5), 0);
        assert_eq!(count_alpha_gt(&compact_buf, 400, 295, 400, 0, 90, 5), 0);

        // 2. Expanded capsule (310px wide, active progress = 0.68 -> circular micro-ring gauge on right slot)
        let mut exp_buf = vec![0u8; 400 * 90 * 4];
        let exp_params = DynamicIslandRenderParams {
            center_x: 200.0,
            top_y: 14.0,
            width_px: pack.family.dynamic_island.expanded_width_px,
            progress: Some(0.68),
            done: false,
            role_rgb: (249, 115, 22),
            anim_phase: 1.4,
            scale: 1.0,
            opacity: 1.0,
        };
        let exp_slots = compute_dynamic_island_slots(
            &pack,
            exp_params.center_x,
            exp_params.top_y,
            exp_params.width_px,
            true,
            1.0,
        );
        assert!(exp_slots.pct_rect.is_some());
        let (ring_cx, ring_cy, ring_r) = exp_slots
            .ring_center_and_r
            .expect("expanded progress capsule must have micro-ring gauge");
        assert!((ring_r - 11.0).abs() < 0.2);

        let _ = with_local_pixmap_onto_bgra(&mut exp_buf, 400, 90, 0, 0, 400, 90, |pm, ox, oy| {
            render_dynamic_island_pixmap(&pack, pm, ox, oy, &exp_params);
        });
        let exp_px = count_alpha_gt(&exp_buf, 400, 40, 360, 12, 62, 180);
        assert!(
            exp_px > compact_px + 4000,
            "expected expanded Dynamic Island ({exp_px}) to be substantially wider than compact ({compact_px})"
        );
        // Verify bright orange role-hue arc pixels on the circular micro-ring gauge (top/right of ring)
        let mut bright_ring_px = 0usize;
        let rx0 = (ring_cx - ring_r - 3.0).floor() as usize;
        let rx1 = (ring_cx + ring_r + 3.0).ceil() as usize;
        let ry0 = (ring_cy - ring_r - 3.0).floor() as usize;
        let ry1 = (ring_cy + ring_r + 3.0).ceil() as usize;
        for y in ry0..=ry1 {
            for x in rx0..=rx1 {
                let idx = (y * 400 + x) * 4;
                // BGRA: R channel (idx + 2) bright orange (> 180)
                if exp_buf[idx + 2] > 180 && exp_buf[idx + 3] > 200 {
                    bright_ring_px += 1;
                }
            }
        }
        assert!(
            bright_ring_px > 60,
            "expected vibrant role-hue micro-ring progress arc pixels on right slot, got {bright_ring_px}"
        );

        // 3. Done capsule (`done = true`, no progress -> crisp emerald `✓` check on left slot)
        let mut done_buf = vec![0u8; 400 * 90 * 4];
        let done_params = DynamicIslandRenderParams {
            center_x: 200.0,
            top_y: 14.0,
            width_px: 260.0,
            progress: None,
            done: true,
            role_rgb: (22, 185, 230),
            anim_phase: 0.4,
            scale: 1.0,
            opacity: 1.0,
        };
        let _ = with_local_pixmap_onto_bgra(&mut done_buf, 400, 90, 0, 0, 400, 90, |pm, ox, oy| {
            render_dynamic_island_pixmap(&pack, pm, ox, oy, &done_params);
        });
        // Left indicator sits around `(200 - 130 + 31 = 101, 35)` -> must have emerald green (`G > 140`) pixels!
        let mut emerald_px = 0usize;
        for y in 26..=44 {
            for x in 92..=110 {
                let idx = (y * 400 + x) * 4;
                // BGRA: G channel (idx + 1) bright emerald, R channel (idx + 2) lower or white check
                if done_buf[idx + 1] > 140 && done_buf[idx + 3] > 200 {
                    emerald_px += 1;
                }
            }
        }
        assert!(
            emerald_px > 80,
            "expected crisp emerald check badge pixels on left slot when done=true, got {emerald_px}"
        );
    }

    #[test]
    fn composite_premul_rgba_onto_bgra_handles_transparent_empty_occupied_and_opaque() {
        let src_rgba = [
            0, 0, 0, 0, // transparent
            100, 60, 20, 128, // semi-transparent on empty
            100, 60, 20, 128, // semi-transparent on occupied
            210, 140, 70, 255, // opaque
        ];
        let mut dst_bgra = [
            10, 20, 30, 255, // stays untouched
            0, 0, 0, 0, // empty fast path
            40, 80, 120, 200, // occupied Porter-Duff
            99, 99, 99, 255, // overwritten by opaque
        ];
        composite_premul_rgba_onto_bgra(&mut dst_bgra, 4, 1, &src_rgba, 4, 1, 0, 0);
        assert_eq!(&dst_bgra[0..4], &[10, 20, 30, 255]);
        assert_eq!(&dst_bgra[4..8], &[20, 60, 100, 128]);
        assert_eq!(&dst_bgra[12..16], &[70, 140, 210, 255]);
        assert!(dst_bgra[11] > 200);
        assert!(
            dst_bgra[8] <= dst_bgra[11]
                && dst_bgra[9] <= dst_bgra[11]
                && dst_bgra[10] <= dst_bgra[11]
        );
    }

    #[test]
    fn fold_dango_8_agent_frame_timing() {
        let pack =
            CompiledDesignPack::compile(EMBEDDED_FAMILY_JSON, EMBEDDED_EFFECTS_JSON, None, None)
                .expect("embedded pack");
        let (w, h) = (1920i32, 1080i32);
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let roles = [
            Some("lead"),
            Some("model"),
            Some("rig"),
            Some("skin"),
            Some("anim"),
            Some("param"),
            Some("lookdev"),
            Some("code"),
        ];
        // Warm up thread-local pixmap scratch
        let mut run_frame = |tick: usize| {
            for (i, &role) in roles.iter().enumerate() {
                let cx = 220.0 + (i as f32) * 200.0;
                let cy = 320.0 + ((i % 2) as f32) * 180.0;
                let params = FoldDangoRenderParams {
                    cx,
                    cy,
                    radius: 26.0,
                    role,
                    override_primary_rgb: None,
                    opacity: 1.0,
                    scale: 1.25,
                    mood: SwarmGoopMood::Work,
                    look_dx: 0.25,
                    look_dy: 0.1,
                    gaze_strength: 1.0,
                    blink: false,
                    anim_phase: (tick as f32) * 0.12 + (i as f32),
                    elapsed_secs: (tick as f32) * 0.016,
                    celebrate_age: 0.0,
                    wake_pop_age: 2.0,
                    vx: 0.0,
                    vy: 0.0,
                    is_typing: false,
                    is_acting: false,
                    is_docked: false,
                    is_kneading_progress: false,
                    pulse_impact: 0.0,
                    reach_target: None,
                    typing_tail: None,
                    desk_keyboard_pos: None,
                    desk_mouse_pos: None,
                    landing_squash_age: 5.0,
                    desk_mouse_cue: None,
                    love: false,
                    love_age_secs: 0.0,
                };
                let pad = (26.0 * 2.15 + 12.0 * 1.25f32).ceil();
                let _ = with_local_pixmap_onto_bgra(
                    &mut buf,
                    w,
                    h,
                    (cx - pad) as i32,
                    (cy - pad) as i32,
                    (cx + pad) as i32,
                    (cy + pad) as i32,
                    |pm, ox, oy| draw_fold_pose(&pack, pm, ox, oy, &params, RestPose::default()),
                );
            }
        };
        run_frame(0);
        let t0 = Instant::now();
        let frames = 20usize;
        for f in 1..=frames {
            run_frame(f);
        }
        let avg = t0.elapsed() / frames as u32;
        println!("Fold Clay Dango 8-agent frame avg={avg:?}");
        assert!(buf.iter().any(|&b| b != 0));
    }
}
