//! Migrated Voxy / Swarm Cursors / OS overlay renderer and `OverlayRenderer` bridge.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_buddy_protocol::skin::{
    SwarmCursorEffect, SwarmCursorEvent, SwarmCursorSpace, SwarmCursorTool, SwarmGoopCrown,
    SwarmGoopMood, SwarmOverlaySettings, SwarmSkinSpec,
};
use agent_buddy_protocol::{
    BuddyRole, BuddyStatus, CoordSpace, DaemonSnapshot, GizmoMode, InteractionKind,
    InteractionPhase, MarqueeShape, ScreenPoint, ScreenRect, SessionSnapshot, TargetRef,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub(crate) mod avatar;
mod host_gesture;
#[cfg(windows)]
pub(crate) mod input_capture;
pub(crate) mod interrupt;
pub mod swarm_cursors;

use crate::reducer::{PresentationContext, is_scripted_demo};
pub use avatar::{AvatarExpression, BannerAvatar};
use interrupt::{interrupt_generation, interrupt_generation_changed};
use swarm_cursors::{BodyForm, SwarmOverlayConfig, SwarmOverlayHandle};

#[allow(dead_code)]
pub(crate) mod theme_tokens {
    include!(concat!(env!("OUT_DIR"), "/theme_tokens.rs"));
}

const MAX_DISPLAY_NAME_CHARS: usize = 80;
/// How long a session-start arrival notice is shown before falling back to the
/// quiet companion. Shared with the reducer so it can schedule a replan at the
/// deadline even when session state is otherwise idle.
pub(crate) const SESSION_ARRIVAL_NOTICE_MS: u64 = 3_500;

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

/// Artwork semantic colors used by the target frame. The frame follows the
/// current scenario, while the companion body keeps its role palette.
pub const FRAME_SIGNAL_RGB: (u8, u8, u8) = (0x16, 0xB9, 0xE6);
pub const FRAME_SUCCESS_RGB: (u8, u8, u8) = (0x04, 0x72, 0x5B);
pub const FRAME_WARNING_RGB: (u8, u8, u8) = (0xE9, 0xAD, 0x55);
pub const FRAME_DANGER_RGB: (u8, u8, u8) = (0xE5, 0x65, 0x50);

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
    platform::system_language_tag().to_owned()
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

/// Abstracts overlay presentation so `agent-buddy-daemon` runs identically in
/// `--headless` CI / Linux environments and on native desktop sessions.
pub trait OverlayRenderer: Send + Sync {
    fn is_headless(&self) -> bool;
    fn on_snapshot(&self, snapshot: &DaemonSnapshot);
    fn on_owned_snapshot(&self, snapshot: &DaemonSnapshot, _owners: &HashSet<String>) {
        self.on_snapshot(snapshot);
    }
    fn on_presentation(&self, snapshot: &DaemonSnapshot, context: &PresentationContext) {
        self.on_owned_snapshot(snapshot, &context.owners);
    }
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

pub const PRIMARY_COMPANION_AGENT_ID: &str = "voxy-primary";
pub const DESKTOP_STAGE_HWND: u64 = 0;
const RESTING_PERCH_X: f64 = 0.93;
const RESTING_PERCH_Y: f64 = 0.075;
const RESTING_LATCH_ANCHOR: [f32; 2] = [0.93, 0.035];
const DESKTOP_CENTER_STAGE_X: f64 = 0.50;
const DESKTOP_CENTER_STAGE_Y: f64 = 0.42;
const DESKTOP_CONDUCTOR_PERCH_Y: f64 = 0.048;
const DISPATCH_TRAVEL_WINDOW_MS: u64 = 700;
pub(crate) const CHILD_REVEAL_DELAY_MS: u64 = 560;
const ARRIVAL_HANDOFF_WINDOW_MS: u64 = 1_500;
/// Window-normalized landing point where a dispatched child agent enters its target window.
const ARRIVAL_POINT: [f64; 2] = [0.50, 0.22];

#[cfg(windows)]
fn is_valid_target_window(hwnd: u64) -> bool {
    if hwnd == 0 {
        return false;
    }
    let raw = windows::Win32::Foundation::HWND(hwnd as usize as *mut _);
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(raw)).as_bool() }
}

/// Resolve the primary visible top-level window for a bound process ID.
///
/// When a producer (such as a DCC adapter or CLI) reports `target.pid` without
/// an explicit `target.hwnd` — or when a previously reported `hwnd` was
/// recreated — this anchors the companion directly to the process's main
/// window instead of letting it fall back to the desktop stage.
#[cfg(windows)]
pub(crate) fn query_main_window_for_pid(pid: u32) -> Option<u64> {
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetWindow,
        GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX,
    };
    use windows::core::BOOL;

    if pid == 0 {
        return None;
    }

    struct SearchState {
        target_pid: u32,
        // (has_maximize_box, not_iconic, area, hwnd)
        best: Option<(bool, bool, i64, u64)>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lparam.0 as *mut SearchState) };
        let mut owner_pid = 0u32;
        let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner_pid)) };
        if owner_pid != state.target_pid {
            return BOOL(1);
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
            return BOOL(1);
        }
        if unsafe { GetWindow(hwnd, GW_OWNER) }
            .ok()
            .is_some_and(|owner| !owner.0.is_null())
        {
            return BOOL(1);
        }
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if (style & WS_CHILD.0) != 0 || (ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)) != 0
        {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
            return BOOL(1);
        }
        let w = i64::from(rect.right - rect.left);
        let h = i64::from(rect.bottom - rect.top);
        if w <= 0 || h <= 0 {
            return BOOL(1);
        }
        let key = (
            (style & WS_MAXIMIZEBOX.0) != 0,
            !unsafe { IsIconic(hwnd) }.as_bool(),
            w.saturating_mul(h),
            hwnd.0 as usize as u64,
        );
        if state.best.is_none_or(|cur| key > cur) {
            state.best = Some(key);
        }
        BOOL(1)
    }

    let mut state = SearchState {
        target_pid: pid,
        best: None,
    };
    let _ = unsafe {
        EnumWindows(
            Some(enum_cb),
            LPARAM((&mut state as *mut SearchState) as isize),
        )
    };
    state.best.map(|(_, _, _, hwnd)| hwnd)
}

#[cfg(not(windows))]
pub(crate) fn query_main_window_for_pid(_pid: u32) -> Option<u64> {
    None
}

#[cfg(windows)]
pub(crate) fn query_window_rect_screen_px(hwnd: u64) -> Option<ScreenRect> {
    if hwnd == 0 {
        return None;
    }
    let raw = windows::Win32::Foundation::HWND(hwnd as usize as *mut _);
    let mut rect = windows::Win32::Foundation::RECT::default();
    let got_dwm = unsafe {
        windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
            raw,
            windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rect as *mut windows::Win32::Foundation::RECT).cast(),
            std::mem::size_of::<windows::Win32::Foundation::RECT>() as u32,
        )
    }
    .is_ok();
    if !got_dwm {
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(raw, &mut rect) }.ok()?;
    }
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some(ScreenRect {
        x: f64::from(rect.left),
        y: f64::from(rect.top),
        width: f64::from(w),
        height: f64::from(h),
    })
}

#[cfg(windows)]
fn query_window_dpi_scale(hwnd: u64) -> f64 {
    if hwnd == 0 {
        return 1.0;
    }
    let raw = windows::Win32::Foundation::HWND(hwnd as usize as *mut _);
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(raw) };
    if dpi == 0 {
        1.0
    } else {
        (f64::from(dpi) / 96.0).clamp(1.0, 4.0)
    }
}

#[cfg(not(windows))]
fn is_valid_target_window(hwnd: u64) -> bool {
    hwnd != 0
}

#[cfg(not(windows))]
pub(crate) fn query_window_rect_screen_px(_hwnd: u64) -> Option<ScreenRect> {
    None
}

#[cfg(not(windows))]
fn query_window_dpi_scale(_hwnd: u64) -> f64 {
    1.0
}

/// Resolve a `TargetRef::rect` into `(ScreenRect, SwarmCursorSpace)` honoring
/// `CoordSpace::WindowNormalized` against the target window's live OS bounds (`window_rect`)
/// so callers never need to compute DPI/Win32 pixels manually.
pub(crate) fn resolve_target_rect(
    target: &TargetRef,
    window_rect: Option<ScreenRect>,
    dpi_scale: f64,
) -> Option<(ScreenRect, SwarmCursorSpace)> {
    let r = target.rect?;
    if !r.x.is_finite()
        || !r.y.is_finite()
        || !r.width.is_finite()
        || !r.height.is_finite()
        || r.width <= 0.0
        || r.height <= 0.0
    {
        return None;
    }
    match target.coord_space {
        Some(CoordSpace::WindowNormalized) => {
            if let Some(wr) = window_rect
                && wr.width > 0.0
                && wr.height > 0.0
            {
                Some((
                    ScreenRect {
                        x: wr.x + r.x * wr.width,
                        y: wr.y + r.y * wr.height,
                        width: r.width * wr.width,
                        height: r.height * wr.height,
                    },
                    SwarmCursorSpace::ScreenPx,
                ))
            } else {
                Some((r, SwarmCursorSpace::WindowNormalized))
            }
        }
        Some(CoordSpace::ScreenLogical) => {
            let s = dpi_scale.clamp(0.5, 4.0);
            Some((
                ScreenRect {
                    x: r.x * s,
                    y: r.y * s,
                    width: r.width * s,
                    height: r.height * s,
                },
                SwarmCursorSpace::ScreenPx,
            ))
        }
        Some(CoordSpace::ScreenPhysical) => Some((r, SwarmCursorSpace::ScreenPx)),
        None => {
            let is_screen_px = r.x > 1.0 || r.y > 1.0 || r.width > 1.0 || r.height > 1.0;
            let sp = if is_screen_px {
                SwarmCursorSpace::ScreenPx
            } else {
                SwarmCursorSpace::WindowNormalized
            };
            Some((r, sp))
        }
    }
}

/// Resolve an interaction [`ScreenPoint`] honoring `coord_space` against `window_rect`.
pub(crate) fn resolve_target_point(
    pt: ScreenPoint,
    coord_space: Option<CoordSpace>,
    window_rect: Option<ScreenRect>,
    dpi_scale: f64,
) -> (f64, f64, SwarmCursorSpace) {
    match coord_space {
        Some(CoordSpace::WindowNormalized) => {
            if let Some(wr) = window_rect
                && wr.width > 0.0
                && wr.height > 0.0
            {
                (
                    wr.x + pt.x * wr.width,
                    wr.y + pt.y * wr.height,
                    SwarmCursorSpace::ScreenPx,
                )
            } else {
                (pt.x, pt.y, SwarmCursorSpace::WindowNormalized)
            }
        }
        Some(CoordSpace::ScreenLogical) => {
            let s = dpi_scale.clamp(0.5, 4.0);
            (pt.x * s, pt.y * s, SwarmCursorSpace::ScreenPx)
        }
        Some(CoordSpace::ScreenPhysical) => (pt.x, pt.y, SwarmCursorSpace::ScreenPx),
        None => {
            let sp = if pt.x > 1.0 || pt.y > 1.0 {
                SwarmCursorSpace::ScreenPx
            } else {
                SwarmCursorSpace::WindowNormalized
            };
            (pt.x, pt.y, sp)
        }
    }
}

/// Native OS overlay renderer backed by the migrated `swarm_cursors` engine.
///
/// Consolidates multiple concurrent Lead sessions into a single primary companion
/// (`PRIMARY_COMPANION_AGENT_ID`) per target window, supports a Desktop Stage
/// Master Leader (`DESKTOP_STAGE_HWND = 0`) that appears in screen center to plan
/// and split-dispatch per-app agents (e.g. OBS / Blender / Maya stationed standby),
/// and yields per-HWND without clearing spring state or blinking sibling windows.
pub struct NativeOverlayRenderer {
    settings: SwarmOverlaySettings,
    portrait: bool,
    capture_visible: bool,
    review: Option<swarm_cursors::WindowReview>,
    yielded_all: AtomicBool,
    yielded_hwnds: Mutex<HashSet<u64>>,
    overlays: Mutex<HashMap<u64, SwarmOverlayHandle>>,
    active_agents_by_hwnd: Mutex<HashMap<u64, HashSet<String>>>,
    last_snapshot: Mutex<Option<(DaemonSnapshot, PresentationContext)>>,
}

struct PlannedBody {
    event: SwarmCursorEvent,
    form: BodyForm,
}

impl NativeOverlayRenderer {
    pub fn new(skin_spec: Option<&str>) -> Self {
        Self::with_options(skin_spec, false)
    }

    pub fn with_options(skin_spec: Option<&str>, capture_visible: bool) -> Self {
        let overrides = swarm_cursors::CliConfigOverrides {
            skin: skin_spec.map(str::to_owned),
            ..Default::default()
        };
        let (settings, appearance) = swarm_cursors::resolve_cua_config(&overrides)
            .and_then(|resolved| {
                let (skin, _, explicit) = swarm_cursors::resolve_skin_from_config(&resolved)?;
                Ok(resolved.native_settings(
                    skin,
                    explicit,
                    swarm_cursors::config::PortraitPreference::read(),
                ))
            })
            .unwrap_or_else(|_| {
                (
                    SwarmOverlaySettings {
                        skin: Some(SwarmSkinSpec::default()),
                        ..Default::default()
                    },
                    swarm_cursors::config::Appearance::NoPortrait,
                )
            });
        Self {
            settings,
            portrait: appearance.portrait(),
            capture_visible,
            review: None,
            yielded_all: AtomicBool::new(false),
            yielded_hwnds: Mutex::new(HashSet::new()),
            overlays: Mutex::new(HashMap::new()),
            active_agents_by_hwnd: Mutex::new(HashMap::new()),
            last_snapshot: Mutex::new(None),
        }
    }

    /// Only the scoped window-review fixture opts in. Ordinary daemon instances
    /// never consult review environment variables, even in diagnostic builds.
    #[cfg(all(windows, feature = "window-review"))]
    pub fn with_window_review(mut self, scan: bool) -> Self {
        self.review = Some(swarm_cursors::WindowReview { scan });
        self
    }

    /// Pure planner converting a [`DaemonSnapshot`] into per-HWND cursor events.
    ///
    /// Guarantees:
    /// 1. **Desktop Master Leader (`hwnd = 0`)**: Root `Lead` sessions without a window
    ///    `hwnd` appear in screen center `(0.50, 0.42)` while analyzing/planning a task,
    ///    physically split out child agents toward target windows, and glide up to the
    ///    top-center conductor perch `(0.50, 0.048)` once per-window agents are stationed.
    /// 2. **Per-window stationed agents + Lead coalescing**: Each target window `hwnd`
    ///    elects one primary stationed companion (`voxy-primary-{hwnd:x}`), coalescing
    ///    duplicate emitters on the same window while allowing stationed standby ("待命")
    ///    across multiple apps (e.g. OBS + Blender + Maya) while their parent coordinator
    ///    is active.
    /// 3. **Single resting Idle companion**: Once all sessions return to `Idle`, only the
    ///    single focused / most recently updated window retains a quiet resting companion
    ///    at the top-right perch ("原始状态").
    #[cfg(test)]
    pub(crate) fn plan_overlay_events_with_filter<F>(
        snapshot: &DaemonSnapshot,
        hwnd_valid: F,
    ) -> BTreeMap<u64, Vec<SwarmCursorEvent>>
    where
        F: FnMut(u64) -> bool,
    {
        Self::plan_overlay_events_with_resolver(snapshot, hwnd_valid, |_| None)
    }

    #[cfg(test)]
    pub(crate) fn plan_overlay_events_with_resolver<F, R>(
        snapshot: &DaemonSnapshot,
        hwnd_valid: F,
        resolve_window_rect: R,
    ) -> BTreeMap<u64, Vec<SwarmCursorEvent>>
    where
        F: FnMut(u64) -> bool,
        R: FnMut(u64) -> Option<ScreenRect>,
    {
        Self::plan_owned_overlay_with_pid_resolver(
            snapshot,
            &HashSet::new(),
            hwnd_valid,
            resolve_window_rect,
            |_| None,
        )
    }

    #[cfg(test)]
    pub(crate) fn plan_owned_overlay<F, R>(
        snapshot: &DaemonSnapshot,
        owners: &HashSet<String>,
        hwnd_valid: F,
        resolve_window_rect: R,
    ) -> BTreeMap<u64, Vec<SwarmCursorEvent>>
    where
        F: FnMut(u64) -> bool,
        R: FnMut(u64) -> Option<ScreenRect>,
    {
        Self::plan_owned_overlay_with_pid_resolver(
            snapshot,
            owners,
            hwnd_valid,
            resolve_window_rect,
            |_| None,
        )
    }

    #[cfg(test)]
    pub(crate) fn plan_owned_overlay_with_pid_resolver<F, R, P>(
        snapshot: &DaemonSnapshot,
        owners: &HashSet<String>,
        hwnd_valid: F,
        resolve_window_rect: R,
        resolve_pid_hwnd: P,
    ) -> BTreeMap<u64, Vec<SwarmCursorEvent>>
    where
        F: FnMut(u64) -> bool,
        R: FnMut(u64) -> Option<ScreenRect>,
        P: FnMut(u32) -> Option<u64>,
    {
        Self::plan_bodies(
            snapshot,
            owners,
            None,
            hwnd_valid,
            resolve_window_rect,
            resolve_pid_hwnd,
            |_| 1.0,
        )
        .into_iter()
        .map(|(hwnd, bodies)| (hwnd, bodies.into_iter().map(|b| b.event).collect()))
        .collect()
    }

