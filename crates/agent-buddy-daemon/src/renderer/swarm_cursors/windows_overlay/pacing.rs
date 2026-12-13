//! One deadline per presentation, independent of event arrival and draw time.
//! Never change the machine-wide timer resolution.
use super::super::motion::HZ;
use super::WM_SWARM_WAKE;
use agent_buddy_protocol::skin::{MAX_MAX_FPS, MIN_MAX_FPS, SwarmPerformanceTier};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, TranslateMessage, WM_QUIT,
};
use windows::core::PCWSTR;

const PERIOD: Duration = Duration::from_nanos(1_000_000_000 / HZ as u64);
const HIGH_RES_TIMER_THRESHOLD: Duration = Duration::from_millis(17);
const HIDDEN_INTERVAL: Duration = Duration::from_millis(125);
const STATIC_INTERVAL: Duration = Duration::from_millis(250);
const REDUCED_ACTIVE_FG_INTERVAL: Duration = Duration::from_millis(66);
const REDUCED_ACTIVE_BG_INTERVAL: Duration = Duration::from_millis(100);
const REDUCED_STATIONARY_INTERVAL: Duration = Duration::from_millis(250);
const HIGH_ACTIVE_NORMAL_INTERVAL: Duration = Duration::from_millis(16);
const HIGH_BACKGROUND_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FramePace {
    pub(super) effective_tier: SwarmPerformanceTier,
    pub(super) interval: Duration,
}

