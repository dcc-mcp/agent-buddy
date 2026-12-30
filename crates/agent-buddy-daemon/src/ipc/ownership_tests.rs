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

const YIELD: &str = r#"{"cmd":"yield_overlay","token":7,"ttl_ms":60000}"#;
const RESTORE: &str = r#"{"cmd":"restore_overlay","token":7}"#;

#[test]
fn only_the_last_matching_restore_releases_the_renderer() {
    let renderer = Arc::new(HeadlessRenderer::new());
    let core = DaemonCore::new(renderer.clone());
    let mut first = super::IpcConnection::new(&core);
    let mut second = super::IpcConnection::new(&core);
    let mut updates = core.subscribe();
    for pipe in [&mut first, &mut second] {
        let response = pipe.handle(YIELD).unwrap().response.unwrap();
        let ack: agent_buddy_protocol::YieldOverlayAck = serde_json::from_str(&response).unwrap();
        assert_eq!(ack.token, 7);
        assert!(ack.yielded);
    }
    core.handle_jsonl(RESTORE).unwrap();
    assert!(updates.try_recv().is_err());
    first.handle(RESTORE).unwrap();
    let super::StreamMessage::Snapshot { seq, snapshot } = updates.try_recv().unwrap() else {
        panic!("expected first release")
    };
    assert!(snapshot.yielded && renderer.is_yielded());
    first.handle(RESTORE).unwrap();
    drop(first);
    assert!(updates.try_recv().is_err());
    assert!(renderer.is_yielded());
    second.handle(RESTORE).unwrap();
    let super::StreamMessage::Snapshot {
        seq: last,
        snapshot,
    } = updates.try_recv().unwrap()
    else {
        panic!("expected final release")
    };
    assert_eq!(last, seq + 1);
    assert!(!snapshot.yielded && !renderer.is_yielded());
    second.handle(RESTORE).unwrap();
    assert!(updates.try_recv().is_err());
}

#[tokio::test]
async fn eof_and_cancellation_release_only_the_disconnected_stream() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let renderer = Arc::new(HeadlessRenderer::new());
    let core = DaemonCore::new(renderer.clone());
    let connect = || async {
        let (client, server) = tokio::io::duplex(512);
        let task = tokio::spawn(super::handle_client_stream(server, core.clone()));
        let mut client = BufReader::new(client);
        client
            .write_all(format!("{YIELD}\n").as_bytes())
            .await
            .unwrap();
        let mut ack = String::new();
        client.read_line(&mut ack).await.unwrap();
        assert!(
            serde_json::from_str::<agent_buddy_protocol::YieldOverlayAck>(&ack)
                .unwrap()
                .yielded
        );
        (client, task)
    };
    let (first, first_task) = connect().await;
    let (_second, second_task) = connect().await;
    drop(first);
    first_task.await.unwrap();
    assert!(core.snapshot(None).yielded && renderer.is_yielded());
    second_task.abort();
    assert!(second_task.await.unwrap_err().is_cancelled());
    assert!(!core.snapshot(None).yielded && !renderer.is_yielded());
    assert_eq!(renderer.snapshot_updates(), 2);
}

