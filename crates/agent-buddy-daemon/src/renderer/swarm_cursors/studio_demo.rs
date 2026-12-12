//! Deterministic native body samples. No daemon, windows, desktop queries or input.
use super::{Canvas, CompanionNode, draw_png_body};
use crate::reducer::BuddyReducer;
use crate::renderer::swarm_cursors::{BodyForm, persona::Pose, state::SwarmSceneState, studio};
use crate::renderer::{NativeOverlayRenderer, PlannedBody};
use agent_buddy_protocol::skin::{SwarmCursorSpace, SwarmOverlaySettings};
use agent_buddy_protocol::{BuddyCommand, PresentationFrame, ToolKind};
use std::io::Write;
use std::time::Instant;

const SIZE: i32 = 160;
const FIXTURES: &str = include_str!("../../../../../examples/personal-assistant/scenes.jsonl");

fn plan(line: &str) -> PlannedBody {
    // Each fixture describes an independent instant, so no status or gesture
    // can bleed into the next example.
    let frame: PresentationFrame = serde_json::from_str(line).unwrap();
    let tool = frame.active_tool();
    let BuddyCommand::Emit { event, .. } = frame.frame.command else {
        panic!("expected emit")
    };
    let mut reducer = BuddyReducer::default();
    reducer.reduce_presented(event, None, 0, tool);
    let ctx = reducer.presentation_context();
    NativeOverlayRenderer::plan_bodies(
        &reducer.snapshot(0, None),
        &ctx.owners,
        Some(&ctx.tools),
        |_| false,
        |_| None,
        |_| None,
        |_| 1.0,
    )
    .remove(&0)
    .unwrap()
    .remove(0)
}

fn render(scene: &SwarmSceneState, scale: f32) -> Vec<u8> {
    let mut pixels = vec![0; (SIZE * SIZE * 4) as usize];
    let mut canvas = Canvas::new(SIZE, SIZE, &mut pixels);
    let c = scene.cursors.values().next().unwrap();
    let pack = scene
        .sprite_cache
        .studio
        .unwrap()
        .body_for(c.role.as_deref(), c.form);
    let node = CompanionNode::from_cursor(c, &pack.skin, scale, true, false, Some(pack), None);
    draw_png_body(
        &mut canvas,
        c,
        &node,
        &scene.skin,
        &scene.sprite_cache,
        scale,
    );
    pixels
}

#[test]
fn all_r2_roles_draw_distinct_five_state_bodies_in_personal_mode() {
    use agent_buddy_protocol::skin::SwarmGoopMood::*;
    use agent_buddy_protocol::{BuddyRole, BuddyStatus, SessionSnapshot, TargetRef};
    let mut scene = SwarmSceneState {
        reduced_motion: true,
        ..Default::default()
    };
    scene.apply_settings(SwarmOverlaySettings {
        skin: Some(studio::default_skin(Some("chick"))),
        ..Default::default()
    });
    let now = Instant::now();
    let mut seen = std::collections::HashSet::new();
    for role in BuddyRole::ALL.into_iter().filter(|r| *r != BuddyRole::Lead) {
        for (status, mood) in [
            (BuddyStatus::Idle, Idle),
            (BuddyStatus::Search, Look),
            (BuddyStatus::Busy, Work),
            (BuddyStatus::Done, Happy),
            (BuddyStatus::Failed, Warn),
        ] {
            let s = SessionSnapshot {
                session: "r2".into(),
                role,
                label: role.as_str().into(),
                parent: None,
                dcc_type: None,
                status,
                detail: None,
                progress: None,
                orav_phase: None,
                orav_ok: None,
                active_interaction: None,
                expression: None,
                target: Some(TargetRef {
                    hwnd: Some(42),
                    ..Default::default()
                }),
                spawned_at_ms: 0,
                updated_at_ms: 0,
            };
            let mut event = NativeOverlayRenderer::session_to_cursor_event(&s, 100);
            let form = BodyForm::personal(
                &s,
                &event,
                (status == BuddyStatus::Busy).then_some(ToolKind::Mcp),
            );
            assert_eq!(form, BodyForm::Skin);
            assert_eq!(event.mood, Some(mood));
            event.space = SwarmCursorSpace::WindowPx;
            event.x = f64::from(SIZE / 2);
            event.y = f64::from(SIZE / 2);
            event.latch_anchor = None;
            scene.apply_presented_event(event, [0, 0, SIZE, SIZE], now, form);
            let c = &scene.cursors["r2"];
            let actual = scene
                .sprite_cache
                .frame_for(form, c.role.as_deref(), c.mood)
                .unwrap();
            let expected = studio::Pack::find(role.as_str())
                .unwrap()
                .frame(mood)
                .unwrap();
            assert!(std::ptr::eq(actual, expected));
            let first = render(&scene, 1.0);
            assert!(first.iter().any(|v| *v != 0));
            assert!(
                seen.insert(first),
                "duplicate pixels for {role:?} / {mood:?}"
            );
        }
    }
    assert_eq!(seen.len(), 35);
}