    fn plan_bodies<F, R, P>(
        snapshot: &DaemonSnapshot,
        owners: &HashSet<String>,
        personal_tools: Option<&HashMap<String, agent_buddy_protocol::ToolKind>>,
        mut hwnd_valid: F,
        mut resolve_window_rect: R,
        mut resolve_pid_hwnd: P,
        mut resolve_dpi: impl FnMut(u64) -> f64,
    ) -> BTreeMap<u64, Vec<PlannedBody>>
    where
        F: FnMut(u64) -> bool,
        R: FnMut(u64) -> Option<ScreenRect>,
        P: FnMut(u32) -> Option<u64>,
    {
        let mut pid_hwnd_cache: HashMap<u32, Option<u64>> = HashMap::new();
        let mut resolve_target_hwnd = |target: &TargetRef| -> Option<u64> {
            if let Some(hwnd) = target.hwnd.filter(|&h| h != 0)
                && hwnd_valid(hwnd)
            {
                return Some(hwnd);
            }
            let pid = target.pid.filter(|&p| p != 0)?;
            let cached = *pid_hwnd_cache
                .entry(pid)
                .or_insert_with(|| resolve_pid_hwnd(pid).filter(|&h| h != 0));
            cached.filter(|&h| hwnd_valid(h))
        };
        let attached = |s: &SessionSnapshot| {
            owners.contains(&s.session) && (s.parent.is_some() || s.role != BuddyRole::Lead)
        };
        // Choose before replacing session ids with stable per-window ids. A cue
        // borrowed by the elected lead must never lend it another claim's pet.
        let body = |session: &SessionSnapshot, mut event: SwarmCursorEvent| {
            let form = personal_tools.map_or(BodyForm::Skin, |tools| {
                BodyForm::personal(session, &event, tools.get(&session.session).copied())
            });
            if matches!(form, BodyForm::Partner(_)) {
                // Only typed activity chooses work art. The overlay's existing
                // quiet-label rules may still suppress a noisy RPC caption.
                event.mood = Some(if session.status == BuddyStatus::Search {
                    SwarmGoopMood::Look
                } else {
                    SwarmGoopMood::Work
                });
            }
            PlannedBody { event, form }
        };
        let mut by_hwnd: BTreeMap<u64, Vec<PlannedBody>> = BTreeMap::new();
        let recent_arrivals: HashSet<&str> =
            snapshot
                .recent_events
                .iter()
                .filter_map(|entry| {
                    if snapshot.timestamp_ms.saturating_sub(entry.timestamp_ms)
                        >= SESSION_ARRIVAL_NOTICE_MS
                    {
                        return None;
                    }
                    match &entry.event {
                        agent_buddy_protocol::BuddyEvent::SessionStart {
                            session, label, ..
                        } if !is_scripted_demo(session, label) => Some(session.as_str()),
                        _ => None,
                    }
                })
                .collect();
        let focus_hwnd = snapshot
            .active_focus
            .as_ref()
            .and_then(&mut resolve_target_hwnd);

        let active_session_ids: HashSet<&str> = snapshot
            .sessions
            .iter()
            .filter(|s| Self::display_status(s) != BuddyStatus::Idle)
            .map(|s| s.session.as_str())
            .collect();

        let mut desktop_leads: Vec<&SessionSnapshot> = Vec::new();
        let mut desktop_specialists = Vec::new();
        let mut sessions_by_hwnd: BTreeMap<u64, Vec<&SessionSnapshot>> = BTreeMap::new();
        for session in &snapshot.sessions {
            let resolved_hwnd = session
                .target
                .as_ref()
                .and_then(&mut resolve_target_hwnd)
                .unwrap_or(0);
            if resolved_hwnd == 0 {
                let lost_binding = session.target.as_ref().is_some_and(|t| {
                    t.hwnd.unwrap_or_default() != 0 || t.pid.unwrap_or_default() != 0
                });
                if session.parent.is_none()
                    && session.role == BuddyRole::Lead
                    && !(personal_tools.is_some() && lost_binding)
                {
                    desktop_leads.push(session);
                } else if session.role != BuddyRole::Lead
                    && !lost_binding
                    && (Self::display_status(session) != BuddyStatus::Idle
                        || Self::presentation_signal(session))
                {
                    // A CLI specialist can work without an application window. Never
                    // relocate a lost host binding onto an unrelated desktop.
                    desktop_specialists.push(session);
                }
                continue;
            }
            sessions_by_hwnd
                .entry(resolved_hwnd)
                .or_default()
                .push(session);
        }

        // Elect one primary stationed representative per HWND, and place any extra active
        // concurrent sessions on the same HWND as sub-agents budding from that primary.
        // Crucially, a session whose parent is ALSO a candidate on this same HWND is a
        // local child (e.g. LookDev under Blender Agent, Animator under Maya Agent) and
        // must NEVER steal the primary slot from its parent, otherwise the primary body
        // flips identity and duplicates the parent's pill during the split transition.
        let mut primary_per_hwnd: BTreeMap<u64, &SessionSnapshot> = BTreeMap::new();
        let mut window_rects: HashMap<u64, Option<ScreenRect>> = HashMap::new();
        let mut any_active_window = false;
        for (&hwnd, candidates) in &sessions_by_hwnd {
            let win_rect = *window_rects
                .entry(hwnd)
                .or_insert_with(|| resolve_window_rect(hwnd));
            let dpi_scale = resolve_dpi(hwnd);
            let candidate_ids: HashSet<&str> =
                candidates.iter().map(|s| s.session.as_str()).collect();
            let parents: HashSet<&str> = candidates
                .iter()
                .filter_map(|s| s.parent.as_deref())
                .collect();
            let primary = candidates.iter().copied().max_by_key(|s| {
                let is_local_child = s
                    .parent
                    .as_deref()
                    .is_some_and(|p| candidate_ids.contains(p));
                let under_active_parent = !is_local_child
                    && s.parent
                        .as_deref()
                        .is_some_and(|p| active_session_ids.contains(p));
                (
                    u8::from(parents.contains(s.session.as_str())),
                    u8::from(attached(s) || Self::display_status(s) != BuddyStatus::Idle),
                    u8::from(!is_local_child),
                    u8::from(under_active_parent),
                    // Dispatched persona agents (with an external parent) own the window's body
                    // over generic unparented tool sessions such as `dcc-cua` host sessions.
                    u8::from(s.parent.is_some()),
                    u8::from(s.role == BuddyRole::Lead),
                    if attached(s) {
                        0
                    } else {
                        Self::display_status(s).priority()
                    },
                    std::cmp::Reverse(s.spawned_at_ms),
                    s.updated_at_ms,
                )
            });
            let Some(primary_session) = primary else {
                continue;
            };

            let mut slot_counter: u8 = 0;
            for &other in candidates {
                if other.session == primary_session.session {
                    continue;
                }
                let is_sub = other.role != BuddyRole::Lead || other.parent.is_some();
                let active = Self::display_status(other) != BuddyStatus::Idle;
                let independent_work =
                    !is_sub && active && parents.contains(primary_session.session.as_str());
                // An idle sub-agent that is currently performing an `Express` gesture or
                // showing a speech bubble must still get a body, otherwise `wave` / `say`
                // on a resting specialist silently disappears.
                let presenting = Self::presentation_signal(other);
                if independent_work || (is_sub && (attached(other) || active || presenting)) {
                    slot_counter = slot_counter.saturating_add(1).min(10);
                    let mut ev = Self::session_to_cursor_event_with_slot_and_bounds(
                        other,
                        slot_counter,
                        win_rect,
                        dpi_scale,
                        snapshot.timestamp_ms,
                    );
                    if (attached(other) || independent_work)
                        && (ev.x.is_nan()
                            || Self::display_status(other) == BuddyStatus::Idle
                            || (independent_work && other.active_interaction.is_none()))
                        && ev.highlight_rect.is_none()
                    {
                        // A role station is presentation geometry, never a fabricated tool target.
                        // The same sentinel survives normalized/local/screen projection.
                        Self::station_role(&mut ev, other.role);
                        ev.name = Some(Self::humanize_session_label(other));
                        ev.verb = None;
                        ev.detail = None;
                        if let Some(signal) = ev.signal.as_mut() {
                            signal.badge = None;
                        }
                    }
                    ev.parent_id = Some(Self::lead_agent_id_for_hwnd(hwnd));
                    by_hwnd.entry(hwnd).or_default().push(body(other, ev));
                }
            }

            any_active_window |= candidates
                .iter()
                .any(|s| Self::display_status(s) != BuddyStatus::Idle);
            primary_per_hwnd.insert(hwnd, primary_session);
        }

        // Desktop Stage Master Leader (`hwnd = 0`) + visible split-out dispatch travelers!
        // A live cue is presentation evidence too: an older lead asked to `Wave` must not
        // lose the single desktop body to a newer idle lead that merely arrived later.
        let chosen_desktop_lead = desktop_leads.iter().copied().max_by_key(|s| {
            (
                u8::from(Self::display_status(s) != BuddyStatus::Idle),
                Self::display_status(s).priority(),
                (s.expression.as_ref().map(|expr| expr.started_at_ms)).unwrap_or(0),
                s.updated_at_ms,
                s.spawned_at_ms,
            )
        });
        // Select a live cue independently of the work-status election: an older lead asked to
        // `Wave` must not lose its cue just because a newer idle lead won the body election.
        // The single desktop body still comes from `chosen_desktop_lead`; the cue is grafted
        // onto it below so exactly one body carries the expression.
        let cue_desktop_lead = desktop_leads
            .iter()
            .copied()
            .filter(|s| s.expression.is_some())
            .max_by_key(|s| {
                (
                    s.expression
                        .as_ref()
                        .map(|expr| expr.started_at_ms)
                        .unwrap_or(0),
                    s.updated_at_ms,
                )
            });
        // The generic desktop transport and an attached window can report the same work.
        // Draw a second conductor only for an explicitly dispatched group of window agents.
        let desktop_lead_presenting = chosen_desktop_lead.is_some_and(Self::presentation_signal)
            || cue_desktop_lead.is_some();
        let desktop_lead_active = chosen_desktop_lead.is_some_and(|lead| {
            (Self::display_status(lead) != BuddyStatus::Idle || desktop_lead_presenting)
                && (!any_active_window
                    || sessions_by_hwnd
                        .values()
                        .flatten()
                        .any(|session| session.parent.as_deref() == Some(lead.session.as_str())))
        });
        let any_active_anywhere = any_active_window || !desktop_specialists.is_empty()
            || desktop_lead_active
            // A resting session that was asked to gesture / speak still needs its body.
            || desktop_lead_presenting;

        let personal_perch = personal_tools.is_some() && primary_per_hwnd.is_empty();
        if let Some(d_lead) = chosen_desktop_lead
            && (desktop_lead_active || desktop_lead_presenting || personal_perch)
        {
            let mut ev = Self::session_to_cursor_event(d_lead, snapshot.timestamp_ms);
            ev.agent_id = Self::lead_agent_id_for_hwnd(DESKTOP_STAGE_HWND);
            ev.window_handle = Some(DESKTOP_STAGE_HWND);
            ev.parent_id = None;
            ev.crown = Some(SwarmGoopCrown::Spark);
            ev.latch_anchor = None;

            let explicit_rect = d_lead
                .target
                .as_ref()
                .and_then(|t| t.rect)
                .filter(|r| r.width >= 0.0 && r.height >= 0.0 && (r.x != 0.0 || r.y != 0.0));
            if personal_tools.is_some_and(|tools| !tools.contains_key(&d_lead.session)) {
                // A normal or thinking assistant sits quietly off the work surface.
                // No synthetic window binding or permanent body after SessionEnd.
                ev.space = SwarmCursorSpace::WindowNormalized;
                ev.x = RESTING_PERCH_X;
                ev.y = RESTING_PERCH_Y;
            } else if let Some(r) = explicit_rect {
                let cx = r.x + r.width * 0.5;
                let cy = r.y + r.height * 0.5;
                ev.space = if cx > 1.0 || cy > 1.0 {
                    SwarmCursorSpace::ScreenPx
                } else {
                    SwarmCursorSpace::WindowNormalized
                };
                ev.x = cx;
                ev.y = cy;
            } else if Self::display_status(d_lead) == BuddyStatus::Idle {
                ev.space = SwarmCursorSpace::WindowNormalized;
                ev.x = RESTING_PERCH_X;
                ev.y = RESTING_PERCH_Y;
                ev.name = Some("Voxy".to_owned());
            } else if primary_per_hwnd.is_empty() {
                // Newly received task before window agents are stationed -> center stage!
                ev.space = SwarmCursorSpace::WindowNormalized;
                ev.x = DESKTOP_CENTER_STAGE_X;
                ev.y = DESKTOP_CENTER_STAGE_Y;
            } else {
                // Window agents stationed -> glide up to top-center conductor bridge!
                ev.space = SwarmCursorSpace::WindowNormalized;
                ev.x = DESKTOP_CENTER_STAGE_X;
                ev.y = DESKTOP_CONDUCTOR_PERCH_Y;
            }
            // Graft the independently elected live cue onto the one desktop body. When the
            // cue's lead differs from the work-elected body lead, carry the cue's gesture,
            // speech and aim so an older lead's `Wave` is not discarded by the election.
            let cue_source = cue_desktop_lead.unwrap_or(d_lead);
            if cue_source.session != d_lead.session {
                let (gesture, gesture_age_secs, bubble, bubble_age_secs) =
                    Self::expression_fields(cue_source, snapshot.timestamp_ms);
                ev.gesture = gesture;
                ev.gesture_age_secs = gesture_age_secs;
                ev.bubble = bubble;
                ev.bubble_age_secs = bubble_age_secs;
            }
            // The body uses normalized placement here, but a cue's aim keeps its own space and
            // is resolved with its own HWND bounds/DPI so ScreenLogical is scaled correctly.
            if let Some((point, aim_space)) = Self::cue_aim_from_aim_hwnd(cue_source) {
                ev.look_at = Some(point);
                ev.look_at_space = Some(aim_space);
            }
            by_hwnd
                .entry(DESKTOP_STAGE_HWND)
                .or_default()
                .push(body(d_lead, ev));

            // Emit short-lived split-out travelers on Desktop Stage for freshly dispatched child agents
            for (&child_hwnd, &primary) in &primary_per_hwnd {
                if primary.parent.as_deref() == Some(d_lead.session.as_str())
                    && snapshot.timestamp_ms.saturating_sub(primary.spawned_at_ms)
                        <= DISPATCH_TRAVEL_WINDOW_MS
                {
                    let dst = window_rects
                        .get(&child_hwnd)
                        .copied()
                        .flatten()
                        .map(|wr| {
                            (
                                wr.x + wr.width * ARRIVAL_POINT[0],
                                wr.y + wr.height * ARRIVAL_POINT[1],
                            )
                        })
                        .or_else(|| {
                            primary
                                .target
                                .as_ref()
                                .and_then(|t| t.rect)
                                .filter(|r| r.width > 0.0 && r.height > 0.0)
                                .map(|r| {
                                    (
                                        r.x + r.width * ARRIVAL_POINT[0],
                                        r.y + r.height * ARRIVAL_POINT[1],
                                    )
                                })
                        });
                    if let Some((dx, dy)) = dst {
                        let spec = primary.role.spec();
                        let sp = if dx > 1.0 || dy > 1.0 {
                            SwarmCursorSpace::ScreenPx
                        } else {
                            SwarmCursorSpace::WindowNormalized
                        };
                        by_hwnd.entry(DESKTOP_STAGE_HWND).or_default().push(body(
                            primary,
                            SwarmCursorEvent {
                                agent_id: format!("dispatch-travel-{}", primary.session),
                                name: Some(primary.label.clone()),
                                avatar: None,
                                color: Some(spec.primary_hex.to_owned()),
                                window_handle: Some(DESKTOP_STAGE_HWND),
                                space: sp,
                                x: dx,
                                y: dy,
                                highlight_rect: None,
                                zone_rect: None,
                                rubber_band_from: None,
                                handoff_from: None,
                                role: Some(format!("{:?}", primary.role).to_lowercase()),
                                tool: SwarmCursorTool::Pointer,
                                verb: Self::humanize_detail_verb(
                                    Some(&primary.session),
                                    primary.detail.as_deref(),
                                    BuddyStatus::Idle,
                                ),
                                detail: Self::humanize_detail_verb(
                                    Some(&primary.session),
                                    primary.detail.as_deref(),
                                    BuddyStatus::Idle,
                                ),
                                progress: None,
                                progress_target: None,
                                progress_duration_ms: None,
                                path: Vec::new(),
                                path_duration_ms: None,
                                effect: SwarmCursorEffect::Trail,
                                mood: Some(SwarmGoopMood::Shy),
                                crown: None,
                                latch_anchor: None,
                                look_at: None,
                                look_at_space: None,
                                radius: Some(f32::from(spec.default_radius_pt)),
                                parent_id: Some(Self::lead_agent_id_for_hwnd(DESKTOP_STAGE_HWND)),
                                signal: None,
                                keys: Vec::new(),
                                gesture: None,
                                gesture_age_secs: None,
                                bubble: None,
                                bubble_age_secs: None,
                                ttl_ms: Some(1_000),
                                remove: false,
                            },
                        ));
                    }
                }
            }
        }

        for specialist in desktop_specialists {
            let mut ev = Self::session_to_cursor_event(specialist, snapshot.timestamp_ms);
            ev.window_handle = Some(DESKTOP_STAGE_HWND);
            ev.parent_id = None;
            if specialist.active_interaction.is_none() && ev.highlight_rect.is_none() {
                Self::station_role(&mut ev, specialist.role);
            }
            by_hwnd
                .entry(DESKTOP_STAGE_HWND)
                .or_default()
                .push(body(specialist, ev));
        }

        let resting_idle_hwnd: Option<u64> = if any_active_anywhere {
            None
        } else {
            focus_hwnd
                .filter(|fh| primary_per_hwnd.contains_key(fh))
                .or_else(|| {
                    primary_per_hwnd
                        .iter()
                        .max_by_key(|(_, s)| (s.updated_at_ms, s.spawned_at_ms))
                        .map(|(&hwnd, _)| hwnd)
                })
        };

        for (hwnd, primary) in primary_per_hwnd {
            let window_has_active_subs = by_hwnd.contains_key(&hwnd);
            let stationed_under_active_parent = primary
                .parent
                .as_deref()
                .is_some_and(|p| active_session_ids.contains(p));
            let should_render = attached(primary)
                || Self::display_status(primary) != BuddyStatus::Idle
                || window_has_active_subs
                || stationed_under_active_parent
                || recent_arrivals.contains(primary.session.as_str())
                // An idle window agent with an `Express` cue or an ORAV phase still
                // needs a body; neither changes the reduced work status.
                || Self::presentation_signal(primary)
                || resting_idle_hwnd == Some(hwnd);
            if !should_render {
                continue;
            }
            let win_rect = window_rects.get(&hwnd).copied().flatten();
            let dpi_scale = resolve_dpi(hwnd);
            let mut ev = Self::session_to_cursor_event_with_slot_and_bounds(
                primary,
                1,
                win_rect,
                dpi_scale,
                snapshot.timestamp_ms,
            );
            ev.agent_id = Self::lead_agent_id_for_hwnd(hwnd);
            ev.parent_id = None;
            if ev.x.is_nan() {
                // The window's own agent never orbits anyone: hold its last work position.
                ev.y = 0.0;
            }
            let child_age_ms = snapshot.timestamp_ms.saturating_sub(primary.spawned_at_ms);
            // A director that has already dispatched children is past its arrival
            // notice, even if the last short-lived job ends during that notice.
            let dispatched = owners.contains(&primary.session) && recent_arrivals.contains(primary.session.as_str())
                && snapshot.recent_events.iter().rev().any(|entry| {
                    entry.timestamp_ms >= primary.spawned_at_ms && matches!(
                        &entry.event, agent_buddy_protocol::BuddyEvent::SessionStart { parent: Some(p), .. }
                        if p == &primary.session)
                });
            let arrival_notice = !dispatched
                && Self::display_status(primary) == BuddyStatus::Idle
                && primary.active_interaction.is_none()
                && recent_arrivals.contains(primary.session.as_str());
            if arrival_notice {
                Self::show_arrival_notice(&mut ev, primary);
            }
            // While the desktop Director's split-out traveler is still flying across the screen,
            // keep the child hidden so exactly one body travels; it then "lands" in its window.
            if desktop_lead_active
                && primary.parent.is_some()
                && primary.parent.as_deref() == chosen_desktop_lead.map(|d| d.session.as_str())
                && child_age_ms < CHILD_REVEAL_DELAY_MS
            {
                continue;
            }
            // Standby formatting must not clobber a fresh arrival notice: a recent
            // idle child under an active parent would otherwise lose "Connected" /
            // "Window detected" and become indistinguishable from standby. The
            // reveal delay above still hides the child until it lands.
            if Self::display_status(primary) == BuddyStatus::Idle && !arrival_notice {
                if stationed_under_active_parent || attached(primary) || window_has_active_subs {
                    // Stationed Standby: keep its distinct role persona, color, and caller detail.
                    let standby_tag = if attached(primary) {
                        Some("Standby".to_owned())
                    } else {
                        Self::humanize_detail_verb(
                            Some(&primary.session),
                            primary.detail.as_deref(),
                            BuddyStatus::Idle,
                        )
                    };
                    ev.verb = standby_tag.clone();
                    ev.detail = standby_tag;
                    ev.x = f64::NAN;
                    ev.y = 0.0;
                    ev.latch_anchor = None;
                } else {
                    // Final quiet resting companion ("原始状态")
                    ev.name = Some("Voxy".to_owned());
                }
            }
            if primary.parent.is_some() && child_age_ms <= ARRIVAL_HANDOFF_WINDOW_MS {
                ev.handoff_from = Some(ARRIVAL_POINT);
            }
            let has_owned_peers = by_hwnd.get(&hwnd).is_some_and(|peers| {
                peers
                    .iter()
                    .any(|peer| owners.contains(&peer.event.agent_id))
            });
            if has_owned_peers
                && primary.active_interaction.is_none()
                && ev.highlight_rect.is_none()
            {
                ev.space = SwarmCursorSpace::WindowNormalized;
                ev.x = 0.90;
                ev.y = 0.075;
                ev.latch_anchor = None;
                ev.handoff_from = None;
            }
            by_hwnd
                .entry(hwnd)
                .or_default()
                .insert(0, body(primary, ev));
        }

        by_hwnd
    }