#[test]
fn stream_yield_does_not_claim_detached_events_or_http_leases() {
    let renderer = Arc::new(HeadlessRenderer::new());
    let core = DaemonCore::new(renderer.clone());
    core.handle_jsonl(YIELD).unwrap();
    let mut stream = super::IpcConnection::new(&core);
    stream.handle(YIELD).unwrap();
    stream
        .handle(r#"{"cmd":"emit","event":{"type":"status","session":"legacy","status":"busy"}}"#)
        .unwrap();
    drop(stream);
    assert_eq!(core.snapshot(None).sessions.len(), 1);
    assert!(renderer.is_yielded());
    core.handle_jsonl(RESTORE).unwrap();
    assert!(!renderer.is_yielded());
}

#[test]
fn expiry_observed_by_emit_or_query_restores_once() {
    for query_first in [false, true] {
        let renderer = Arc::new(HeadlessRenderer::new());
        let core = DaemonCore::new(renderer.clone());
        core.handle_jsonl(YIELD).unwrap();
        // Move the deadline into the past without sleeping.
        let mut guard = core.reducer.lock().unwrap();
        guard.request_yield(
            &agent_buddy_protocol::YieldOverlayRequest {
                hwnd: None,
                token: 7,
                ttl_ms: 1,
                timeout_ms: None,
            },
            0,
        );
        drop(guard);
        if query_first {
            assert!(!core.snapshot(None).yielded);
            assert!(renderer.is_yielded());
            core.tick_timers();
        } else {
            core.handle_jsonl(
                r#"{"cmd":"emit","event":{"type":"status","session":"legacy","status":"busy"}}"#,
            )
            .unwrap();
        }
        assert!(!renderer.is_yielded());
        core.tick_timers();
        assert_eq!(renderer.snapshot_updates(), 1);
    }
}

#[test]
fn dispatch_is_private_and_lasts_only_for_the_emitting_claim() {
    use super::IpcConnection;
    use agent_buddy_protocol::{PresentationFrame, ToolKind};
    let core = DaemonCore::new(Arc::new(HeadlessRenderer::new()));
    let selected = || {
        core.reducer
            .lock()
            .unwrap()
            .presentation_context()
            .tools
            .get("lead")
            .copied()
    };
    let mut stream = IpcConnection::new(&core);
    let emit = |event, owned, kind| {
        PresentationFrame::emit(event, owned, kind)
            .to_jsonl()
            .unwrap()
    };
    let status = |status| BuddyEvent::Status {
        session: "lead".into(),
        status,
        detail: Some("CUA or MCP".into()),
        progress: None,
        target: None,
    };
    stream
        .handle(&emit(
            BuddyEvent::SessionStart {
                session: "lead".into(),
                label: "MCP".into(),
                role: BuddyRole::Lead,
                parent: None,
                target: None,
                dcc_type: None,
            },
            true,
            None,
        ))
        .unwrap();
    for kind in [ToolKind::Mcp, ToolKind::Cua] {
        stream
            .handle(&emit(status(BuddyStatus::Busy), false, Some(kind)))
            .unwrap();
        assert_eq!(selected(), Some(kind));
        let query = stream
            .handle(r#"{"cmd":"query","token":1}"#)
            .unwrap()
            .response
            .unwrap();
        assert!(!query.contains("tool_kind"));
        let _: agent_buddy_protocol::QuerySnapshotAck = serde_json::from_str(&query).unwrap();
        stream
            .handle(&emit(status(BuddyStatus::Failed), false, None))
            .unwrap();
        assert_eq!(selected(), None);
    }
    stream
        .handle(&emit(status(BuddyStatus::Busy), false, Some(ToolKind::Cua)))
        .unwrap();
    drop(stream);
    assert_eq!(selected(), None);
    assert!(core.snapshot(None).sessions.is_empty());
    core.handle_jsonl(&emit(status(BuddyStatus::Busy), false, Some(ToolKind::Mcp)))
        .unwrap();
    assert_eq!(selected(), Some(ToolKind::Mcp));
    core.handle_jsonl(&emit(status(BuddyStatus::Busy), false, None))
        .unwrap();
    assert_eq!(selected(), None);
}

#[cfg(unix)]
struct SocketDir(std::path::PathBuf);

#[cfg(unix)]
impl SocketDir {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ab-{}-{nonce:x}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

#[cfg(unix)]
impl Drop for SocketDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn back_to_back_connections_survive_pipe_rebuild_window() {
    // Reproduces the Windows CI sequence: an `emit` opens two connections
    // (query + emit_sync), then `status` opens two more immediately. With a
    // single listening pipe instance, a connect landing between accept() and
    // replacement creation fails and `status` reports running:false. Several
    // concurrent instances plus client-side retries must keep every connect
    // alive and every ping answered.
    #[cfg(windows)]
    let ep = format!(r"\\.\pipe\buddy-race-{}", std::process::id());
    #[cfg(not(windows))]
    let directory = SocketDir::new();
    #[cfg(not(windows))]
    let ep = directory.0.join("s").display().to_string();
    let core = DaemonCore::new(Arc::new(HeadlessRenderer::new()));
    let (stop, rx) = watch::channel(false);
    let server = tokio::spawn(serve_ipc(ep.clone(), core, rx));

    let deadline = Instant::now() + Duration::from_secs(3);
    let probe = loop {
        let c = BuddyClient::try_connect_to(&ep);
        if c.is_connected() {
            break c;
        }
        assert!(Instant::now() < deadline, "daemon never started listening");
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert!(probe.ping(Duration::from_secs(1)).is_some());

    // Hammer the listener with back-to-back one-shot connections, each opening
    // an emit + sync pair exactly like a real CLI emit/status cycle.
    for round in 0..40u32 {
        let c = BuddyClient::try_connect_to(&ep);
        assert!(c.is_connected(), "connect {round} landed in a rebuild gap");
        assert!(
            c.ping(Duration::from_secs(1)).is_some(),
            "ping {round} was not answered"
        );
    }

    stop.send(true).unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ipc_query_drives_concurrent_personas_and_preserves_surviving_interaction() {
    #[cfg(windows)]
    let ep = format!(r"\\.\pipe\buddy-plan-{}", std::process::id());
    #[cfg(unix)]
    let directory = SocketDir::new();
    #[cfg(unix)]
    let ep = directory.0.join("s").display().to_string();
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

#[test]
fn idle_root_inventory_is_preserved_while_presentation_returns_to_one_lead() {
    use crate::reducer::BuddyReducer;
    use std::collections::HashSet;
    let mut reducer = BuddyReducer::default();
    // Installed-v2 inventory shape: four idle root leads, exactly one HWND.
    for index in 0..4 {
        reducer.apply_event(
            BuddyEvent::SessionStart {
                session: format!("root-{index}"),
                role: BuddyRole::Lead,
                label: "Director".into(),
                parent: None,
                dcc_type: None,
                target: (index == 0).then_some(TargetRef {
                    hwnd: Some(42),
                    ..Default::default()
                }),
            },
            index * 300,
        );
    }
    let snapshot = reducer.snapshot(6000, None);
    assert_eq!(snapshot.sessions.len(), 4);
    let plan =
        NativeOverlayRenderer::plan_owned_overlay(&snapshot, &HashSet::new(), |_| true, |_| None);
    assert_eq!(plan.values().map(Vec::len).sum::<usize>(), 1);
    assert_eq!(plan[&42][0].name.as_deref(), Some("Voxy"));
    reducer.apply_event(
        BuddyEvent::Status {
            session: "root-2".into(),
            status: BuddyStatus::Busy,
            target: None,
            progress: None,
            detail: None,
        },
        6010,
    );
    let active = reducer.snapshot(6020, None);
    assert_eq!(active.sessions.len(), 4);
    assert_eq!(
        active
            .sessions
            .iter()
            .find(|s| s.session == "root-2")
            .unwrap()
            .status,
        BuddyStatus::Busy
    );
    let plan =
        NativeOverlayRenderer::plan_owned_overlay(&active, &HashSet::new(), |_| true, |_| None);
    assert!(
        !plan[&0].is_empty(),
        "the active desktop director should be presented"
    );

    // An owned specialist alone in another host remains identifiable in standby.
    reducer.reduce(
        BuddyEvent::SessionStart {
            session: "lighting".into(),
            role: BuddyRole::Lookdev,
            label: "Lighting".into(),
            parent: Some("root-0".into()),
            dcc_type: Some("unreal".into()),
            target: Some(TargetRef {
                hwnd: Some(43),
                ..Default::default()
            }),
        },
        Some(1),
        6500,
    );
    let snapshot = reducer.snapshot(14000, None);
    let plan = NativeOverlayRenderer::plan_owned_overlay(
        &snapshot,
        &reducer.owned_sessions(),
        |_| true,
        |_| None,
    );
    assert_eq!(plan[&43][0].verb.as_deref(), Some("Standby"));
    assert_eq!(plan[&43][0].name.as_deref(), Some("Lighting"));
}

#[test]
fn query_observed_decay_is_published_to_subscribers_on_the_next_tick() {
    let core = DaemonCore::new(Arc::new(HeadlessRenderer::new()));
    let mut stream = core.subscribe();
    let t = super::now_ms();
    core.reducer.lock().unwrap().apply_event(
        BuddyEvent::Status {
            session: "done".into(),
            status: BuddyStatus::Done,
            detail: None,
            progress: None,
            target: None,
        },
        t - 10000,
    );
    assert_eq!(core.snapshot(None).sessions[0].status, BuddyStatus::Idle);
    core.tick_timers();
    let super::StreamMessage::Snapshot { snapshot, .. } = stream.try_recv().unwrap() else {
        panic!("expected snapshot")
    };
    assert_eq!(snapshot.sessions[0].status, BuddyStatus::Idle);
    core.tick_timers();
    assert!(stream.try_recv().is_err());
}

#[test]
fn idle_family_preserves_unrelated_active_roots_on_the_window_and_desktop() {
    let mut r = crate::reducer::BuddyReducer::default();
    for (i, (id, parent, hwnd)) in [
        ("parent", None, Some(42)),
        ("child", Some("parent"), Some(42)),
        ("window-worker", None, Some(42)),
        ("desktop-worker", None, None),
    ]
    .into_iter()
    .enumerate()
    {
        r.reduce(
            BuddyEvent::SessionStart {
                session: id.into(),
                role: BuddyRole::Lead,
                label: id.into(),
                parent: parent.map(str::to_owned),
                dcc_type: None,
                target: hwnd.map(|h| TargetRef {
                    hwnd: Some(h),
                    ..Default::default()
                }),
            },
            Some(1),
            i as u64 * 300,
        );
    }
    let status = |id: &str, state| BuddyEvent::Status {
        session: id.into(),
        status: state,
        target: None,
        progress: None,
        detail: None,
    };
    r.reduce(status("window-worker", BuddyStatus::Busy), Some(1), 1000);
    let plan = NativeOverlayRenderer::plan_owned_overlay(
        &r.snapshot(6000, None),
        &r.owned_sessions(),
        |_| true,
        |_| None,
    );
    assert!(plan[&42].iter().any(|e| e.agent_id == "window-worker"));
    assert_eq!(plan[&42][0].name.as_deref(), Some("parent"));
    r.reduce(status("window-worker", BuddyStatus::Idle), Some(1), 6001);
    r.reduce(status("desktop-worker", BuddyStatus::Busy), Some(1), 6002);
    let plan = NativeOverlayRenderer::plan_owned_overlay(
        &r.snapshot(6002, None),
        &r.owned_sessions(),
        |_| true,
        |_| None,
    );
    assert!(plan[&42].iter().any(|e| e.agent_id == "child"));
    assert!(plan.contains_key(&0));
}

#[test]
fn persistent_user_hide_survives_connection_drop_and_unhides_across_connections() {
    use crate::ipc::IpcConnection;

    let core = DaemonCore::new(Arc::new(HeadlessRenderer::new()));
    let mut hide_conn = IpcConnection::new(&core);
    let hide_resp = hide_conn
        .handle(r#"{"cmd":"hide_overlay","token":42,"ttl_ms":60000,"timeout_ms":250}"#)
        .unwrap()
        .response
        .expect("hide_overlay must return an ack");
    let hide_ack: agent_buddy_protocol::UserHideAck = serde_json::from_str(&hide_resp).unwrap();
    assert!(hide_ack.ok);
    assert!(hide_ack.hidden);
    assert_eq!(hide_ack.token, 42);
    drop(hide_conn);

    // Must remain hidden after the CLI connection closes.
    assert!(core.snapshot(None).yielded);

    // Wrong token on another connection must NOT clear user hide.
    let mut wrong_conn = IpcConnection::new(&core);
    let wrong_resp = wrong_conn
        .handle(r#"{"cmd":"unhide_overlay","token":999}"#)
        .unwrap()
        .response
        .expect("unhide_overlay must return an ack");
    let wrong_ack: agent_buddy_protocol::UserHideAck = serde_json::from_str(&wrong_resp).unwrap();
    assert!(!wrong_ack.ok);
    assert!(wrong_ack.hidden);
    assert!(core.snapshot(None).yielded);

    // Matching token on a different connection restores the overlay.
    let mut unhide_conn = IpcConnection::new(&core);
    let unhide_resp = unhide_conn
        .handle(r#"{"cmd":"unhide_overlay","token":42}"#)
        .unwrap()
        .response
        .expect("unhide_overlay must return an ack");
    let unhide_ack: agent_buddy_protocol::UserHideAck = serde_json::from_str(&unhide_resp).unwrap();
    assert!(unhide_ack.ok);
    assert!(!unhide_ack.hidden);
    assert!(!core.snapshot(None).yielded);
}

#[test]
fn query_reports_active_work_for_queued_pending_spawns() {
    use crate::reducer::{BuddyReducer, ReducerConfig};

    let mut r = BuddyReducer::new(ReducerConfig::default());
    // First session appears immediately and becomes idle.
    r.reduce(
        BuddyEvent::SessionStart {
            session: "a".into(),
            role: BuddyRole::Lead,
            label: "A".into(),
            parent: None,
            dcc_type: None,
            target: None,
        },
        None,
        1_000,
    );
    r.reduce(
        BuddyEvent::Status {
            session: "a".into(),
            status: BuddyStatus::Idle,
            detail: None,
            progress: None,
            target: None,
        },
        None,
        1_001,
    );
    assert!(!r.has_active_work());

    // Second session within spawn stagger stays queued in pending_spawns.
    r.reduce(
        BuddyEvent::SessionStart {
            session: "b".into(),
            role: BuddyRole::Lead,
            label: "B".into(),
            parent: None,
            dcc_type: None,
            target: None,
        },
        None,
        1_010,
    );
    r.reduce(
        BuddyEvent::Status {
            session: "b".into(),
            status: BuddyStatus::Busy,
            detail: Some("queued work".into()),
            progress: None,
            target: None,
        },
        None,
        1_011,
    );
    let snap = r.snapshot(1_011, None);
    assert_eq!(snap.sessions.len(), 1, "queued session must stay hidden");
    assert!(
        r.has_active_work(),
        "queued active session must block quit/update"
    );
}

#[test]
fn quit_if_idle_refuses_active_work_and_blocks_subsequent_emits() {
    let core = DaemonCore::new(Arc::new(HeadlessRenderer::new()));
    let (quit_tx, quit_rx) = watch::channel(false);
    core.attach_graceful_quit(quit_tx);

    let emit_status = |st: BuddyStatus| {
        agent_buddy_protocol::BuddyCommand::Emit {
            protocol_version: agent_buddy_protocol::PROTOCOL_VERSION,
            event: BuddyEvent::Status {
                session: "s".into(),
                status: st,
                detail: None,
                progress: None,
                target: None,
            },
        }
        .to_jsonl()
        .unwrap()
    };

    core.handle_jsonl(&emit_status(BuddyStatus::Busy)).unwrap();
    let busy_resp = core
        .handle_jsonl(r#"{"cmd":"quit_if_idle","token":7}"#)
        .unwrap()
        .expect("quit_if_idle must return an ack");
    let busy_ack: agent_buddy_protocol::QuitAck = serde_json::from_str(&busy_resp).unwrap();
    assert!(!busy_ack.ok);
    assert_eq!(busy_ack.reason.as_deref(), Some("active_work"));
    assert!(!*quit_rx.borrow());

    let end_session = agent_buddy_protocol::BuddyCommand::Emit {
        protocol_version: agent_buddy_protocol::PROTOCOL_VERSION,
        event: BuddyEvent::SessionEnd {
            session: "s".into(),
        },
    }
    .to_jsonl()
    .unwrap();
    core.handle_jsonl(&end_session).unwrap();
    let idle_resp = core
        .handle_jsonl(r#"{"cmd":"quit_if_idle","token":8}"#)
        .unwrap()
        .expect("quit_if_idle must return an ack");
    let idle_ack: agent_buddy_protocol::QuitAck = serde_json::from_str(&idle_resp).unwrap();
    assert!(idle_ack.ok);
    assert!(*quit_rx.borrow());

    // Subsequent emits after shutdown acceptance must not be admitted.
    core.handle_jsonl(&emit_status(BuddyStatus::Busy)).unwrap();
    assert!(!core.has_active_work());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serve_ipc_delivers_quit_ack_before_signalling_shutdown() {
    #[cfg(windows)]
    let ep = format!(r"\\.\pipe\buddy-quit-ack-{}", std::process::id());
    #[cfg(not(windows))]
    let directory = SocketDir::new();
    #[cfg(not(windows))]
    let ep = directory.0.join("s").display().to_string();

    let core = DaemonCore::new(Arc::new(HeadlessRenderer::new()));
    let (quit_tx, mut quit_rx) = watch::channel(false);
    core.attach_graceful_quit(quit_tx);
    let (stop_tx, stop_rx) = watch::channel(false);
    let server = tokio::spawn(serve_ipc(ep.clone(), Arc::clone(&core), stop_rx));

    let deadline = Instant::now() + Duration::from_secs(3);
    let client = loop {
        let c = BuddyClient::try_connect_to(&ep);
        if c.is_connected() {
            break c;
        }
        assert!(Instant::now() < deadline, "daemon never started listening");
        tokio::time::sleep(Duration::from_millis(5)).await;
    };

    let emit_busy = agent_buddy_protocol::BuddyCommand::Emit {
        protocol_version: agent_buddy_protocol::PROTOCOL_VERSION,
        event: BuddyEvent::Status {
            session: "s".into(),
            status: BuddyStatus::Busy,
            detail: None,
            progress: None,
            target: None,
        },
    }
    .to_jsonl()
    .unwrap();
    core.handle_jsonl(&emit_busy).unwrap();

    let busy_ack = client
        .quit_if_idle(Duration::from_secs(1))
        .expect("busy quit_if_idle must receive QuitAck over IPC");
    assert!(!busy_ack.ok);
    assert_eq!(busy_ack.reason.as_deref(), Some("active_work"));
    assert!(!*quit_rx.borrow());

    let end_session = agent_buddy_protocol::BuddyCommand::Emit {
        protocol_version: agent_buddy_protocol::PROTOCOL_VERSION,
        event: BuddyEvent::SessionEnd {
            session: "s".into(),
        },
    }
    .to_jsonl()
    .unwrap();
    core.handle_jsonl(&end_session).unwrap();

    let daemon_exit = tokio::spawn(async move {
        quit_rx.changed().await.unwrap();
        let _ = stop_tx.send(true);
        server.await.unwrap().unwrap();
    });

    let idle_client = client.clone();
    let idle_ack =
        tokio::task::spawn_blocking(move || idle_client.quit_if_idle(Duration::from_secs(2)))
            .await
            .unwrap()
            .expect("idle quit_if_idle must receive QuitAck before server shuts down");
    assert!(idle_ack.ok);
    assert_eq!(idle_ack.reason, None);
    assert_eq!(idle_ack.pid, std::process::id());

    tokio::time::timeout(Duration::from_secs(2), daemon_exit)
        .await
        .expect("daemon did not exit after QuitAck")
        .unwrap();

    assert!(core.is_shutting_down());
    core.handle_jsonl(&emit_busy).unwrap();
    assert!(!core.has_active_work());
}
