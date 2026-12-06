//! Migrated Voxy / Swarm Cursors / OS overlay renderer and `OverlayRenderer` bridge.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dcc_buddy_protocol::skin::{
    SwarmCursorEffect, SwarmCursorEvent, SwarmCursorSpace, SwarmCursorTool, SwarmGoopMood,
    SwarmOverlaySettings, SwarmSkinSpec,
};
use dcc_buddy_protocol::{BuddyStatus, DaemonSnapshot, InteractionKind, SessionSnapshot};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub(crate) mod avatar;
#[cfg(windows)]
pub(crate) mod input_capture;
pub(crate) mod interrupt;
pub mod swarm_cursors;

pub use avatar::{AvatarExpression, BannerAvatar};
use interrupt::{interrupt_generation, interrupt_generation_changed};
use swarm_cursors::{SwarmOverlayConfig, SwarmOverlayHandle};

#[allow(dead_code)]
pub(crate) mod theme_tokens {
    include!(concat!(env!("OUT_DIR"), "/theme_tokens.rs"));
}

const MAX_DISPLAY_NAME_CHARS: usize = 80;

pub const TARGET_FRAME_THICKNESS_DIP: i32 = theme_tokens::FRAME_THICKNESS_DIP;
pub const TARGET_FRAME_GRADIENT_STEPS: usize = theme_tokens::FRAME_GRADIENT_STEPS;
pub const TARGET_FRAME_PULSE_PERIOD: Duration =
    Duration::from_millis(theme_tokens::FRAME_PULSE_PERIOD_MS);