    fn station_role(event: &mut SwarmCursorEvent, role: BuddyRole) {
        event.x = f64::NAN;
        event.y = -f64::from(match role {
            BuddyRole::Anim => 1,
            BuddyRole::Lookdev => 2,
            BuddyRole::Model => 3,
            BuddyRole::Rig => 4,
            BuddyRole::Skin => 5,
            BuddyRole::Param => 6,
            BuddyRole::Code => 7,
            BuddyRole::Lead => 8,
        });
        event.latch_anchor = None;
    }

    fn show_arrival_notice(event: &mut SwarmCursorEvent, session: &SessionSnapshot) {
        event.name = Some(Self::humanize_session_label(session));
        event.verb = Some("Connected".to_owned());
        event.detail = Some("Window detected".to_owned());
        event.effect = SwarmCursorEffect::Pulse;
        event.mood = Some(SwarmGoopMood::Look);
        event.radius = Some(f32::from(session.role.spec().default_radius_pt) * 1.2);
        event.x = 0.86;
        event.y = 0.06;
        event.space = SwarmCursorSpace::WindowNormalized;
    }

    pub(crate) fn lead_agent_id_for_hwnd(hwnd: u64) -> String {
        format!("{PRIMARY_COMPANION_AGENT_ID}-{hwnd:x}")
    }

    fn session_to_cursor_event(session: &SessionSnapshot, now_ms: u64) -> SwarmCursorEvent {
        Self::session_to_cursor_event_with_slot_and_bounds(session, 1, None, 1.0, now_ms)
    }

    /// Map a reduced `ExpressionState` into the cursor event's gesture / bubble fields.
    /// The last element is the producer cue's age, carried to the overlay as the bubble's
    /// own clock so cue identity (not text equality) drives bubble timing.
    fn expression_fields(
        session: &SessionSnapshot,
        now_ms: u64,
    ) -> (
        Option<agent_buddy_protocol::BuddyGesture>,
        Option<f32>,
        Option<String>,
        Option<f32>,
    ) {
        let Some(expr) = session.expression.as_ref() else {
            return (None, None, None, None);
        };
        let age = now_ms.saturating_sub(expr.started_at_ms) as f32 / 1000.0;
        let bubble = expr.text.clone().filter(|text| !text.is_empty());
        let bubble_age_secs = bubble.as_ref().map(|_| age);
        (Some(expr.gesture), Some(age), bubble, bubble_age_secs)
    }

    /// Resolve the presentation-only aim carried by an `Express` cue into a point in
    /// `space`. Uses the aim's own coordinate space and DPI/window context, never the
    /// session's work target, so a point-only cue cannot be mistaken for a work target and
    /// a window-fraction aim is not mistaken for a screen pixel.
    fn cue_aim(
        session: &SessionSnapshot,
        _space: SwarmCursorSpace,
        window_rect: Option<ScreenRect>,
        dpi_scale: f64,
    ) -> Option<([f64; 2], SwarmCursorSpace)> {
        let aim = session.expression.as_ref()?.aim.as_ref()?;
        // A window-normalized rectangle belongs to the aim's own HWND, which may differ
        // from the session's work window. Resolve against that HWND's live bounds rather
        // than the body's, so a cue aimed at window B never faces window A's fraction.
        let aim_hwnd = aim.hwnd.filter(|h| *h != 0);
        // A ScreenLogical aim belongs to the aim's own HWND's DPI, which may differ from the
        // body window's DPI. Resolve against that DPI when the aim has an HWND, otherwise keep
        // the caller's body DPI as fallback. This holds across resting, active and desktop
        // paths regardless of which rect/DPI the caller supplied.
        let aim_dpi_scale = aim_hwnd.map_or(dpi_scale, query_window_dpi_scale);
        let aim_window_rect = if aim.coord_space == Some(CoordSpace::WindowNormalized)
            && let Some(hwnd) = aim_hwnd
        {
            query_window_rect_screen_px(hwnd)
        } else {
            None
        };
        let (px, py, aim_coord_space) = match aim.rect {
            Some(r) if r.x.is_finite() && r.y.is_finite() => {
                // A zero-size rect is a point; use its origin. Otherwise use its center.
                let (x, y) = if r.width <= 0.0 && r.height <= 0.0 {
                    (r.x, r.y)
                } else {
                    (r.x + r.width * 0.5, r.y + r.height * 0.5)
                };
                (x, y, aim.coord_space)
            }
            _ => {
                // No rectangle: an aim HWND still names a window. Resolve its live centre
                // into a screen point, kept separate from work-target binding.
                let hwnd = aim_hwnd?;
                let wr = query_window_rect_screen_px(hwnd)?;
                (
                    wr.x + wr.width * 0.5,
                    wr.y + wr.height * 0.5,
                    Some(CoordSpace::ScreenPhysical),
                )
            }
        };
        // Return the point in its own resolved coordinate space; the consumer keeps that
        // space alongside look_at so the overlay projects it independently of body placement.
        let rect_for_aim = aim_window_rect.or(window_rect);
        let (rx, ry, aim_space) = resolve_target_point(
            ScreenPoint { x: px, y: py },
            aim_coord_space,
            rect_for_aim,
            aim_dpi_scale,
        );
        Some(([rx, ry], aim_space))
    }

    /// Resolve a cue aim from a context (such as the desktop stage) that has no single body
    /// window: use the aim's own HWND live bounds and DPI so a `ScreenLogical` aim is scaled
    /// just as it is on the active path, while the resolved space stays independent.
    fn cue_aim_from_aim_hwnd(session: &SessionSnapshot) -> Option<([f64; 2], SwarmCursorSpace)> {
        let hwnd = session
            .expression
            .as_ref()?
            .aim
            .as_ref()?
            .hwnd
            .filter(|h| *h != 0);
        let (window_rect, dpi_scale) = match hwnd {
            Some(h) => (query_window_rect_screen_px(h), query_window_dpi_scale(h)),
            None => (None, 1.0),
        };
        Self::cue_aim(
            session,
            SwarmCursorSpace::WindowNormalized,
            window_rect,
            dpi_scale,
        )
    }

    fn display_status(session: &SessionSnapshot) -> BuddyStatus {
        if session.active_interaction.is_some() {
            BuddyStatus::Busy
        } else {
            session.status
        }
    }

    /// Whether a resting session has a presentation-only signal worth drawing a body for.
    /// ORAV phases and one-shot expressions keep an otherwise Idle session eligible without
    /// changing its reduced work status.
    fn presentation_signal(session: &SessionSnapshot) -> bool {
        session.expression.is_some() || session.orav_phase.is_some()
    }