#[test]
fn custom_png_acts_on_gestures_without_replacing_a_result() {
    use agent_buddy_protocol::BuddyGesture;
    use agent_buddy_protocol::skin::SwarmGoopMood::*;
    let mut skin = studio::default_skin(Some("fold"));
    skin.id = "example.author".into();
    let mut scene = SwarmSceneState::default();
    scene.apply_settings(SwarmOverlaySettings {
        skin: Some(skin),
        ..Default::default()
    });
    assert!(scene.sprite_cache.studio.is_none());
    let mut event = plan(FIXTURES.lines().next().unwrap()).event;
    event.gesture = Some(BuddyGesture::Code);
    scene.apply_event(event, [0, 0, SIZE, SIZE], Instant::now());
    let c = scene.cursors.values_mut().next().unwrap();
    let pose = |c: &super::ActiveSwarmCursor| {
        let node = CompanionNode::from_cursor(c, &scene.skin, 1.0, true, false, None, None);
        node.sprite_pose(c, &scene.skin)
    };
    assert_eq!(pose(c), Look);
    c.gesture_age = 0.7;
    assert_eq!(pose(c), Work);
    for outcome in [Happy, Warn] {
        c.mood = outcome;
        assert_eq!(pose(c), outcome);
    }
    c.mood = Idle;
    c.gesture_age = 1.6;
    assert_eq!(pose(c), Idle);
}

#[test]
fn native_portrait_scene_replay() {
    use BodyForm::{Partner, Portrait};
    use Pose::*;
    let expected = [
        Portrait(Neutral),
        Portrait(Thinking),
        Portrait(Searching),
        Portrait(Executing),
        Partner(ToolKind::Mcp),
        Portrait(Waiting),
        Portrait(Failed),
        Partner(ToolKind::Cua),
        Portrait(Success),
        Portrait(Speaking),
    ];
    let mut output = std::env::var_os("DCC_BUDDY_DEMO_BGRA")
        .map(|path| std::io::BufWriter::new(std::fs::File::create(path).unwrap()));
    let bounds = [0, 0, SIZE, SIZE];
    let mut now = Instant::now();
    let mut scenes = ["classic", "fold", "chick"].map(|key| {
        let mut scene = SwarmSceneState::default();
        scene.apply_settings(SwarmOverlaySettings {
            skin: Some(studio::default_skin(Some(key))),
            ..Default::default()
        });
        scene
    });
    assert_eq!(FIXTURES.lines().count(), expected.len());
    for (line, expected) in FIXTURES.lines().zip(expected) {
        let PlannedBody { mut event, form } = plan(line);
        assert_eq!(form, expected);
        // Center only the body layer for the proof. Keep its real radius,
        // expression, gesture and clock. BGRA is premultiplied like the presenter.
        event.space = SwarmCursorSpace::WindowPx;
        event.x = f64::from(SIZE / 2);
        event.y = f64::from(SIZE / 2);
        for scene in &mut scenes {
            scene.reduced_motion = true;
            scene.apply_presented_event(event.clone(), bounds, now, form);
            let first = render(scene, 1.0);
            assert!(first.iter().any(|b| *b != 0));
            scene.step(0.05, now);
            assert!(
                first == render(scene, 1.0),
                "static body changed for {form:?}"
            );
            scene.reduced_motion = false;
            scene.apply_presented_event(event.clone(), bounds, now, form);
        }
        let n = if form == Portrait(Neutral) { 88 } else { 30 };
        for _ in 0..n {
            now += std::time::Duration::from_millis(50);
            for scene in &mut scenes {
                scene.step(0.05, now);
                if let Some(file) = &mut output {
                    file.write_all(&render(scene, 2.5)).unwrap();
                }
            }
        }
    }
    if let Some(file) = &mut output {
        file.flush().unwrap();
    }
}

