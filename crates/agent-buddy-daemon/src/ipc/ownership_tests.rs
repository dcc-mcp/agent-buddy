use super::{DaemonCore, serve_ipc};
use crate::renderer::{HeadlessRenderer, NativeOverlayRenderer};
use agent_buddy_client::BuddyClient;
use agent_buddy_protocol::skin::SwarmCursorTool;
use agent_buddy_protocol::{
    BuddyEvent, BuddyRole, BuddyStatus, InteractionKind, InteractionPhase, TargetRef,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ipc_query_drives_concurrent_personas_and_preserves_surviving_interaction() {
    #[cfg(windows)]
    let ep = format!(r"\\.\pipe\buddy-plan-{}", std::process::id());
    #[cfg(not(windows))]
    let ep = std::env::temp_dir()
        .join(format!("buddy-plan-{}.sock", std::process::id()))
        .display()
        .to_string();
    let core = DaemonCore::new(Arc::new(HeadlessRenderer::new()));
    let (stop, rx) = watch::channel(false);
    let server = tokio::spawn(serve_ipc(ep.clone(), core, rx));
    let wait = Duration::from_secs(3);
    let deadline = Instant::now() + wait;
    let model = loop {
        let c = BuddyClient::try_connect_to(&ep);
        if c.is_connected() {
            break c;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let look = BuddyClient::try_connect_to(&ep);
    let second_model = BuddyClient::try_connect_to(&ep);
    let target = TargetRef {
        pid: Some(std::process::id()),
        hwnd: Some(42),
        ..Default::default()
    };
    let pid_only = TargetRef {
        hwnd: None,
        ..target.clone()
    };
    for (client, session, role, target) in [
        (&model, "model", BuddyRole::Model, &target),
        (&look, "look", BuddyRole::Lookdev, &target),
        (&second_model, "model", BuddyRole::Model, &pid_only),
    ] {
        assert!(client.emit_owned_sync(
            BuddyEvent::SessionStart {
                session: session.into(),
                role,
                label: session.into(),
                parent: Some("director".into()),
                dcc_type: None,
                target: Some(target.clone())
            },
            wait
        ));
        assert!(client.emit_owned_sync(
            BuddyEvent::Status {
                session: session.into(),
                status: BuddyStatus::Busy,
                progress: None,
                detail: None,
                target: None
            },
            wait
        ));
    }
    assert!(model.emit_owned_sync(
        BuddyEvent::Status {
            session: "model".into(),
            status: BuddyStatus::Idle,
            detail: None,
            progress: None,
            target: None,
        },
        wait
    ));
    assert!(model.emit_owned_sync(
        BuddyEvent::Interaction {
            session: "model".into(),
            kind: InteractionKind::Type { text_len: 7 },
            phase: InteractionPhase::Begin,
            target: pid_only
        },
        wait
    ));
    let concurrent = model.query(Some("model"), wait).unwrap().sessions.remove(0);
    assert_eq!(concurrent.status, BuddyStatus::Busy);
    assert!(concurrent.active_interaction.is_some());
    assert!(model.emit_owned_sync(
        BuddyEvent::Status {
            session: "model".into(),
            status: BuddyStatus::Busy,
            detail: None,
            progress: None,
            target: None,
        },
        wait
    ));
    assert!(second_model.emit_owned_sync(
        BuddyEvent::Status {
            session: "model".into(),
            status: BuddyStatus::Failed,
            detail: Some("separate scope".into()),
            progress: None,
            target: None
        },
        wait
    ));
    assert!(second_model.emit_owned_sync(
        BuddyEvent::SessionEnd {
            session: "model".into()
        },
        wait
    ));

    let limit = Instant::now() + wait;
    let snapshot = loop {
        let s = model.query(None, wait).unwrap();
        if s.sessions.len() == 2 {
            break s;
        }
        assert!(Instant::now() < limit);
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let actor = snapshot
        .sessions
        .iter()
        .find(|s| s.session == "model")
        .unwrap();
    assert_eq!(actor.status, BuddyStatus::Busy);
    assert_eq!(
        actor.active_interaction.as_ref().unwrap().target.hwnd,
        Some(42)
    );
    let plan =
        NativeOverlayRenderer::plan_overlay_events_with_resolver(&snapshot, |h| h == 42, |_| None);
    let events = &plan[&42];
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .any(|e| e.role.as_deref() == Some("model") && e.tool == SwarmCursorTool::Type)
    );
    assert!(events.iter().any(|e| e.role.as_deref() == Some("lookdev")));
    assert!(look.emit_owned_sync(
        BuddyEvent::SessionEnd {
            session: "look".into()
        },
        wait
    ));
    let s = model.query(None, wait).unwrap();
    let plan = NativeOverlayRenderer::plan_overlay_events_with_resolver(&s, |h| h == 42, |_| None);
    assert_eq!(plan[&42].len(), 1);
    assert_eq!(plan[&42][0].tool, SwarmCursorTool::Type);
    drop((model, look, second_model));
    stop.send(true).unwrap();
    server.await.unwrap().unwrap();
}