    fn session_to_cursor_event_with_slot_and_bounds(
        session: &SessionSnapshot,
        sub_header_slot: u8,
        window_rect: Option<ScreenRect>,
        dpi_scale: f64,
        now_ms: u64,
    ) -> SwarmCursorEvent {
        let spec = session.role.spec();
        let is_sub = session.role != BuddyRole::Lead || session.parent.is_some();

        let status = Self::display_status(session);
        let waiting_for_result = matches!(
            status,
            BuddyStatus::Idle | BuddyStatus::Busy | BuddyStatus::Connecting
        ) && session.active_interaction.is_none()
            && session.orav_phase == Some(agent_buddy_protocol::OravPhase::Verify)
            && session.orav_ok.is_none();
        let stay_perched = session.active_interaction.is_none()
            && (matches!(
                status,
                BuddyStatus::Capture
                    | BuddyStatus::Waiting
                    | BuddyStatus::Done
                    | BuddyStatus::Failed
            ) || waiting_for_result);
        let element_rect_resolved =
            session
                .target
                .as_ref()
                .filter(|_| !stay_perched)
                .and_then(|target| {
                    let (rect, space) = resolve_target_rect(target, window_rect, dpi_scale)?;
                    if target.element_ref.is_some() {
                        return Some((rect, space));
                    }
                    let is_element = match (space, window_rect) {
                        (SwarmCursorSpace::ScreenPx, Some(window)) => {
                            let tolerance = 2.0 * dpi_scale.clamp(0.5, 4.0);
                            (rect.x - window.x).abs() > tolerance
                                || (rect.y - window.y).abs() > tolerance
                                || (rect.width - window.width).abs() > tolerance
                                || (rect.height - window.height).abs() > tolerance
                        }
                        (SwarmCursorSpace::WindowNormalized, _) => {
                            rect.width < 0.98 || rect.height < 0.98
                        }
                        _ => rect.width < 2000.0 || rect.height < 1200.0,
                    };
                    is_element.then_some((rect, space))
                });
        let element_rect = element_rect_resolved.map(|(r, _)| r);

        // A resting Idle session parks quietly at the perch, but only when nothing
        // observable is in flight: an ORAV phase or an attributed interaction on an
        // Idle session must still reach the body instead of being dropped here.
        if status == BuddyStatus::Idle
            && session.orav_phase.is_none()
            && session.active_interaction.is_none()
        {
            let (gesture, gesture_age_secs, bubble, bubble_age_secs) =
                Self::expression_fields(session, now_ms);
            // Resolve the cue aim with the same window bounds and DPI as the active path so a
            // ScreenLogical aim is scaled identically; the returned aim space stays independent
            // of the normalized resting body placement.
            let resting_aim = Self::cue_aim(
                session,
                SwarmCursorSpace::WindowNormalized,
                window_rect,
                dpi_scale,
            );
            return SwarmCursorEvent {
                agent_id: session.session.clone(),
                name: Some(session.label.clone()),
                avatar: None,
                color: Some(spec.primary_hex.to_owned()),
                window_handle: session.target.as_ref().and_then(|t| t.hwnd),
                space: SwarmCursorSpace::WindowNormalized,
                x: RESTING_PERCH_X,
                y: RESTING_PERCH_Y,
                highlight_rect: None,
                zone_rect: None,
                rubber_band_from: None,
                handoff_from: None,
                role: Some(format!("{:?}", session.role).to_lowercase()),
                tool: SwarmCursorTool::Pointer,
                verb: None,
                detail: None,
                progress: None,
                progress_target: None,
                progress_duration_ms: None,
                path: Vec::new(),
                path_duration_ms: None,
                effect: SwarmCursorEffect::None,
                mood: Some(SwarmGoopMood::Idle),
                crown: None,
                latch_anchor: Some([
                    RESTING_LATCH_ANCHOR[0] as f64,
                    RESTING_LATCH_ANCHOR[1] as f64,
                ]),
                look_at: resting_aim.map(|(point, _)| point),
                look_at_space: resting_aim.map(|(_, sp)| sp),
                radius: Some(f32::from(spec.default_radius_pt)),
                parent_id: session.parent.clone(),
                signal: None,
                keys: Vec::new(),
                gesture,
                gesture_age_secs,
                bubble,
                bubble_age_secs,
                ttl_ms: None,
                remove: false,
            };
        }

        let interaction_rect_resolved = session
            .active_interaction
            .as_ref()
            .and_then(|i| resolve_target_rect(&i.target, window_rect, dpi_scale));
        let interaction_rect = interaction_rect_resolved.map(|(r, _)| r);

        let standoff_point = |r: ScreenRect,
                              sp: SwarmCursorSpace|
         -> (f64, f64, SwarmCursorSpace) {
            let is_screen_px = sp == SwarmCursorSpace::ScreenPx;
            let aspect = (r.width / r.height.max(1e-4)).max(r.height / r.width.max(1e-4));
            let is_3d_box = is_screen_px && r.width >= 60.0 && r.height >= 60.0 && aspect <= 3.2;
            if is_3d_box {
                let standoff = f64::from(spec.default_radius_pt) * 2.6;
                (r.x + r.width + standoff, r.y + r.height * 0.34, sp)
            } else if !is_screen_px && r.width >= 0.12 && r.height >= 0.12 {
                (
                    (r.x + r.width + 0.06).min(0.92),
                    (r.y + r.height * 0.34).clamp(0.10, 0.88),
                    sp,
                )
            } else {
                (r.x + r.width * 0.5, r.y + r.height * 0.5, sp)
            }
        };

        let explicit_point: Option<(f64, f64, SwarmCursorSpace)> = session
            .active_interaction
            .as_ref()
            .and_then(|i| match &i.kind {
                InteractionKind::Drag { to, .. } => Some(resolve_target_point(
                    *to,
                    i.target.coord_space,
                    window_rect,
                    dpi_scale,
                )),
                InteractionKind::Type { .. } => interaction_rect_resolved.map(|(r, sp)| {
                    // Perch the Fold Clay Dango right beside the active typing tail (never obscuring
                    // text and never requiring a rigid full-row `.afield` rectangle box!).
                    if sp == SwarmCursorSpace::ScreenPx {
                        let standoff = f64::from(spec.default_radius_pt) * 1.9 + 14.0;
                        let tail_y = r.y + r.height.min(36.0) * 0.5;
                        let mut px = r.x + r.width + standoff;
                        let mut py = (tail_y - 10.0).max(28.0);
                        if let Some(wr) = window_rect
                            && wr.width > 80.0
                            && px > wr.x + wr.width - 32.0
                        {
                            // Near right window edge: tuck cleanly just above the tail
                            px = (r.x + r.width - 12.0).clamp(wr.x + 28.0, wr.x + wr.width - 32.0);
                            py = (r.y - 36.0).max(wr.y + 28.0);
                        }
                        (px, py, sp)
                    } else {
                        let px = (r.x + r.width + 0.045).clamp(0.10, 0.94);
                        let py = (r.y + r.height.min(0.08) * 0.5 - 0.015).clamp(0.06, 0.92);
                        (px, py, sp)
                    }
                }),
                InteractionKind::Scrub { value } => interaction_rect_resolved.map(|(r, sp)| {
                    // Spec #dcc-ops TimelineKey & Channel Scrub: perch cleanly ABOVE the exact
                    // calibrated playhead / scrub thumb so frame numbers and values remain 100% legible.
                    let frac = value.clamp(0.0, 1.0);
                    if sp == SwarmCursorSpace::ScreenPx {
                        let px = r.x + r.width * frac;
                        let py = (r.y - 46.0).max(26.0);
                        (px, py, sp)
                    } else {
                        let px = (r.x + r.width * frac).clamp(0.04, 0.96);
                        let py = (r.y - 0.07).clamp(0.06, 0.90);
                        (px, py, sp)
                    }
                }),
                InteractionKind::Click { .. }
                | InteractionKind::LongPress { .. }
                | InteractionKind::GizmoTransform { .. } => {
                    interaction_rect_resolved.map(|(r, sp)| standoff_point(r, sp))
                }
                InteractionKind::MarqueeSelect { .. } => {
                    interaction_rect_resolved.map(|(r, sp)| {
                        if sp == SwarmCursorSpace::ScreenPx {
                            let standoff = f64::from(spec.default_radius_pt) * 1.4;
                            (r.x + r.width + standoff, r.y + r.height, sp)
                        } else {
                            (
                                (r.x + r.width + 0.04).min(0.94),
                                (r.y + r.height).clamp(0.10, 0.92),
                                sp,
                            )
                        }
                    })
                }
                InteractionKind::Relay { .. } => interaction_rect_resolved
                    .map(|(r, sp)| (r.x + r.width * 0.5, r.y + r.height * 0.5, sp))
                    .or(
                        if let Some(wr) = window_rect
                            && wr.width > 0.0
                            && wr.height > 0.0
                        {
                            Some((
                                wr.x + wr.width * 0.62,
                                wr.y + wr.height * 0.42,
                                SwarmCursorSpace::ScreenPx,
                            ))
                        } else {
                            Some((0.62, 0.42, SwarmCursorSpace::WindowNormalized))
                        },
                    ),
            })
            .or_else(|| element_rect_resolved.map(|(r, sp)| standoff_point(r, sp)));

        let (x, y, space, latch_anchor) = if let Some((px, py, sp)) = explicit_point {
            (px, py, sp, None)
        } else if stay_perched && status == BuddyStatus::Waiting {
            // Waiting companions return to the top perch even for non-Lead specialists.
            (0.90, 0.08, SwarmCursorSpace::WindowNormalized, None)
        } else if is_sub {
            // Helper sub-agents without their own work point gather around their parent's live
            // work point (`x = NaN` follow sentinel, `y` = orbit slot) instead of lining up in
            // the window header, so the team visibly works where the operation happens.
            (
                f64::NAN,
                f64::from(sub_header_slot.clamp(1, 10)),
                SwarmCursorSpace::WindowNormalized,
                None,
            )
        } else if session.active_interaction.is_none() {
            // A completed action or pending response returns the lead to its
            // window-relative home; the render surface places it outside tools.
            (0.90, 0.08, SwarmCursorSpace::WindowNormalized, None)
        } else {
            // Active Lead between operations: hold its last work position (`x = NaN, y = 0`
            // sentinel) instead of snapping back to the header after every click/drag.
            (f64::NAN, 0.0, SwarmCursorSpace::WindowNormalized, None)
        };

        let silent_rpc_only = status != BuddyStatus::Waiting
            && session.active_interaction.is_none()
            && session.expression.is_none()
            && session
                .detail
                .as_deref()
                .is_some_and(Self::is_silent_background_rpc);

        let mood = if silent_rpc_only {
            SwarmGoopMood::Idle
        } else if waiting_for_result {
            SwarmGoopMood::Look
        } else {
            match status {
                BuddyStatus::Idle => SwarmGoopMood::Idle,
                BuddyStatus::Capture | BuddyStatus::Search => SwarmGoopMood::Look,
                BuddyStatus::Busy => SwarmGoopMood::Work,
                BuddyStatus::Waiting => SwarmGoopMood::Shy,
                BuddyStatus::Connecting => SwarmGoopMood::Shy,
                BuddyStatus::Done => SwarmGoopMood::Happy,
                BuddyStatus::Failed => SwarmGoopMood::Warn,
            }
        };
        // An ORAV phase on an otherwise idle session still reads as activity on the body:
        // `observe` looks, `reflect`/`act` work, and `verify` shows its result.
        // A terminal failure wins over a stale Verify(true): never draw a completion
        // badge for a session the producer has since reported as Failed.
        // A terminal outcome (Done/Failed) wins over a stale ORAV phase so the face
        // keeps its completion / warning expression; ORAV overrides stay for Idle and Busy.
        let orav_eligible = matches!(
            status,
            BuddyStatus::Idle | BuddyStatus::Busy | BuddyStatus::Connecting
        );
        let mood = match (
            orav_eligible && session.active_interaction.is_none(),
            session.orav_phase,
        ) {
            (true, Some(agent_buddy_protocol::OravPhase::Observe)) => SwarmGoopMood::Look,
            (
                true,
                Some(
                    agent_buddy_protocol::OravPhase::Reflect | agent_buddy_protocol::OravPhase::Act,
                ),
            ) => SwarmGoopMood::Work,
            (true, Some(agent_buddy_protocol::OravPhase::Verify)) if !waiting_for_result => {
                if session.orav_ok.unwrap_or(false) {
                    SwarmGoopMood::Happy
                } else {
                    SwarmGoopMood::Warn
                }
            }
            _ => mood,
        };

        // Closed-loop ORAV phase: when no explicit interaction is running, the phase itself
        // drives a sustained body reaction so `observe / reflect / act / verify` is visible
        // even for producers that only emit `orav` frames.
        let (tool, effect, signal, keys, rubber_band_from, mut handoff_from) = match session
            .active_interaction
            .as_ref()
        {
            Some(inter) => match &inter.kind {
                InteractionKind::Click { .. } => (
                    SwarmCursorTool::Click,
                    SwarmCursorEffect::Pulse,
                    Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                        impression: agent_buddy_protocol::skin::SwarmCursorImpression::Click,
                        badge: inter.target.label.clone(),
                        ..Default::default()
                    }),
                    Vec::new(),
                    None,
                    None,
                ),
                InteractionKind::Drag { from, .. } => {
                    let (fx, fy, _) = resolve_target_point(
                        *from,
                        inter.target.coord_space,
                        window_rect,
                        dpi_scale,
                    );
                    let lbl_l = inter
                        .target
                        .label
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let det_l = session.detail.as_deref().unwrap_or("").to_ascii_lowercase();
                    let is_cam = lbl_l.contains("camera")
                        || lbl_l.contains("orbit")
                        || lbl_l.contains("视角")
                        || lbl_l.contains("镜头")
                        || lbl_l.contains("环绕")
                        || lbl_l.contains("观察")
                        || det_l.contains("orbit")
                        || det_l.contains("camera")
                        || det_l.contains("视角")
                        || det_l.contains("镜头");
                    let is_wire = inter.target.anchor.as_deref() == Some("node_graph")
                        || lbl_l.contains("wire")
                        || lbl_l.contains("node")
                        || lbl_l.contains("shader")
                        || lbl_l.contains("节点")
                        || lbl_l.contains("连线")
                        || lbl_l.contains("连接");
                    if is_cam {
                        (
                            SwarmCursorTool::Inspect,
                            SwarmCursorEffect::Trail,
                            Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                                impression:
                                    agent_buddy_protocol::skin::SwarmCursorImpression::Extract,
                                badge: Some(
                                    inter
                                        .target
                                        .label
                                        .clone()
                                        .unwrap_or_else(|| "观察视角 · 未修改场景".to_owned()),
                                ),
                                ..Default::default()
                            }),
                            Vec::new(),
                            Some([fx, fy]),
                            None,
                        )
                    } else if is_wire {
                        (
                            SwarmCursorTool::NodeWire,
                            SwarmCursorEffect::Trail,
                            Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                                impression: agent_buddy_protocol::skin::SwarmCursorImpression::Grab,
                                badge: inter.target.label.clone(),
                                ..Default::default()
                            }),
                            Vec::new(),
                            Some([fx, fy]),
                            None,
                        )
                    } else {
                        (
                            SwarmCursorTool::Drag,
                            SwarmCursorEffect::Trail,
                            Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                                impression: agent_buddy_protocol::skin::SwarmCursorImpression::Grab,
                                badge: inter.target.label.clone(),
                                ..Default::default()
                            }),
                            Vec::new(),
                            Some([fx, fy]),
                            None,
                        )
                    }
                }
                InteractionKind::Type { text_len } => {
                    let parsed_keys =
                        Self::extract_type_keys(inter.target.label.as_deref(), *text_len);
                    (
                        SwarmCursorTool::Type,
                        SwarmCursorEffect::KeyCombo,
                        Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                            impression: agent_buddy_protocol::skin::SwarmCursorImpression::Type,
                            badge: inter.target.label.clone(),
                            ..Default::default()
                        }),
                        parsed_keys,
                        None,
                        None,
                    )
                }
                InteractionKind::LongPress { .. } => (
                    SwarmCursorTool::Brush,
                    SwarmCursorEffect::Pulse,
                    Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                        impression: agent_buddy_protocol::skin::SwarmCursorImpression::Sculpt,
                        badge: inter.target.label.clone(),
                        ..Default::default()
                    }),
                    Vec::new(),
                    None,
                    None,
                ),
                InteractionKind::Scrub { value } => (
                    SwarmCursorTool::RigAxis,
                    SwarmCursorEffect::RubberBand,
                    Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                        impression: agent_buddy_protocol::skin::SwarmCursorImpression::Smooth,
                        badge: inter
                            .target
                            .label
                            .clone()
                            .or_else(|| Some(format!("{value:.2}"))),
                        intensity: Some((*value as f32).clamp(0.0, 1.0)),
                        ..Default::default()
                    }),
                    Vec::new(),
                    None,
                    None,
                ),
                InteractionKind::GizmoTransform { mode, axis, delta } => {
                    let mode_str = match mode {
                        GizmoMode::Translate => "translate",
                        GizmoMode::Rotate => "rotate",
                        GizmoMode::Scale => "scale",
                    };
                    let modifier = match axis.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        Some(ax) => Some(format!("{mode_str}:{}", ax.to_ascii_uppercase())),
                        None => Some(mode_str.to_owned()),
                    };
                    let eff = if inter.phase == InteractionPhase::Begin {
                        SwarmCursorEffect::Pulse
                    } else {
                        SwarmCursorEffect::Trail
                    };
                    (
                        SwarmCursorTool::Gizmo,
                        eff,
                        Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                            impression: agent_buddy_protocol::skin::SwarmCursorImpression::Grab,
                            modifier,
                            badge: delta.clone().or_else(|| inter.target.label.clone()),
                            ..Default::default()
                        }),
                        Vec::new(),
                        None,
                        None,
                    )
                }
                InteractionKind::MarqueeSelect { shape } => {
                    let shape_str = match shape {
                        MarqueeShape::Box => "box",
                        MarqueeShape::Lasso => "lasso",
                    };
                    (
                        SwarmCursorTool::Marquee,
                        SwarmCursorEffect::RubberBand,
                        Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                            impression: agent_buddy_protocol::skin::SwarmCursorImpression::Select,
                            modifier: Some(shape_str.to_owned()),
                            badge: inter.target.label.clone(),
                            ..Default::default()
                        }),
                        Vec::new(),
                        None,
                        None,
                    )
                }
                InteractionKind::Relay {
                    from_app,
                    to_app,
                    asset_kind,
                } => {
                    let from_name =
                        Self::humanize_app_name(from_app).unwrap_or_else(|| from_app.clone());
                    let to_name = Self::humanize_app_name(to_app).unwrap_or_else(|| to_app.clone());
                    let kind_clean = asset_kind
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let relay_badge = match kind_clean {
                        Some(kind) => format!("{from_name} → {to_name} · {kind}"),
                        None => format!("{from_name} → {to_name}"),
                    };
                    let arc_origin = if space == SwarmCursorSpace::ScreenPx {
                        if let Some(wr) = window_rect
                            && wr.width > 0.0
                            && wr.height > 0.0
                        {
                            [wr.x + wr.width * 0.06, wr.y + wr.height * 0.36]
                        } else {
                            [(x - 240.0).max(16.0), (y - 32.0).max(24.0)]
                        }
                    } else {
                        [0.06, 0.36]
                    };
                    (
                        SwarmCursorTool::Relay,
                        SwarmCursorEffect::Trail,
                        Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                            impression: agent_buddy_protocol::skin::SwarmCursorImpression::Extract,
                            modifier: Some(kind_clean.unwrap_or("mesh").to_ascii_lowercase()),
                            badge: Some(relay_badge),
                            ..Default::default()
                        }),
                        Vec::new(),
                        Some(arc_origin),
                        Some(arc_origin),
                    )
                }
            },
            None => match (status, session.orav_phase) {
                // Screenshot / observation: a laser sweep runs across the window.
                (BuddyStatus::Capture, _) => (
                    SwarmCursorTool::Inspect,
                    SwarmCursorEffect::Scan,
                    None,
                    Vec::new(),
                    None,
                    None,
                ),
                // Searching skills/tools/UI: radar rings + orbiting probes.
                (BuddyStatus::Search, _) => (
                    SwarmCursorTool::Inspect,
                    SwarmCursorEffect::Seek,
                    None,
                    Vec::new(),
                    None,
                    None,
                ),
                // Loading a skill / connecting to an app: voxels assemble into the agent.
                (BuddyStatus::Connecting, _) => (
                    SwarmCursorTool::Pointer,
                    SwarmCursorEffect::Assemble,
                    None,
                    Vec::new(),
                    None,
                    None,
                ),
                (BuddyStatus::Waiting, _) => (
                    // Human takeover is a safe pause. Keep the companion at the top
                    // perch and show an explicit wait impression without implying input.
                    SwarmCursorTool::Pointer,
                    SwarmCursorEffect::None,
                    Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                        impression: agent_buddy_protocol::skin::SwarmCursorImpression::Wait,
                        badge: Some("Human control".to_owned()),
                        ..Default::default()
                    }),
                    Vec::new(),
                    None,
                    None,
                ),
                (BuddyStatus::Done, _) => (
                    SwarmCursorTool::Pointer,
                    SwarmCursorEffect::None,
                    Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                        impression: agent_buddy_protocol::skin::SwarmCursorImpression::Done,
                        ..Default::default()
                    }),
                    Vec::new(),
                    None,
                    None,
                ),
                (BuddyStatus::Failed, _) => (
                    SwarmCursorTool::Pointer,
                    SwarmCursorEffect::None,
                    Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                        impression: agent_buddy_protocol::skin::SwarmCursorImpression::Warn,
                        ..Default::default()
                    }),
                    Vec::new(),
                    None,
                    None,
                ),
                (_, _) if waiting_for_result => (
                    // Waiting for a response is not an input operation.
                    SwarmCursorTool::Pointer,
                    SwarmCursorEffect::None,
                    Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                        impression: agent_buddy_protocol::skin::SwarmCursorImpression::Wait,
                        ..Default::default()
                    }),
                    Vec::new(),
                    None,
                    None,
                ),
                // ORAV closed-loop phases with no explicit status of their own:
                // `observe` sweeps like a capture, `reflect` / `act` show a thinking
                // or working aura, and `verify` renders the verification result.
                (BuddyStatus::Idle | BuddyStatus::Busy, Some(phase)) => {
                    use agent_buddy_protocol::OravPhase;
                    match phase {
                        OravPhase::Observe => (
                            SwarmCursorTool::Inspect,
                            SwarmCursorEffect::Scan,
                            Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                                impression:
                                    agent_buddy_protocol::skin::SwarmCursorImpression::Extract,
                                ..Default::default()
                            }),
                            Vec::new(),
                            None,
                            None,
                        ),
                        OravPhase::Reflect => (
                            SwarmCursorTool::Pointer,
                            SwarmCursorEffect::Seek,
                            Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                                impression: agent_buddy_protocol::skin::SwarmCursorImpression::Wait,
                                ..Default::default()
                            }),
                            Vec::new(),
                            None,
                            None,
                        ),
                        OravPhase::Act => (
                            SwarmCursorTool::Pointer,
                            SwarmCursorEffect::None,
                            Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                                impression: agent_buddy_protocol::skin::SwarmCursorImpression::Grab,
                                ..Default::default()
                            }),
                            Vec::new(),
                            None,
                            None,
                        ),
                        OravPhase::Verify => {
                            let verified = session.orav_ok.unwrap_or(false);
                            (
                                SwarmCursorTool::Pointer,
                                SwarmCursorEffect::None,
                                Some(agent_buddy_protocol::skin::SwarmSignalSlot {
                                    impression: if verified {
                                        agent_buddy_protocol::skin::SwarmCursorImpression::Done
                                    } else {
                                        agent_buddy_protocol::skin::SwarmCursorImpression::Warn
                                    },
                                    ..Default::default()
                                }),
                                Vec::new(),
                                None,
                                None,
                            )
                        }
                    }
                }
                _ => (
                    SwarmCursorTool::Pointer,
                    SwarmCursorEffect::None,
                    None,
                    Vec::new(),
                    None,
                    None,
                ),
            },
        };

        // A one-shot cue's aim takes precedence over the work point and keeps its own
        // coordinate space, independent of body placement.
        let cue_aim = Self::cue_aim(session, space, window_rect, dpi_scale);
        let (look_at, look_at_space) = if let Some((point, aim_space)) = cue_aim {
            (Some(point), aim_space)
        } else {
            (
                interaction_rect
                    .or(element_rect)
                    .map(|r| [r.x + r.width * 0.5, r.y + r.height * 0.5])
                    .or_else(|| explicit_point.map(|(px, py, _)| [px, py])),
                space,
            )
        };

        let display_label = Self::humanize_session_label(session);
        let display_verb = if silent_rpc_only {
            None
        } else if waiting_for_result {
            Some("Waiting for application".to_owned())
        } else if let Some(interaction) = session.active_interaction.as_ref() {
            Some(
                match interaction.kind {
                    InteractionKind::Click { .. } => "Clicking",
                    InteractionKind::Type { .. } => "Typing",
                    InteractionKind::Drag { .. } => "Dragging",
                    InteractionKind::LongPress { .. } => "Holding",
                    InteractionKind::GizmoTransform { .. } | InteractionKind::Scrub { .. } => {
                        "Adjusting"
                    }
                    InteractionKind::MarqueeSelect { .. } => "Selecting",
                    InteractionKind::Relay { .. } => "Transferring",
                }
                .to_owned(),
            )
        } else if status == BuddyStatus::Waiting {
            Some("Waiting for your input".to_owned())
        } else if status == BuddyStatus::Done {
            Some("Completed".to_owned())
        } else if status == BuddyStatus::Failed {
            Some("Failed".to_owned())
        } else {
            Self::humanize_detail_verb(Some(&session.session), session.detail.as_deref(), status)
        };
        let effect = if silent_rpc_only {
            SwarmCursorEffect::None
        } else {
            effect
        };
        let signal = if silent_rpc_only { None } else { signal };
        let _ = &mut handoff_from;
        let (gesture, gesture_age_secs, bubble, bubble_age_secs) =
            Self::expression_fields(session, now_ms);

        let mut event = SwarmCursorEvent {
            agent_id: session.session.clone(),
            name: Some(display_label),
            avatar: None,
            color: Some(spec.primary_hex.to_owned()),
            window_handle: session.target.as_ref().and_then(|t| t.hwnd),
            space,
            x,
            y,
            highlight_rect: interaction_rect
                .or(element_rect)
                .map(|r| [r.x, r.y, r.width, r.height]),
            zone_rect: None,
            rubber_band_from,
            handoff_from,
            role: Some(format!("{:?}", session.role).to_lowercase()),
            tool,
            verb: display_verb.clone(),
            detail: display_verb,
            progress: session.progress,
            progress_target: None,
            progress_duration_ms: None,
            path: Vec::new(),
            path_duration_ms: None,
            effect,
            mood: Some(mood),
            crown: Some(match session.role {
                BuddyRole::Lead => SwarmGoopCrown::Spark,
                BuddyRole::Lookdev => SwarmGoopCrown::Cam,
                BuddyRole::Model | BuddyRole::Skin => SwarmGoopCrown::Clay,
                BuddyRole::Rig | BuddyRole::Anim => SwarmGoopCrown::Joint,
                BuddyRole::Param | BuddyRole::Code => SwarmGoopCrown::Node,
            }),
            latch_anchor,
            look_at,
            look_at_space: Some(look_at_space),
            radius: Some(f32::from(spec.default_radius_pt)),
            parent_id: session.parent.clone(),
            signal,
            keys,
            gesture,
            gesture_age_secs,
            bubble,
            bubble_age_secs,
            ttl_ms: None,
            remove: false,
        };
        host_gesture::apply(&mut event, session, window_rect, dpi_scale);
        event
    }

    /// Convert a raw DCC app identifier into a clean user-facing product name.
    fn humanize_app_name(raw: &str) -> Option<String> {
        let lower = raw.trim().to_ascii_lowercase();
        let trimmed = lower.trim_end_matches(".exe");
        match trimmed {
            "" | "gateway" | "cli" | "dccmcp" | "dccmcp-cli" | "dcc-mcp-gateway" | "dcc-cua" => {
                None
            }
            "blender" => Some("Blender".to_owned()),
            "maya" => Some("Maya".to_owned()),
            "houdini" | "houdinifx" | "houdinicore" => Some("Houdini".to_owned()),
            "unreal" | "ue" | "ue5" | "unrealeditor" => Some("Unreal".to_owned()),
            "3dsmax" | "max" => Some("3ds Max".to_owned()),
            "photoshop" | "ps" => Some("Photoshop".to_owned()),
            "zbrush" => Some("ZBrush".to_owned()),
            "cinema4d" | "c4d" => Some("Cinema 4D".to_owned()),
            "nuke" => Some("Nuke".to_owned()),
            "substance" | "painter" => Some("Substance".to_owned()),
            "desktop" => Some("Desktop".to_owned()),
            other => {
                let mut chars = other.chars();
                chars
                    .next()
                    .map(|first| format!("{}{}", first.to_uppercase(), chars.as_str()))
            }
        }
    }

    /// Return `true` when `raw` is a noisy background read-only RPC / polling probe
    /// (`call_batch`, `list_windows`, `get_window_state`, `get_scene_info`, `ping`, `health`,
    /// `maya_info`, `gate_*`, `*_info`, etc.) that must NEVER flash on screen.
    pub(crate) fn is_silent_background_rpc(raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty() || !trimmed.is_ascii() || trimmed.chars().any(char::is_whitespace) {
            return false;
        }
        let seg = trimmed
            .rsplit(['.', '/', ':'])
            .next()
            .unwrap_or(trimmed)
            .to_ascii_lowercase();
        let norm = seg.replace('-', "_");
        if matches!(
            norm.as_str(),
            "call_batch"
                | "batch_call"
                | "list_windows"
                | "list_sessions"
                | "list_tools"
                | "list_actions"
                | "list_skills"
                | "get_window_state"
                | "get_window_rect"
                | "get_window_info"
                | "get_scene_info"
                | "get_selection"
                | "get_state"
                | "get_status"
                | "ping"
                | "pong"
                | "health"
                | "healthz"
                | "readyz"
                | "heartbeat"
                | "poll"
                | "probe"
                | "maya_info"
                | "blender_info"
                | "houdini_info"
                | "max_info"
                | "cua_info"
                | "info"
                | "gate"
                | "gateway_status"
                | "gateway_info"
                | "query_state"
                | "read_state"
                | "check_health"
                | "fetch_state"
        ) {
            return true;
        }
        let is_ident = norm.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !is_ident {
            return false;
        }
        norm.starts_with("gate_")
            || norm.starts_with("gateway_")
            || norm.starts_with("poll_")
            || norm.starts_with("probe_")
            || norm.starts_with("health_")
            || norm.ends_with("_info")
            || norm.ends_with("_health")
            || norm.ends_with("_ping")
            || norm.ends_with("_probe")
            || norm.ends_with("_poll")
            || (norm.starts_with("get_") && (norm.ends_with("_state") || norm.ends_with("_status")))
    }

    /// Return `true` when `raw` is a pure ASCII `snake_case` technical identifier (e.g.
    /// `foo_bar`, `call_batch`, `execute_python`) that must never be displayed verbatim.
    pub(crate) fn is_pure_ascii_snake_case(raw: &str) -> bool {
        let trimmed = raw.trim();
        !trimmed.is_empty()
            && trimmed.is_ascii()
            && trimmed.contains('_')
            && !trimmed.chars().any(char::is_whitespace)
            && trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    }

    /// Map a pure ASCII `snake_case` action identifier to clean natural text (zero `_`).
    pub(crate) fn humanize_snake_case_identifier(raw: &str) -> String {
        let seg = raw
            .trim()
            .rsplit(['.', '/', ':'])
            .next()
            .unwrap_or(raw.trim());
        match seg.to_ascii_lowercase().as_str() {
            "execute_python" | "run_python" => "run python".to_owned(),
            "execute_mel" | "run_mel" => "run script".to_owned(),
            _ => seg
                .split('_')
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    /// Return `true` when `raw` is an internal engineering identifier (e.g. `DCCMcpCli`,
    /// `DCCMcpGateway`, `dccmcp-cli`, `dcc-mcp-gateway`, `call_batch`, `gate_status`)
    /// that should never be shown to users.
    fn is_internal_engineering_label(raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return true;
        }
        // Any label containing non-ASCII characters (e.g. Chinese "主控", "建模") is user-authored.
        if !trimmed.is_ascii() {
            return false;
        }
        if Self::is_silent_background_rpc(trimmed) || Self::is_pure_ascii_snake_case(trimmed) {
            return true;
        }
        let compact: String = trimmed
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .map(|ch| ch.to_ascii_lowercase())
            .collect();
        matches!(
            compact.as_str(),
            "" | "dccmcp"
                | "dccmcpcli"
                | "dccmcpgateway"
                | "dccmcpserver"
                | "dccmcphost"
                | "agentbuddy"
                | "agentbuddydaemon"
                | "dccbuddy"
                | "dccbuddydaemon"
                | "dcccua"
                | "dcccuahost"
                | "gateway"
                | "cli"
                | "default"
        )
    }

    /// Sanitize session display labels so end users see factual app/role names rather than
    /// internal plumbing tokens (`DCCMcpCli`, `DCCMcpGateway`, `CUA: ...`).
    pub(crate) fn humanize_session_label(session: &SessionSnapshot) -> String {
        let mut cleaned = session.label.trim();
        for prefix in ["CUA:", "cua:", "MCP:", "mcp:", "DCC-CUA:", "DCC-MCP:"] {
            if let Some(rest) = cleaned.strip_prefix(prefix) {
                cleaned = rest.trim();
                break;
            }
        }
        let demo_prefix = is_scripted_demo(&session.session, cleaned).then_some(());
        if (cleaned.chars().count() > 32 || cleaned.ends_with(".exe"))
            && let Some(app) = session
                .target
                .as_ref()
                .and_then(|target| target.app.as_deref())
                .and_then(Self::humanize_app_name)
        {
            return if demo_prefix.is_some() {
                let label = format!("Demo · {app}");
                if label.chars().count() > 32 {
                    format!("{}…", label.chars().take(31).collect::<String>())
                } else {
                    label
                }
            } else {
                app
            };
        }
        if !cleaned.is_empty() && !Self::is_internal_engineering_label(cleaned) {
            return cleaned.to_owned();
        }
        if let Some(app) = session
            .target
            .as_ref()
            .and_then(|t| t.app.as_deref())
            .and_then(Self::humanize_app_name)
        {
            return app;
        }
        if let Some(app) = session
            .dcc_type
            .as_deref()
            .and_then(Self::humanize_app_name)
        {
            return app;
        }
        match session.role {
            BuddyRole::Lead => "Voxy".to_owned(),
            other => other.spec().display_name.to_owned(),
        }
    }

    /// Sanitize verbose technical details (`127.0.0.1:9765`, `maya.a1b2c3d4.poly_cube`) into
    /// concise factual descriptions, strictly silencing background read-only RPC polling
    /// (`call_batch`, `list_windows`, `get_scene_info`, `ping`, `health`, `maya_info`, `gate_*`)
    /// while preserving natural human-authored text untouched.
    pub(crate) fn humanize_detail_verb(
        session: Option<&str>,
        detail: Option<&str>,
        status: BuddyStatus,
    ) -> Option<String> {
        let raw = detail.map(str::trim).filter(|s| !s.is_empty());
        if let Some(text) = raw {
            if session.is_some_and(|id| is_scripted_demo(id, text)) {
                let clipped: String = text.chars().take(33).collect();
                return Some(if text.chars().count() > 34 {
                    format!("{clipped}…")
                } else {
                    text.to_owned()
                });
            }
            if status == BuddyStatus::Capture
                && matches!(
                    text,
                    "snapshot" | "accessibility_snapshot" | "desktop_snapshot"
                )
            {
                return Some("Scanning".to_owned());
            }
            // Strictly silence noisy background read-only RPC polling probes!
            if Self::is_silent_background_rpc(text) {
                return None;
            }
            // Suppress raw loopback host:port endpoints (`127.0.0.1:9765`, `localhost:9765`).
            let looks_like_socket = (text.starts_with("127.0.0.1:")
                || text.starts_with("localhost:")
                || text.starts_with("[::1]:"))
                && !text.contains(' ');
            if !looks_like_socket {
                // Humanize 3-part dotted internal tool slugs like `maya.a1b2c3d4.create_poly_cube`.
                let parts: Vec<&str> = text.split('.').collect();
                if parts.len() == 3
                    && parts[1].len() >= 4
                    && parts[1].chars().all(|c| c.is_ascii_hexdigit())
                    && !parts[2].is_empty()
                {
                    if Self::is_silent_background_rpc(parts[2]) {
                        return None;
                    }
                    let readable = Self::humanize_snake_case_identifier(parts[2]);
                    if !readable.is_empty() && readable.chars().count() <= 34 {
                        return Some(readable);
                    }
                }
                // Never display pure ASCII `snake_case` identifiers verbatim to users.
                if Self::is_pure_ascii_snake_case(text) {
                    let readable = Self::humanize_snake_case_identifier(text);
                    if !readable.is_empty() && readable.chars().count() <= 34 {
                        return Some(readable);
                    }
                }
                if text.chars().count() <= 34 {
                    return Some(text.to_owned());
                }
            }
        }
        (status != BuddyStatus::Idle).then(|| status.as_str().to_owned())
    }

    /// Extract floating keycap / typed-text ink tokens from an `InteractionKind::Type` target label.
    fn extract_type_keys(label: Option<&str>, text_len: usize) -> Vec<String> {
        if let Some(raw) = label.map(str::trim).filter(|s| !s.is_empty()) {
            if raw.contains('+') && raw.chars().count() <= 24 {
                let parts: Vec<String> = raw
                    .split('+')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .take(4)
                    .map(str::to_owned)
                    .collect();
                if !parts.is_empty() {
                    return parts;
                }
            }
            let clipped: String = raw.chars().take(18).collect();
            return vec![clipped];
        }
        if text_len > 0 {
            return vec!["•".repeat(text_len.clamp(1, 6))];
        }
        Vec::new()
    }

    fn removal_event(agent_id: String, hwnd: u64) -> SwarmCursorEvent {
        SwarmCursorEvent {
            agent_id,
            name: None,
            avatar: None,
            color: None,
            window_handle: Some(hwnd),
            space: SwarmCursorSpace::WindowNormalized,
            x: RESTING_PERCH_X,
            y: RESTING_PERCH_Y,
            highlight_rect: None,
            zone_rect: None,
            rubber_band_from: None,
            handoff_from: None,
            role: None,
            tool: SwarmCursorTool::Pointer,
            verb: None,
            detail: None,
            progress: None,
            progress_target: None,
            progress_duration_ms: None,
            path: Vec::new(),
            path_duration_ms: None,
            effect: SwarmCursorEffect::None,
            mood: None,
            crown: None,
            latch_anchor: None,
            look_at: None,
            look_at_space: None,
            radius: None,
            parent_id: None,
            signal: None,
            keys: Vec::new(),
            gesture: None,
            gesture_age_secs: None,
            bubble: None,
            bubble_age_secs: None,
            ttl_ms: None,
            remove: true,
        }
    }
}

