//! Non-blocking, 60fps multi-agent Swarm Cursor overlay engine.
//!
//! Renders arbitrary parallel agent cursors with distinct theme colors, vector
//! bot avatars, tool-specific pointer shapes, progress arcs/bars (`Smooth 50%`),
//! auto-fading action comment toasts (`Moved to (x, y)` / `Clicked X`), click
//! pulse ripples, motion trails, and rubber-band guides — with zero blocking on
//! the caller's execution hot path.

pub mod behavior;
#[cfg(windows)]
pub(crate) mod canvas;
#[cfg(any(windows, test))]
mod chick;
pub mod config;
pub(crate) mod cursor_contract;
#[cfg(any(windows, test))]
mod footprint;
#[cfg(windows)]
pub(crate) mod goop;
#[cfg(any(windows, test))]
mod motion;
mod persona;
#[cfg(any(windows, test))]
pub(crate) mod placement;
pub(crate) mod sprites;
#[cfg(windows)]
pub(crate) mod state;
mod studio;
pub mod vector_pack;
#[cfg(windows)]
mod windows_overlay;

use std::path::PathBuf;

use agent_buddy_protocol::skin::{SwarmCursorEvent, SwarmOverlaySettings, SwarmSkinSpec};

pub(super) use persona::BodyForm;

#[derive(Clone, Copy)]
pub(super) struct WindowReview {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub scan: bool,
}

pub use config::{
    CliConfigOverrides, DiscoveredSkin, ResolvedCuaConfig, ResolvedOverlayScales,
    compute_adaptive_scales, default_home_config_path, discover_available_skins,
    load_skin_spec_with_paths, resolve_cua_config, resolve_cua_home_dir, resolve_skin_from_config,
    write_config_file,
};

/// Window title used by the native Swarm Cursor overlay window.
pub const OVERLAY_WINDOW_TITLE: &str = "DCC Buddy Overlay";

/// Configuration for one window-bound Swarm Cursor overlay instance.
#[derive(Debug, Clone, PartialEq)]
pub struct SwarmOverlayConfig {
    /// Exact native target window handle (HWND on Windows).
    pub target_window_handle: u64,
    /// When `false` (default for VLM capture), sets `WDA_EXCLUDEFROMCAPTURE` so
    /// screenshots stay clean with zero hide/restore locking overhead.
    /// When `true` (e.g. OBS showcase recording), keeps cursors visible to capture.
    pub capture_visible: bool,
    /// Optional path where the overlay writes its latest rendered premultiplied
    /// BGRA32 frame (`b"SWMR" + width:u32le + height:u32le + bgra`) for
    /// non-DWM / isolated-desktop compositors and verification harnesses.
    pub export_frame_path: Option<PathBuf>,
    /// Initial LOD, Swarm Command Dock mode, and HUD title settings.
    pub initial_settings: SwarmOverlaySettings,
}

/// Fire-and-forget handle to a live 60fps Swarm Cursor overlay.
pub struct SwarmOverlayHandle {
    #[cfg(windows)]
    inner: windows_overlay::WindowsSwarmOverlay,
}

impl SwarmOverlayHandle {
    /// Start a non-activating, click-through Swarm Cursor overlay bound to
    /// `config.target_window_handle`.
    pub fn start(config: SwarmOverlayConfig) -> Result<Self, String> {
        Self::start_for_renderer(config, None)
    }

