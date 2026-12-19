//! Private IPC test fixture for an explicit set of DCC-CUA recording tasks.
//! No public endpoints, desktop-wide lead, launcher, guardian or installation.
use agent_buddy_daemon::{
    ipc::{DaemonCore, now_ms, serve_ipc},
    reducer::PresentationContext,
    renderer::{NativeOverlayRenderer, OverlayRenderer},
};
use agent_buddy_protocol::DaemonSnapshot;
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::sync::watch;

struct Scoped<R> {
    inner: R,
    allowed: BTreeMap<String, (u32, u64)>,
}
impl<R: OverlayRenderer> OverlayRenderer for Scoped<R> {
    fn is_headless(&self) -> bool {
        false
    }
    fn on_snapshot(&self, s: &DaemonSnapshot) {
        self.on_presentation(s, &PresentationContext::default())
    }
    fn on_presentation(&self, s: &DaemonSnapshot, c: &PresentationContext) {
        if !c.matches_window_scope(s, &self.allowed) {
            eprintln!("{} refused out-of-scope snapshot", now_ms());
            self.inner.on_presentation(
                &DaemonSnapshot {
                    sessions: Vec::new(),
                    ..s.clone()
                },
                &PresentationContext::default(),
            );
            return;
        }
        println!(
            "{} {}",
            now_ms(),
            s.sessions
                .iter()
                .map(|v| format!(
                    "{}={:?}",
                    v.session,
                    if v.active_interaction.is_some() {
                        agent_buddy_protocol::BuddyStatus::Busy
                    } else {
                        v.status
                    }
                ))
                .collect::<Vec<_>>()
                .join(" ")
        );
        self.inner.on_presentation(s, c)
    }
    fn yield_overlay(&self, h: Option<u64>, d: Duration) -> bool {
        println!("{} yield {:?}", now_ms(), h);
        self.inner.yield_overlay(h, d)
    }
    fn restore_overlay(&self) {
        println!("{} restore", now_ms());
        self.inner.restore_overlay()
    }
}
#[allow(dead_code)]
#[tokio::main(flavor = "multi_thread", worker_threads = 3)]
async fn main() {
    run(std::env::args().skip(1)).await;
}

pub async fn run(mut args: impl Iterator<Item = String>) {
    let tag = args.next().unwrap();
    assert!(tag.len() == 32 && tag.bytes().all(|c| c.is_ascii_hexdigit()));
    let endpoint = format!(r"\\.\pipe\dcc-buddy-review-{tag}");
    let mut allowed = BTreeMap::new();
    while let Some(id) = args.next() {
        let pid = args.next().unwrap().parse::<u32>().unwrap();
        let hwnd = args.next().unwrap().parse::<u64>().unwrap();
        assert!(pid != 0 && hwnd != 0 && allowed.insert(id, (pid, hwnd)).is_none());
    }
    assert!(!allowed.is_empty());
    let inner = NativeOverlayRenderer::with_options(None, false);
    #[cfg(all(windows, feature = "window-review"))]
    let inner =
        inner.with_window_review(std::env::var("DCC_BUDDY_REVIEW_SCAN_30HZ").as_deref() == Ok("1"));
    let core = DaemonCore::for_desktop(Arc::new(Scoped { inner, allowed }));
    let (tx, rx) = watch::channel(false);
    let server = tokio::spawn(serve_ipc(endpoint, core.clone(), rx));
    let until = std::time::Instant::now() + Duration::from_secs(2400);
    println!("ready");
    while !server.is_finished()
        && std::time::Instant::now() < until
        && !std::path::Path::new("finish").exists()
    {
        tokio::time::sleep(Duration::from_millis(40)).await;
        core.tick_timers();
    }
    let _ = tx.send(true);
    server.await.unwrap().unwrap();
}

#[test]
fn review_forwards_only_exact_session_pid_and_window() {
    use agent_buddy_daemon::{reducer::BuddyReducer, renderer::HeadlessRenderer};
    use agent_buddy_protocol::{BuddyEvent, BuddyRole, TargetRef};

    let scoped = Scoped {
        inner: HeadlessRenderer::new(),
        allowed: BTreeMap::from([("artist".into(), (12, 34))]),
    };
    let mut reducer = BuddyReducer::default();
    reducer.apply_event(
        BuddyEvent::SessionStart {
            session: "artist".into(),
            role: BuddyRole::Model,
            label: "Artist".into(),
            parent: None,
            dcc_type: None,
            target: Some(TargetRef {
                pid: Some(12),
                hwnd: Some(34),
                ..Default::default()
            }),
        },
        1,
    );
    let mut snapshot = reducer.snapshot(2, None);
    scoped.on_snapshot(&snapshot);
    assert_eq!(scoped.inner.snapshot_updates(), 1);
    for (id, pid, hwnd) in [
        ("other", 12, Some(34)),
        ("artist", 13, Some(34)),
        ("artist", 12, Some(35)),
        ("artist", 12, None),
    ] {
        let session = &mut snapshot.sessions[0];
        session.session = id.into();
        let target = session.target.as_mut().unwrap();
        target.pid = Some(pid);
        target.hwnd = hwnd;
        scoped.on_snapshot(&snapshot);
    }
    assert_eq!(scoped.inner.snapshot_updates(), 1);
}
