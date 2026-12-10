use std::time::{Duration, Instant};

use agent_buddy_daemon::renderer::swarm_cursors::behavior::{
    RestContext, RestMotion, RestPose, SCAN_DURATION, ScanSweep,
};
use agent_buddy_protocol::skin::{
    SwarmCursorEffect as Effect, SwarmCursorImpression as Impression, SwarmCursorTool as Tool,
    SwarmGoopMood as Mood,
};

#[test]
fn one_capture_sweeps_once_even_if_the_request_stays_pending() {
    let start = Instant::now();
    let mut scan = ScanSweep::default();
    for ms in [0, 120, 480, 899, 900, 1800, 5000] {
        let now = start + Duration::from_millis(ms);
        scan.update(true, false, now);
        assert_eq!(scan.progress(now).is_some(), ms < 900);
    }
}

#[test]
fn fast_completion_keeps_one_visual_sweep_and_a_new_capture_rearms_it() {
    let start = Instant::now();
    let mut scan = ScanSweep::default();
    scan.update(true, false, start);
    scan.update(false, false, start + Duration::from_millis(10));
    assert!(scan.progress(start + Duration::from_millis(450)).unwrap() > 0.4);
    assert_eq!(scan.progress(start + SCAN_DURATION), None);
    scan.update(true, false, start + Duration::from_secs(2));
    assert_eq!(scan.progress(start + Duration::from_secs(2)), Some(0.0));
}

#[test]
fn actual_input_interrupts_scan_feedback_immediately() {
    let start = Instant::now();
    let mut scan = ScanSweep::default();
    scan.update(true, false, start);
    scan.update(false, true, start + Duration::from_millis(10));
    assert_eq!(scan.progress(start + Duration::from_millis(10)), None);
}

#[test]
fn real_contexts_choose_distinct_rest_actions() {
    assert_eq!(
        RestContext::resolve(Mood::Idle, Tool::Pointer, Effect::None, None),
        RestContext::Ready
    );
    assert_eq!(
        RestContext::resolve(Mood::Look, Tool::Inspect, Effect::Scan, None),
        RestContext::Observing
    );
    assert_eq!(
        RestContext::resolve(
            Mood::Look,
            Tool::Pointer,
            Effect::None,
            Some(Impression::Wait)
        ),
        RestContext::Waiting
    );
    assert_eq!(
        RestContext::resolve(
            Mood::Happy,
            Tool::Pointer,
            Effect::None,
            Some(Impression::Done)
        ),
        RestContext::Complete
    );
    assert_eq!(
        RestContext::resolve(
            Mood::Warn,
            Tool::Pointer,
            Effect::None,
            Some(Impression::Warn)
        ),
        RestContext::Failed
    );
    // Input always wins over old idle, completion, or waiting feedback.
    for mood in [Mood::Idle, Mood::Happy, Mood::Warn, Mood::Look] {
        assert_eq!(
            RestContext::resolve(mood, Tool::Type, Effect::None, Some(Impression::Wait)),
            RestContext::Active
        );
    }
}

#[test]
fn contextual_motion_is_bounded_and_can_be_disabled() {
    for context in [
        RestContext::Ready,
        RestContext::Observing,
        RestContext::Waiting,
        RestContext::Complete,
        RestContext::Failed,
    ] {
        let mut varied = false;
        for step in 0..560 {
            let motion = RestMotion {
                context,
                age: step as f32 * 0.025,
            };
            let pose = motion.pose(true);
            varied |= pose != RestPose::default();
            for value in pose
                .offset
                .into_iter()
                .chain(pose.paws.into_iter().flatten())
            {
                assert!(value.is_finite() && value.abs() <= 1.2);
            }
            assert!(pose.tilt.abs() <= 15.0 && pose.stretch.abs() <= 0.21);
            assert_eq!(motion.pose(false), RestPose::default());
        }
        assert!(varied, "{context:?} must have its own visible motion");
    }
}

#[test]
fn changing_context_starts_a_new_action_and_input_stops_it() {
    let mut motion = RestMotion {
        context: RestContext::Ready,
        age: 6.0,
    };
    assert!(motion.pose(true).stretch > 0.1);
    motion.advance(RestContext::Waiting, 0.016);
    assert_eq!(motion.age, 0.0);
    motion.advance(RestContext::Active, 0.016);
    assert_eq!(motion.pose(true), RestPose::default());
}
