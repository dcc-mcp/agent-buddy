//! One deadline per presentation, independent of event arrival and draw time.
//! Never change the machine-wide timer resolution.
use super::super::motion::HZ;
use super::WM_SWARM_WAKE;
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rate {
    Hidden,
    Background,
    Normal,
    Personal,
}

impl Rate {
    pub(super) fn visible(personal: bool, foreground: bool, reduced: bool) -> Self {
        if !personal {
            Self::Normal
        } else if reduced || !foreground {
            Self::Background
        } else {
            Self::Personal
        }
    }

    fn interval(self) -> Duration {
        match self {
            Self::Personal => PERIOD,
            Self::Normal => Duration::from_millis(16),
            Self::Background => Duration::from_millis(50),
            Self::Hidden => Duration::from_millis(125),
        }
    }
}

pub(super) struct Clock {
    timer: Option<HANDLE>,
    deadline: Instant,
    rate: Rate,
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
            rate: Rate::Normal,
        }
    }

    pub(super) fn due(&self) -> bool {
        Instant::now() >= self.deadline
    }

    pub(super) fn schedule(&mut self, rate: Rate, now: Instant) {
        self.deadline = next_deadline(self.deadline, now, self.rate, rate);
        self.rate = rate;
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
                self.rate == Rate::Personal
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

fn next_deadline(previous: Instant, now: Instant, old: Rate, rate: Rate) -> Instant {
    let interval = rate.interval();
    if old != rate {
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
        let next = |now| next_deadline(start, now, Rate::Personal, Rate::Personal);
        assert_eq!(next(start - Duration::from_millis(1)), start);
        assert_eq!(next(start + Duration::from_millis(4)), start + PERIOD);
        assert_eq!(next(start + Duration::from_millis(60)), start + PERIOD * 4);
        assert!(Rate::visible(true, true, false) == Rate::Personal);
        assert!(Rate::visible(true, false, false) == Rate::Background);
        assert!(Rate::visible(true, true, true) == Rate::Background);
        assert!(Rate::visible(false, true, false) == Rate::Normal);
    }
}