impl FramePace {
    pub(super) fn hidden() -> Self {
        Self {
            effective_tier: SwarmPerformanceTier::Static,
            interval: HIDDEN_INTERVAL,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve(
        personal: bool,
        foreground: bool,
        reduced_motion: bool,
        remote_session: bool,
        requested_tier: SwarmPerformanceTier,
        max_fps: Option<u8>,
        has_active_motion: bool,
    ) -> Self {
        let effective_tier = resolve_effective_tier(requested_tier, reduced_motion, remote_session);
        let base_interval = match effective_tier {
            SwarmPerformanceTier::Static => STATIC_INTERVAL,
            SwarmPerformanceTier::Reduced => {
                if !has_active_motion {
                    REDUCED_STATIONARY_INTERVAL
                } else if foreground {
                    REDUCED_ACTIVE_FG_INTERVAL
                } else {
                    REDUCED_ACTIVE_BG_INTERVAL
                }
            }
            SwarmPerformanceTier::High => {
                if !foreground || !has_active_motion {
                    HIGH_BACKGROUND_INTERVAL
                } else if personal {
                    PERIOD
                } else {
                    HIGH_ACTIVE_NORMAL_INTERVAL
                }
            }
            SwarmPerformanceTier::Auto => {
                unreachable!("resolve_effective_tier never leaves Auto unresolved")
            }
        };
        let interval = clamp_interval_by_max_fps(base_interval, max_fps);
        Self {
            effective_tier,
            interval,
        }
    }
}

pub(super) fn resolve_effective_tier(
    requested_tier: SwarmPerformanceTier,
    reduced_motion: bool,
    remote_session: bool,
) -> SwarmPerformanceTier {
    match requested_tier {
        SwarmPerformanceTier::Auto => {
            if remote_session || reduced_motion {
                SwarmPerformanceTier::Reduced
            } else {
                SwarmPerformanceTier::High
            }
        }
        explicit => explicit,
    }
}

pub(super) fn max_fps_interval(max_fps: Option<u8>) -> Option<Duration> {
    let fps = max_fps?;
    let clamped_fps = fps.clamp(MIN_MAX_FPS, MAX_MAX_FPS);
    Some(Duration::from_secs_f64(1.0 / f64::from(clamped_fps)))
}

fn clamp_interval_by_max_fps(interval: Duration, max_fps: Option<u8>) -> Duration {
    match max_fps_interval(max_fps) {
        Some(min_interval) => interval.max(min_interval),
        None => interval,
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
            interval: HIGH_ACTIVE_NORMAL_INTERVAL,
        }
    }

    pub(super) fn due(&self) -> bool {
        Instant::now() >= self.deadline
    }

    pub(super) fn schedule_pace(&mut self, pace: FramePace, now: Instant) {
        self.deadline = next_deadline(self.deadline, now, self.interval, pace.interval);
        self.interval = pace.interval;
    }

    pub(super) fn schedule_deadline(&mut self, deadline: Instant, interval: Duration) {
        self.deadline = deadline;
        self.interval = interval;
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
            let armed = self.timer.filter(|&handle| {
                self.interval <= HIGH_RES_TIMER_THRESHOLD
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

fn next_deadline(previous: Instant, now: Instant, old: Duration, interval: Duration) -> Instant {
    if old != interval {
        now + interval
    } else if now < previous {
        previous
    } else {
        // Skip missed ticks instead of queuing bursts or accumulating paint time.
        let late = now.duration_since(previous).as_nanos() % interval.as_nanos();
        now + interval - Duration::from_nanos(late as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_deadlines_dont_drift_or_restart_on_progress() {
        let start = Instant::now();
        let next = |now| next_deadline(start, now, PERIOD, PERIOD);
        assert_eq!(next(start - Duration::from_millis(1)), start);
        assert_eq!(next(start + Duration::from_millis(4)), start + PERIOD);
        assert_eq!(next(start + Duration::from_millis(60)), start + PERIOD * 4);
    }

    #[test]
    fn adaptive_frame_pace_handles_remote_reduced_static_and_max_fps() {
        // Local foreground active Auto -> High (~16.67ms personal / 16ms default)
        let local_personal = FramePace::resolve(
            true,
            true,
            false,
            false,
            SwarmPerformanceTier::Auto,
            None,
            true,
        );
        assert_eq!(local_personal.effective_tier, SwarmPerformanceTier::High);
        assert_eq!(local_personal.interval, PERIOD);

        let local_skin = FramePace::resolve(
            false,
            true,
            false,
            false,
            SwarmPerformanceTier::Auto,
            None,
            true,
        );
        assert_eq!(local_skin.effective_tier, SwarmPerformanceTier::High);
        assert_eq!(local_skin.interval, HIGH_ACTIVE_NORMAL_INTERVAL);

        // Local background or stationary drops to 50ms (20 FPS)
        let stationary_high = FramePace::resolve(
            true,
            true,
            false,
            false,
            SwarmPerformanceTier::High,
            None,
            false,
        );
        assert_eq!(stationary_high.interval, HIGH_BACKGROUND_INTERVAL);

        // Remote Desktop session in Auto mode steps down to Reduced (~15/10/4 FPS)
        let rdp_active_fg = FramePace::resolve(
            false,
            true,
            false,
            true,
            SwarmPerformanceTier::Auto,
            None,
            true,
        );
        assert_eq!(rdp_active_fg.effective_tier, SwarmPerformanceTier::Reduced);
        assert_eq!(rdp_active_fg.interval, REDUCED_ACTIVE_FG_INTERVAL);

        let rdp_active_bg = FramePace::resolve(
            false,
            false,
            false,
            true,
            SwarmPerformanceTier::Auto,
            None,
            true,
        );
        assert_eq!(rdp_active_bg.interval, REDUCED_ACTIVE_BG_INTERVAL);

        let rdp_stationary = FramePace::resolve(
            true,
            true,
            false,
            true,
            SwarmPerformanceTier::Auto,
            None,
            false,
        );
        assert_eq!(rdp_stationary.interval, REDUCED_STATIONARY_INTERVAL);

        // Static forces 250ms polling
        let static_pace = FramePace::resolve(
            true,
            true,
            false,
            false,
            SwarmPerformanceTier::Static,
            Some(120),
            true,
        );
        assert_eq!(static_pace.effective_tier, SwarmPerformanceTier::Static);
        assert_eq!(static_pace.interval, STATIC_INTERVAL);

        // Explicit max_fps caps active High tier (30 FPS -> ~33.33ms, clamped to 10..=120)
        let capped_30 = FramePace::resolve(
            true,
            true,
            false,
            false,
            SwarmPerformanceTier::High,
            Some(30),
            true,
        );
        assert!(capped_30.interval >= Duration::from_millis(33));
        assert!(capped_30.interval <= Duration::from_millis(34));

        let capped_below_min = FramePace::resolve(
            true,
            true,
            false,
            false,
            SwarmPerformanceTier::High,
            Some(2),
            true,
        );
        assert_eq!(capped_below_min.interval, Duration::from_millis(100));
    }
}