#[test]
fn native_motion_pass_clips_each_cell_and_uses_no_procedural_transform() {
    use crate::renderer::swarm_cursors::{motion, sprites::DecodedSprite};
    use std::sync::Arc;
    let mut scene = SwarmSceneState::default();
    let pack = studio::Pack::prepare(&studio::default_skin(Some("classic"))).unwrap();
    scene.apply_settings(SwarmOverlaySettings {
        skin: Some(pack.skin.clone()),
        ..Default::default()
    });
    let PlannedBody { mut event, form } = plan(FIXTURES.lines().next().unwrap());
    event.space = SwarmCursorSpace::WindowPx;
    event.x = f64::from(SIZE / 2);
    event.y = f64::from(SIZE / 2);
    scene.apply_presented_event(event, [0, 0, SIZE, SIZE], Instant::now(), form);
    let c = scene.cursors.values_mut().next().unwrap();
    c.opacity = 1.0;
    let mut sheet = DecodedSprite {
        width: 1536,
        height: 1280,
        rgba: vec![0; 1536 * 1280 * 4],
    };
    for (index, pixel) in sheet.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let cell = (index / 1536 / 128) * 12 + (index % 1536 / 128);
        *pixel = [(cell as u8).wrapping_mul(47), 0, 0, 255];
    }
    let sheet = Arc::new(sheet);
    for cell in [0u32, 11, 12, 119] {
        let frame = motion::Frame {
            sheet: sheet.clone(),
            origin: [cell % 12 * 128, cell / 12 * 128],
        };
        let node =
            CompanionNode::from_cursor(c, &pack.skin, 1.0, true, false, Some(pack), Some(frame));
        assert_eq!(
            (node.stretch, node.squash, node.r),
            (1.0, 1.0, c.goop_radius)
        );
        let mut pixels = vec![0; (SIZE * SIZE * 4) as usize];
        draw_png_body(
            &mut Canvas::new(SIZE, SIZE, &mut pixels),
            c,
            &node,
            &scene.skin,
            &scene.sprite_cache,
            1.0,
        );
        let mut painted = 0;
        for pixel in pixels.as_chunks::<4>().0.iter().filter(|p| p[3] > 0) {
            assert!(pixel[2].abs_diff((cell as u8).wrapping_mul(47)) <= 1);
            painted += 1;
        }
        assert!(painted > 100);
    }
}

