use super::swarm_cursors::{
    canvas::Canvas,
    goop::{GoopSceneContext, draw_goop_scene_with_context},
    normalize_planned_event,
    placement::Placement,
    state::SwarmSceneState,
};
use super::{NativeOverlayRenderer, OverlayRenderer};
use crate::ipc::{DaemonCore, serve_ipc};
use agent_buddy_client::BuddyClient;
use agent_buddy_protocol::skin::{SwarmCursorEvent, SwarmGoopMood};
use agent_buddy_protocol::{BuddyEvent, BuddyRole, BuddyStatus, DaemonSnapshot, TargetRef};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const HWND: u64 = 42;
const HOST: [i32; 4] = [176, 255, 1536, 1120];
const WAIT: Duration = Duration::from_secs(4);
const PRIMARY: &str = "voxy-primary-2a";

#[derive(Default)]
struct Published(Mutex<Option<(DaemonSnapshot, HashSet<String>)>>);

impl OverlayRenderer for Published {
    fn is_headless(&self) -> bool {
        true
    }
    fn on_snapshot(&self, _: &DaemonSnapshot) {
        panic!("missing native ownership context");
    }
    fn on_owned_snapshot(&self, s: &DaemonSnapshot, owners: &HashSet<String>) {
        *self.0.lock().unwrap() = Some((s.clone(), owners.clone()));
    }
    fn yield_overlay(&self, _: Option<u64>, _: Duration) -> bool {
        true
    }
    fn restore_overlay(&self) {}
}

impl Published {
    fn plan(&self) -> Vec<SwarmCursorEvent> {
        let snapshot = self.0.lock().unwrap();
        let (s, owners) = snapshot.as_ref().unwrap();
        // Resolve the host bounds only. No operation identifies a point or target rectangle.
        let mut plan = NativeOverlayRenderer::plan_owned_overlay(
            s,
            owners,
            |h| h == HWND,
            |_| {
                Some(agent_buddy_protocol::ScreenRect {
                    x: 176.0,
                    y: 255.0,
                    width: 1536.0,
                    height: 1120.0,
                })
            },
        );
        plan.remove(&HWND).unwrap_or_default()
    }
}

struct Surface {
    scene: SwarmSceneState,
    placement: Placement,
    published: HashSet<String>,
    now: Instant,
}

impl Surface {
    fn new() -> Self {
        let placement = Placement::floating(HOST, [0, 0, 3440, 1440], 144);
        Self {
            scene: SwarmSceneState {
                target_bounds: Some(HOST),
                exterior_dock: placement.dock,
                dpi: 144,
                ..Default::default()
            },
            placement,
            published: HashSet::new(),
            now: Instant::now(),
        }
    }

    fn apply(&mut self, events: Vec<SwarmCursorEvent>) {
        let ids = events
            .iter()
            .map(|e| e.agent_id.clone())
            .collect::<HashSet<_>>();
        for id in self.published.difference(&ids) {
            self.scene.apply_event(
                NativeOverlayRenderer::removal_event(id.clone(), HWND),
                self.placement.bounds,
                self.now,
            );
        }
        self.published = ids;
        for e in events {
            self.scene.apply_planned_event(
                normalize_planned_event(e).unwrap(),
                self.placement.bounds,
                self.now,
            );
        }
    }

    fn advance(&mut self, frames: usize) {
        for _ in 0..frames {
            self.now += Duration::from_secs_f64(1.0 / 60.0);
            self.scene.step_interactive(
                1.0 / 60.0,
                self.now,
                Some(self.placement.bounds),
                144,
                false,
                None,
            );
        }
    }

    fn centers(&self) -> [[f64; 2]; 3] {
        [PRIMARY, "camera", "surface"].map(|id| {
            let c = &self.scene.cursors[id];
            [c.x, c.y]
        })
    }

    fn assert_three_bodies(&self) {
        let [_, _, w, h] = self.placement.bounds;
        let mut pixels = vec![0; (w * h * 4) as usize];
        let cursors = self.scene.cursors.values().collect::<Vec<_>>();
        let layouts = draw_goop_scene_with_context(
            &mut Canvas::new(w, h, &mut pixels),
            &cursors,
            &self.scene.skin,
            &self.scene.sprite_cache,
            1.5,
            1.5,
            GoopSceneContext::default(),
            &mut |s| s.chars().count() as i32 * 10,
        );
        let centers = self.centers();
        for (i, [x, y]) in centers.into_iter().enumerate() {
            assert!(
                centers
                    .iter()
                    .skip(i + 1)
                    .all(|p| (p[0] - x).hypot(p[1] - y) > 200.0),
                "crowded native body centers: {centers:?}"
            );
            let opaque = ((y as i32 - 12)..(y as i32 + 12))
                .flat_map(|row| {
                    ((x as i32 - 12)..(x as i32 + 12))
                        .map(move |col| ((row * w + col) * 4 + 3) as usize)
                })
                .filter(|&alpha| pixels.get(alpha).is_some_and(|v| *v > 128))
                .count();
            assert!(opaque > 80, "missing body pixels around {x},{y}: {opaque}");
        }
        let titles = layouts
            .iter()
            .map(|l| l.title_text.as_str())
            .collect::<Vec<_>>();
        for name in ["Camera", "Lookdev"] {
            assert!(
                titles.contains(&name),
                "expected a readable role chip for {name}: {titles:?}"
            );
        }
        let a = layouts
            .iter()
            .find(|l| l.title_text == "Camera")
            .unwrap()
            .title_rect;
        let b = layouts
            .iter()
            .find(|l| l.title_text == "Lookdev")
            .unwrap()
            .title_rect;
        assert!(
            a[0] + a[2] < b[0] || b[0] + b[2] < a[0] || a[1] + a[3] < b[1] || b[1] + b[3] < a[1]
        );
    }
}