pub const TARGET_FRAME_ALPHA_MIN: u8 = theme_tokens::FRAME_ALPHA_MIN;
pub const TARGET_FRAME_ALPHA_MAX: u8 = theme_tokens::FRAME_ALPHA_MAX;
pub const SHARED_CURSOR_THEME_ID: &str = theme_tokens::CURSOR_THEME_ID;
pub const SHARED_REDUCED_MOTION_POLICY: &str = theme_tokens::REDUCED_MOTION;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndicatorMotionPolicy {
    #[default]
    Auto,
    Reduce,
    Animate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedIndicatorMotion {
    Reduce,
    Animate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IndicatorMotionSource {
    SystemPreference,
    SessionOverride,
    SafeFallback,
    PlatformUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct IndicatorMotionStatus {
    pub requested: IndicatorMotionPolicy,
    pub resolved: ResolvedIndicatorMotion,
    pub motion_enabled: bool,
    pub source: IndicatorMotionSource,
}

impl IndicatorMotionStatus {
    #[must_use]
    pub const fn resolve(requested: IndicatorMotionPolicy, system_animations: bool) -> Self {
        match requested {
            IndicatorMotionPolicy::Auto => Self::from_enabled(
                requested,
                system_animations,
                IndicatorMotionSource::SystemPreference,
            ),
            IndicatorMotionPolicy::Reduce => {
                Self::from_enabled(requested, false, IndicatorMotionSource::SessionOverride)
            }
            IndicatorMotionPolicy::Animate => {
                Self::from_enabled(requested, true, IndicatorMotionSource::SessionOverride)
            }
        }
    }

    #[must_use]
    pub const fn resolve_from_system(
        requested: IndicatorMotionPolicy,
        system_animations: Option<bool>,
    ) -> Self {
        match requested {
            IndicatorMotionPolicy::Auto => match system_animations {
                Some(enabled) => Self::resolve(requested, enabled),
                None => Self::from_enabled(requested, false, IndicatorMotionSource::SafeFallback),
            },
            IndicatorMotionPolicy::Reduce => Self::resolve(requested, false),
            IndicatorMotionPolicy::Animate => Self::resolve(requested, true),
        }
    }

    #[must_use]
    pub const fn platform_unavailable(requested: IndicatorMotionPolicy) -> Self {
        Self::from_enabled(requested, false, IndicatorMotionSource::PlatformUnavailable)
    }

    const fn from_enabled(
        requested: IndicatorMotionPolicy,
        motion_enabled: bool,
        source: IndicatorMotionSource,
    ) -> Self {
        Self {
            requested,
            resolved: if motion_enabled {
                ResolvedIndicatorMotion::Animate
            } else {
                ResolvedIndicatorMotion::Reduce
            },
            motion_enabled,
            source,
        }
    }
}

#[must_use]
pub fn breathing_frame_alpha(elapsed: Duration) -> u8 {
    let phase = elapsed.as_secs_f64() / TARGET_FRAME_PULSE_PERIOD.as_secs_f64();
    let wave = (phase * std::f64::consts::TAU).cos().mul_add(0.5, 0.5);
    f64::from(TARGET_FRAME_ALPHA_MIN)
        .mul_add(1.0 - wave, f64::from(TARGET_FRAME_ALPHA_MAX) * wave)
        .round() as u8
}

#[cfg(windows)]
#[must_use]
pub(crate) fn indicator_frame_alpha(motion: IndicatorMotionStatus, elapsed: Duration) -> u8 {
    if motion.motion_enabled {
        breathing_frame_alpha(elapsed)
    } else {
        TARGET_FRAME_ALPHA_MAX
    }
}

#[must_use]
pub fn target_frame_band_alpha(alpha: u8, band: usize) -> u8 {
    let remaining = TARGET_FRAME_GRADIENT_STEPS
        .saturating_sub(band)
        .min(TARGET_FRAME_GRADIENT_STEPS);
    let divisor = TARGET_FRAME_GRADIENT_STEPS * TARGET_FRAME_GRADIENT_STEPS;
    (usize::from(alpha) * remaining * remaining / divisor) as u8
}

#[must_use]
pub fn target_frame_band_insets(thickness: i32, band: usize) -> Option<(i32, i32)> {
    if thickness <= 0 || band >= TARGET_FRAME_GRADIENT_STEPS {
        return None;
    }
    let steps = TARGET_FRAME_GRADIENT_STEPS as i32;
    let outer = thickness * band as i32 / steps;
    let inner = thickness * (band as i32 + 1) / steps;
    Some((outer, inner))
}

#[cfg(windows)]
pub(crate) fn visible_target_frame_band(thickness: i32, band: usize) -> Option<(i32, i32)> {
    target_frame_band_insets(thickness, band).filter(|(outer, inner)| outer < inner)
}

#[cfg(windows)]
#[must_use]
pub(crate) fn target_frame_has_visible_band(thickness: i32) -> bool {
    (0..TARGET_FRAME_GRADIENT_STEPS)
        .any(|band| visible_target_frame_band(thickness, band).is_some())
}

#[derive(Debug, Clone)]
pub struct BannerTarget {
    pub process_id: u32,
    pub window_handle: u64,
    pub agent_name: String,
    pub application_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BannerColor {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

pub const SHARED_CURSOR_ACCENT: BannerColor = color_from_token(theme_tokens::CURSOR_ACCENT);

const fn color_from_token((red, green, blue): (u8, u8, u8)) -> BannerColor {
    BannerColor { red, green, blue }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum BannerActivity {
    Connecting,
    #[default]
    Ready,
    Observing,
    PointerInput,
    KeyboardInput,
    Navigating,
    Waiting,
    Recording,
    Stopping,
    Operating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BannerBadge {
    Recording,
    LiveObservation,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct BannerIndicators {
    pub recording: bool,
    pub live_observation: bool,
}

impl BannerIndicators {
    #[must_use]
    pub const fn badges(self) -> [Option<BannerBadge>; 2] {
        [
            if self.recording {
                Some(BannerBadge::Recording)
            } else {
                None
            },
            if self.live_observation {
                Some(BannerBadge::LiveObservation)
            } else {
                None
            },
        ]
    }
}

impl BannerActivity {
    #[must_use]
    pub const fn presented_with(self, indicators: BannerIndicators) -> Self {
        if !matches!(self, Self::Ready) {
            return self;
        }
        if indicators.live_observation {
            Self::Observing
        } else if indicators.recording {
            Self::Recording
        } else {
            Self::Ready
        }
    }

    #[must_use]
    pub const fn color(self) -> BannerColor {
        match self {
            Self::Connecting | Self::Observing | Self::Navigating => {
                color_from_token(theme_tokens::STATUS_INFORMATION)
            }
            Self::Ready => color_from_token(theme_tokens::STATUS_READY),
            Self::PointerInput | Self::KeyboardInput | Self::Waiting | Self::Operating => {
                color_from_token(theme_tokens::STATUS_ACTION)
            }
            Self::Recording => color_from_token(theme_tokens::STATUS_RECORDING),
            Self::Stopping => color_from_token(theme_tokens::STATUS_STOPPING),
        }
    }

    #[must_use]
    pub(crate) const fn from_code(code: u8) -> Self {
        match code {
            0 => Self::Connecting,
            2 => Self::Observing,
            3 => Self::PointerInput,
            4 => Self::KeyboardInput,
            5 => Self::Navigating,
            6 => Self::Waiting,
            7 => Self::Recording,
            8 => Self::Stopping,
            9 => Self::Operating,
            _ => Self::Ready,
        }
    }

    #[must_use]
    pub(crate) fn localized_label(self, language_tag: &str) -> &'static str {
        let chinese = language_tag
            .split(['-', '_'])
            .next()
            .is_some_and(|language| language.eq_ignore_ascii_case("zh"));
        if chinese {
            match self {
                Self::Connecting => "正在连接…",
                Self::Ready => "已连接 · 等待操作",
                Self::Observing => "正在观察画面",
                Self::PointerInput => "正在使用鼠标",
                Self::KeyboardInput => "正在输入文本",
                Self::Navigating => "正在切换界面",
                Self::Waiting => "正在等待应用",
                Self::Recording => "正在录制",
                Self::Stopping => "正在停止…",
                Self::Operating => "正在操作",
            }
        } else {
            match self {
                Self::Connecting => "Connecting…",
                Self::Ready => "Connected · Ready",
                Self::Observing => "Observing screen",
                Self::PointerInput => "Using pointer",
                Self::KeyboardInput => "Entering text",
                Self::Navigating => "Navigating",
                Self::Waiting => "Waiting for application",
                Self::Recording => "Recording",
                Self::Stopping => "Stopping…",
                Self::Operating => "Operating",
            }
        }
    }
}

fn display_name(value: &str, fallback: &str) -> String {
    let value: String = value
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_DISPLAY_NAME_CHARS)
        .collect();
    if value.is_empty() {
        fallback.into()
    } else {
        value
    }
}

#[cfg(windows)]
#[allow(dead_code)]
fn system_language_tag() -> String {
    platform::system_language_tag()
}

#[cfg(not(windows))]
#[allow(dead_code)]
fn system_language_tag() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "en".into())
}

impl BannerTarget {
    fn validate(&self) -> Result<(), IndicatorError> {
        if self.process_id == 0 || self.window_handle == 0 {
            return Err(IndicatorError::InvalidTarget(
                "control banner requires an exact process and window".into(),
            ));
        }
        display_name(&self.agent_name, "Agent");
        display_name(&self.application_name, "application");
        Ok(())
    }

    fn identity(&self) -> String {
        format!(
            "DCC Buddy · {} · {}",
            display_name(&self.agent_name, "Agent"),
            display_name(&self.application_name, "application")
        )
    }

    #[cfg(windows)]
    fn caption(&self) -> String {
        format!(
            "Voxy · {}",
            display_name(&self.application_name, "application")
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BannerStatus {
    pub backend: &'static str,
    pub healthy: bool,
    pub running: bool,
    pub last_error: Option<String>,
    pub failure: Option<BannerFailure>,
    pub visible: bool,
    pub target_frame_visible: bool,
    pub interrupted: bool,
    pub stop_key: &'static str,
    pub label: String,
    pub activity: BannerActivity,
    pub activity_label: String,
    pub recording: bool,
    pub live_observation: bool,
    pub placement: &'static str,
    pub color: BannerColor,
    pub motion: IndicatorMotionStatus,
    #[serde(skip)]
    pub avatar: BannerAvatar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BannerFailureKind {
    TargetLost,
    Backend,
    Rendering,
}

impl BannerFailureKind {
    #[must_use]
    pub const fn is_session_fatal(self) -> bool {
        !matches!(self, Self::Rendering)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BannerFailure {
    pub kind: BannerFailureKind,
    pub message: String,
}

#[derive(Debug, Clone, Error)]
pub enum IndicatorError {
    #[error("invalid banner target: {0}")]
    InvalidTarget(String),
    #[error("control banner backend failed: {0}")]
    Backend(String),
    #[error("control banner capture exclusion blocked: {0}")]
    CaptureExclusion(String),
    #[error("control banner rendering degraded: {0}")]
    Rendering(String),
}

impl From<&IndicatorError> for BannerFailure {
    fn from(error: &IndicatorError) -> Self {
        Self {
            kind: match error {
                IndicatorError::InvalidTarget(_) => BannerFailureKind::TargetLost,
                IndicatorError::Backend(_) | IndicatorError::CaptureExclusion(_) => {
                    BannerFailureKind::Backend
                }
                IndicatorError::Rendering(_) => BannerFailureKind::Rendering,
            },
            message: error.to_string(),
        }
    }
}

pub struct ControlBanner {
    generation: u64,
    label: String,
    platform: platform::PlatformBanner,
}

const ACTIVITY_CODE_BITS: u32 = 8;
const ACTIVITY_CODE_MASK: u64 = (1 << ACTIVITY_CODE_BITS) - 1;

pub(crate) struct BannerActivitySignal {
    state: AtomicU64,
}

impl BannerActivitySignal {
    fn new(activity: BannerActivity) -> Self {
        Self {
            state: AtomicU64::new(u64::from(activity as u8)),
        }
    }

    fn load(&self) -> BannerActivity {
        BannerActivity::from_code((self.state.load(Ordering::Acquire) & ACTIVITY_CODE_MASK) as u8)
    }

    fn set(&self, activity: BannerActivity) -> u64 {
        let mut current = self.state.load(Ordering::Acquire);
        loop {
            let generation = (current >> ACTIVITY_CODE_BITS).wrapping_add(1);
            let next = (generation << ACTIVITY_CODE_BITS) | u64::from(activity as u8);
            match self.state.compare_exchange_weak(
                current,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return next,
                Err(observed) => current = observed,
            }
        }
    }

    fn clear_if_current(&self, token: u64) {
        let ready = (token & !ACTIVITY_CODE_MASK) | u64::from(BannerActivity::Ready as u8);
        let _ = self
            .state
            .compare_exchange(token, ready, Ordering::AcqRel, Ordering::Acquire);
    }
}

#[must_use = "keep the guard alive for the duration of the visible operation"]
pub struct BannerActivityGuard {
    activity: Arc<BannerActivitySignal>,
    token: u64,
}

impl BannerActivityGuard {
    fn begin(activity: Arc<BannerActivitySignal>, next: BannerActivity) -> Self {
        let token = activity.set(next);
        Self { activity, token }
    }
}

impl Drop for BannerActivityGuard {
    fn drop(&mut self) {
        self.activity.clear_if_current(self.token);
    }
}

#[must_use = "keep the guard alive until exact-window desktop capture is published"]
pub struct BannerCaptureExclusionGuard {
    _platform: platform::PlatformCaptureExclusionGuard,
}

#[cfg(windows)]
#[must_use = "hold until native input cleanup and postcheck finish"]
pub struct BannerInputCursorGuard {
    _platform: platform::PlatformInputCursorGuard,
}

#[cfg(windows)]
#[derive(Clone)]
pub struct BannerInputSuppressionSource {
    platform: platform::PlatformInputSuppressionSource,
}

#[cfg(windows)]
#[must_use = "the native worker must hold this until input cleanup and postcheck finish"]
pub struct BannerInputSuppressionGuard {
    _platform: platform::PlatformInputSuppressionGuard,
}

#[cfg(windows)]
#[must_use = "hold through native key release and final input postcheck"]
pub struct BannerInputCaptureGuard {
    _platform: platform::cooperative_capture::OwnedEpoch,
}

#[cfg(windows)]
impl BannerInputSuppressionSource {
    pub fn execution_frame_visible(&self) -> bool {
        self.platform.execution_frame_visible()
    }
    pub fn begin_with_capture(
        &self,
        process_id: u32,
        window_handle: u64,
    ) -> Result<BannerInputCaptureGuard, IndicatorError> {
        Ok(BannerInputCaptureGuard {
            _platform: self
                .platform
                .begin_with_capture(process_id, window_handle)?,
        })
    }
    pub fn validate_active(&self) -> Result<(), IndicatorError> {
        self.platform.validate_active()
    }

    pub fn begin(
        &self,
        process_id: u32,
        window_handle: u64,
    ) -> Result<BannerInputSuppressionGuard, IndicatorError> {
        Ok(BannerInputSuppressionGuard {
            _platform: self.platform.begin(process_id, window_handle)?,
        })
    }
}

#[derive(Clone)]
pub struct BannerCaptureExclusionSource {
    platform: platform::PlatformCaptureExclusionSource,
}

impl BannerCaptureExclusionSource {
    pub fn validate_active(&self) -> Result<(), IndicatorError> {
        self.platform.validate_active()
    }

    pub fn begin(&self) -> Result<BannerCaptureExclusionGuard, IndicatorError> {
        Ok(BannerCaptureExclusionGuard {
            _platform: self.platform.begin()?,
        })
    }

    #[cfg(windows)]
    pub fn begin_input_cursor(&self) -> Result<BannerInputCursorGuard, IndicatorError> {
        Ok(BannerInputCursorGuard {
            _platform: self.platform.begin_input_cursor()?,
        })
    }
}

impl ControlBanner {
    pub fn start(target: BannerTarget) -> Result<Self, IndicatorError> {
        Self::start_with_motion(target, IndicatorMotionPolicy::Auto)
    }

    pub fn start_with_motion(
        target: BannerTarget,
        motion: IndicatorMotionPolicy,
    ) -> Result<Self, IndicatorError> {
        target.validate()?;
        let generation = interrupt_generation();
        let label = target.identity();
        let platform = platform::PlatformBanner::start(target, motion, generation)?;
        Ok(Self {
            generation,
            label,
            platform,
        })
    }

    #[must_use]
    pub fn status(&self) -> BannerStatus {
        let mut status = self.platform.status();
        status.interrupted = self.interrupted();
        status.label = self.label.clone();
        status
    }

    #[must_use]
    pub fn interrupted(&self) -> bool {
        interrupt_generation_changed(self.generation, interrupt_generation())
            || self.platform.interrupted()
    }

    pub fn set_activity(&self, activity: BannerActivity) {
        self.platform.set_activity(activity);
    }

    pub fn begin_activity(&self, activity: BannerActivity) -> BannerActivityGuard {
        BannerActivityGuard::begin(self.platform.activity_handle(), activity)
    }

    #[must_use]
    pub fn capture_exclusion_source(&self) -> BannerCaptureExclusionSource {
        BannerCaptureExclusionSource {
            platform: self.platform.capture_exclusion_source(),
        }
    }

    #[cfg(windows)]
    #[must_use]
    pub fn input_suppression_source(&self) -> BannerInputSuppressionSource {
        BannerInputSuppressionSource {
            platform: self.platform.input_suppression_source(),
        }
    }

    pub fn begin_capture_exclusion(&self) -> Result<BannerCaptureExclusionGuard, IndicatorError> {
        Ok(BannerCaptureExclusionGuard {
            _platform: self.platform.begin_capture_exclusion()?,
        })
    }

    pub fn set_recording(&self, recording: bool) {
        self.platform.set_recording(recording);
    }

    pub fn set_live_observation(&self, live_observation: bool) {
        self.platform.set_live_observation(live_observation);
    }
}

#[allow(dead_code)]
#[cfg(windows)]
pub(crate) mod platform;

#[allow(dead_code)]
#[cfg(not(windows))]
pub(crate) mod platform {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{
        BannerActivity, BannerActivitySignal, BannerAvatar, BannerFailure, BannerFailureKind,
        BannerIndicators, BannerStatus, BannerTarget, IndicatorError, IndicatorMotionPolicy,
        IndicatorMotionStatus, system_language_tag,
    };

    pub(crate) fn set_active_frame_accent_rgb(_r: u8, _g: u8, _b: u8) {}

    #[derive(Clone)]
    pub(super) struct PlatformCaptureExclusionSource;

    impl PlatformCaptureExclusionSource {
        pub(super) fn validate_active(&self) -> Result<(), IndicatorError> {
            Ok(())
        }

        pub(super) fn begin(&self) -> Result<PlatformCaptureExclusionGuard, IndicatorError> {
            Ok(PlatformCaptureExclusionGuard)
        }
    }

    pub(super) struct PlatformBanner {
        activity: Arc<BannerActivitySignal>,
        recording: AtomicBool,
        live_observation: AtomicBool,
        motion: IndicatorMotionStatus,
    }

    pub(super) struct PlatformCaptureExclusionGuard;

    impl PlatformBanner {
        pub(super) fn start(
            _target: BannerTarget,
            motion: IndicatorMotionPolicy,
            _generation: u64,
        ) -> Result<Self, IndicatorError> {
            Ok(Self {
                activity: Arc::new(BannerActivitySignal::new(BannerActivity::Ready)),
                recording: AtomicBool::new(false),
                live_observation: AtomicBool::new(false),
                motion: IndicatorMotionStatus::platform_unavailable(motion),
            })
        }

        pub(super) fn status(&self) -> BannerStatus {
            let indicators = BannerIndicators {
                recording: self.recording.load(Ordering::Acquire),
                live_observation: self.live_observation.load(Ordering::Acquire),
            };
            let activity = self.activity.load().presented_with(indicators);
            BannerStatus {
                backend: "unavailable",
                healthy: false,
                running: false,
                last_error: Some("no native control-banner presenter is available".into()),
                failure: Some(BannerFailure {
                    kind: BannerFailureKind::Backend,
                    message: "no native control-banner presenter is available".into(),
                }),
                visible: false,
                target_frame_visible: false,
                interrupted: false,
                stop_key: "Escape",
                label: String::new(),
                activity,
                activity_label: activity.localized_label(&system_language_tag()).into(),
                recording: indicators.recording,
                live_observation: indicators.live_observation,
                placement: "unavailable",
                color: activity.color(),
                motion: self.motion,
                avatar: BannerAvatar::from_activity(activity, self.motion.motion_enabled),
            }
        }

        pub(super) fn interrupted(&self) -> bool {
            false
        }

        pub(super) fn set_activity(&self, activity: BannerActivity) {
            self.activity.set(activity);
        }

        pub(super) fn capture_exclusion_source(&self) -> PlatformCaptureExclusionSource {
            PlatformCaptureExclusionSource
        }

        pub(super) fn begin_capture_exclusion(
            &self,
        ) -> Result<PlatformCaptureExclusionGuard, IndicatorError> {
            Ok(PlatformCaptureExclusionGuard)
        }

        pub(super) fn activity_handle(&self) -> Arc<BannerActivitySignal> {
            Arc::clone(&self.activity)
        }

        pub(super) fn set_recording(&self, recording: bool) {
            self.recording.store(recording, Ordering::Release);
        }

        pub(super) fn set_live_observation(&self, live_observation: bool) {
            self.live_observation
                .store(live_observation, Ordering::Release);
        }
    }
}

#[cfg(target_os = "macos")]
pub mod macos_frame;

// ============================================================================
// OverlayRenderer Bridge (Reducer -> Native / Headless Overlay)
// ============================================================================

/// Abstracts overlay presentation so `dcc-buddy-daemon` runs identically in
/// `--headless` CI / Linux environments and on native desktop sessions.
pub trait OverlayRenderer: Send + Sync {
    fn is_headless(&self) -> bool;
    fn on_snapshot(&self, snapshot: &DaemonSnapshot);
    fn yield_overlay(&self, hwnd: Option<u64>, timeout: Duration) -> bool;
    fn restore_overlay(&self);
}

/// Zero-UI renderer used with `--headless` and deterministic unit tests.
#[derive(Debug, Default)]
pub struct HeadlessRenderer {
    yielded: AtomicBool,
    snapshot_updates: AtomicU64,
    last_yield_hwnd: Mutex<Option<u64>>,
}

impl HeadlessRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_yielded(&self) -> bool {
        self.yielded.load(Ordering::Acquire)
    }

    pub fn snapshot_updates(&self) -> u64 {
        self.snapshot_updates.load(Ordering::Acquire)
    }

    pub fn last_yield_hwnd(&self) -> Option<u64> {
        self.last_yield_hwnd.lock().ok().and_then(|g| *g)
    }
}

impl OverlayRenderer for HeadlessRenderer {
    fn is_headless(&self) -> bool {
        true
    }

    fn on_snapshot(&self, _snapshot: &DaemonSnapshot) {
        self.snapshot_updates.fetch_add(1, Ordering::Relaxed);
    }

    fn yield_overlay(&self, hwnd: Option<u64>, _timeout: Duration) -> bool {
        if let Ok(mut g) = self.last_yield_hwnd.lock() {
            *g = hwnd;
        }
        self.yielded.store(true, Ordering::Release);
        true
    }

    fn restore_overlay(&self) {
        self.yielded.store(false, Ordering::Release);
    }
}

/// Native OS overlay renderer backed by the migrated `swarm_cursors` engine.
///
/// Lazily attaches a [`SwarmOverlayHandle`] to target HWNDs discovered in
/// `DaemonSnapshot` and atomically clears/hides overlays on `YieldOverlay`.
pub struct NativeOverlayRenderer {
    skin: SwarmSkinSpec,
    yielded: AtomicBool,
    overlays: Mutex<HashMap<u64, SwarmOverlayHandle>>,
    last_snapshot: Mutex<Option<DaemonSnapshot>>,
}

impl NativeOverlayRenderer {
    pub fn new(skin_spec: Option<&str>) -> Self {
        let skin = swarm_cursors::resolve_skin_spec(skin_spec).unwrap_or_default();
        Self {
            skin,
            yielded: AtomicBool::new(false),
            overlays: Mutex::new(HashMap::new()),
            last_snapshot: Mutex::new(None),
        }
    }

    fn session_to_cursor_event(session: &SessionSnapshot) -> SwarmCursorEvent {
        let spec = session.role.spec();
        let (x, y) = session
            .active_interaction
            .as_ref()
            .and_then(|i| match &i.kind {
                InteractionKind::Drag { to, .. } => Some((to.x, to.y)),
                _ => i
                    .target
                    .rect
                    .map(|r| (r.x + r.width * 0.5, r.y + r.height * 0.5)),
            })
            .or_else(|| {
                session
                    .target
                    .as_ref()
                    .and_then(|t| t.rect)
                    .map(|r| (r.x + r.width * 0.5, r.y + r.height * 0.5))
            })
            .unwrap_or((0.5, 0.5));

        let space = if x > 1.0 || y > 1.0 {
            SwarmCursorSpace::ScreenPx
        } else {
            SwarmCursorSpace::WindowNormalized
        };

        let mood = match session.status {
            BuddyStatus::Idle => SwarmGoopMood::Idle,
            BuddyStatus::Capture | BuddyStatus::Search => SwarmGoopMood::Look,
            BuddyStatus::Busy => SwarmGoopMood::Work,
            BuddyStatus::Connecting => SwarmGoopMood::Shy,
            BuddyStatus::Done => SwarmGoopMood::Happy,
            BuddyStatus::Failed => SwarmGoopMood::Warn,
        };

        let (tool, effect) = match session.active_interaction.as_ref().map(|i| &i.kind) {
            Some(InteractionKind::Click { .. }) => {
                (SwarmCursorTool::Click, SwarmCursorEffect::Pulse)
            }
            Some(InteractionKind::Drag { .. }) => (SwarmCursorTool::Drag, SwarmCursorEffect::Trail),
            Some(InteractionKind::Type { .. }) => {
                (SwarmCursorTool::Type, SwarmCursorEffect::KeyCombo)
            }
            Some(InteractionKind::LongPress { .. }) => {
                (SwarmCursorTool::Brush, SwarmCursorEffect::Pulse)
            }
            Some(InteractionKind::Scrub { .. }) => {
                (SwarmCursorTool::RigAxis, SwarmCursorEffect::RubberBand)
            }
            None => match session.status {
                BuddyStatus::Capture | BuddyStatus::Search => {
                    (SwarmCursorTool::Inspect, SwarmCursorEffect::None)
                }
                _ => (SwarmCursorTool::Pointer, SwarmCursorEffect::None),
            },
        };

        SwarmCursorEvent {
            agent_id: session.session.clone(),
            name: Some(session.label.clone()),
            avatar: None,
            color: Some(spec.primary_hex.to_owned()),
            window_handle: session.target.as_ref().and_then(|t| t.hwnd),
            space,
            x,
            y,
            highlight_rect: session
                .target
                .as_ref()
                .and_then(|t| t.rect)
                .map(|r| [r.x, r.y, r.width, r.height]),
            zone_rect: None,
            rubber_band_from: None,
            handoff_from: None,
            role: Some(format!("{:?}", session.role).to_lowercase()),
            tool,
            verb: Some(session.status.as_str().to_owned()),
            detail: session.detail.clone(),
            progress: session.progress,
            progress_target: None,
            progress_duration_ms: None,
            path: Vec::new(),
            path_duration_ms: None,
            effect,
            mood: Some(mood),
            crown: None,
            latch_anchor: None,
            look_at: None,
            radius: Some(f32::from(spec.default_radius_pt)),
            parent_id: session.parent.clone(),
            signal: None,
            keys: Vec::new(),
            ttl_ms: None,
            remove: false,
        }
    }
}

impl OverlayRenderer for NativeOverlayRenderer {
    fn is_headless(&self) -> bool {
        false
    }

    fn on_snapshot(&self, snapshot: &DaemonSnapshot) {
        if let Ok(mut last) = self.last_snapshot.lock() {
            *last = Some(snapshot.clone());
        }
        if self.yielded.load(Ordering::Acquire) || snapshot.yielded {
            return;
        }
        let Ok(mut overlays) = self.overlays.lock() else {
            return;
        };
        for session in &snapshot.sessions {
            let Some(hwnd) = session
                .target
                .as_ref()
                .and_then(|t| t.hwnd)
                .filter(|&h| h != 0)
            else {
                continue;
            };
            let handle = match overlays.entry(hwnd) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let cfg = SwarmOverlayConfig {
                        target_window_handle: hwnd,
                        capture_visible: false,
                        export_frame_path: None,
                        initial_settings: SwarmOverlaySettings {
                            skin: Some(self.skin.clone()),
                            ..SwarmOverlaySettings::default()
                        },
                    };
                    let Ok(started) = SwarmOverlayHandle::start(cfg) else {
                        continue;
                    };
                    e.insert(started)
                }
            };
            let _ = handle.push_event(Self::session_to_cursor_event(session));
        }
    }

    fn yield_overlay(&self, hwnd: Option<u64>, timeout: Duration) -> bool {
        self.yielded.store(true, Ordering::Release);
        let deadline = Instant::now() + timeout;
        let mut all_acked = true;
        let mut receivers = Vec::new();
        if let Ok(overlays) = self.overlays.lock() {
            match hwnd {
                Some(target) => {
                    if let Some(handle) = overlays.get(&target) {
                        match handle.begin_yield() {
                            Some(rx) => receivers.push(rx),
                            None => all_acked = false,
                        }
                    }
                }
                None => {
                    receivers.reserve(overlays.len());
                    for handle in overlays.values() {
                        match handle.begin_yield() {
                            Some(rx) => receivers.push(rx),
                            None => all_acked = false,
                        }
                    }
                }
            }
        }
        let had_windows = !receivers.is_empty();
        for rx in receivers {
            let rem = deadline.saturating_duration_since(Instant::now());
            all_acked &= rx.recv_timeout(rem).unwrap_or(false);
        }
        // Perform at most ONE compositor flush across all hidden overlay HWNDs,
        // and only when the caller's remaining budget comfortably accommodates a
        // 60 Hz DWM vblank interval (~16.7 ms).
        #[cfg(windows)]
        if all_acked
            && had_windows
            && deadline.saturating_duration_since(Instant::now()) >= Duration::from_millis(20)
        {
            unsafe {
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
        }
        let _ = had_windows;
        all_acked
    }

    fn restore_overlay(&self) {
        self.yielded.store(false, Ordering::Release);
        if let Ok(overlays) = self.overlays.lock() {
            for handle in overlays.values() {
                handle.restore();
            }
        }
        let snap = self.last_snapshot.lock().ok().and_then(|g| g.clone());
        if let Some(mut s) = snap {
            s.yielded = false;
            self.on_snapshot(&s);
        }
    }
}

impl Drop for NativeOverlayRenderer {
    fn drop(&mut self) {
        if let Ok(mut overlays) = self.overlays.lock() {
            for (_, mut handle) in overlays.drain() {
                handle.stop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_buddy_protocol::{BuddyRole, TargetRef};

    #[test]
    fn banner_avatar_poses_and_reduced_motion_match_spec() {
        let connecting = BannerAvatar::from_activity(BannerActivity::Connecting, true);
        let observing = BannerAvatar::from_activity(BannerActivity::Observing, true);
        assert_eq!(
            connecting.expression,
            AvatarExpression::WaitingForApplication
        );
        assert_eq!(observing.expression, AvatarExpression::Observing);
        assert_eq!(connecting.pose(220), [1, -2]);
        assert_eq!(observing.pose(450), [-2, 0]);
        assert_eq!(observing.pose(1600), [2, 0]);
        assert_eq!(
            BannerAvatar::from_activity(BannerActivity::Observing, false).pose(u64::MAX),
            [0, 0]
        );
    }

    #[test]
    fn migrated_skins_all_parse_cleanly() {
        let skins_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("assets")
            .join("skins");
        if !skins_dir.exists() {
            // Standalone `.crate` tarball outside workspace checkout
            return;
        }
        let entries: Vec<_> = std::fs::read_dir(&skins_dir)
            .expect("read assets/skins")
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
            .collect();
        assert_eq!(entries.len(), 10, "expected 10 migrated skin packs");
        for entry in entries {
            let raw = std::fs::read_to_string(entry.path()).expect("read skin file");
            let spec = SwarmSkinSpec::from_json_str(&raw)
                .unwrap_or_else(|e| panic!("failed to parse {}: {e}", entry.path().display()));
            assert!(!spec.id.is_empty());
        }
    }

    #[test]
    fn overlay_window_title_is_rebranded_to_dcc_buddy() {
        assert_eq!(swarm_cursors::OVERLAY_WINDOW_TITLE, "DCC Buddy Overlay");
    }

    #[test]
    fn native_renderer_translates_session_to_cursor_event() {
        let session = SessionSnapshot {
            session: "rig-1".into(),
            role: BuddyRole::Rig,
            parent: Some("lead".into()),
            label: "Rig Helper".into(),
            dcc_type: Some("maya".into()),
            status: BuddyStatus::Busy,
            detail: Some("Skinning".into()),
            progress: Some(0.5),
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            target: Some(TargetRef {
                hwnd: Some(1234),
                app: Some("maya".into()),
                ..Default::default()
            }),
            spawned_at_ms: 100,
            updated_at_ms: 120,
        };
        let ev = NativeOverlayRenderer::session_to_cursor_event(&session);
        assert_eq!(ev.agent_id, "rig-1");
        assert_eq!(ev.role.as_deref(), Some("rig"));
        assert_eq!(ev.color.as_deref(), Some(BuddyRole::Rig.spec().primary_hex));
        assert_eq!(ev.mood, Some(SwarmGoopMood::Work));
    }

    #[test]
    fn native_renderer_yield_and_restore_sync_ack_semantics() {
        let renderer = NativeOverlayRenderer::new(None);
        let snap = DaemonSnapshot {
            protocol_version: 2,
            seq: 1,
            timestamp_ms: 100,
            yielded: false,
            aggregate_status: BuddyStatus::Idle,
            active_focus: None,
            sessions: vec![SessionSnapshot {
                session: "s1".into(),
                role: BuddyRole::Lead,
                parent: None,
                label: "Lead".into(),
                dcc_type: None,
                status: BuddyStatus::Idle,
                detail: None,
                progress: None,
                orav_phase: None,
                orav_ok: None,
                active_interaction: None,
                target: None,
                spawned_at_ms: 100,
                updated_at_ms: 100,
            }],
            recent_events: vec![],
        };
        renderer.on_snapshot(&snap);
        assert!(renderer.yield_overlay(None, Duration::from_millis(25)));
        assert!(renderer.yielded.load(Ordering::Acquire));
        renderer.restore_overlay();
        assert!(!renderer.yielded.load(Ordering::Acquire));
    }

    #[cfg(windows)]
    #[test]
    fn windows_overlay_yield_sync_hides_window_and_restore_recovers() {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, IsWindowVisible, RegisterClassW,
            SW_SHOWNOACTIVATE, ShowWindow, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
        };
        use windows::core::PCWSTR;

        unsafe extern "system" fn test_wnd_proc(
            hwnd: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
        ) -> LRESULT {
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }

        let class_name: Vec<u16> = OsStr::new("DCC.Buddy.YieldTestTarget")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let title: Vec<u16> = OsStr::new("Target")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(test_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }
        let target = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                40,
                40,
                320,
                240,
                None,
                None,
                Some(hinst.into()),
                None,
            )
        }
        .expect("create target test window");
        unsafe {
            let _ = ShowWindow(target, SW_SHOWNOACTIVATE);
        }

        let mut handle = SwarmOverlayHandle::start(SwarmOverlayConfig {
            target_window_handle: target.0 as usize as u64,
            capture_visible: false,
            export_frame_path: None,
            initial_settings: SwarmOverlaySettings::default(),
        })
        .expect("start overlay");

        let overlay_hwnd = HWND(handle.overlay_window_handle() as usize as *mut _);
        assert!(unsafe { IsWindowVisible(overlay_hwnd).as_bool() });

        let acked = handle.yield_sync(Duration::from_millis(250));
        assert!(acked, "yield_sync must hide overlay window and ACK");
        assert!(
            !unsafe { IsWindowVisible(overlay_hwnd).as_bool() },
            "overlay HWND must be hidden after yield_sync"
        );

        handle.restore();
        // Wait for the overlay thread wake/timer tick to re-show
        let restore_deadline = Instant::now() + Duration::from_millis(250);
        while !unsafe { IsWindowVisible(overlay_hwnd).as_bool() }
            && Instant::now() < restore_deadline
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            unsafe { IsWindowVisible(overlay_hwnd).as_bool() },
            "overlay HWND must become visible again after restore"
        );

        handle.stop();
        unsafe {
            let _ = DestroyWindow(target);
        }
    }
}