#[test]
#[ignore = "Run beside the unpacked Windows motion pack or set DCC_BUDDY_MOTION_DIR"]
fn installed_motion_pack_renders_every_frame() {
    use crate::renderer::swarm_cursors::motion;
    use std::collections::{HashSet, hash_map::DefaultHasher};
    use std::hash::{Hash, Hasher};
    use std::time::Duration;

    let mut timings = Vec::new();
    let mut cold = Vec::new();
    let mut total_distinct = 0;
    // Optional raw CPU proof, in profile / fixture / frame order. Never opened
    // by the player or the normal test suite.
    let mut proof = std::env::var_os("DCC_BUDDY_MOTION_PROOF_BGRA")
        .map(|path| std::io::BufWriter::new(std::fs::File::create_new(path).unwrap()));
    let mut pixels = vec![0; (SIZE * SIZE * 4) as usize];
    for profile in ["classic", "fold", "chick"] {
        let mut scene = SwarmSceneState::default();
        scene.apply_settings(SwarmOverlaySettings {
            skin: Some(studio::default_skin(Some(profile))),
            ..Default::default()
        });
        let pack = scene.sprite_cache.studio.unwrap();
        for line in FIXTURES.lines() {
            let PlannedBody { mut event, form } = plan(line);
            event.space = SwarmCursorSpace::WindowPx;
            event.x = f64::from(SIZE / 2);
            event.y = f64::from(SIZE / 2);
            let start = Instant::now();
            scene.apply_presented_event(event, [0, 0, SIZE, SIZE], start, form);
            let c = scene.cursors.values_mut().next().unwrap();
            c.opacity = 1.0;
            c.goop_radius = 24.0;
            // The same process cache and loader as the live player. Count
            // admission, I/O and worker decode separately from warm paints.
            let requested = Instant::now();
            let first = loop {
                if let Some(frame) = motion::sample(profile, form, Duration::ZERO) {
                    break frame;
                }
                assert!(
                    requested.elapsed() < Duration::from_secs(15),
                    "unavailable {profile} {form:?}"
                );
                std::thread::sleep(Duration::from_millis(1));
            };
            cold.push(requested.elapsed());
            let mut unique = HashSet::new();
            for index in 0..120u64 {
                let age = Duration::from_nanos((index * 1_000_000_000).div_ceil(60));
                let now = Instant::now();
                pixels.fill(0);
                let frame = motion::sample(profile, form, age).unwrap();
                assert!(std::sync::Arc::ptr_eq(&first.sheet, &frame.sheet));
                let node = CompanionNode::from_cursor(
                    c,
                    &pack.skin,
                    1.0,
                    true,
                    false,
                    Some(pack),
                    Some(frame),
                );
                draw_png_body(
                    &mut Canvas::new(SIZE, SIZE, &mut pixels),
                    c,
                    &node,
                    &pack.skin,
                    &scene.sprite_cache,
                    1.0,
                );
                timings.push(now.elapsed());
                if let Some(file) = &mut proof {
                    file.write_all(&pixels).unwrap();
                }
                let mut hash = DefaultHasher::new();
                pixels.hash(&mut hash);
                unique.insert(hash.finish());
                let ink = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[3] > 32)
                    .count();
                assert!(
                    ink > 100 && ink < (SIZE * SIZE) as usize / 2,
                    "{profile} {form:?} frame {index} ink {ink}"
                );
            }
            let end = motion::sample(profile, form, Duration::from_secs(2)).unwrap();
            let once = matches!(form, BodyForm::Portrait(Pose::Success | Pose::Failed));
            assert_eq!(end.origin, if once { [1408, 1152] } else { [0, 0] });
            assert_eq!(unique.len(), 120, "{profile} {form:?}");
            total_distinct += unique.len();
        }
    }
    if let Some(file) = &mut proof {
        file.flush().unwrap();
    }
    cold.sort_unstable();
    timings.sort_unstable();
    assert_eq!(total_distinct, 3600);
    eprintln!(
        "3600 distinct body paints (per clip), 160x160 BGRA, radius 24: warm p50 {:?}, p95 {:?}, max {:?}; request to ready p50 {:?}, p95 {:?}, max {:?}",
        timings[1800], timings[3420], timings[3599], cold[15], cold[28], cold[29]
    );
}