fn start(id: &str, role: BuddyRole, label: &str) -> BuddyEvent {
    BuddyEvent::SessionStart {
        session: id.into(),
        role,
        parent: (id != "director").then(|| "director".into()),
        label: label.into(),
        dcc_type: Some("maya".into()),
        target: Some(TargetRef {
            pid: Some(std::process::id()),
            hwnd: Some(HWND),
            ..Default::default()
        }),
    }
}
fn status(id: &str, status: BuddyStatus) -> BuddyEvent {
    BuddyEvent::Status {
        session: id.into(),
        status,
        detail: Some("maya.scripting.execute_python".into()),
        progress: None,
        target: None,
    }
}
fn end(id: &str) -> BuddyEvent {
    BuddyEvent::SessionEnd { session: id.into() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn leased_hwnd_only_jobs_stay_in_separate_raster_slots_across_short_requests() {
    #[cfg(windows)]
    let ep = format!(r"\\.\pipe\buddy-rim-{}", std::process::id());
    #[cfg(not(windows))]
    let ep = std::env::temp_dir()
        .join(format!("buddy-rim-{}.sock", std::process::id()))
        .display()
        .to_string();
    let view = Arc::new(Published::default());
    let core = DaemonCore::new(view.clone());
    let (stop, rx) = watch::channel(false);
    let server = tokio::spawn(serve_ipc(ep.clone(), core.clone(), rx));
    let until = Instant::now() + WAIT;
    let jobs = loop {
        let c = BuddyClient::try_connect_to(&ep);
        if c.is_connected() {
            break c;
        }
        assert!(Instant::now() < until);
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let requests = BuddyClient::try_connect_to(&ep);
    let camera_job = BuddyClient::try_connect_to(&ep);
    let roles = [
        ("camera", BuddyRole::Anim, "Camera"),
        ("surface", BuddyRole::Lookdev, "Lookdev"),
    ];
    assert!(jobs.emit_owned_sync(start("director", BuddyRole::Lead, "Director"), WAIT));
    for (id, role, label) in roles {
        let owner = if id == "camera" { &camera_job } else { &jobs };
        assert!(owner.emit_owned_sync(start(id, role, label), WAIT));
    }
    tokio::time::sleep(Duration::from_millis(480)).await;
    core.tick_timers();
    let idle_snapshot = jobs.query(None, WAIT).unwrap();
    let legacy = NativeOverlayRenderer::plan_overlay_events_with_resolver(
        &idle_snapshot,
        |_| true,
        |_| None,
    );
    assert_eq!(
        legacy[&HWND].len(),
        1,
        "detached idle sessions retain single-body collapse"
    );
    let mut surface = Surface::new();
    surface.apply(view.plan());
    surface.advance(90);
    surface.assert_three_bodies();
    let original = surface.centers();
    println!("Retained CPU body centers (overlay-local physical pixels): {original:?}");
    for _ in 0..3 {
        for (id, role, label) in roles {
            assert!(requests.emit_owned_sync(start(id, role, label), WAIT));
            assert!(requests.emit_owned_sync(status(id, BuddyStatus::Busy), WAIT));
        }
        assert!(jobs.emit_owned_sync(status("director", BuddyStatus::Busy), WAIT));
        surface.apply(view.plan());
        surface.advance(3);
        assert_eq!(surface.centers(), original);
        surface.assert_three_bodies();
        assert!(jobs.emit_owned_sync(status("director", BuddyStatus::Idle), WAIT));
        for (id, _, _) in roles {
            assert!(requests.emit_owned_sync(status(id, BuddyStatus::Done), WAIT));
            assert!(requests.emit_owned_sync(end(id), WAIT));
        }
        assert!(
            jobs.query(None, WAIT)
                .unwrap()
                .sessions
                .iter()
                .all(|s| s.status == BuddyStatus::Idle)
        );
        surface.apply(view.plan());
        surface.advance(180);
        for (id, _, _) in roles {
            assert_eq!(surface.scene.cursors[id].mood, SwarmGoopMood::Idle);
        }
        assert_eq!(
            surface.centers(),
            original,
            "a work burst moved a reserved body"
        );
        surface.assert_three_bodies();
    }
    drop(camera_job);
    let until = Instant::now() + WAIT;
    while view.plan().len() != 2 {
        assert!(Instant::now() < until, "camera was not retired on EOF");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    surface.apply(view.plan());
    surface.advance(90);
    assert_eq!(surface.scene.cursors.len(), 2);
    assert_eq!(surface.scene.cursors["surface"].x, original[2][0]);
    assert!(jobs.emit_owned_sync(end("surface"), WAIT));
    surface.apply(view.plan());
    surface.advance(90);
    assert_eq!(surface.scene.cursors.len(), 1);
    assert_eq!(surface.scene.cursors[PRIMARY].mood, SwarmGoopMood::Idle);
    assert!(jobs.emit_owned_sync(end("director"), WAIT));
    stop.send(true).unwrap();
    server.await.unwrap().unwrap();
}
