//! Finite capture feedback and contextual companion choreography.

use std::time::{Duration, Instant};

use agent_buddy_protocol::skin::{
    SwarmCursorEffect, SwarmCursorImpression, SwarmCursorTool, SwarmGoopMood,
};

// Artwork studio 0.2.0-rc.1 press and enter tokens. Use the same contact
// instant for the body, the desk mouse and the pointer marks.
pub const PRESS_SECS: f32 = 0.100;
pub const ENTER_SECS: f32 = 0.180;
pub const CLICK_SECS: f32 = PRESS_SECS + ENTER_SECS;

pub fn press_weight(age: f32) -> f32 {
    let t = if age < PRESS_SECS {
        age / PRESS_SECS
    } else {
        (CLICK_SECS - age) / ENTER_SECS
    }
    .clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Only producer-declared operations get a pointer glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCue {
    Left,
    Double,
    Right,
    Middle,
    Orbit,
    Pan,
    Zoom,
    Sculpt,
}

impl PointerCue {
    pub fn resolve(
        tool: SwarmCursorTool,
        modifier: Option<&str>,
        impression: Option<SwarmCursorImpression>,
    ) -> Option<Self> {
        use SwarmCursorTool::*;
        match (tool, modifier) {
            (Click, Some("click.double")) => Some(Self::Double),
            (Click, Some("click.right")) => Some(Self::Right),
            (Click, Some("click.middle")) => Some(Self::Middle),
            (Click, _) => Some(Self::Left),
            (Inspect, Some("orbit")) => Some(Self::Orbit),
            (Inspect, Some("pan")) => Some(Self::Pan),
            (Inspect, Some("zoom")) => Some(Self::Zoom),
            (Brush, _) if impression == Some(SwarmCursorImpression::Sculpt) => Some(Self::Sculpt),
            _ => None,
        }
    }

    pub fn is_click(self) -> bool {
        matches!(self, Self::Left | Self::Double | Self::Right | Self::Middle)
    }
}

#[cfg(test)]
#[test]
fn pointer_cues_require_the_matching_tool() {
    use PointerCue as Cue;
    use SwarmCursorTool as Tool;
    for (modifier, expected) in [
        ("click.double", Cue::Double),
        ("click.right", Cue::Right),
        ("click.middle", Cue::Middle),
        ("orbit", Cue::Orbit),
        ("pan", Cue::Pan),
        ("zoom", Cue::Zoom),
    ] {
        let tool = if expected.is_click() {
            Tool::Click
        } else {
            Tool::Inspect
        };
        assert_eq!(Cue::resolve(tool, Some(modifier), None), Some(expected));
        assert_eq!(Cue::resolve(Tool::Drag, Some(modifier), None), None);
    }
    assert_eq!(
        Cue::resolve(Tool::Brush, None, Some(SwarmCursorImpression::Sculpt)),
        Some(Cue::Sculpt)
    );
    for tool in [Tool::Pointer, Tool::Inspect, Tool::Drag, Tool::Brush] {
        assert_eq!(Cue::resolve(tool, None, None), None);
    }
}

pub const SCAN_DURATION: Duration = Duration::from_millis(900);

/// A capture edge starts one sweep. Repeated snapshots of the same status do not.
#[derive(Debug, Clone, Default)]
pub struct ScanSweep {
    requested: bool,
    started_at: Option<Instant>,
}

impl ScanSweep {
    pub fn update(&mut self, requested: bool, interrupt: bool, now: Instant) {
        if requested && !self.requested {
            self.started_at = Some(now);
        }
        self.requested = requested;
        if interrupt {
            self.started_at = None;
        }
    }

    pub fn progress(&self, now: Instant) -> Option<f32> {
        let age = now.saturating_duration_since(self.started_at?);
        (age < SCAN_DURATION).then(|| age.as_secs_f32() / SCAN_DURATION.as_secs_f32())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RestContext {
    #[default]
    Active,
    Ready,
    Observing,
    Waiting,
    Complete,
    Failed,
}

impl RestContext {
    pub fn resolve(
        mood: SwarmGoopMood,
        tool: SwarmCursorTool,
        effect: SwarmCursorEffect,
        impression: Option<SwarmCursorImpression>,
    ) -> Self {
        if !matches!(tool, SwarmCursorTool::Pointer | SwarmCursorTool::Inspect) {
            return Self::Active;
        }
        if impression == Some(SwarmCursorImpression::Wait) {
            return Self::Waiting;
        }
        match mood {
            SwarmGoopMood::Happy => Self::Complete,
            SwarmGoopMood::Warn => Self::Failed,
            SwarmGoopMood::Idle if effect == SwarmCursorEffect::None => Self::Ready,
            SwarmGoopMood::Look => Self::Observing,
            _ => Self::Active,
        }
    }
}

/// Offsets are in body radii; stretch preserves area and never changes hit targets.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RestPose {
    pub offset: [f32; 2],
    pub stretch: f32,
    pub tilt: f32,
    pub paws: [[f32; 2]; 2],
    pub gaze: Option<[f32; 2]>,
    pub blink: bool,
    /// Overlay-local y of the window rim held by a planted paw.
    pub ledge_y: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct RestMotion {
    pub context: RestContext,
    pub age: f32,
}

impl RestMotion {
    pub fn advance(&mut self, context: RestContext, dt: f32) {
        if self.context != context {
            self.context = context;
            self.age = 0.0;
        } else {
            self.age += dt.clamp(0.0, 0.25);
        }
    }

    pub fn pose(&self, enabled: bool) -> RestPose {
        if !enabled {
            return RestPose::default();
        }
        use std::f32::consts::{PI, TAU};
        let t = self.age;
        let mut pose = RestPose::default();
        match self.context {
            RestContext::Active => {}
            RestContext::Ready => {
                let phase = t.rem_euclid(14.0);
                // Look around, stretch both paws, settle, then a buoyant little hop.
                if (2.0..5.0).contains(&phase) {
                    let u = (phase - 2.0) / 3.0;
                    let glance = (u * TAU).sin();
                    pose.gaze = Some([glance * 0.9, -0.15]);
                    pose.tilt = glance * 13.0;
                    pose.offset[0] = glance * 0.10;
                    pose.blink = (3.25..3.37).contains(&phase) || (3.52..3.64).contains(&phase);
                } else if (5.0..7.5).contains(&phase) {
                    let stretch = ((phase - 5.0) / 2.5 * PI).sin();
                    pose.stretch = stretch * 0.20;
                    pose.offset[1] = -stretch * 0.16;
                    pose.paws = [
                        [-stretch * 0.20, -stretch * 1.1],
                        [stretch * 0.20, -stretch * 1.1],
                    ];
                    pose.blink = stretch > 0.92;
                } else if (10.0..11.5).contains(&phase) {
                    let u = (phase - 10.0) / 1.5;
                    let hop = (u * PI).sin();
                    pose.offset[1] = -hop * 0.65;
                    pose.stretch = hop * 0.12;
                    pose.paws = [[-hop * 0.12, -hop * 0.4], [hop * 0.12, -hop * 0.4]];
                }
            }
            RestContext::Observing => {
                let lean = (t * 1.8).sin();
                pose.tilt = lean * 11.0;
                pose.offset = [lean * 0.14, -0.10 * (t * 1.5).sin().abs()];
                pose.paws[0] = [0.12, -0.34];
                pose.paws[1] = [-0.10, -0.10];
            }
            RestContext::Waiting => {
                // A patient paw tap and chin-rest, not an invented input operation.
                let tap = (t * 4.2).sin().max(0.0);
                pose.tilt = 8.0 * (t * 0.9).sin();
                pose.offset[1] = 0.08 * (t * 2.1).sin();
                pose.paws = [[0.18, -0.56], [0.0, -0.32 * tap]];
                pose.gaze = Some([0.55 * (t * 0.75).sin(), -0.35]);
            }
            RestContext::Complete => {
                let lift = (t * 7.0).sin().abs() * (-t * 0.85).exp();
                pose.offset[1] = -lift * 0.85;
                pose.stretch = lift * 0.20;
                pose.paws = [[-lift * 0.3, -lift * 0.85], [lift * 0.3, -lift * 0.85]];
                pose.tilt = (t * 4.0).sin() * 10.0 * (-t).exp();
            }
            RestContext::Failed => {
                let recoil = (-t * 1.8).exp();
                pose.offset[0] = (t * 20.0).sin() * 0.16 * recoil;
                pose.tilt = -12.0 * recoil;
                let shrug = (t * 1.5).sin().max(0.0) * 0.45;
                pose.paws = [[-0.18, -shrug], [0.18, -shrug]];
            }
        }
        pose
    }
}
