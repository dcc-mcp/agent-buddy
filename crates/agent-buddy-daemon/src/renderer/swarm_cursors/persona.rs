//! Local body selection. A portrait is an expression on the existing overlay,
//! never a conversation UI, input claim, work status or protocol role.

use agent_buddy_protocol::skin::SwarmCursorEvent;
use agent_buddy_protocol::{
    BuddyGesture, BuddyRole, BuddyStatus, OravPhase, SessionSnapshot, ToolKind,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::renderer) enum BodyForm {
    /// Includes R2 specialists, previews, explicit skins and choreography.
    #[default]
    Skin,
    Portrait(Pose),
    Partner(ToolKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::renderer) enum Pose {
    Neutral,
    Thinking,
    Searching,
    Executing,
    Waiting,
    Success,
    Failed,
    Speaking,
    #[cfg(any(windows, test))]
    Blink,
}

impl BodyForm {
    pub(in crate::renderer) fn personal(
        session: &SessionSnapshot,
        event: &SwarmCursorEvent,
        confirmed: Option<ToolKind>,
    ) -> Self {
        use BuddyStatus::{Busy, Capture, Connecting, Done, Idle, Search};
        use Pose::*;

        // A specialist is its own actor, including when elected primary for a
        // window. Only the personal lead has a portrait/partner transition.
        if session.role != BuddyRole::Lead {
            return Self::Skin;
        }
        // Read only typed evidence. A bubble's presence can indicate speech,
        // never a tool or a result. The elected body and cue can have different owners.
        let pose = match (session.status, session.orav_phase) {
            (BuddyStatus::Failed, _) => Pose::Failed,
            (Done, _) => Success,
            (BuddyStatus::Waiting, _) => Pose::Waiting,
            (Connecting, _) => Waiting,
            (Capture, _) => Searching,
            (_, Some(OravPhase::Verify)) => match session.orav_ok {
                Some(false) => Pose::Failed,
                Some(true) => Success,
                None => Waiting,
            },
            (Busy | Search, _) if let Some(tool) = confirmed => return Self::Partner(tool),
            (Search, _) => Searching,
            _ if session.active_interaction.is_some() => Executing,
            (_, Some(OravPhase::Reflect)) => Thinking,
            (_, Some(OravPhase::Observe)) => Searching,
            (Busy, _) | (_, Some(OravPhase::Act)) => Executing,
            (Idle, None) => match event.gesture {
                Some(BuddyGesture::Think) => Thinking,
                Some(BuddyGesture::Search | BuddyGesture::Read) => Searching,
                _ if event.bubble.is_some() => Speaking,
                _ => Neutral,
            },
        };
        Self::Portrait(pose)
    }
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PortraitSample {
    pub pose: Pose,
    /// Dimensionless offsets in body radii. The target, spring and label remain independent.
    pub offset: [f32; 2],
    pub scale: f32,
}

#[cfg(any(windows, test))]
impl Pose {
    pub(super) const ALL: [Self; 9] = [
        Self::Neutral,
        Self::Thinking,
        Self::Searching,
        Self::Executing,
        Self::Waiting,
        Self::Success,
        Self::Failed,
        Self::Speaking,
        Self::Blink,
    ];

    /// An expression clock restarts only on a real transition, never on a progress update.
    /// Blink is a brief neutral-only substitution. Each outcome settles without looping.
    pub(super) fn sample(
        self,
        age: f32,
        tempo: f32,
        work_beat: [f32; 2],
        reduced: bool,
    ) -> PortraitSample {
        use std::f32::consts::{PI, TAU};
        let mut sample = PortraitSample {
            pose: self,
            offset: [0.0; 2],
            scale: 1.0,
        };
        if reduced {
            return sample;
        }
        let t = age * tempo;
        let enter = (1.0 - age / 0.18).max(0.0).powi(3);
        let breath = (t * TAU / 3.8).sin();
        sample.scale -= 0.045 * enter;
        sample.offset = match self {
            Self::Neutral => {
                let phase = t.rem_euclid(10.4);
                if (3.6..3.72).contains(&phase) || (9.15..9.27).contains(&phase) {
                    sample.pose = Self::Blink;
                }
                [0.0, 0.025 * breath]
            }
            Self::Thinking => {
                let lean = (t * TAU / 4.6).sin();
                [0.045 * lean, -0.045 * lean.abs() + 0.015 * breath]
            }
            Self::Searching => {
                let scan = (t * TAU / 2.5).sin();
                [0.095 * scan, -0.035 * (1.0 - scan * scan)]
            }
            Self::Executing => work_beat,
            Self::Waiting => [0.0, 0.012 * breath],
            Self::Success => [0.0, -0.18 * (PI * (age / 0.55).min(1.0)).sin()],
            Self::Failed => [0.09 * (age * 25.0).sin() * (-age * 6.0).exp(), 0.0],
            Self::Speaking => {
                let nod = (t * TAU * 1.55).sin().max(0.0);
                [0.015 * breath, 0.06 * nod * (0.65 + 0.35 * breath)]
            }
            Self::Blink => [0.0; 2],
        };
        sample.offset[1] += 0.07 * enter;
        sample
    }
}

#[cfg(test)]
mod tests {
    use super::super::studio::{PACKS, default_skin, portrait_available};
    use super::*;
    use crate::renderer::NativeOverlayRenderer;
    use agent_buddy_protocol::{DaemonSnapshot, ToolKind};
    use serde_json::json;
    use std::collections::{HashMap, HashSet};

    fn session() -> SessionSnapshot {
        serde_json::from_value(json!({
            "session": "mcp:fake-cua", "role": "lead", "label": "MCP / CUA",
            "detail": "searching, failed, thinking, done, click", "dcc_type": "cua",
            "status": "idle", "spawned_at_ms": 0, "updated_at_ms": 0
        }))
        .unwrap()
    }

    fn decide(s: &SessionSnapshot, marked: bool) -> BodyForm {
        let ev = NativeOverlayRenderer::session_to_cursor_event(s, 100);
        BodyForm::personal(s, &ev, marked.then_some(ToolKind::Mcp))
    }

    #[test]
    fn real_status_and_cues_select_expressions_without_parsing_content() {
        use BodyForm::{Partner, Portrait};
        use Pose::*;
        let mut s = session();
        for (status, pose) in [
            (BuddyStatus::Idle, Neutral),
            (BuddyStatus::Search, Searching),
            (BuddyStatus::Busy, Executing),
            (BuddyStatus::Capture, Searching),
            (BuddyStatus::Connecting, Waiting),
            (BuddyStatus::Failed, Failed),
            (BuddyStatus::Done, Success),
        ] {
            s.status = status;
            assert_eq!(decide(&s, false), Portrait(pose));
            let active = matches!(status, BuddyStatus::Busy | BuddyStatus::Search);
            assert_eq!(
                decide(&s, true),
                if active {
                    Partner(ToolKind::Mcp)
                } else {
                    Portrait(pose)
                }
            );
        }
        s.status = BuddyStatus::Idle;
        for (phase, ok, pose) in [
            (OravPhase::Reflect, None, Thinking),
            (OravPhase::Observe, None, Searching),
            (OravPhase::Act, None, Executing),
            (OravPhase::Verify, None, Waiting),
            (OravPhase::Verify, Some(true), Success),
            (OravPhase::Verify, Some(false), Failed),
        ] {
            s.orav_phase = Some(phase);
            s.orav_ok = ok;
            assert_eq!(decide(&s, false), Portrait(pose));
        }
        s.orav_phase = None;
        s.orav_ok = None;
        for (gesture, text, pose) in [
            (BuddyGesture::Think, None, Thinking),
            (BuddyGesture::Search, None, Searching),
            (BuddyGesture::Cheer, None, Neutral),
            (BuddyGesture::Wave, Some("MCP click CUA"), Speaking),
            (BuddyGesture::Wave, Some("正在运行"), Speaking),
        ] {
            s.expression = Some(agent_buddy_protocol::ExpressionState {
                gesture,
                text: text.map(str::to_owned),
                aim: None,
                started_at_ms: 0,
                expires_at_ms: 2000,
            });
            s.status = BuddyStatus::Idle;
            assert_eq!(decide(&s, false), Portrait(pose));
            s.status = BuddyStatus::Connecting;
            assert_eq!(decide(&s, false), Portrait(Waiting));
            s.status = BuddyStatus::Failed;
            assert_eq!(decide(&s, false), Portrait(Failed));
        }
    }

    #[test]
    fn every_specialist_keeps_its_own_skin_on_the_desktop_and_in_a_host() {
        use super::super::studio::Pack;
        let lead = Pack::prepare(&default_skin(Some("fold"))).unwrap();
        for role in BuddyRole::ALL.into_iter().filter(|r| *r != BuddyRole::Lead) {
            let mut specialist = session();
            specialist.session = role.as_str().to_owned();
            specialist.role = role;
            let tools = HashMap::from([(specialist.session.clone(), ToolKind::Cua)]);
            for status in BuddyStatus::ALL {
                specialist.status = status;
                for marked in [false, true] {
                    assert_eq!(decide(&specialist, marked), BodyForm::Skin);
                }
                let ev = NativeOverlayRenderer::session_to_cursor_event(&specialist, 10);
                let pack = lead.body_for(ev.role.as_deref(), decide(&specialist, true));
                assert_eq!(pack.key, role.as_str());
                assert!(pack.frame(ev.mood.unwrap()).is_some());
            }
            specialist.status = BuddyStatus::Busy;
            let mut snap = DaemonSnapshot {
                protocol_version: 2,
                seq: 1,
                timestamp_ms: 1200,
                yielded: false,
                aggregate_status: BuddyStatus::Busy,
                active_focus: None,
                sessions: vec![specialist],
                recent_events: vec![],
            };
            let plan = |snap: &DaemonSnapshot| {
                NativeOverlayRenderer::plan_bodies(
                    snap,
                    &HashSet::new(),
                    Some(&tools),
                    |hwnd| hwnd == 42,
                    |_| None,
                    |_| None,
                    |_| 1.0,
                )
            };
            let free = plan(&snap);
            let body = &free[&0][0];
            assert_eq!(body.form, BodyForm::Skin);
            assert_eq!(body.event.role.as_deref(), Some(role.as_str()));
            assert!(body.event.x.is_nan() && body.event.y < 0.0);
            snap.sessions[0].target = Some(agent_buddy_protocol::TargetRef {
                hwnd: Some(42),
                ..Default::default()
            });
            let bound = plan(&snap);
            assert!(!bound.contains_key(&0));
            assert_eq!(bound[&42][0].form, BodyForm::Skin);
            assert_eq!(bound[&42][0].event.role.as_deref(), Some(role.as_str()));
            snap.sessions[0].target.as_mut().unwrap().hwnd = Some(83);
            assert!(
                plan(&snap).is_empty(),
                "an invalid binding must not float onto the desktop"
            );
        }
    }

    #[test]
    fn consecutive_real_calls_do_not_inherit_a_cue_or_a_previous_result() {
        use crate::reducer::BuddyReducer;
        use BodyForm::{Partner, Portrait};
        use Pose::*;
        use agent_buddy_protocol::{BuddyCommand, PresentationFrame};
        let mut reducer = BuddyReducer::default();
        let mut now = 0;
        let mut send = |event: serde_json::Value, hint: Option<&str>| {
            now += 1;
            let envelope: PresentationFrame = serde_json::from_value(json!({
                "cmd":"emit", "protocol_version":2, "event":event, "tool_kind":hint
            }))
            .unwrap();
            let kind = envelope.active_tool();
            let BuddyCommand::Emit { event, .. } = envelope.frame.command else {
                unreachable!()
            };
            reducer.reduce_presented(event, None, now, kind);
            let ctx = reducer.presentation_context();
            let raw = reducer.snapshot(now, None);
            let display = ctx.for_overlay(&raw);
            let planned = NativeOverlayRenderer::plan_bodies(
                &display,
                &ctx.owners,
                Some(&ctx.tools),
                |_| false,
                |_| None,
                |_| None,
                |_| 1.0,
            );
            (planned[&0][0].form, raw.sessions[0].orav_phase)
        };
        let status =
            |s| json!({"session":"s","type":"status","status":s,"detail":"mcp__example__run"});
        let phase = |p| json!({"session":"s","type":"orav","phase":p});
        let thought = json!({"session":"s","type":"express","gesture":"think","text":"CUA"});
        assert_eq!(send(thought, None).0, Portrait(Thinking));
        assert_eq!(send(status("busy"), None).0, Portrait(Executing));
        assert_eq!(send(phase("act"), None).0, Portrait(Executing));
        assert_eq!(send(phase("verify"), None).0, Portrait(Waiting));
        assert_eq!(
            send(status("busy"), Some("command")),
            (Portrait(Executing), Some(OravPhase::Verify))
        );
        assert_eq!(send(status("busy"), Some("mcp")).0, Partner(ToolKind::Mcp));
        assert_eq!(send(phase("act"), None).0, Partner(ToolKind::Mcp));
        assert_eq!(send(phase("reflect"), None).0, Portrait(Thinking));
        assert_eq!(send(status("busy"), Some("cua")).0, Partner(ToolKind::Cua));
        assert_eq!(send(status("busy"), None).0, Portrait(Executing));
        assert_eq!(send(status("failed"), Some("mcp")).0, Portrait(Failed));
        assert_eq!(send(status("busy"), None).0, Portrait(Executing));
        assert_eq!(send(status("done"), None).0, Portrait(Success));
    }

    #[test]
    fn personal_desktop_keeps_one_quiet_body_and_never_borrows_a_dispatch() {
        let mut snap = DaemonSnapshot {
            protocol_version: 2,
            seq: 0,
            timestamp_ms: 100,
            yielded: false,
            aggregate_status: BuddyStatus::Idle,
            active_focus: None,
            sessions: vec![session()],
            recent_events: vec![],
        };
        let plan = |s: &DaemonSnapshot, tools: Option<&HashMap<String, ToolKind>>| {
            NativeOverlayRenderer::plan_bodies(
                s,
                &HashSet::new(),
                tools,
                |_| false,
                |_| None,
                |_| None,
                |_| 1.0,
            )
        };
        let mut tools = HashMap::from([("some-other-session".into(), ToolKind::Mcp)]);
        assert!(plan(&snap, None).is_empty());
        let normal = plan(&snap, Some(&tools));
        assert_eq!(normal[&0].len(), 1);
        let resting = &normal[&0][0];
        assert_eq!(resting.form, BodyForm::Portrait(Pose::Neutral));
        assert!(resting.event.verb.is_none());
        snap.sessions[0].status = BuddyStatus::Busy;
        snap.sessions[0].orav_phase = Some(OravPhase::Reflect);
        let thinking = plan(&snap, Some(&tools));
        let thought = &thinking[&0][0];
        assert_eq!(thought.form, BodyForm::Portrait(Pose::Thinking));
        assert_eq!(
            (resting.event.x, resting.event.y),
            (thought.event.x, thought.event.y)
        );
        snap.sessions[0].orav_phase = None;
        tools.insert(snap.sessions[0].session.clone(), ToolKind::Cua);
        assert_eq!(
            plan(&snap, Some(&tools))[&0][0].form,
            BodyForm::Partner(ToolKind::Cua)
        );
        assert_eq!(plan(&snap, None)[&0][0].form, BodyForm::Skin);
        snap.sessions.clear();
        assert!(plan(&snap, Some(&tools)).is_empty());
    }

    #[test]
    fn portrait_availability_is_limited_to_leads_and_validates_each_png() {
        for pack in PACKS.iter() {
            let personal = matches!(pack.key, "classic" | "fold" | "chick");
            assert_eq!(portrait_available(&pack.skin), personal);
            if !personal {
                continue;
            }
            assert_eq!(
                pack.body_for(Some("code"), BodyForm::Partner(ToolKind::Mcp))
                    .key,
                pack.key
            );
            assert_eq!(pack.body_for(Some("code"), BodyForm::Skin).key, "code");
            let sample = pack.sample_portrait(Pose::Executing, 0.25, false);
            assert_eq!(sample.offset, pack.work_beat(0.25));
            for pose in Pose::ALL {
                let image = pack.portrait(pose).expect("all named expressions decode");
                assert_eq!((image.width, image.height), (256, 256));
                let (pixels, tail) = image.rgba.as_chunks::<4>();
                assert!(tail.is_empty());
                assert!(pixels.iter().any(|p| p[3] == 0));
                assert!(pixels.iter().any(|p| p[3] == 255));
                assert!(std::ptr::eq(image, pack.portrait(pose).unwrap()));
                if pose != Pose::Neutral {
                    assert!(
                        image.rgba != pack.portrait(Pose::Neutral).unwrap().rgba,
                        "{} {pose:?} needs distinct artwork",
                        pack.key
                    );
                }
            }
        }
        assert!(!portrait_available(&default_skin(Some("legacy"))));
    }

    #[test]
    fn only_neutral_blinks_and_reduced_motion_always_keeps_the_chosen_frame() {
        for pose in Pose::ALL {
            let still = pose.sample(0.0, 1.0, [0.1, 0.1], true);
            assert_eq!(still.pose, pose);
            assert_eq!(still.offset, [0.0; 2]);
            assert_eq!(still.scale, 1.0);
            assert_eq!(pose.sample(3.65, 1.0, [0.1, 0.1], true), still);
            let active = pose.sample(3.65, 1.0, [0.1, 0.1], false);
            assert_eq!(
                active.pose,
                if pose == Pose::Neutral {
                    Pose::Blink
                } else {
                    pose
                }
            );
        }
        assert_eq!(
            Pose::Neutral.sample(3.8, 1.0, [0.0; 2], false).pose,
            Pose::Neutral
        );
    }
}