    pub(super) fn start_for_renderer(
        config: SwarmOverlayConfig,
        review: Option<WindowReview>,
    ) -> Result<Self, String> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: windows_overlay::WindowsSwarmOverlay::start(config, review)?,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (config, review);
            Err("the native swarm overlay presenter is unavailable on this platform".into())
        }
    }

    /// Native window handle (HWND on Windows) of the overlay window itself.
    pub fn overlay_window_handle(&self) -> u64 {
        #[cfg(windows)]
        {
            self.inner.hwnd_raw()
        }
        #[cfg(not(windows))]
        {
            0
        }
    }

    /// Window title of the overlay window itself.
    pub fn overlay_window_title(&self) -> &'static str {
        OVERLAY_WINDOW_TITLE
    }

    /// Push one cursor telemetry update without blocking (< 5µs).
    pub fn push_event(&self, event: SwarmCursorEvent) -> Result<(), String> {
        let normalized = event.normalized()?;
        #[cfg(windows)]
        self.inner.push_event(normalized);
        #[cfg(not(windows))]
        let _ = normalized;
        Ok(())
    }

    /// Push a trusted planner-generated event that may use the internal `x = NaN`
    /// hold-position / follow-parent sentinel (`y == 0.0` holds last work position;
    /// `y >= 1.0` orbits parent in slot `y`).
    pub(super) fn push_planned_event(
        &self,
        event: SwarmCursorEvent,
        form: BodyForm,
    ) -> Result<(), String> {
        let normalized = normalize_planned_event(event)?;
        #[cfg(windows)]
        self.inner.push_presented_event(normalized, form);
        #[cfg(not(windows))]
        let _ = (normalized, form);
        Ok(())
    }

    /// Update LOD, Command Dock mode, or HUD telemetry title without blocking.
    pub fn configure(&self, settings: SwarmOverlaySettings) {
        let normalized = settings.normalized();
        #[cfg(windows)]
        self.inner.configure(normalized);
        #[cfg(not(windows))]
        let _ = normalized;
    }

    /// Clear all active cursors immediately.
    pub fn clear(&self) {
        #[cfg(windows)]
        self.inner.clear();
    }

    /// Post an asynchronous hide/clear command to this overlay window and return
    /// a channel receiver that resolves once `ShowWindow(SW_HIDE)` completes.
    pub fn begin_yield(&self) -> Option<std::sync::mpsc::Receiver<bool>> {
        #[cfg(windows)]
        {
            self.inner.begin_yield()
        }
        #[cfg(not(windows))]
        {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let _ = tx.send(true);
            Some(rx)
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        #[cfg(windows)]
        {
            self.inner.is_finished()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Synchronously hide and flush the overlay surface within `timeout`.
    pub fn yield_sync(&self, timeout: std::time::Duration) -> bool {
        #[cfg(windows)]
        {
            self.inner.yield_sync(timeout)
        }
        #[cfg(not(windows))]
        {
            let _ = timeout;
            true
        }
    }

    /// Restore overlay visibility after a yield handoff.
    pub fn restore(&self) {
        #[cfg(windows)]
        self.inner.restore();
    }

    /// Stop the overlay cleanly and release its native window and render thread.
    pub fn stop(&mut self) {
        #[cfg(windows)]
        self.inner.stop();
    }
}

/// Resolve a `dcc-cua.skin.v1` skin pack with full layered config precedence:
///
/// 1. Explicit CLI `--skin <preset|id|codex:id|path|json>` argument
/// 2. `DCC_CUA_SKIN_JSON` / `DCC_CUA_SKIN_PATH` / `DCC_CUA_SKIN` env vars
/// 3. Workspace `.dcc-mcp/cua-config.json` / `.dcc-mcp/cua-skin.json`
/// 4. User Home `$DCC_CUA_HOME/config.json` (default `~/.dcc-cua/config.json`) / `~/.dcc-mcp/cua-skin.json`
/// 5. Built-in Voxy Studio family, or the selected legacy vector profile.
pub fn resolve_skin_spec(cli_skin: Option<&str>) -> Result<SwarmSkinSpec, String> {
    resolve_skin_spec_with_source(cli_skin).map(|(skin, _)| skin)
}

/// Same precedence as [`resolve_skin_spec`], also returning whether an explicit CLI,
/// environment variable, or config/skin file was matched (`true`) versus falling back
/// to the built-in default Voxy skin (`false`).
pub fn resolve_skin_spec_with_source(
    cli_skin: Option<&str>,
) -> Result<(SwarmSkinSpec, bool), String> {
    let overrides = CliConfigOverrides {
        skin: cli_skin.map(str::to_owned),
        ..CliConfigOverrides::default()
    };
    let resolved = resolve_cua_config(&overrides)?;
    let (skin, _source, explicit) = resolve_skin_from_config(&resolved)?;
    Ok((skin, explicit))
}

/// Normalize a trusted planner-generated [`SwarmCursorEvent`] while preserving its
/// internal `x = NaN` hold-position (`y == 0.0`) and parent-orbit or reserved-rim slot sentinels.
pub(crate) fn normalize_planned_event(
    mut event: SwarmCursorEvent,
) -> Result<SwarmCursorEvent, String> {
    let preserve_nan_x = !event.remove && event.x.is_nan() && event.y.is_finite();
    let slot = event.y;
    if preserve_nan_x {
        event.x = 0.0;
        event.y = 0.0;
    }
    let mut normalized = event.normalized()?;
    if preserve_nan_x {
        normalized.x = f64::NAN;
        normalized.y = slot;
    }
    Ok(normalized)
}

/// Load a skin pack from a built-in preset name, `codex:<pet-id>` shorthand,
/// inline JSON object, skin slug in default search paths, or file/folder path.
pub fn load_skin_spec_source(spec: &str) -> Result<SwarmSkinSpec, String> {
    let resolved = resolve_cua_config(&CliConfigOverrides::default())?;
    load_skin_spec_with_paths(spec, &resolved.skin_search_paths, &resolved.codex_pet_paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_buddy_protocol::skin::{
        SwarmCursorEffect, SwarmCursorSpace, SwarmCursorTool, SwarmGoopMood,
    };

    #[test]
    fn normalize_planned_event_preserves_nan_hold_position_sentinel_for_progress_updates() {
        let ev = SwarmCursorEvent {
            agent_id: "voxy-primary-ue".into(),
            name: Some("帧章".into()),
            avatar: None,
            color: Some("#E11D48".into()),
            window_handle: Some(0x1234),
            space: SwarmCursorSpace::WindowNormalized,
            x: f64::NAN,
            y: 0.0,
            highlight_rect: None,
            zone_rect: None,
            rubber_band_from: None,
            handoff_from: None,
            role: Some("anim".into()),
            tool: SwarmCursorTool::Pointer,
            verb: Some("导入 60 帧破碎缓存".into()),
            detail: Some("导入 60 帧破碎缓存".into()),
            progress: Some(0.68),
            progress_target: None,
            progress_duration_ms: None,
            path: Vec::new(),
            path_duration_ms: None,
            effect: SwarmCursorEffect::None,
            mood: Some(SwarmGoopMood::Work),
            crown: None,
            latch_anchor: None,
            look_at: None,
            look_at_space: None,
            radius: Some(24.0),
            parent_id: None,
            signal: None,
            keys: Vec::new(),
            gesture: None,
            gesture_age_secs: None,
            bubble: None,
            bubble_age_secs: None,
            ttl_ms: None,
            remove: false,
        };
        let norm = normalize_planned_event(ev)
            .expect("planner hold-position sentinel must not be dropped");
        assert!(norm.x.is_nan());
        assert_eq!(norm.y, 0.0);
        assert_eq!(norm.progress, Some(0.68));
        assert_eq!(norm.verb.as_deref(), Some("导入 60 帧破碎缓存"));
    }
}
