//! One deadline per presentation, independent of event arrival and draw time.
//! Adapts frame cadence and visual quality to local/remote sessions and live CPU budget.
//! Never changes the machine-wide timer resolution.
use super::super::goop::RenderQuality;
use super::super::motion::HZ;
use super::super::state::MotionDemand;
use super::WM_SWARM_WAKE;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetSystemMetrics, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
    PM_REMOVE, PeekMessageW, QS_ALLINPUT, SM_REMOTECONTROL, SM_REMOTESESSION, TranslateMessage,
    WM_QUIT,
};
use windows::core::PCWSTR;

const PERIOD: Duration = Duration::from_nanos(1_000_000_000 / HZ as u64);
const INTERVAL_30_FPS: Duration = Duration::from_nanos(1_000_000_000 / 30);
const INTERVAL_20_FPS: Duration = Duration::from_millis(50);
const INTERVAL_12_FPS: Duration = Duration::from_millis(80);
const INTERVAL_8_FPS: Duration = Duration::from_millis(125);
const INTERVAL_HIDDEN: Duration = Duration::from_millis(125);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PerfMode {
    Auto,
    High,
    Balanced,
    Remote,
    Low,
}

impl PerfMode {
    pub(super) fn parse(raw: Option<&str>) -> Self {
        match raw
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "high" | "60" | "full" => Self::High,
            "balanced" | "30" => Self::Balanced,
            "remote" | "rdp" => Self::Remote,
            "low" | "20" | "eco" => Self::Low,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum PerfTier {
    Full60,
    Smooth30,
    Lean20,
    Reduced,
}

impl PerfTier {
    fn nominal_interval(self) -> Duration {
        match self {
            Self::Full60 => PERIOD,
            Self::Smooth30 => INTERVAL_30_FPS,
            Self::Lean20 => INTERVAL_20_FPS,
            Self::Reduced => Duration::from_millis(100),
        }
    }

    fn down(self) -> Self {
        match self {
            Self::Full60 => Self::Smooth30,
            Self::Smooth30 => Self::Lean20,
            Self::Lean20 | Self::Reduced => self,
        }
    }

    fn up(self) -> Self {
        match self {
            Self::Lean20 => Self::Smooth30,
            Self::Smooth30 => Self::Full60,
            Self::Full60 | Self::Reduced => self,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EnvironmentProfile {
    pub is_remote_session: bool,
    pub mode: PerfMode,
    pub max_fps: Option<u32>,
}

impl EnvironmentProfile {
    pub(super) fn detect() -> Self {
        let remote_metric = unsafe {
            GetSystemMetrics(SM_REMOTESESSION) != 0 || GetSystemMetrics(SM_REMOTECONTROL) != 0
        };
        let remote_env = std::env::var("SESSIONNAME")
            .ok()
            .is_some_and(|v| v.to_ascii_uppercase().starts_with("RDP-"));
        let mode_raw = agent_buddy_protocol::config_env("AGENT_BUDDY_PERF_MODE")
            .or_else(|| agent_buddy_protocol::config_env("DCC_BUDDY_PERF_MODE"));
        let max_fps_raw = agent_buddy_protocol::config_env("AGENT_BUDDY_MAX_FPS")
            .or_else(|| agent_buddy_protocol::config_env("DCC_BUDDY_MAX_FPS"));
        let max_fps = max_fps_raw
            .and_then(|s| s.trim().parse::<u32>().ok())
            .map(|fps| fps.clamp(10, 60));
        Self {
            is_remote_session: remote_metric || remote_env,
            mode: PerfMode::parse(mode_raw.as_deref()),
            max_fps,
        }
    }

    pub(super) fn ceiling_tier(self, reduced_motion: bool) -> PerfTier {
        if reduced_motion {
            return PerfTier::Reduced;
        }
        match self.mode {
            PerfMode::High => PerfTier::Full60,
            PerfMode::Balanced | PerfMode::Remote => PerfTier::Smooth30,
            PerfMode::Low => PerfTier::Lean20,
            PerfMode::Auto => {
                if self.is_remote_session {
                    PerfTier::Smooth30
                } else {
                    PerfTier::Full60
                }
            }
        }
    }
}

pub(super) struct PerfGovernor {
    profile: EnvironmentProfile,
    tier: PerfTier,
    ceiling: PerfTier,
    ewma_work_ms: f32,
    recent_over: u8,
    over_streak: u8,
    under_since: Option<Instant>,
}

impl PerfGovernor {
    pub(super) fn new(profile: EnvironmentProfile, reduced_motion: bool) -> Self {
        let ceiling = profile.ceiling_tier(reduced_motion);
        Self {
            profile,
            tier: ceiling,
            ceiling,
            ewma_work_ms: 2.0,
            recent_over: 0,
            over_streak: 0,
            under_since: None,
        }
    }

    pub(super) fn set_reduced_motion(&mut self, reduced_motion: bool) {
        let new_ceiling = self.profile.ceiling_tier(reduced_motion);
        self.ceiling = new_ceiling;
        if reduced_motion {
            self.tier = PerfTier::Reduced;
        } else if self.tier == PerfTier::Reduced || self.tier < self.ceiling {
            self.tier = self.ceiling;
        }
    }

    pub(super) fn tier(&self) -> PerfTier {
        self.tier
    }

    pub(super) fn min_burst_interval(&self) -> Duration {
        let mut interval = self.tier.nominal_interval();
        if let Some(cap_fps) = self.profile.max_fps {
            let cap_interval = Duration::from_nanos(1_000_000_000 / u64::from(cap_fps.max(1)));
            interval = interval.max(cap_interval);
        }
        interval
    }

    pub(super) fn note_idle_pause(&mut self, idle_for: Duration) {
        if self.tier == PerfTier::Reduced || self.ceiling == PerfTier::Reduced {
            return;
        }
        if idle_for >= Duration::from_secs(4) && self.tier > self.ceiling {
            self.tier = self.ceiling;
            self.over_streak = 0;
            self.recent_over = 0;
            self.under_since = None;
            self.ewma_work_ms = 2.0;
        }
    }

    pub(super) fn record_frame(&mut self, work: Duration, now: Instant, is_burst: bool) {
        if self.tier == PerfTier::Reduced || self.ceiling == PerfTier::Reduced {
            return;
        }
        let work_ms = work.as_secs_f32() * 1000.0;
        self.ewma_work_ms = self.ewma_work_ms * 0.80 + work_ms * 0.20;
        if is_burst {
            let budget_ms = self.tier.nominal_interval().as_secs_f32() * 1000.0;
            let over = work_ms > budget_ms;
            self.recent_over = (self.recent_over << 1) | u8::from(over);
            let overloaded =
                self.ewma_work_ms > budget_ms * 0.72 || self.recent_over.count_ones() >= 4;

            if overloaded {
                self.over_streak = self.over_streak.saturating_add(1);
                self.under_since = None;
                if self.over_streak >= 8 {
                    let next = self.tier.down();
                    if next != self.tier {
                        self.tier = next;
                        self.over_streak = 0;
                        self.recent_over = 0;
                        self.ewma_work_ms =
                            work_ms.min(next.nominal_interval().as_secs_f32() * 500.0);
                    }
                }
                return;
            }
            self.over_streak = 0;
        }

        if self.tier > self.ceiling {
            let higher = self.tier.up();
            let higher_budget_ms = higher.nominal_interval().as_secs_f32() * 1000.0;
            if self.ewma_work_ms < higher_budget_ms * 0.45 {
                let start = self.under_since.get_or_insert(now);
                if now.saturating_duration_since(*start) >= Duration::from_secs(4) {
                    self.tier = higher;
                    self.under_since = None;
                    self.recent_over = 0;
                }
            } else {
                self.under_since = None;
            }
        }
    }

    pub(super) fn target_interval(
        &self,
        demand: MotionDemand,
        foreground: bool,
        reduced_motion: bool,
    ) -> Duration {
        let mut interval = if reduced_motion || self.tier == PerfTier::Reduced {
            match demand {
                MotionDemand::Burst => Duration::from_millis(100),
                MotionDemand::Ambient | MotionDemand::Quiescent => Duration::from_millis(160),
            }
        } else if !foreground {
            match demand {
                MotionDemand::Burst => INTERVAL_20_FPS,
                MotionDemand::Ambient => INTERVAL_12_FPS,
                MotionDemand::Quiescent => Duration::from_millis(150),
            }
        } else {
            match (self.tier, demand) {
                (PerfTier::Full60, MotionDemand::Burst) => PERIOD,
                (PerfTier::Full60, MotionDemand::Ambient) => INTERVAL_30_FPS,
                (PerfTier::Full60, MotionDemand::Quiescent) => INTERVAL_8_FPS,
                (PerfTier::Smooth30, MotionDemand::Burst) => INTERVAL_30_FPS,
                (PerfTier::Smooth30, MotionDemand::Ambient) => INTERVAL_20_FPS,
                (PerfTier::Smooth30, MotionDemand::Quiescent) => Duration::from_millis(140),
                (PerfTier::Lean20, MotionDemand::Burst) => INTERVAL_20_FPS,
                (PerfTier::Lean20, MotionDemand::Ambient) => INTERVAL_12_FPS,
                (PerfTier::Lean20, MotionDemand::Quiescent) => Duration::from_millis(160),
                (PerfTier::Reduced, _) => Duration::from_millis(160),
            }
        };
        if let Some(cap_fps) = self.profile.max_fps {
            let cap_interval = Duration::from_nanos(1_000_000_000 / u64::from(cap_fps.max(1)));
            interval = interval.max(cap_interval);
        }
        interval
    }

    pub(super) fn render_quality(&self, active_count: usize) -> RenderQuality {
        let is_remote = self.profile.is_remote_session || self.profile.mode == PerfMode::Remote;
        match self.tier {
            PerfTier::Full60 if !is_remote && active_count <= 8 => RenderQuality::full(),
            PerfTier::Full60 | PerfTier::Smooth30 => RenderQuality {
                particles_scale: if is_remote { 0.35 } else { 0.55 },
                motion_blur_enabled: !is_remote && active_count <= 6,
                breathing_border_hz: if is_remote { 0 } else { 12 },
                ambient_glow: !is_remote,
            },
            PerfTier::Lean20 | PerfTier::Reduced => RenderQuality {
                particles_scale: 0.0,
                motion_blur_enabled: false,
                breathing_border_hz: 0,
                ambient_glow: false,
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(super) enum Rate {
    Hidden,
    Background,
    Normal,
    Personal,
}

impl Rate {
    #[allow(dead_code)]
    pub(super) fn visible(personal: bool, foreground: bool, reduced: bool) -> Self {
        if !personal {
            Self::Normal
        } else if reduced || !foreground {
            Self::Background
        } else {
            Self::Personal
        }
    }

    #[allow(dead_code)]
    fn interval(self) -> Duration {
        match self {
            Self::Personal => PERIOD,
            Self::Normal => Duration::from_millis(16),
            Self::Background => INTERVAL_20_FPS,
            Self::Hidden => INTERVAL_HIDDEN,
        }
    }
}

pub(super) struct Clock {
    timer: Option<HANDLE>,
    deadline: Instant,
    interval: Duration,
}

impl Clock {
    pub(super) fn new() -> Self {
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        }
        .ok();
        Self {
            timer,
            deadline: Instant::now(),
            interval: INTERVAL_30_FPS,
        }
    }

    pub(super) fn due(&self) -> bool {
        Instant::now() >= self.deadline
    }

    pub(super) fn schedule_interval(&mut self, interval: Duration, now: Instant) {
        self.deadline = next_interval_deadline(self.deadline, now, self.interval, interval);
        self.interval = interval;
    }

    pub(super) fn schedule_hidden(&mut self, now: Instant) {
        self.schedule_interval(INTERVAL_HIDDEN, now);
    }

    // Handle input, shutdown and yield requests even between animation ticks.
    // A coarse message wait also works on systems without high-res timers.
    pub(super) fn wait(&self) -> bool {
        let mut msg = MSG::default();
        loop {
            if unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
                if msg.message == WM_QUIT {
                    return false;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if msg.message == WM_SWARM_WAKE {
                    return true;
                }
                continue;
            }

            let Some(remaining) = self.deadline.checked_duration_since(Instant::now()) else {
                return true;
            };
            let timeout = remaining.as_millis() as u32 + 1;
            let due = -(remaining.as_nanos().div_ceil(100).max(1) as i64);
            // Arm high-res timer for all active 25..60 FPS cadences (not only Personal),
            // avoiding Windows' 15.6ms coarse timer quantization to ~32 FPS.
            let armed = self.timer.filter(|&handle| {
                self.interval <= Duration::from_millis(40)
                    && unsafe { SetWaitableTimer(handle, &due, 0, None, None, false) }.is_ok()
            });
            let result = unsafe {
                MsgWaitForMultipleObjectsEx(
                    armed.as_ref().map(std::slice::from_ref),
                    timeout,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            };
            if result == WAIT_FAILED {
                return false;
            }
        }
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        if let Some(timer) = self.timer {
            unsafe {
                let _ = CloseHandle(timer);
            }
        }
    }
}

fn next_interval_deadline(
    previous: Instant,
    now: Instant,
    old_interval: Duration,
    interval: Duration,
) -> Instant {
    if old_interval != interval {
        now + interval
    } else if now < previous {
        previous
    } else {
        // Skip missed ticks instead of queuing bursts or accumulating paint time.
        let late = now.duration_since(previous).as_nanos() % interval.as_nanos().max(1);
        now + interval - Duration::from_nanos(late as u64)
    }
}

#[allow(dead_code)]
fn next_deadline(previous: Instant, now: Instant, old: Rate, rate: Rate) -> Instant {
    next_interval_deadline(previous, now, old.interval(), rate.interval())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_deadlines_dont_drift_or_restart_on_progress() {
        let start = Instant::now();
        let next = |now| next_deadline(start, now, Rate::Personal, Rate::Personal);
        assert_eq!(next(start - Duration::from_millis(1)), start);
        assert_eq!(next(start + Duration::from_millis(4)), start + PERIOD);
        assert_eq!(next(start + Duration::from_millis(60)), start + PERIOD * 4);
        assert!(Rate::visible(true, true, false) == Rate::Personal);
        assert!(Rate::visible(true, false, false) == Rate::Background);
        assert!(Rate::visible(true, true, true) == Rate::Background);
        assert!(Rate::visible(false, true, false) == Rate::Normal);
    }

    #[test]
    fn perf_governor_downshifts_on_overload_and_recovers_when_idle_headroom_returns() {
        let t0 = Instant::now();
        let profile = EnvironmentProfile {
            is_remote_session: false,
            mode: PerfMode::Auto,
            max_fps: None,
        };
        let mut gov = PerfGovernor::new(profile, false);
        assert_eq!(gov.tier(), PerfTier::Full60);

        for i in 0..14 {
            gov.record_frame(
                Duration::from_millis(20),
                t0 + Duration::from_millis(i * 16),
                true,
            );
        }
        assert_eq!(gov.tier(), PerfTier::Smooth30);

        // Sustained fast Ambient frames (< 45% of 16.6ms) for >= 4s also upshift back to Full60
        let t_recover = t0 + Duration::from_secs(1);
        for i in 0..160 {
            gov.record_frame(
                Duration::from_millis(2),
                t_recover + Duration::from_millis(i * 33),
                false,
            );
        }
        assert_eq!(gov.tier(), PerfTier::Full60);

        // Overload again then recover cleanly after a >= 4s idle pause
        for i in 0..14 {
            gov.record_frame(
                Duration::from_millis(20),
                t_recover + Duration::from_secs(8) + Duration::from_millis(i * 16),
                true,
            );
        }
        assert_eq!(gov.tier(), PerfTier::Smooth30);
        gov.note_idle_pause(Duration::from_secs(5));
        assert_eq!(gov.tier(), PerfTier::Full60);
    }

    #[test]
    fn remote_session_caps_to_smooth30_and_trimmed_quality() {
        let profile = EnvironmentProfile {
            is_remote_session: true,
            mode: PerfMode::Auto,
            max_fps: None,
        };
        let gov = PerfGovernor::new(profile, false);
        assert_eq!(gov.tier(), PerfTier::Smooth30);
        let q = gov.render_quality(2);
        assert!(!q.motion_blur_enabled);
        assert!(!q.ambient_glow);
        assert_eq!(q.breathing_border_hz, 0);
        assert!(q.particles_scale < 0.5);
        assert_eq!(
            gov.target_interval(MotionDemand::Burst, true, false),
            INTERVAL_30_FPS
        );
    }
}
