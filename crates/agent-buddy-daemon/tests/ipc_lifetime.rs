use agent_buddy_client::BuddyClient;
use agent_buddy_protocol::{BuddyEvent, BuddyRole, BuddyStatus, SessionSnapshot, TargetRef};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(3);

struct Daemon {
    child: Child,
    dir: PathBuf,
    endpoint: String,
}

impl Daemon {
    fn location(name: &str) -> (PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("buddy-{name}-{}", std::process::id()));
        #[cfg(windows)]
        let endpoint = format!(r"\\.\pipe\buddy-{name}-{}", std::process::id());
        #[cfg(not(windows))]
        let endpoint = dir.join("buddy.sock").to_str().unwrap().to_owned();
        (dir, endpoint)
    }

    fn launch(binary: &str, name: &str) -> Self {
        let (dir, endpoint) = Self::location(name);
        std::fs::create_dir(&dir).unwrap();
        let mut cmd = Command::new(binary);
        cmd.args([
            "--headless",
            "--no-guardian",
            "--endpoint",
            &endpoint,
            "--http-addr",
            "127.0.0.1:0",
        ])
        .env("HOME", &dir)
        .env("USERPROFILE", &dir);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        Self {
            child: cmd.spawn().unwrap(),
            dir,
            endpoint,
        }
    }

    fn connect(&self) -> BuddyClient {
        let deadline = Instant::now() + WAIT;
        loop {
            let client = BuddyClient::try_connect_to(&self.endpoint);
            if client.is_connected() {
                return client;
            }
            assert!(
                Instant::now() < deadline,
                "private daemon did not accept connections"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn start(id: &str, target: Option<TargetRef>) -> BuddyEvent {
    BuddyEvent::SessionStart {
        session: id.into(),
        role: BuddyRole::Model,
        parent: Some("dispatcher".into()),
        label: "Modeler".into(),
        dcc_type: Some("maya".into()),
        target,
    }
}

fn status(id: &str, status: BuddyStatus, target: Option<TargetRef>) -> BuddyEvent {
    BuddyEvent::Status {
        session: id.into(),
        status,
        detail: Some(status.as_str().into()),
        progress: None,
        target,
    }
}

fn end(id: &str) -> BuddyEvent {
    BuddyEvent::SessionEnd { session: id.into() }
}

fn target(pid: u32, hwnd: Option<u64>) -> Option<TargetRef> {
    Some(TargetRef {
        pid: Some(pid),
        hwnd,
        ..Default::default()
    })
}

fn actor(reader: &BuddyClient, id: &str) -> SessionSnapshot {
    reader
        .query(Some(id), WAIT)
        .unwrap()
        .sessions
        .into_iter()
        .next()
        .unwrap()
}

fn wait_removed(reader: &BuddyClient, id: &str) {
    let limit = Instant::now() + WAIT;
    while !reader.query(Some(id), WAIT).unwrap().sessions.is_empty() {
        assert!(Instant::now() < limit, "actor survived EOF");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn cli_specialist_without_label_preserves_its_role_and_known_actor() {
    let daemon = Daemon::launch(env!("CARGO_BIN_EXE_agent-buddy-daemon"), "r2-cli");
    let reader = daemon.connect();
    let emit = |status: &str, label: Option<&str>| {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_agent-buddy"));
        cli.args([
            "emit",
            "--endpoint",
            &daemon.endpoint,
            "--session",
            "worker",
            "--status",
            status,
            "--role",
            "rig",
        ]);
        if let Some(label) = label {
            cli.args(["--label", label]);
        }
        assert!(cli.status().unwrap().success());
    };
    emit("busy", None);
    assert_eq!(actor(&reader, "worker").role, BuddyRole::Rig);
    emit("failed", Some("Rig review"));
    emit("done", None);
    let preserved = actor(&reader, "worker");
    assert_eq!(preserved.label, "Rig review");
    assert_eq!(preserved.status, BuddyStatus::Failed);
}

#[test]
fn independent_native_connections_release_only_their_work() {
    let daemon = Daemon::launch(env!("CARGO_BIN_EXE_agent-buddy-daemon"), "ownership");
    let a = daemon.connect();
    let b = daemon.connect();
    let observer = daemon.connect();
    let pid = std::process::id();
    let id = "model";
    assert!(a.emit_owned_sync(start(id, target(pid, Some(42))), WAIT));
    assert!(a.emit_owned_sync(status(id, BuddyStatus::Busy, None), WAIT));
    let original = actor(&observer, id);
    // The same client can use a detached scope without acquiring or ending its managed claim.
    assert!(a.emit_sync(status(id, BuddyStatus::Capture, None), WAIT));
    assert_eq!(actor(&observer, id).status, BuddyStatus::Capture);
    assert!(a.emit_sync(end(id), WAIT));
    assert_eq!(actor(&observer, id), original);

    let sparse_start = BuddyEvent::SessionStart {
        session: id.into(),
        role: BuddyRole::Lead,
        parent: None,
        label: id.into(),
        dcc_type: None,
        target: target(pid, None),
    };
    assert!(b.emit_owned_sync(sparse_start.clone(), WAIT));
    assert!(b.emit_owned_sync(sparse_start, WAIT));
    assert_eq!(actor(&observer, id), original);
    for terminal in [BuddyStatus::Done, BuddyStatus::Failed, BuddyStatus::Idle] {
        assert!(b.emit_owned_sync(status(id, terminal, None), WAIT));
        assert_eq!(actor(&observer, id), original);
    }
    // A terminal idle from the previously higher-priority owner reveals the
    // surviving busy claim immediately, before the end frame.
    assert!(b.emit_owned_sync(status(id, BuddyStatus::Capture, None), WAIT));
    assert_eq!(actor(&observer, id).status, BuddyStatus::Capture);
    assert!(b.emit_owned_sync(status(id, BuddyStatus::Idle, None), WAIT));
    assert_eq!(actor(&observer, id), original);
    // An unrelated detached end cannot retire a strictly managed actor.
    assert!(observer.emit_sync(end(id), WAIT));
    assert!(b.emit_owned_sync(end(id), WAIT));
    assert_eq!(actor(&observer, id), original);
    assert!(b.emit_owned_sync(start(id, None), WAIT));
    assert!(b.emit_owned_sync(status(id, BuddyStatus::Capture, target(pid, None)), WAIT));
    assert_eq!(actor(&observer, id).target.unwrap().hwnd, Some(42));
    assert!(b.emit_owned_sync(start("queued", None), WAIT));
    drop(b);
    let limit = Instant::now() + WAIT;
    while actor(&observer, id).status != BuddyStatus::Busy {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(250));
    wait_removed(&observer, "queued");
    assert_eq!(actor(&observer, id), original);
    assert!(a.emit_owned_sync(
        status(id, BuddyStatus::Capture, target(pid, Some(84))),
        WAIT
    ));
    assert_eq!(actor(&observer, id).target.unwrap().hwnd, Some(84));
    assert!(a.emit_owned_sync(
        status(id, BuddyStatus::Capture, target(pid + 1, None)),
        WAIT
    ));
    assert_eq!(actor(&observer, id).target.unwrap().hwnd, None);
    drop(a);
    wait_removed(&observer, id);
    // The detached session remains writable across three separate one-shot connections.
    assert!(daemon.connect().emit_sync(start("detached", None), WAIT));
    assert!(
        daemon
            .connect()
            .emit_sync(status("detached", BuddyStatus::Busy, None), WAIT)
    );
    assert!(
        daemon
            .connect()
            .emit_owned_sync(start("detached", None), WAIT)
    );
    assert_eq!(actor(&observer, "detached").status, BuddyStatus::Busy);
    assert!(daemon.connect().emit_sync(end("detached"), WAIT));
    wait_removed(&observer, "detached");
}

#[test]
#[ignore = "set BUDDY_LEGACY_DAEMON to a shipped pre-capability daemon binary"]
fn shipped_v2_leaves_legacy_actor_untouched_by_managed_client() {
    let binary = std::env::var("BUDDY_LEGACY_DAEMON").unwrap();
    let daemon = Daemon::launch(&binary, "legacy");
    let reader = daemon.connect();
    let id = "protected";
    assert!(daemon.connect().emit_sync(start(id, None), WAIT));
    assert!(reader.emit_sync(status(id, BuddyStatus::Busy, None), WAIT));
    let before = reader.query(Some(id), WAIT).unwrap();
    let managed = daemon.connect();
    for event in [
        start(id, None),
        status(id, BuddyStatus::Failed, None),
        end(id),
    ] {
        assert!(!managed.emit_owned_sync(event, WAIT));
    }
    drop(managed);
    let after = reader.query(Some(id), WAIT).unwrap();
    assert_eq!(before.seq, after.seq);
    assert_eq!(before.sessions, after.sessions);
    println!(
        "Shipped v2 daemon {:?}; isolated PID {}; preserved actor {:?}, sequence {}",
        reader.ping(WAIT).unwrap().version,
        daemon.child.id(),
        id,
        after.seq
    );
}

#[test]
fn status_after_emit_reports_running_under_back_to_back_connects() {
    // Reproduces the Windows CI sequence that regressed: an `emit` opens two
    // connections back to back (query + emit_sync), then `status --json` probes
    // immediately. Without spare pipe instances + connect retries, the status
    // probe landed in the listener rebuild window and reported running:false.
    let daemon = Daemon::launch(env!("CARGO_BIN_EXE_agent-buddy-daemon"), "emit-status");
    let reader = daemon.connect();

    for round in 0..10u32 {
        let mut emit = Command::new(env!("CARGO_BIN_EXE_agent-buddy"));
        emit.args([
            "emit",
            "--endpoint",
            &daemon.endpoint,
            "--session",
            "race",
            "--status",
            "busy",
        ]);
        assert!(
            emit.status().unwrap().success(),
            "emit {round} must not fail"
        );

        let mut status = Command::new(env!("CARGO_BIN_EXE_agent-buddy"));
        status.args([
            "status",
            "--endpoint",
            &daemon.endpoint,
            "--http-addr",
            "127.0.0.1:0",
            "--json",
        ]);
        let out = status.output().unwrap();
        assert!(
            out.status.success(),
            "status {round} must exit 0: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            json["running"].as_bool(),
            Some(true),
            "status {round} must report running: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }

    assert_eq!(reader.query(Some("race"), WAIT).unwrap().sessions.len(), 1);
}

#[test]
fn managed_only_producer_reconnects_after_initial_miss() {
    let name = "owned-reconnect";
    let (_, endpoint) = Daemon::location(name);
    let client = BuddyClient::try_connect_to(endpoint);
    assert!(!client.is_connected());
    let daemon = Daemon::launch(env!("CARGO_BIN_EXE_agent-buddy-daemon"), name);
    let deadline = Instant::now() + Duration::from_secs(12);
    while !client.emit_owned_sync(start("reconnected", None), WAIT) {
        assert!(
            Instant::now() < deadline,
            "managed producer failed to reconnect"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(client.emit_owned_sync(status("reconnected", BuddyStatus::Busy, None), WAIT));
    assert_eq!(
        actor(&daemon.connect(), "reconnected").status,
        BuddyStatus::Busy
    );
}