impl OverlayRenderer for NativeOverlayRenderer {
    fn is_headless(&self) -> bool {
        false
    }

    fn on_snapshot(&self, snapshot: &DaemonSnapshot) {
        self.on_owned_snapshot(snapshot, &HashSet::new());
    }

    fn on_owned_snapshot(&self, snapshot: &DaemonSnapshot, owners: &HashSet<String>) {
        self.on_presentation(
            snapshot,
            &PresentationContext {
                owners: owners.clone(),
                ..Default::default()
            },
        );
    }

    fn on_presentation(&self, snapshot: &DaemonSnapshot, context: &PresentationContext) {
        if let Ok(mut last) = self.last_snapshot.lock() {
            *last = Some((snapshot.clone(), context.clone()));
        }
        if self.yielded_all.load(Ordering::Acquire) {
            return;
        }
        let yielded_set: HashSet<u64> = self
            .yielded_hwnds
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let Ok(mut overlays) = self.overlays.lock() else {
            return;
        };
        let Ok(mut active_by_hwnd) = self.active_agents_by_hwnd.lock() else {
            return;
        };

        // 1. Reap destroyed OS target windows immediately (preserving Desktop Stage `0`).
        let dead_hwnds: Vec<u64> = overlays
            .iter()
            .filter_map(|(&hwnd, handle)| {
                (handle.is_finished()
                    || (hwnd != DESKTOP_STAGE_HWND && !is_valid_target_window(hwnd)))
                .then_some(hwnd)
            })
            .collect();
        for hwnd in dead_hwnds {
            if let Some(mut handle) = overlays.remove(&hwnd) {
                handle.stop();
            }
            active_by_hwnd.remove(&hwnd);
        }

        let display = context.for_overlay(snapshot);
        let desired_by_hwnd = Self::plan_bodies(
            &display,
            &context.owners,
            self.portrait.then_some(&context.tools),
            is_valid_target_window,
            query_window_rect_screen_px,
            query_main_window_for_pid,
            query_window_dpi_scale,
        );

        // 2. Remove stale agents or clear windows that no longer host any active/focused companion.
        let prev_hwnds: Vec<u64> = active_by_hwnd.keys().copied().collect();
        for hwnd in prev_hwnds {
            if yielded_set.contains(&hwnd) {
                continue;
            }
            let Some(prev_ids) = active_by_hwnd.get(&hwnd) else {
                continue;
            };
            let desired_events = desired_by_hwnd.get(&hwnd);
            let desired_ids: HashSet<&str> = desired_events
                .map(|evs| evs.iter().map(|e| e.event.agent_id.as_str()).collect())
                .unwrap_or_default();

            if let Some(handle) = overlays.get(&hwnd) {
                if desired_ids.is_empty() {
                    handle.clear();
                } else {
                    for stale_id in prev_ids {
                        if !desired_ids.contains(stale_id.as_str()) {
                            let _ = handle.push_event(Self::removal_event(stale_id.clone(), hwnd));
                        }
                    }
                }
            }
            if desired_ids.is_empty() {
                active_by_hwnd.remove(&hwnd);
            }
        }

        // 3. Push desired companion events to their exact target HWND overlays.
        for (hwnd, events) in desired_by_hwnd {
            if yielded_set.contains(&hwnd) {
                continue;
            }
            let handle = match overlays.entry(hwnd) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let cfg = SwarmOverlayConfig {
                        target_window_handle: hwnd,
                        capture_visible: self.capture_visible,
                        // Opt-in diagnostic output contains only the overlay,
                        // never the underlying application pixels.
                        export_frame_path: std::env::var_os("AGENT_BUDDY_FRAME_EXPORT_DIR")
                            .map(std::path::PathBuf::from)
                            .map(|dir| dir.join(format!("window-{hwnd}.bgra"))),
                        initial_settings: self.settings.clone(),
                    };
                    let Ok(started) = SwarmOverlayHandle::start_for_renderer(cfg, self.review)
                    else {
                        continue;
                    };
                    e.insert(started)
                }
            };
            let mut ids = HashSet::with_capacity(events.len());
            for PlannedBody { event, form } in events {
                ids.insert(event.agent_id.clone());
                let _ = handle.push_planned_event(event, form);
            }
            active_by_hwnd.insert(hwnd, ids);
        }
    }

    fn yield_overlay(&self, hwnd: Option<u64>, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut all_acked = true;
        let mut receivers = Vec::new();
        if let Ok(overlays) = self.overlays.lock() {
            match hwnd {
                Some(target) => {
                    if let Ok(mut yset) = self.yielded_hwnds.lock() {
                        yset.insert(target);
                    }
                    if let Some(handle) = overlays.get(&target) {
                        match handle.begin_yield() {
                            Some(rx) => receivers.push(rx),
                            None => all_acked = false,
                        }
                    }
                }
                None => {
                    self.yielded_all.store(true, Ordering::Release);
                    if let Ok(mut yset) = self.yielded_hwnds.lock() {
                        yset.extend(overlays.keys().copied());
                    }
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
        self.yielded_all.store(false, Ordering::Release);
        let to_restore: HashSet<u64> = self
            .yielded_hwnds
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        if let Ok(overlays) = self.overlays.lock() {
            for hwnd in &to_restore {
                if let Some(handle) = overlays.get(hwnd) {
                    handle.restore();
                }
            }
        }
        let snap = self.last_snapshot.lock().ok().and_then(|g| g.clone());
        if let Some((mut s, context)) = snap {
            s.yielded = false;
            self.on_presentation(&s, &context);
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
    use agent_buddy_protocol::{BuddyRole, TargetRef};

    #[test]
    fn banner_avatar_poses_and_reduced_motion_match_spec() {
        let connecting = BannerAvatar::from_activity(BannerActivity::Connecting, true);
        let observing = BannerAvatar::from_activity(BannerActivity::Observing, true);
        assert_eq!(
            connecting.expression,
            AvatarExpression::WaitingForApplication
        );
        assert_eq!(observing.expression, AvatarExpression::Observing);
        let waiting = BannerAvatar::from_activity(BannerActivity::Waiting, true);
        assert_eq!(waiting.expression, AvatarExpression::WaitingForApplication);
        assert!(waiting.animate);
        assert_eq!(connecting.pose(220), [1, -2]);
        assert_eq!(observing.pose(450), [-2, 0]);
        assert_eq!(observing.pose(1600), [2, 0]);
        assert_eq!(
            BannerAvatar::from_activity(BannerActivity::Observing, false).pose(u64::MAX),
            [0, 0]
        );
    }

    #[test]
    fn actual_input_overrides_idle_and_terminal_presentation() {
        for status in [BuddyStatus::Idle, BuddyStatus::Done, BuddyStatus::Failed] {
            let target = TargetRef {
                hwnd: Some(42),
                rect: Some(ScreenRect {
                    x: 120.0,
                    y: 240.0,
                    width: 180.0,
                    height: 30.0,
                }),
                coord_space: Some(CoordSpace::ScreenPhysical),
                ..Default::default()
            };
            let session = SessionSnapshot {
                expression: None,
                session: "native-input".into(),
                role: BuddyRole::Lead,
                parent: None,
                label: "Tool".into(),
                dcc_type: Some("maya".into()),
                status,
                detail: None,
                progress: None,
                orav_phase: None,
                orav_ok: None,
                active_interaction: Some(agent_buddy_protocol::InteractionState {
                    kind: InteractionKind::Type { text_len: 12 },
                    target: target.clone(),
                    phase: agent_buddy_protocol::InteractionPhase::Begin,
                    started_at_ms: 1,
                    updated_at_ms: 2,
                }),
                target: Some(target),
                spawned_at_ms: 1,
                updated_at_ms: 2,
            };
            let event = NativeOverlayRenderer::session_to_cursor_event(&session, 0);
            assert_eq!(event.tool, SwarmCursorTool::Type);
            assert_eq!(event.mood, Some(SwarmGoopMood::Work));
            assert_eq!(event.verb.as_deref(), Some("Typing"));
            assert!(event.highlight_rect.is_some());
            assert!(!event.x.is_nan());
            assert_eq!(session.status, status);
            let snapshot = DaemonSnapshot {
                protocol_version: 2,
                seq: 1,
                timestamp_ms: 5000,
                yielded: false,
                aggregate_status: status,
                active_focus: None,
                sessions: vec![session],
                recent_events: vec![],
            };
            let plan = NativeOverlayRenderer::plan_overlay_events_with_resolver(
                &snapshot,
                |_| true,
                |_| None,
            );
            assert_eq!(plan[&42][0].tool, SwarmCursorTool::Type);
        }
    }

    #[test]
    fn pending_verification_is_visibly_distinct_from_running_or_finished_work() {
        let mut session = SessionSnapshot {
            expression: None,
            session: "publish".into(),
            role: BuddyRole::Lead,
            parent: None,
            label: "Publisher".into(),
            dcc_type: Some("maya".into()),
            status: BuddyStatus::Busy,
            detail: Some("publish".into()),
            progress: None,
            orav_phase: Some(agent_buddy_protocol::OravPhase::Verify),
            orav_ok: None,
            active_interaction: None,
            target: Some(TargetRef {
                hwnd: Some(42),
                ..Default::default()
            }),
            spawned_at_ms: 1,
            updated_at_ms: 2,
        };
        let waiting = NativeOverlayRenderer::session_to_cursor_event(&session, 0);
        assert_eq!(waiting.tool, SwarmCursorTool::Pointer);
        assert_eq!(waiting.mood, Some(SwarmGoopMood::Look));
        assert_eq!(waiting.effect, SwarmCursorEffect::None);
        assert_eq!(
            waiting.signal.unwrap().impression,
            agent_buddy_protocol::skin::SwarmCursorImpression::Wait
        );
        assert_eq!(waiting.verb.as_deref(), Some("Waiting for application"));
        assert_eq!(waiting.progress, None);
        session.orav_phase = Some(agent_buddy_protocol::OravPhase::Act);
        assert_eq!(
            NativeOverlayRenderer::session_to_cursor_event(&session, 0).mood,
            Some(SwarmGoopMood::Work)
        );
        session.status = BuddyStatus::Done;
        session.detail = Some("Waiting for application".into());
        session.orav_phase = Some(agent_buddy_protocol::OravPhase::Verify);
        session.orav_ok = Some(true);
        assert_eq!(
            NativeOverlayRenderer::session_to_cursor_event(&session, 0).mood,
            Some(SwarmGoopMood::Happy)
        );
        assert_eq!(
            NativeOverlayRenderer::session_to_cursor_event(&session, 0)
                .verb
                .as_deref(),
            Some("Completed")
        );
        session.status = BuddyStatus::Failed;
        assert_eq!(
            NativeOverlayRenderer::session_to_cursor_event(&session, 0)
                .verb
                .as_deref(),
            Some("Failed")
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
    fn newly_attached_window_shows_its_name_before_the_quiet_idle_perch() {
        let session = SessionSnapshot {
            session: "maya-launch".into(),
            role: BuddyRole::Lead,
            parent: None,
            label: "Maya".into(),
            dcc_type: None,
            status: BuddyStatus::Idle,
            detail: None,
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(12),
                ..Default::default()
            }),
            spawned_at_ms: 100,
            updated_at_ms: 100,
        };
        let mut snapshot = DaemonSnapshot {
            protocol_version: 2,
            seq: 1,
            timestamp_ms: 150,
            yielded: false,
            aggregate_status: BuddyStatus::Idle,
            active_focus: None,
            sessions: vec![session.clone()],
            recent_events: vec![agent_buddy_protocol::TimestampedBuddyEvent {
                seq: 1,
                timestamp_ms: 100,
                event: agent_buddy_protocol::BuddyEvent::SessionStart {
                    session: session.session,
                    role: session.role,
                    parent: None,
                    label: session.label,
                    dcc_type: None,
                    target: session.target,
                },
            }],
        };
        let plan =
            NativeOverlayRenderer::plan_overlay_events_with_resolver(&snapshot, |_| true, |_| None);
        assert_eq!(plan[&12][0].name.as_deref(), Some("Maya"));
        assert_eq!(plan[&12][0].verb.as_deref(), Some("Connected"));
        assert_eq!(plan[&12][0].space, SwarmCursorSpace::WindowNormalized);
        snapshot.timestamp_ms = 5_000;
        let quiet =
            NativeOverlayRenderer::plan_overlay_events_with_resolver(&snapshot, |_| true, |_| None);
        assert_eq!(quiet[&12][0].name.as_deref(), Some("Voxy"));
        assert!(quiet[&12][0].verb.is_none());
    }

    #[test]
    fn arriving_child_under_active_parent_keeps_connected_label() {
        // A recently started idle child stationed under an active parent must
        // keep its arrival "Connected" presentation; the standby formatter
        // used to overwrite both verb and detail with the standby tag.
        let parent = SessionSnapshot {
            session: "lead".into(),
            role: BuddyRole::Lead,
            parent: None,
            label: "Lead".into(),
            dcc_type: None,
            status: BuddyStatus::Busy,
            detail: None,
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(20),
                ..Default::default()
            }),
            spawned_at_ms: 0,
            updated_at_ms: 100,
        };
        let child = SessionSnapshot {
            session: "child".into(),
            role: BuddyRole::Rig,
            parent: Some("lead".into()),
            label: "Child".into(),
            dcc_type: None,
            status: BuddyStatus::Idle,
            detail: None,
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(21),
                ..Default::default()
            }),
            spawned_at_ms: 100,
            updated_at_ms: 100,
        };
        let snapshot = DaemonSnapshot {
            protocol_version: 2,
            seq: 1,
            timestamp_ms: 150,
            yielded: false,
            aggregate_status: BuddyStatus::Busy,
            active_focus: None,
            sessions: vec![parent, child.clone()],
            recent_events: vec![agent_buddy_protocol::TimestampedBuddyEvent {
                seq: 1,
                timestamp_ms: 100,
                event: agent_buddy_protocol::BuddyEvent::SessionStart {
                    session: child.session,
                    role: child.role,
                    parent: child.parent,
                    label: child.label,
                    dcc_type: None,
                    target: child.target,
                },
            }],
        };
        let plan =
            NativeOverlayRenderer::plan_overlay_events_with_resolver(&snapshot, |_| true, |_| None);
        assert_eq!(plan[&21][0].verb.as_deref(), Some("Connected"));
        assert_eq!(plan[&21][0].detail.as_deref(), Some("Window detected"));
    }

    #[test]
    fn overlay_window_title_uses_dcc_buddy() {
        assert_eq!(swarm_cursors::OVERLAY_WINDOW_TITLE, "DCC Buddy Overlay");
    }

    #[test]
    fn a_cli_activity_and_an_attached_maya_task_share_the_window_actor() {
        let snapshot: DaemonSnapshot = serde_json::from_value(serde_json::json!({
            "protocol_version":2,"seq":12,"timestamp_ms":9000,"yielded":false,
            "sessions":[
                {"session":"dccmcp-cli","role":"lead","label":"CLI","status":"busy",
                 "spawned_at_ms":1,"updated_at_ms":8500},
                {"session":"maya-task","role":"lead","label":"Mesh Preview","status":"capture",
                 "target":{"hwnd":42},"spawned_at_ms":100,"updated_at_ms":8720}
            ]
        }))
        .unwrap();
        let plan = NativeOverlayRenderer::plan_overlay_events_with_filter(&snapshot, |_| true);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[&42].len(), 1);
        assert!(!plan.contains_key(&DESKTOP_STAGE_HWND));
    }

    #[test]
    fn passive_feedback_on_a_small_maya_window_keeps_the_perch() {
        let window = ScreenRect {
            x: 1314.0,
            y: 837.0,
            width: 320.0,
            height: 326.0,
        };
        let mut session: SessionSnapshot = serde_json::from_value(serde_json::json!({
            "session":"maya-preview","role":"lead","label":"Mesh Preview","status":"capture",
            "target":{"hwnd":42,"rect":window},"spawned_at_ms":1,"updated_at_ms":10
        }))
        .unwrap();
        for status in [
            BuddyStatus::Capture,
            BuddyStatus::Done,
            BuddyStatus::Failed,
            BuddyStatus::Search,
            BuddyStatus::Busy,
        ] {
            session.status = status;
            session.orav_phase =
                (status == BuddyStatus::Busy).then_some(agent_buddy_protocol::OravPhase::Verify);
            let event = NativeOverlayRenderer::session_to_cursor_event_with_slot_and_bounds(
                &session,
                1,
                Some(window),
                1.0,
                0,
            );
            assert_eq!(
                event.space,
                SwarmCursorSpace::WindowNormalized,
                "{status:?}"
            );
            assert!(event.highlight_rect.is_none(), "{status:?}");
            assert!(event.x >= 0.6 && event.y <= 0.12, "{status:?}");
        }
        session.active_interaction = Some(
            serde_json::from_value(serde_json::json!({
                "kind":{"kind":"click","button":"left"},"phase":"begin","target":{"hwnd":42,
                    "rect":{"x":1333,"y":1033,"width":282,"height":51}},
                "started_at_ms":10,"updated_at_ms":11
            }))
            .unwrap(),
        );
        let click = NativeOverlayRenderer::session_to_cursor_event_with_slot_and_bounds(
            &session,
            1,
            Some(window),
            1.0,
            0,
        );
        assert_eq!(click.tool, SwarmCursorTool::Click);
        assert_eq!(click.highlight_rect, Some([1333.0, 1033.0, 282.0, 51.0]));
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
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(1234),
                app: Some("maya".into()),
                ..Default::default()
            }),
            spawned_at_ms: 100,
            updated_at_ms: 120,
        };
        let ev = NativeOverlayRenderer::session_to_cursor_event(&session, 0);
        assert_eq!(ev.agent_id, "rig-1");
        assert_eq!(ev.role.as_deref(), Some("rig"));
        assert_eq!(ev.color.as_deref(), Some(BuddyRole::Rig.spec().primary_hex));
        assert_eq!(ev.mood, Some(SwarmGoopMood::Work));
    }

    #[test]
    fn express_on_an_idle_session_still_gets_a_body() {
        // Only one window keeps the quiet resting companion. A second idle window agent
        // is normally dropped; a live `Express` must keep it on screen.
        let idle = |session: &str, hwnd: u64, updated_at_ms: u64| SessionSnapshot {
            session: session.into(),
            role: BuddyRole::Lead,
            parent: None,
            label: session.into(),
            dcc_type: None,
            status: BuddyStatus::Idle,
            detail: None,
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(hwnd),
                ..Default::default()
            }),
            spawned_at_ms: 0,
            updated_at_ms,
        };
        let snapshot = |sessions: Vec<SessionSnapshot>| DaemonSnapshot {
            protocol_version: 2,
            seq: 1,
            timestamp_ms: 60_000,
            yielded: false,
            aggregate_status: BuddyStatus::Idle,
            active_focus: None,
            sessions,
            recent_events: vec![],
        };

        // Two idle windows: only the most recently updated one rests on screen.
        let quiet = NativeOverlayRenderer::plan_overlay_events_with_resolver(
            &snapshot(vec![idle("resting", 77, 500), idle("quiet", 78, 100)]),
            |_| true,
            |_| None,
        );
        assert!(quiet.contains_key(&77), "the resting companion stays");
        assert!(
            !quiet.contains_key(&78),
            "a second quiet idle window agent must not hold a body"
        );

        // With an expression, the second window gets a body carrying the gesture and bubble.
        let mut expressing = idle("quiet", 78, 100);
        expressing.expression = Some(agent_buddy_protocol::ExpressionState {
            gesture: agent_buddy_protocol::BuddyGesture::Cheer,
            text: Some("ready".into()),
            aim: None,
            started_at_ms: 59_000,
            expires_at_ms: 61_000,
        });
        let planned = NativeOverlayRenderer::plan_overlay_events_with_resolver(
            &snapshot(vec![idle("resting", 77, 500), expressing]),
            |_| true,
            |_| None,
        );
        let ev = &planned[&78][0];
        assert_eq!(
            ev.gesture,
            Some(agent_buddy_protocol::BuddyGesture::Cheer),
            "the gesture must reach the body"
        );
        assert_eq!(ev.bubble.as_deref(), Some("ready"));
        assert_eq!(ev.gesture_age_secs, Some(1.0));
    }

    #[test]
    fn orav_phase_drives_a_body_reaction_without_a_status() {
        // A producer that only emits ORAV frames must still show visible work.
        let mk = |phase: agent_buddy_protocol::OravPhase, ok: Option<bool>| SessionSnapshot {
            session: "orav".into(),
            role: BuddyRole::Lead,
            parent: None,
            label: "Loop".into(),
            dcc_type: None,
            status: BuddyStatus::Idle,
            detail: None,
            progress: None,
            orav_phase: Some(phase),
            orav_ok: ok,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(88),
                ..Default::default()
            }),
            spawned_at_ms: 0,
            updated_at_ms: 0,
        };
        let plan = |s: SessionSnapshot| {
            let snapshot = DaemonSnapshot {
                protocol_version: 2,
                seq: 1,
                timestamp_ms: 1_000,
                yielded: false,
                aggregate_status: BuddyStatus::Idle,
                active_focus: None,
                sessions: vec![s],
                recent_events: vec![],
            };
            NativeOverlayRenderer::plan_overlay_events_with_resolver(&snapshot, |_| true, |_| None)
        };

        use agent_buddy_protocol::OravPhase;
        let observe = plan(mk(OravPhase::Observe, None));
        assert_eq!(observe[&88][0].mood, Some(SwarmGoopMood::Look));
        assert_eq!(observe[&88][0].effect, SwarmCursorEffect::Scan);

        let reflect = plan(mk(OravPhase::Reflect, None));
        assert_eq!(reflect[&88][0].mood, Some(SwarmGoopMood::Work));
        assert_eq!(reflect[&88][0].effect, SwarmCursorEffect::Seek);

        let act = plan(mk(OravPhase::Act, None));
        assert_eq!(act[&88][0].mood, Some(SwarmGoopMood::Work));

        let verified = plan(mk(OravPhase::Verify, Some(true)));
        assert_eq!(verified[&88][0].mood, Some(SwarmGoopMood::Happy));

        let failed = plan(mk(OravPhase::Verify, Some(false)));
        assert_eq!(failed[&88][0].mood, Some(SwarmGoopMood::Warn));
    }

    #[test]
    fn an_express_frame_is_not_mistaken_for_a_silent_background_probe() {
        // `is_silent_background_rpc` suppresses noisy polling probes. An explicit
        // expression must never be swallowed by that filter.
        let mut session = SessionSnapshot {
            session: "probe".into(),
            role: BuddyRole::Lead,
            parent: None,
            label: "Probe".into(),
            dcc_type: None,
            status: BuddyStatus::Busy,
            detail: Some("list_windows".into()),
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: Some(agent_buddy_protocol::ExpressionState {
                gesture: agent_buddy_protocol::BuddyGesture::Attention,
                text: None,
                aim: None,
                started_at_ms: 0,
                expires_at_ms: 5_000,
            }),
            target: None,
            spawned_at_ms: 0,
            updated_at_ms: 0,
        };
        let ev = NativeOverlayRenderer::session_to_cursor_event(&session, 100);
        assert_eq!(
            ev.mood,
            Some(SwarmGoopMood::Work),
            "an explicit expression must defeat the silent-RPC filter"
        );

        session.expression = None;
        let silent = NativeOverlayRenderer::session_to_cursor_event(&session, 100);
        assert_eq!(silent.mood, Some(SwarmGoopMood::Idle));
        assert!(silent.verb.is_none());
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
                expression: None,
                target: None,
                spawned_at_ms: 100,
                updated_at_ms: 100,
            }],
            recent_events: vec![],
        };
        renderer.on_snapshot(&snap);
        assert!(renderer.yield_overlay(None, Duration::from_millis(25)));
        assert!(renderer.yielded_all.load(Ordering::Acquire));
        renderer.restore_overlay();
        assert!(!renderer.yielded_all.load(Ordering::Acquire));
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
        handle
            .push_event(
                serde_json::from_value(serde_json::json!({
                    "agent_id":"yield-test", "x":0.5, "y":0.5, "name":"Test"
                }))
                .unwrap(),
            )
            .unwrap();
        let paint_deadline = Instant::now() + Duration::from_secs(2);
        while !unsafe { IsWindowVisible(overlay_hwnd).as_bool() } && Instant::now() < paint_deadline
        {
            std::thread::sleep(Duration::from_millis(5));
        }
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

    #[test]
    fn planner_consolidates_leads_switches_apps_cleanly_and_returns_to_resting_perch() {
        let maya_session = SessionSnapshot {
            session: "cua-maya".into(),
            role: BuddyRole::Lead,
            parent: None,
            label: "CUA: Maya".into(),
            dcc_type: Some("maya".into()),
            status: BuddyStatus::Idle,
            detail: None,
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(1001),
                app: Some("maya".into()),
                ..Default::default()
            }),
            spawned_at_ms: 100,
            updated_at_ms: 200,
        };
        let blender_session = SessionSnapshot {
            session: "cua-blender".into(),
            role: BuddyRole::Lead,
            parent: None,
            label: "CUA: Blender".into(),
            dcc_type: Some("blender".into()),
            status: BuddyStatus::Busy,
            detail: Some("Modeling".into()),
            progress: Some(0.5),
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(2002),
                app: Some("blender".into()),
                ..Default::default()
            }),
            spawned_at_ms: 300,
            updated_at_ms: 400,
        };
        let idle_sub = SessionSnapshot {
            session: "rig-sub".into(),
            role: BuddyRole::Rig,
            parent: Some("cua-maya".into()),
            label: "Rig Sub".into(),
            dcc_type: Some("maya".into()),
            status: BuddyStatus::Idle,
            detail: None,
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(1001),
                ..Default::default()
            }),
            spawned_at_ms: 150,
            updated_at_ms: 250,
        };

        // 1. Active Blender (hwnd=2002) supersedes idle Maya (hwnd=1001) with zero duplicate Lead bodies
        let snap_active = DaemonSnapshot {
            protocol_version: 2,
            seq: 1,
            timestamp_ms: 400,
            yielded: false,
            aggregate_status: BuddyStatus::Busy,
            active_focus: None,
            sessions: vec![maya_session.clone(), blender_session.clone(), idle_sub],
            recent_events: vec![],
        };
        let planned =
            NativeOverlayRenderer::plan_overlay_events_with_filter(&snap_active, |h| h != 0);
        assert!(
            !planned.contains_key(&1001),
            "old Maya HWND must have zero duplicate/ghost cursors when Blender is active"
        );
        let bl_events = planned
            .get(&2002)
            .expect("Blender HWND has primary companion");
        assert_eq!(bl_events.len(), 1);
        assert_eq!(
            bl_events[0].agent_id,
            NativeOverlayRenderer::lead_agent_id_for_hwnd(2002)
        );
        assert_eq!(bl_events[0].mood, Some(SwarmGoopMood::Work));

        // 1b. When BOTH Maya (1001) and Blender (2002) have active Leads simultaneously,
        // BOTH windows render their own Lead companion in parallel, while duplicate Leads
        // targeting the same window coalesce into 1 Lead!
        let mut maya_active = maya_session.clone();
        maya_active.status = BuddyStatus::Busy;
        maya_active.detail = Some("Rigging".into());
        let mut blender_dup_lead = blender_session.clone();
        blender_dup_lead.session = "gateway-blender".into();
        let snap_parallel = DaemonSnapshot {
            protocol_version: 2,
            seq: 2,
            timestamp_ms: 420,
            yielded: false,
            aggregate_status: BuddyStatus::Busy,
            active_focus: None,
            sessions: vec![maya_active, blender_session.clone(), blender_dup_lead],
            recent_events: vec![],
        };
        let planned_parallel =
            NativeOverlayRenderer::plan_overlay_events_with_filter(&snap_parallel, |h| h != 0);
        assert_eq!(
            planned_parallel.len(),
            2,
            "both active DCC windows must render their Lead companions concurrently"
        );
        assert_eq!(
            planned_parallel.get(&1001).unwrap().len(),
            1,
            "Maya has 1 Lead"
        );
        assert_eq!(
            planned_parallel.get(&2002).unwrap().len(),
            1,
            "duplicate Leads on Blender coalesce into 1 Lead"
        );

        // 2. Once Blender finishes and decays to Idle, primary companion returns to resting perch ("原始状态")
        let mut blender_idle = blender_session;
        blender_idle.status = BuddyStatus::Idle;
        blender_idle.detail = None;
        blender_idle.progress = None;
        blender_idle.updated_at_ms = 500;
        let snap_idle = DaemonSnapshot {
            protocol_version: 2,
            seq: 3,
            timestamp_ms: 500,
            yielded: false,
            aggregate_status: BuddyStatus::Idle,
            active_focus: None,
            sessions: vec![maya_session, blender_idle],
            recent_events: vec![],
        };
        let planned_idle =
            NativeOverlayRenderer::plan_overlay_events_with_filter(&snap_idle, |h| h != 0);
        assert!(!planned_idle.contains_key(&1001));
        let resting = &planned_idle.get(&2002).unwrap()[0];
        assert_eq!(
            resting.agent_id,
            NativeOverlayRenderer::lead_agent_id_for_hwnd(2002)
        );
        assert_eq!(resting.mood, Some(SwarmGoopMood::Idle));
        assert_eq!(resting.detail, None);
        assert_eq!(resting.verb, None);
        assert_eq!(resting.highlight_rect, None);
        assert_eq!(resting.x, RESTING_PERCH_X);
        assert_eq!(resting.y, RESTING_PERCH_Y);
    }

    #[test]
    fn planner_supports_desktop_leader_dispatch_and_stationed_standby_agents() {
        use agent_buddy_protocol::ScreenRect;

        // Stage 1: Master Leader arrives in screen center with zero window agents yet
        let master_lead = SessionSnapshot {
            session: "master-lead".into(),
            role: BuddyRole::Lead,
            parent: None,
            label: "Director".into(),
            dcc_type: None,
            status: BuddyStatus::Search,
            detail: Some("Planning OBS + Blender + Maya".into()),
            progress: Some(0.1),
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: None,
            spawned_at_ms: 100,
            updated_at_ms: 100,
        };
        let snap_center = DaemonSnapshot {
            protocol_version: 2,
            seq: 1,
            timestamp_ms: 150,
            yielded: false,
            aggregate_status: BuddyStatus::Search,
            active_focus: None,
            sessions: vec![master_lead.clone()],
            recent_events: vec![],
        };
        let p_center =
            NativeOverlayRenderer::plan_overlay_events_with_filter(&snap_center, |h| h != 0);
        let d_evs = p_center
            .get(&DESKTOP_STAGE_HWND)
            .expect("desktop stage active");
        assert_eq!(d_evs.len(), 1);
        assert_eq!(d_evs[0].x, DESKTOP_CENTER_STAGE_X);
        assert_eq!(d_evs[0].y, DESKTOP_CENTER_STAGE_Y);
        assert_eq!(d_evs[0].crown, Some(SwarmGoopCrown::Spark));

        // Stage 2: Dispatches OBS Agent (Idle standby on OBS=3003), Blender Agent (Busy on 2002),
        // and Maya Agent (Idle standby on 1001). Master Leader glides to top-center perch!
        let obs_standby = SessionSnapshot {
            session: "obs-agent".into(),
            role: BuddyRole::Lookdev,
            parent: Some("master-lead".into()),
            label: "OBS Recorder".into(),
            dcc_type: Some("obs".into()),
            status: BuddyStatus::Idle,
            detail: Some("REC 待命中".into()),
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(3003),
                rect: Some(ScreenRect {
                    x: 900.0,
                    y: 1400.0,
                    width: 1200.0,
                    height: 500.0,
                }),
                ..Default::default()
            }),
            spawned_at_ms: 400,
            updated_at_ms: 450,
        };
        let blender_busy = SessionSnapshot {
            session: "blender-agent".into(),
            role: BuddyRole::Model,
            parent: Some("master-lead".into()),
            label: "Blender Sculptor".into(),
            dcc_type: Some("blender".into()),
            status: BuddyStatus::Busy,
            detail: Some("Modeling Cyber-Core".into()),
            progress: Some(0.5),
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(2002),
                ..Default::default()
            }),
            spawned_at_ms: 500,
            updated_at_ms: 600,
        };
        let maya_standby = SessionSnapshot {
            session: "maya-agent".into(),
            role: BuddyRole::Rig,
            parent: Some("master-lead".into()),
            label: "Maya Rigger".into(),
            dcc_type: Some("maya".into()),
            status: BuddyStatus::Idle,
            detail: Some("待命接收资产".into()),
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(1001),
                ..Default::default()
            }),
            spawned_at_ms: 550,
            updated_at_ms: 600,
        };
        let snap_multi = DaemonSnapshot {
            protocol_version: 2,
            seq: 2,
            timestamp_ms: 700,
            yielded: false,
            aggregate_status: BuddyStatus::Busy,
            active_focus: None,
            sessions: vec![master_lead, obs_standby, blender_busy, maya_standby],
            recent_events: vec![],
        };
        let p_multi =
            NativeOverlayRenderer::plan_overlay_events_with_filter(&snap_multi, |h| h != 0);
        // Desktop Master Leader glided up to top-center conductor bridge + emitted split-out traveler!
        let d_multi = p_multi.get(&DESKTOP_STAGE_HWND).expect("desktop conductor");
        assert_eq!(d_multi[0].y, DESKTOP_CONDUCTOR_PERCH_Y);
        assert!(
            d_multi
                .iter()
                .any(|e| e.agent_id == "dispatch-travel-obs-agent"),
            "freshly spawned child emits split-out dispatch traveler on Desktop Stage"
        );
        // While its split-out droplet is still in flight (<560ms old), the OBS child is
        // carried by the desktop traveler only, so exactly one body crosses the screen.
        assert!(
            !p_multi.contains_key(&3003),
            "in-flight child must not also appear in its target window"
        );
        // Once landed, every app shows its own stationed agent.
        let mut snap_landed = snap_multi.clone();
        snap_landed.timestamp_ms = 1_200;
        let p_multi =
            NativeOverlayRenderer::plan_overlay_events_with_filter(&snap_landed, |h| h != 0);
        let obs_ev = &p_multi.get(&3003).expect("OBS stationed agent")[0];
        assert_eq!(obs_ev.name.as_deref(), Some("OBS Recorder"));
        assert_eq!(obs_ev.mood, Some(SwarmGoopMood::Idle));
        assert_eq!(obs_ev.detail.as_deref(), Some("REC 待命中"));
        assert!(obs_ev.handoff_from.is_some());
        assert!(
            obs_ev.x.is_nan() && obs_ev.y == 0.0,
            "stationed agent holds its landing spot instead of parking in the header"
        );
        assert_eq!(
            p_multi.get(&2002).expect("Blender active agent")[0].mood,
            Some(SwarmGoopMood::Work)
        );
        assert_eq!(
            p_multi.get(&1001).expect("Maya standby agent")[0]
                .name
                .as_deref(),
            Some("Maya Rigger")
        );
    }

    #[test]
    fn planner_keeps_parent_primary_on_same_window_and_maps_mixed_interactions() {
        use agent_buddy_protocol::{
            InteractionKind, InteractionPhase, InteractionState, ScreenPoint, ScreenRect,
        };
        let blender_hwnd = 2002u64;
        let maya_hwnd = 1001u64;
        let mk = |session: &str,
                  role: BuddyRole,
                  parent: Option<&str>,
                  label: &str,
                  status: BuddyStatus,
                  hwnd: u64,
                  spawned_at_ms: u64,
                  updated_at_ms: u64,
                  inter: Option<InteractionState>| SessionSnapshot {
            session: session.into(),
            role,
            parent: parent.map(str::to_owned),
            label: label.into(),
            dcc_type: Some("blender".into()),
            status,
            detail: Some(label.into()),
            progress: Some(0.5),
            target: Some(TargetRef {
                pid: Some(100),
                hwnd: Some(hwnd),
                app: None,
                rect: Some(ScreenRect {
                    x: 120.0,
                    y: 200.0,
                    width: 140.0,
                    height: 80.0,
                }),
                element_ref: None,
                label: None,
                coord_space: None,
                anchor: None,
            }),
            orav_phase: None,
            orav_ok: None,
            active_interaction: inter,
            expression: None,
            spawned_at_ms,
            updated_at_ms,
        };

        let snapshot = DaemonSnapshot {
            protocol_version: 2,
            seq: 99,
            timestamp_ms: 5000,
            yielded: false,
            aggregate_status: BuddyStatus::Busy,
            active_focus: None,
            sessions: vec![
                // Blender parent (older updated_at) + local LookDev child (newer updated_at + Type interaction!)
                mk(
                    "blender-agent",
                    BuddyRole::Model,
                    Some("director"),
                    "Blender Agent",
                    BuddyStatus::Busy,
                    blender_hwnd,
                    1000,
                    2000,
                    None,
                ),
                mk(
                    "bl-lookdev",
                    BuddyRole::Lookdev,
                    Some("blender-agent"),
                    "LookDev",
                    BuddyStatus::Busy,
                    blender_hwnd,
                    3000,
                    4900,
                    Some(InteractionState {
                        kind: InteractionKind::Type { text_len: 6 },
                        target: TargetRef {
                            hwnd: Some(blender_hwnd),
                            rect: Some(ScreenRect {
                                x: 700.0,
                                y: 300.0,
                                width: 160.0,
                                height: 28.0,
                            }),
                            label: Some("Ctrl+S".into()),
                            ..Default::default()
                        },
                        phase: InteractionPhase::Begin,
                        started_at_ms: 4800,
                        updated_at_ms: 4900,
                    }),
                ),
                // Maya parent (Drag) + Animator child (Scrub) running concurrently!
                mk(
                    "maya-agent",
                    BuddyRole::Rig,
                    Some("director"),
                    "Maya Agent",
                    BuddyStatus::Busy,
                    maya_hwnd,
                    1100,
                    2200,
                    Some(InteractionState {
                        kind: InteractionKind::Drag {
                            from: ScreenPoint {
                                x: 1400.0,
                                y: 500.0,
                            },
                            to: ScreenPoint {
                                x: 1600.0,
                                y: 480.0,
                            },
                        },
                        target: TargetRef {
                            hwnd: Some(maya_hwnd),
                            ..Default::default()
                        },
                        phase: InteractionPhase::Update,
                        started_at_ms: 2100,
                        updated_at_ms: 2200,
                    }),
                ),
                mk(
                    "maya-anim",
                    BuddyRole::Anim,
                    Some("maya-agent"),
                    "Animator",
                    BuddyStatus::Busy,
                    maya_hwnd,
                    3500,
                    4950,
                    Some(InteractionState {
                        kind: InteractionKind::Scrub { value: 0.65 },
                        target: TargetRef {
                            hwnd: Some(maya_hwnd),
                            rect: Some(ScreenRect {
                                x: 1200.0,
                                y: 920.0,
                                width: 320.0,
                                height: 28.0,
                            }),
                            label: Some("Frame 30".into()),
                            ..Default::default()
                        },
                        phase: InteractionPhase::Update,
                        started_at_ms: 4900,
                        updated_at_ms: 4950,
                    }),
                ),
            ],
            recent_events: Vec::new(),
        };

        let planned = NativeOverlayRenderer::plan_overlay_events_with_filter(&snapshot, |_| true);
        let bl = planned.get(&blender_hwnd).expect("blender events");
        assert_eq!(bl.len(), 2, "parent + 1 child on Blender");
        assert_eq!(
            bl[0].name.as_deref(),
            Some("Blender Agent"),
            "local child must never steal primary slot from parent on same window"
        );
        assert_eq!(bl[1].name.as_deref(), Some("LookDev"));
        assert_eq!(bl[1].keys, vec!["Ctrl", "S"]);
        assert!(bl[1].highlight_rect.is_some());
        assert!(bl[1].look_at.is_some());

        let ma = planned.get(&maya_hwnd).expect("maya events");
        assert_eq!(ma.len(), 2, "parent + 1 child on Maya");
        assert_eq!(ma[0].name.as_deref(), Some("Maya Agent"));
        assert!(ma[0].rubber_band_from.is_some());
        assert_eq!(ma[1].name.as_deref(), Some("Animator"));
        assert_eq!(ma[1].tool, SwarmCursorTool::RigAxis);
        assert!(ma[1].highlight_rect.is_some());
    }

    #[cfg(windows)]
    #[test]
    fn windows_overlay_tracks_target_z_order_behind_foreground_window() {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GW_HWNDPREV, GWL_EXSTYLE, GetWindow,
            GetWindowLongW, HWND_TOP, RegisterClassW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow, WNDCLASSW, WS_EX_TOOLWINDOW,
            WS_EX_TOPMOST, WS_POPUP,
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

        let class_name: Vec<u16> = OsStr::new("DCC.Buddy.ZOrderTest")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let title_a: Vec<u16> = OsStr::new("TargetA").encode_wide().chain(Some(0)).collect();
        let title_b: Vec<u16> = OsStr::new("BlockerB")
            .encode_wide()
            .chain(Some(0))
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
        let target_a = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title_a.as_ptr()),
                WS_POPUP,
                50,
                50,
                300,
                220,
                None,
                None,
                Some(hinst.into()),
                None,
            )
        }
        .expect("create target_a");
        let blocker_b = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title_b.as_ptr()),
                WS_POPUP,
                50,
                50,
                300,
                220,
                None,
                None,
                Some(hinst.into()),
                None,
            )
        }
        .expect("create blocker_b");
        unsafe {
            let _ = ShowWindow(target_a, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(blocker_b, SW_SHOWNOACTIVATE);
        }

        let mut handle = SwarmOverlayHandle::start(SwarmOverlayConfig {
            target_window_handle: target_a.0 as usize as u64,
            capture_visible: false,
            export_frame_path: None,
            initial_settings: SwarmOverlaySettings::default(),
        })
        .expect("start overlay on target_a");
        let overlay_hwnd = HWND(handle.overlay_window_handle() as usize as *mut _);

        // Non-topmost target must NOT produce a WS_EX_TOPMOST overlay!
        let ex = unsafe { GetWindowLongW(overlay_hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(
            ex & WS_EX_TOPMOST.0,
            0,
            "overlay attached to normal DCC window must not force WS_EX_TOPMOST"
        );

        // Raise blocker_b to front (simulating user clicking/moving another window in front of target_a)
        unsafe {
            let _ = SetWindowPos(
                blocker_b,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        // Push an active event and let the overlay tick once
        let _ = handle.push_event(SwarmCursorEvent {
            agent_id: "voxy-primary".into(),
            name: Some("Voxy".into()),
            avatar: None,
            color: None,
            window_handle: Some(target_a.0 as usize as u64),
            space: SwarmCursorSpace::WindowNormalized,
            x: 0.5,
            y: 0.5,
            highlight_rect: None,
            zone_rect: None,
            rubber_band_from: None,
            handoff_from: None,
            role: Some("lead".into()),
            tool: SwarmCursorTool::Pointer,
            verb: Some("busy".into()),
            detail: None,
            progress: None,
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
            radius: Some(28.0),
            parent_id: None,
            signal: None,
            keys: Vec::new(),
            gesture: None,
            gesture_age_secs: None,
            bubble: None,
            bubble_age_secs: None,
            ttl_ms: None,
            remove: false,
        });
        let paint_deadline = Instant::now() + Duration::from_secs(2);
        while !unsafe {
            windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(overlay_hwnd).as_bool()
        } && Instant::now() < paint_deadline
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            unsafe {
                windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(overlay_hwnd).as_bool()
            },
            "overlay_hwnd must become visible after push_event"
        );

        // Walk upward (GW_HWNDPREV) from target_a: we must encounter overlay_hwnd BEFORE blocker_b!
        let mut cur = target_a;
        let mut saw_overlay = false;
        let mut saw_blocker_after_overlay = false;
        for _ in 0..256 {
            let Ok(prev) = (unsafe { GetWindow(cur, GW_HWNDPREV) }) else {
                break;
            };
            if prev.0.is_null() {
                break;
            }
            if prev == overlay_hwnd {
                saw_overlay = true;
            } else if prev == blocker_b {
                assert!(
                    saw_overlay,
                    "blocker_b came BEFORE overlay_hwnd upward from target_a — meaning overlay_hwnd floated above blocker_b!"
                );
                saw_blocker_after_overlay = true;
                break;
            }
            cur = prev;
        }
        assert!(saw_overlay, "overlay_hwnd must sit above target_a");
        assert!(
            saw_blocker_after_overlay,
            "blocker_b must sit strictly above overlay_hwnd so foreground windows occlude Buddy"
        );

        handle.stop();
        unsafe {
            let _ = DestroyWindow(target_a);
            let _ = DestroyWindow(blocker_b);
        }
    }

    #[test]
    fn internal_engineering_labels_are_humanized_to_plain_facts() {
        let make = |label: &str, dcc_type: Option<&str>, app: Option<&str>, role: BuddyRole| {
            SessionSnapshot {
                session: label.into(),
                role,
                parent: None,
                label: label.into(),
                dcc_type: dcc_type.map(str::to_owned),
                status: BuddyStatus::Busy,
                detail: None,
                progress: None,
                orav_phase: None,
                orav_ok: None,
                active_interaction: None,
                expression: None,
                target: app.map(|a| TargetRef {
                    app: Some(a.into()),
                    ..Default::default()
                }),
                spawned_at_ms: 0,
                updated_at_ms: 0,
            }
        };

        assert_eq!(
            NativeOverlayRenderer::humanize_session_label(&make(
                "DCCMcpCli",
                Some("maya"),
                None,
                BuddyRole::Lead
            )),
            "Maya"
        );
        assert_eq!(
            NativeOverlayRenderer::humanize_session_label(&make(
                "dccmcp-cli",
                None,
                Some("blender"),
                BuddyRole::Lead
            )),
            "Blender"
        );
        assert_eq!(
            NativeOverlayRenderer::humanize_session_label(&make(
                "DCCMcpGateway",
                Some("gateway"),
                None,
                BuddyRole::Lead
            )),
            "Voxy"
        );
        assert_eq!(
            NativeOverlayRenderer::humanize_session_label(&make(
                "dcc-mcp-gateway",
                None,
                None,
                BuddyRole::Lead
            )),
            "Voxy"
        );
        assert_eq!(
            NativeOverlayRenderer::humanize_session_label(&make(
                "CUA: Autodesk Maya",
                Some("maya"),
                None,
                BuddyRole::Lead
            )),
            "Autodesk Maya"
        );
        assert_eq!(
            NativeOverlayRenderer::humanize_session_label(&make(
                "Blender 建模",
                Some("blender"),
                None,
                BuddyRole::Model
            )),
            "Blender 建模"
        );
        assert_eq!(
            NativeOverlayRenderer::humanize_session_label(&make(
                "主控",
                None,
                Some("intro"),
                BuddyRole::Lead
            )),
            "主控"
        );
        assert_eq!(
            NativeOverlayRenderer::humanize_detail_verb(
                None,
                Some("127.0.0.1:9765"),
                BuddyStatus::Connecting
            )
            .as_deref(),
            Some("connecting")
        );
        assert_eq!(
            NativeOverlayRenderer::humanize_detail_verb(
                None,
                Some("maya.a1b2c3d4.create_poly_cube"),
                BuddyStatus::Busy
            )
            .as_deref(),
            Some("create poly cube")
        );
        assert_eq!(
            NativeOverlayRenderer::humanize_detail_verb(
                None,
                Some("正在调整灯光"),
                BuddyStatus::Busy,
            )
            .as_deref(),
            Some("正在调整灯光")
        );
        // Silent background RPC polling session must not flash `call_batch` / `gate_status`
        let mut rpc_session = make("call_batch", Some("maya"), None, BuddyRole::Lead);
        rpc_session.detail = Some("call_batch".into());
        rpc_session.target = Some(TargetRef {
            hwnd: Some(9001),
            app: Some("maya".into()),
            ..Default::default()
        });
        let ev = NativeOverlayRenderer::session_to_cursor_event(&rpc_session, 0);
        assert_eq!(ev.name.as_deref(), Some("Maya"));
        assert_eq!(ev.verb, None);
        assert_eq!(ev.detail, None);
        assert_eq!(ev.mood, Some(SwarmGoopMood::Idle));
    }

    #[test]
    fn scripted_demo_marker_requires_the_playback_namespace() {
        let session = "demo-0123456789abcdef0123456789abcdef:paint";
        assert!(is_scripted_demo(session, "Demo"));
        assert!(is_scripted_demo(session, "Demo · Paint"));
        assert!(!is_scripted_demo("demo-tool:paint", "Demo"));
        assert!(!is_scripted_demo(session, "Demo: Paint"));

        let mut demo = SessionSnapshot {
            session: session.into(),
            role: BuddyRole::Model,
            parent: None,
            label: "Demo · A very long scripted application label".into(),
            dcc_type: None,
            status: BuddyStatus::Idle,
            detail: Some("Demo · A very long scripted operation detail".into()),
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                app: Some("maya.exe".into()),
                ..Default::default()
            }),
            spawned_at_ms: 0,
            updated_at_ms: 0,
        };
        assert_eq!(
            NativeOverlayRenderer::humanize_session_label(&demo),
            "Demo · Maya"
        );
        let detail = NativeOverlayRenderer::humanize_detail_verb(
            Some(session),
            demo.detail.as_deref(),
            BuddyStatus::Idle,
        )
        .expect("scripted demo detail should be preserved");
        assert!(detail.starts_with("Demo · "));
        assert!(detail.ends_with('…'));
        assert_eq!(detail.chars().count(), 34);

        demo.session = "live-session".into();
        assert_eq!(
            NativeOverlayRenderer::humanize_detail_verb(
                Some(&demo.session),
                demo.detail.as_deref(),
                BuddyStatus::Idle,
            )
            .as_deref(),
            None
        );
    }

    #[test]
    fn window_normalized_coords_resolve_against_live_window_bounds_and_map_semantic_ops() {
        use agent_buddy_protocol::{InteractionPhase, InteractionState};

        let win_bounds = ScreenRect {
            x: 100.0,
            y: 50.0,
            width: 1600.0,
            height: 900.0,
        };
        let norm_target = TargetRef {
            hwnd: Some(4040),
            app: Some("blender".into()),
            rect: Some(ScreenRect {
                x: 0.25,
                y: 0.20,
                width: 0.30,
                height: 0.40,
            }),
            coord_space: Some(CoordSpace::WindowNormalized),
            anchor: Some("viewport".into()),
            label: Some("HeroCube".into()),
            ..Default::default()
        };

        // 1. Direct rect resolution into physical screen pixels
        let (resolved, sp) =
            resolve_target_rect(&norm_target, Some(win_bounds), 1.0).expect("resolved rect");
        assert_eq!(sp, SwarmCursorSpace::ScreenPx);
        assert!((resolved.x - 500.0).abs() < 1e-6);
        assert!((resolved.y - 230.0).abs() < 1e-6);
        assert!((resolved.width - 480.0).abs() < 1e-6);
        assert!((resolved.height - 360.0).abs() < 1e-6);

        // 2. Planner resolves GizmoTransform, MarqueeSelect, and Relay cleanly against mock bounds
        let mk_sess = |id: &str, role: BuddyRole, parent: Option<&str>, kind: InteractionKind| {
            SessionSnapshot {
                session: id.into(),
                role,
                parent: parent.map(str::to_owned),
                label: id.into(),
                dcc_type: Some("blender".into()),
                status: BuddyStatus::Busy,
                detail: Some("Semantic op".into()),
                progress: Some(0.5),
                orav_phase: None,
                orav_ok: None,
                active_interaction: Some(InteractionState {
                    kind,
                    target: norm_target.clone(),
                    phase: InteractionPhase::Update,
                    started_at_ms: 100,
                    updated_at_ms: 200,
                }),
                expression: None,
                target: Some(norm_target.clone()),
                spawned_at_ms: 100,
                updated_at_ms: 200,
            }
        };

        let snapshot = DaemonSnapshot {
            protocol_version: 2,
            seq: 1,
            timestamp_ms: 200,
            yielded: false,
            aggregate_status: BuddyStatus::Busy,
            active_focus: None,
            sessions: vec![
                mk_sess(
                    "model-1",
                    BuddyRole::Model,
                    None,
                    InteractionKind::GizmoTransform {
                        mode: GizmoMode::Rotate,
                        axis: Some("Y".into()),
                        delta: Some("旋转 Y +180°".into()),
                    },
                ),
                mk_sess(
                    "select-sub",
                    BuddyRole::Skin,
                    Some("model-1"),
                    InteractionKind::MarqueeSelect {
                        shape: MarqueeShape::Lasso,
                    },
                ),
                mk_sess(
                    "relay-sub",
                    BuddyRole::Lookdev,
                    Some("model-1"),
                    InteractionKind::Relay {
                        from_app: "blender".into(),
                        to_app: "maya".into(),
                        asset_kind: Some("material".into()),
                    },
                ),
            ],
            recent_events: vec![],
        };

        let planned = NativeOverlayRenderer::plan_overlay_events_with_resolver(
            &snapshot,
            |_| true,
            |_| Some(win_bounds),
        );
        let evs = planned.get(&4040).expect("events on hwnd 4040");
        assert_eq!(evs.len(), 3);

        // GizmoTransform primary
        assert_eq!(evs[0].tool, SwarmCursorTool::Gizmo);
        assert_eq!(evs[0].space, SwarmCursorSpace::ScreenPx);
        assert_eq!(evs[0].highlight_rect, Some([500.0, 230.0, 480.0, 360.0]));
        let gizmo_sig = evs[0].signal.as_ref().expect("gizmo signal");
        assert_eq!(gizmo_sig.modifier.as_deref(), Some("rotate:Y"));
        assert_eq!(gizmo_sig.badge.as_deref(), Some("旋转 Y +180°"));

        // MarqueeSelect sub-agent
        let marquee_ev = evs
            .iter()
            .find(|e| e.tool == SwarmCursorTool::Marquee)
            .expect("marquee event");
        assert_eq!(marquee_ev.space, SwarmCursorSpace::ScreenPx);
        assert_eq!(
            marquee_ev
                .signal
                .as_ref()
                .and_then(|s| s.modifier.as_deref()),
            Some("lasso")
        );

        // Relay sub-agent
        let relay_ev = evs
            .iter()
            .find(|e| e.tool == SwarmCursorTool::Relay)
            .expect("relay event");
        assert_eq!(relay_ev.space, SwarmCursorSpace::ScreenPx);
        assert!(relay_ev.rubber_band_from.is_some());
        assert_eq!(
            relay_ev.signal.as_ref().and_then(|s| s.badge.as_deref()),
            Some("Blender → Maya · material")
        );
    }

    #[test]
    fn pid_only_target_anchors_to_resolved_window_instead_of_desktop_stage() {
        let win_bounds = ScreenRect {
            x: 120.0,
            y: 80.0,
            width: 1440.0,
            height: 900.0,
        };
        let pid_bound_lead = SessionSnapshot {
            session: "blender-lead".into(),
            label: "Blender".into(),
            dcc_type: Some("blender".into()),
            role: BuddyRole::Lead,
            parent: None,
            status: BuddyStatus::Busy,
            orav_phase: None,
            orav_ok: None,
            detail: Some("Rigify generate".into()),
            progress: Some(0.5),
            target: Some(TargetRef {
                app: Some("blender".into()),
                pid: Some(47684),
                hwnd: None,
                ..Default::default()
            }),
            active_interaction: None,
            expression: None,
            spawned_at_ms: 1_000,
            updated_at_ms: 2_000,
        };
        let pid_bound_specialist = SessionSnapshot {
            session: "maya-rig".into(),
            label: "Maya Rig".into(),
            dcc_type: Some("maya".into()),
            role: BuddyRole::Rig,
            parent: None,
            status: BuddyStatus::Busy,
            orav_phase: None,
            orav_ok: None,
            detail: Some("Bind skin".into()),
            progress: Some(0.4),
            target: Some(TargetRef {
                app: Some("maya".into()),
                pid: Some(50892),
                hwnd: Some(99999), // stale/destroyed HWND should recover via PID
                ..Default::default()
            }),
            active_interaction: None,
            expression: None,
            spawned_at_ms: 1_000,
            updated_at_ms: 2_100,
        };
        let snapshot = DaemonSnapshot {
            protocol_version: agent_buddy_protocol::PROTOCOL_VERSION,
            seq: 1,
            timestamp_ms: 2_500,
            aggregate_status: BuddyStatus::Busy,
            active_focus: Some(TargetRef {
                app: Some("blender".into()),
                pid: Some(47684),
                hwnd: None,
                ..Default::default()
            }),
            yielded: false,
            sessions: vec![pid_bound_lead, pid_bound_specialist],
            recent_events: vec![],
        };

        let mut pid_lookups = 0usize;
        let planned = NativeOverlayRenderer::plan_owned_overlay_with_pid_resolver(
            &snapshot,
            &HashSet::new(),
            |hwnd| hwnd == 0x14122C || hwnd == 0x191306,
            |_| Some(win_bounds),
            |pid| {
                pid_lookups += 1;
                match pid {
                    47684 => Some(0x14122C),
                    50892 => Some(0x191306),
                    _ => None,
                }
            },
        );

        assert!(
            !planned.contains_key(&DESKTOP_STAGE_HWND),
            "PID-bound sessions must anchor to their resolved windows, not desktop stage"
        );
        assert!(planned.contains_key(&0x14122C), "Blender PID anchored");
        assert!(
            planned.contains_key(&0x191306),
            "Maya stale HWND recovered via PID"
        );
        // PID 47684 appeared in both active_focus and session, but cache ensures one lookup per PID.
        assert_eq!(pid_lookups, 2);
    }

    #[test]
    fn resting_cue_aim_keeps_screen_point_space() {
        use agent_buddy_protocol::{BuddyGesture, CoordSpace, ExpressionState};
        let session = SessionSnapshot {
            session: "lead".into(),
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
            expression: Some(ExpressionState {
                gesture: BuddyGesture::Wave,
                text: None,
                aim: Some(TargetRef {
                    rect: Some(ScreenRect {
                        x: 1240.0,
                        y: 380.0,
                        width: 0.0,
                        height: 0.0,
                    }),
                    coord_space: Some(CoordSpace::ScreenPhysical),
                    ..Default::default()
                }),
                started_at_ms: 0,
                expires_at_ms: 5_000,
            }),
            target: None,
            spawned_at_ms: 0,
            updated_at_ms: 0,
        };
        let ev = NativeOverlayRenderer::session_to_cursor_event(&session, 100);
        assert_eq!(
            ev.look_at_space,
            Some(SwarmCursorSpace::ScreenPx),
            "a screen-point aim must not inherit the normalized resting body space"
        );
        assert_eq!(ev.look_at, Some([1240.0, 380.0]));
    }

    #[test]
    fn resting_cue_aim_uses_supplied_window_rect_and_dpi() {
        use agent_buddy_protocol::{BuddyGesture, CoordSpace, ExpressionState};
        // A resting window agent with a ScreenLogical aim must apply the same DPI scale as the
        // active path; a WindowNormalized aim must be projected against the real window bounds,
        // while the resolved look_at_space stays independent of the normalized resting body.
        let make_session = |space: CoordSpace, x: f64, y: f64| SessionSnapshot {
            session: "lead".into(),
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
            expression: Some(ExpressionState {
                gesture: BuddyGesture::Wave,
                text: None,
                aim: Some(TargetRef {
                    rect: Some(ScreenRect {
                        x,
                        y,
                        width: 0.0,
                        height: 0.0,
                    }),
                    coord_space: Some(space),
                    ..Default::default()
                }),
                started_at_ms: 0,
                expires_at_ms: 5_000,
            }),
            target: None,
            spawned_at_ms: 0,
            updated_at_ms: 0,
        };
        let window = ScreenRect {
            x: 100.0,
            y: 200.0,
            width: 800.0,
            height: 600.0,
        };

        // ScreenLogical at 144 DPI (scale 1.5) -> [150, 150] in screen px.
        let logical = NativeOverlayRenderer::session_to_cursor_event_with_slot_and_bounds(
            &make_session(CoordSpace::ScreenLogical, 100.0, 100.0),
            1,
            Some(window),
            1.5,
            100,
        );
        assert_eq!(logical.look_at_space, Some(SwarmCursorSpace::ScreenPx));
        assert_eq!(logical.look_at, Some([150.0, 150.0]));

        // WindowNormalized (0.5, 0.5) against the window rect -> [500, 500] screen px.
        let normalized = NativeOverlayRenderer::session_to_cursor_event_with_slot_and_bounds(
            &make_session(CoordSpace::WindowNormalized, 0.5, 0.5),
            1,
            Some(window),
            1.5,
            100,
        );
        assert_eq!(normalized.look_at_space, Some(SwarmCursorSpace::ScreenPx));
        assert_eq!(normalized.look_at, Some([500.0, 500.0]));

        // Desktop origin (0,0) remains a valid aim and must not be dropped as absent.
        let origin = NativeOverlayRenderer::session_to_cursor_event_with_slot_and_bounds(
            &make_session(CoordSpace::ScreenPhysical, 0.0, 0.0),
            1,
            Some(window),
            1.5,
            100,
        );
        assert_eq!(origin.look_at, Some([0.0, 0.0]));
    }

    #[test]
    fn desktop_cue_survives_work_election_of_a_newer_idle_lead() {
        use agent_buddy_protocol::{BuddyGesture, ExpressionState};
        // Two idle desktop leads: the newer one wins the body election, but the older one's
        // live Wave cue must still be carried by the single desktop body.
        let idle = |session: &str, updated_at_ms: u64| SessionSnapshot {
            session: session.into(),
            role: BuddyRole::Lead,
            parent: None,
            label: session.into(),
            dcc_type: None,
            status: BuddyStatus::Idle,
            detail: None,
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: None,
            spawned_at_ms: 0,
            updated_at_ms,
        };
        let mut older = idle("older", 10);
        older.expression = Some(ExpressionState {
            gesture: BuddyGesture::Wave,
            text: Some("hello".into()),
            aim: None,
            started_at_ms: 0,
            expires_at_ms: 60_000,
        });
        let newer = idle("newer", 20);
        let snapshot = DaemonSnapshot {
            protocol_version: 2,
            seq: 1,
            timestamp_ms: 1_000,
            yielded: false,
            aggregate_status: BuddyStatus::Idle,
            active_focus: None,
            sessions: vec![older, newer],
            recent_events: vec![],
        };
        let plan =
            NativeOverlayRenderer::plan_overlay_events_with_resolver(&snapshot, |_| true, |_| None);
        let desktop = plan
            .get(&DESKTOP_STAGE_HWND)
            .and_then(|events| events.first())
            .expect("a single desktop body");
        assert_eq!(
            desktop.gesture,
            Some(BuddyGesture::Wave),
            "the older lead's cue must not be discarded by the work election"
        );
        assert_eq!(desktop.bubble.as_deref(), Some("hello"));
    }

    #[test]
    fn waiting_specialist_perches_and_ignores_retained_polling_detail() {
        let session = SessionSnapshot {
            session: "code-1".into(),
            role: BuddyRole::Code,
            parent: None,
            label: "Code".into(),
            dcc_type: Some("blender".into()),
            status: BuddyStatus::Waiting,
            detail: Some("get_state".into()),
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target: Some(TargetRef {
                hwnd: Some(42),
                element_ref: Some("btn".into()),
                rect: Some(ScreenRect {
                    x: 100.0,
                    y: 200.0,
                    width: 80.0,
                    height: 30.0,
                }),
                coord_space: Some(CoordSpace::ScreenPhysical),
                ..TargetRef::default()
            }),
            spawned_at_ms: 0,
            updated_at_ms: 100,
        };
        let event = NativeOverlayRenderer::session_to_cursor_event(&session, 100);
        assert!(event.x.is_finite() && event.y.is_finite());
        assert_eq!((event.x, event.y), (0.90, 0.08));
        assert_eq!(event.mood, Some(SwarmGoopMood::Shy));
        assert_eq!(event.verb.as_deref(), Some("Waiting for your input"));
        assert!(event.signal.is_some());
    }
}

#[cfg(all(test, windows))]
mod owned_layout_tests;
