//! Async multi-instance IPC server (Windows Named Pipe / Unix Socket) and
//! single-instance lock + `Ping` adoption for `agent-buddy-daemon`.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_buddy_client::BuddyClient;
use agent_buddy_protocol::{
    BuddyCommand, BuddyEvent, DEFAULT_ENDPOINT, DaemonSnapshot, MAX_FRAME_BYTES, PROTOCOL_VERSION,
    PongAck, PresentationFrame, QuerySnapshotAck, QuitAck, TimestampedBuddyEvent, UserHideAck,
    YieldOverlayAck, resolve_lock_path, resolve_runtime_dir,
};
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, watch};

use crate::reducer::BuddyReducer;
use crate::renderer::OverlayRenderer;
mod presentation;

pub const DAEMON_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Broadcast event payload consumed by HTTP SSE and WebSocket subscribers.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum StreamMessage {
    Event {
        seq: u64,
        event: TimestampedBuddyEvent,
        snapshot: DaemonSnapshot,
    },
    Snapshot {
        seq: u64,
        snapshot: DaemonSnapshot,
    },
}

/// Shared runtime state passed to IPC servers, HTTP/WS/SSE handlers, and tick loops.
pub struct DaemonCore {
    reducer: Mutex<BuddyReducer>,
    renderer: Arc<dyn OverlayRenderer>,
    stream_tx: broadcast::Sender<StreamMessage>,
    http_addr: Mutex<Option<String>>,
    pid: u32,
    next_owner: AtomicU64,
    // Keep publications in reducer order while allowing snapshot queries during rendering.
    publication: Mutex<()>,
    shutting_down: AtomicBool,
    graceful_quit_tx: Mutex<Option<watch::Sender<bool>>>,
}

struct HandledCommand {
    response: Option<String>,
    deferred_quit: Option<watch::Sender<bool>>,
}

impl HandledCommand {
    fn none() -> Self {
        Self {
            response: None,
            deferred_quit: None,
        }
    }

    fn reply(json: String) -> Self {
        Self {
            response: Some(json),
            deferred_quit: None,
        }
    }
}

impl DaemonCore {
    /// Native daemons acknowledge accepted state without waiting for the
    /// Windows compositor. Keep headless and synchronous embedders unchanged.
    pub fn for_desktop(renderer: Arc<dyn OverlayRenderer>) -> Arc<Self> {
        if renderer.is_headless() {
            return Self::new(renderer);
        }
        match presentation::PresentationWorker::start(Arc::clone(&renderer)) {
            Ok(worker) => Self::new(Arc::new(worker)),
            Err(error) => {
                tracing::warn!("presentation worker unavailable, using inline renderer: {error}");
                Self::new(renderer)
            }
        }
    }

    pub fn new(renderer: Arc<dyn OverlayRenderer>) -> Arc<Self> {
        let (stream_tx, _) = broadcast::channel(256);
        Arc::new(Self {
            reducer: Mutex::new(BuddyReducer::default()),
            renderer,
            stream_tx,
            http_addr: Mutex::new(None),
            pid: std::process::id(),
            next_owner: AtomicU64::new(1),
            publication: Mutex::new(()),
            shutting_down: AtomicBool::new(false),
            graceful_quit_tx: Mutex::new(None),
        })
    }

    pub fn attach_graceful_quit(&self, tx: watch::Sender<bool>) {
        if let Ok(mut guard) = self.graceful_quit_tx.lock() {
            *guard = Some(tx);
        }
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::Acquire)
    }

    pub fn has_active_work(&self) -> bool {
        let mut guard = self
            .reducer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.tick_for_query(now_ms());
        guard.has_active_work()
    }

    /// Atomically verify idle state (including queued spawns) and stop admitting
    /// new work, returning the shutdown sender so callers can signal exit after
    /// flushing the `QuitAck` response.
    fn prepare_graceful_shutdown(&self) -> Result<watch::Sender<bool>, &'static str> {
        let mut guard = self
            .reducer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Use tick_for_query so any expired hide/yield lease is republished if quit is refused.
        guard.tick_for_query(now_ms());
        if guard.has_active_work() {
            return Err("active_work");
        }
        let tx = self
            .graceful_quit_tx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or("unsupported")?;
        self.shutting_down.store(true, Ordering::Release);
        Ok(tx)
    }

    /// Atomically verify idle state (including queued spawns) and stop admitting
    /// new work before signalling graceful daemon shutdown.
    pub fn try_begin_graceful_shutdown(&self) -> Result<(), &'static str> {
        let tx = self.prepare_graceful_shutdown()?;
        let _ = tx.send(true);
        Ok(())
    }

    pub fn set_http_addr(&self, addr: Option<String>) {
        if let Ok(mut guard) = self.http_addr.lock() {
            *guard = addr;
        }
    }

    pub fn http_addr(&self) -> Option<String> {
        self.http_addr.lock().ok().and_then(|g| g.clone())
    }

    pub fn subscribe(&self) -> broadcast::Receiver<StreamMessage> {
        self.stream_tx.subscribe()
    }

    pub fn snapshot(&self, session: Option<&str>) -> DaemonSnapshot {
        self.snapshot_with_activity(session).0
    }

    pub fn snapshot_with_activity(&self, session: Option<&str>) -> (DaemonSnapshot, bool) {
        let now = now_ms();
        let mut guard = self
            .reducer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.tick_for_query(now);
        let active = guard.has_active_work();
        (guard.snapshot(now, session), active)
    }

    pub fn tick_timers(&self) {
        self.update_and_publish(|guard, now| {
            guard.tick(now);
            None
        });
    }

    // Emits and restores also sweep TTLs. Whichever operation observes the
    // last lease ending must restore once, in the same order as publication.
    fn update_and_publish(
        &self,
        update: impl FnOnce(&mut BuddyReducer, u64) -> Option<TimestampedBuddyEvent>,
    ) {
        let _publication = self.publication.lock().unwrap_or_else(|p| p.into_inner());
        let mut guard = self.reducer.lock().unwrap_or_else(|p| p.into_inner());
        let now = now_ms();
        let seq = guard.seq();
        let before_yield = guard.take_expired_yield() || guard.is_yielded();
        let event = update(&mut guard, now);
        // A read-only query may have observed expiry before this update.
        if !guard.take_replan_due() && guard.seq() == seq {
            return;
        }
        let snapshot = guard.snapshot(now, None);
        let context = guard.presentation_context();
        drop(guard);
        if before_yield && !snapshot.yielded {
            self.renderer.restore_overlay();
        }
        self.renderer.on_presentation(&snapshot, &context);
        let seq = snapshot.seq;
        let message = match event {
            Some(event) => StreamMessage::Event {
                seq,
                event,
                snapshot,
            },
            None => StreamMessage::Snapshot { seq, snapshot },
        };
        let _ = self.stream_tx.send(message);
    }

    /// Process a single JSONL frame and return `Some(response_jsonl)` for
    /// synchronous commands (`YieldOverlay`, `Query`, `Ping`).
    pub fn handle_jsonl(&self, line: &str) -> Result<Option<String>, serde_json::Error> {
        let handled = self.handle_command(serde_json::from_str(line)?, None, false)?;
        if let Some(tx) = handled.deferred_quit {
            let _ = tx.send(true);
        }
        Ok(handled.response)
    }

    fn handle_command(
        &self,
        envelope: PresentationFrame,
        owner: Option<u64>,
        owner_transport: bool,
    ) -> Result<HandledCommand, serde_json::Error> {
        let tool_kind = envelope.active_tool();
        match envelope.frame.command {
            BuddyCommand::Emit { event, .. } => {
                self.update_and_publish(|guard, now| {
                    if self.shutting_down.load(Ordering::Acquire) {
                        tracing::debug!("dropping emit frame during graceful shutdown");
                        return None;
                    }
                    let (event, publish) = guard.reduce_presented(event, owner, now, tool_kind);
                    publish.then_some(event)
                });
                Ok(HandledCommand::none())
            }
            BuddyCommand::YieldOverlay { request, .. } => {
                let start = Instant::now();
                let _publication = self.publication.lock().unwrap_or_else(|p| p.into_inner());
                {
                    let mut guard = self.reducer.lock().unwrap_or_else(|p| p.into_inner());
                    guard.request_yield_for(owner, &request, now_ms());
                }
                let budget =
                    Duration::from_millis(request.timeout_ms.unwrap_or(25).clamp(1, 5_000));
                let yielded = self
                    .renderer
                    .yield_overlay(request.hwnd, budget.saturating_sub(start.elapsed()));
                let ack = YieldOverlayAck {
                    token: request.token,
                    yielded,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                };
                let mut json = serde_json::to_string(&ack)?;
                json.push('\n');
                Ok(HandledCommand::reply(json))
            }
            BuddyCommand::RestoreOverlay { token, .. } => {
                self.update_and_publish(|guard, now| {
                    guard.restore_yield_for(owner, token, now);
                    None
                });
                Ok(HandledCommand::none())
            }
            BuddyCommand::HideOverlay {
                token,
                ttl_ms,
                timeout_ms,
                ..
            } => {
                let start = Instant::now();
                let _publication = self.publication.lock().unwrap_or_else(|p| p.into_inner());
                let previous_user_hidden = {
                    let mut guard = self.reducer.lock().unwrap_or_else(|p| p.into_inner());
                    let prev = guard.user_hidden_state();
                    guard.set_user_hidden(token, ttl_ms, now_ms());
                    prev
                };
                let budget = Duration::from_millis(timeout_ms.unwrap_or(250).clamp(1, 5_000));
                let hidden = self
                    .renderer
                    .yield_overlay(None, budget.saturating_sub(start.elapsed()));
                if !hidden {
                    let should_restore = {
                        let mut guard = self.reducer.lock().unwrap_or_else(|p| p.into_inner());
                        guard.restore_user_hidden_state(previous_user_hidden);
                        !guard.is_yielded()
                    };
                    if should_restore {
                        self.renderer.restore_overlay();
                    }
                }
                let ack = UserHideAck {
                    token,
                    ok: hidden,
                    hidden,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                };
                let mut json = serde_json::to_string(&ack)?;
                json.push('\n');
                Ok(HandledCommand::reply(json))
            }
            BuddyCommand::UnhideOverlay { token, .. } => {
                let start = Instant::now();
                self.update_and_publish(|guard, now| {
                    guard.clear_user_hidden(token, now);
                    None
                });
                let still_hidden = self
                    .reducer
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .is_user_hidden();
                let ack = UserHideAck {
                    token,
                    ok: !still_hidden,
                    hidden: still_hidden,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                };
                let mut json = serde_json::to_string(&ack)?;
                json.push('\n');
                Ok(HandledCommand::reply(json))
            }
            BuddyCommand::QuitIfIdle { token, .. } => {
                let (ack, deferred_quit) = match self.prepare_graceful_shutdown() {
                    Ok(tx) => (
                        QuitAck {
                            token,
                            ok: true,
                            reason: None,
                            pid: self.pid,
                        },
                        Some(tx),
                    ),
                    Err(reason) => (
                        QuitAck {
                            token,
                            ok: false,
                            reason: Some(reason.to_owned()),
                            pid: self.pid,
                        },
                        None,
                    ),
                };
                let mut json = serde_json::to_string(&ack)?;
                json.push('\n');
                Ok(HandledCommand {
                    response: Some(json),
                    deferred_quit,
                })
            }
            BuddyCommand::Query { token, session, .. } => {
                let (snap, has_active_work) = self.snapshot_with_activity(session.as_deref());
                let ack = QuerySnapshotAck {
                    token,
                    snapshot: snap,
                    has_active_work,
                };
                let mut json = serde_json::to_string(&ack)?;
                json.push('\n');
                Ok(HandledCommand::reply(json))
            }
            BuddyCommand::Ping { token } => {
                let ack = PongAck {
                    pong: token,
                    version: DAEMON_VERSION.to_owned(),
                    protocol_version: PROTOCOL_VERSION,
                    pid: self.pid,
                    http_addr: self.http_addr(),
                };
                let mut pong = serde_json::to_value(&ack)?;
                if owner_transport {
                    pong["capabilities"] =
                        serde_json::json!([agent_buddy_protocol::CONNECTION_OWNED_CAPABILITY]);
                }
                let mut json = serde_json::to_string(&pong)?;
                json.push('\n');
                Ok(HandledCommand::reply(json))
            }
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Exclusive single-instance lock held for the daemon lifetime.
pub struct InstanceLockGuard {
    _file: File,
    lock_path: PathBuf,
    #[cfg(unix)]
    endpoint_to_cleanup: Option<PathBuf>,
}

impl Drop for InstanceLockGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(ref sock) = self.endpoint_to_cleanup {
            use std::os::unix::fs::FileTypeExt;
            if std::fs::symlink_metadata(sock).is_ok_and(|m| m.file_type().is_socket()) {
                let _ = std::fs::remove_file(sock);
            }
        }
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

pub enum LockAcquisition {
    Acquired(InstanceLockGuard),
    Adopted(PongAck),
}

pub fn guardian_lock_path_for_endpoint(endpoint: &str) -> PathBuf {
    let hash = agent_buddy_protocol::endpoint_hash(endpoint);
    resolve_runtime_dir().join(format!("buddy-guardian-{hash:016x}.lock"))
}

pub fn try_acquire_guardian_lock(endpoint: &str) -> Option<InstanceLockGuard> {
    let lock_path = guardian_lock_path_for_endpoint(endpoint);
    let file = try_open_exclusive_lock(&lock_path).ok()?;
    Some(InstanceLockGuard {
        _file: file,
        lock_path,
        #[cfg(unix)]
        endpoint_to_cleanup: None,
    })
}

pub fn lock_path_for_endpoint(endpoint: &str) -> PathBuf {
    let default_expanded =
        agent_buddy_protocol::expand_tilde(agent_buddy_protocol::DEFAULT_ENDPOINT);
    if endpoint == DEFAULT_ENDPOINT || endpoint == default_expanded {
        resolve_lock_path()
    } else {
        let hash = agent_buddy_protocol::endpoint_hash(endpoint);
        resolve_runtime_dir().join(format!("buddy-daemon-{hash:016x}.lock"))
    }
}

fn probe_existing_daemon(endpoint: &str) -> Option<PongAck> {
    let client = BuddyClient::try_connect_to(endpoint);
    if !client.is_connected() {
        return None;
    }
    client.ping(Duration::from_millis(150))
}

fn try_open_exclusive_lock(lock_path: &Path) -> io::Result<File> {
    if let Some(parent) = lock_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(lock_path)
    }
    #[cfg(not(windows))]
    {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        file.try_lock()?;
        Ok(file)
    }
}

/// Acquire the single-instance lock for `endpoint`, or adopt an already-running
/// daemon verified via `Ping`.
pub fn acquire_or_adopt(endpoint: &str) -> io::Result<LockAcquisition> {
    if let Some(pong) = probe_existing_daemon(endpoint) {
        return Ok(LockAcquisition::Adopted(pong));
    }

    let mut lock_path = lock_path_for_endpoint(endpoint);
    let open_res = match try_open_exclusive_lock(&lock_path) {
        Ok(f) => Ok(f),
        Err(err)
            if err.kind() == io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(30) =>
        {
            // Read-only rootfs Docker container where HOME is read-only (/root)
            // while /tmp is a writable tmpfs: fall back to temp_dir()/dcc-mcp.
            let fallback_name = lock_path
                .file_name()
                .map(|n| n.to_owned())
                .unwrap_or_else(|| "buddy-daemon.lock".into());
            let fallback = std::env::temp_dir().join("dcc-mcp").join(fallback_name);
            if fallback != lock_path {
                lock_path = fallback;
                try_open_exclusive_lock(&lock_path)
            } else {
                Err(err)
            }
        }
        Err(err) => Err(err),
    };
    match open_res {
        Ok(file) => {
            #[cfg(not(windows))]
            let endpoint_to_cleanup = {
                let sock = PathBuf::from(endpoint);
                if let Some(parent) = sock.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match std::fs::symlink_metadata(&sock) {
                    Ok(meta) => {
                        use std::os::unix::fs::FileTypeExt;
                        if !meta.file_type().is_socket() {
                            return Err(io::Error::new(
                                io::ErrorKind::AlreadyExists,
                                format!(
                                    "refusing to replace non-socket endpoint '{}'",
                                    sock.display()
                                ),
                            ));
                        }
                        if let Some(pong) = probe_existing_daemon(endpoint) {
                            return Ok(LockAcquisition::Adopted(pong));
                        }
                        // Alias startup must not unlink a listening socket that did not answer Buddy Ping.
                        if std::os::unix::net::UnixStream::connect(&sock).is_ok() {
                            return Err(io::Error::new(
                                io::ErrorKind::AddrInUse,
                                "socket is accepting connections",
                            ));
                        }
                        std::fs::remove_file(&sock)?;
                    }
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
                Some(sock)
            };

            Ok(LockAcquisition::Acquired(InstanceLockGuard {
                _file: file,
                lock_path,
                #[cfg(unix)]
                endpoint_to_cleanup,
            }))
        }
        Err(err) => {
            // Another daemon won the lock race; probe Ping briefly for adoption.
            let deadline = Instant::now() + Duration::from_millis(400);
            while Instant::now() < deadline {
                if let Some(pong) = probe_existing_daemon(endpoint) {
                    return Ok(LockAcquisition::Adopted(pong));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(io::Error::new(
                err.kind(),
                format!(
                    "single-instance lock '{}' is held and existing daemon did not respond to Ping: {err}",
                    lock_path.display()
                ),
            ))
        }
    }
}

/// Yield leases always belong to the stream. Session events opt in separately
/// on the first marked start. EOF, I/O failure and cancellation all run Drop.
struct IpcConnection<'a> {
    core: &'a DaemonCore,
    owner: Option<u64>,
    owns_sessions: bool,
}

impl<'a> IpcConnection<'a> {
    fn new(core: &'a DaemonCore) -> Self {
        Self {
            core,
            owner: None,
            owns_sessions: false,
        }
    }

    fn handle(&mut self, line: &str) -> Result<HandledCommand, serde_json::Error> {
        let envelope: PresentationFrame = serde_json::from_str(line)?;
        if envelope.frame.connection_owned
            && matches!(
                envelope.frame.command,
                BuddyCommand::Emit {
                    event: BuddyEvent::SessionStart { .. },
                    ..
                }
            )
        {
            self.owns_sessions = true;
        }
        let owned = self.owns_sessions
            || matches!(
                envelope.frame.command,
                BuddyCommand::YieldOverlay { .. } | BuddyCommand::RestoreOverlay { .. }
            );
        let owner = owned.then(|| {
            *self
                .owner
                .get_or_insert_with(|| self.core.next_owner.fetch_add(1, Ordering::Relaxed))
        });
        self.core.handle_command(envelope, owner, true)
    }
}

impl Drop for IpcConnection<'_> {
    fn drop(&mut self) {
        if let Some(owner) = self.owner {
            self.core.update_and_publish(|guard, now| {
                guard.abandon(owner, now);
                None
            });
        }
    }
}

async fn handle_client_stream<S>(stream: S, core: Arc<DaemonCore>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut connection = IpcConnection::new(&core);
    let (reader, mut writer) = tokio::io::split(stream);
    let mut buf_reader = BufReader::new(reader);
    let mut line_buf = Vec::with_capacity(512);

    loop {
        line_buf.clear();
        let n = match read_line_bounded(&mut buf_reader, &mut line_buf, MAX_FRAME_BYTES).await {
            Ok(n) => n,
            Err(err) => {
                tracing::debug!("ipc client read terminated: {err}");
                break;
            }
        };
        if n == 0 {
            break;
        }
        let Ok(line) = std::str::from_utf8(&line_buf) else {
            tracing::warn!("ipc client sent non-UTF8 frame");
            continue;
        };
        if line.trim().is_empty() {
            continue;
        }
        match connection.handle(line) {
            Ok(handled) => {
                if let Some(resp) = handled.response {
                    if let Err(err) = writer.write_all(resp.as_bytes()).await {
                        tracing::debug!("ipc client write error: {err}");
                        if let Some(tx) = handled.deferred_quit {
                            let _ = tx.send(true);
                        }
                        break;
                    }
                    if let Err(err) = writer.flush().await {
                        tracing::debug!("ipc client flush error: {err}");
                        if let Some(tx) = handled.deferred_quit {
                            let _ = tx.send(true);
                        }
                        break;
                    }
                }
                // Signal graceful shutdown only after QuitAck has been written and flushed
                // so the daemon does not exit before the client receives its acknowledgement.
                if let Some(tx) = handled.deferred_quit {
                    let _ = tx.send(true);
                    break;
                }
            }
            Err(err) => {
                tracing::warn!("ipc invalid JSONL frame: {err}");
            }
        }
    }
}

async fn read_line_bounded<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<usize> {
    let mut total = 0usize;
    loop {
        let avail = reader.fill_buf().await?;
        if avail.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if total + take > max_bytes {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "IPC frame exceeds MAX_FRAME_BYTES",
                ));
            }
            out.extend_from_slice(&avail[..take]);
            reader.consume(take);
            return Ok(total + take);
        }
        let len = avail.len();
        if total + len > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "IPC frame exceeds MAX_FRAME_BYTES",
            ));
        }
        out.extend_from_slice(avail);
        reader.consume(len);
        total += len;
    }
}

/// Run the multi-instance IPC listener until `shutdown` signals `true`.
pub async fn serve_ipc(
    endpoint: String,
    core: Arc<DaemonCore>,
    shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};
        use tokio::task::JoinSet;

        // A single listening instance leaves a gap between `connect()` returning
        // and the replacement being created, where a back-to-back client connect
        // gets ERROR_PIPE_BUSY / NotFound -- exactly the emit -> status sequence
        // seen in CI. Keep several instances listening concurrently: while one is
        // rebuilding after an accept, the others still accept new clients.
        const IDLE_INSTANCES: usize = 4;
        fn new_instance(endpoint: &str, first: bool) -> io::Result<NamedPipeServer> {
            ServerOptions::new()
                .first_pipe_instance(first)
                .pipe_mode(PipeMode::Byte)
                .max_instances(254)
                .create(endpoint)
        }

        // The first instance claims the pipe name; the rest are idle spares.
        let mut first = Some(new_instance(&endpoint, true)?);
        let mut tasks: JoinSet<io::Result<()>> = JoinSet::new();
        for index in 0..IDLE_INSTANCES {
            let server = if index == 0 {
                first.take().expect("first pipe instance is available once")
            } else {
                new_instance(&endpoint, false)?
            };
            let endpoint = endpoint.clone();
            let core = Arc::clone(&core);
            let mut shutdown = shutdown.clone();
            tasks.spawn(async move {
                let mut server = server;
                loop {
                    tokio::select! {
                        res = server.connect() => {
                            res?;
                            let client_pipe = server;
                            // Rebuild this instance's listening slot before serving
                            // the accepted client, so the next connect has a spare.
                            server = new_instance(&endpoint, false)?;
                            let core_clone = Arc::clone(&core);
                            tokio::spawn(handle_client_stream(client_pipe, core_clone));
                        }
                        _ = shutdown.changed() => {
                            if *shutdown.borrow() {
                                return Ok(());
                            }
                        }
                    }
                }
            });
        }

        // Drain the instance tasks. A failure in any of them stops the listener.
        while let Some(result) = tasks.join_next().await {
            result??;
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        // `watch::Receiver::changed` needs a mutable receiver. Bind locally so the
        // Windows branch (which clones it into mutable per-instance receivers)
        // does not trigger an unused_mut warning there.
        let mut shutdown = shutdown;
        let listener = tokio::net::UnixListener::bind(&endpoint)?;
        loop {
            tokio::select! {
                res = listener.accept() => {
                    let (stream, _) = res?;
                    let core_clone = Arc::clone(&core);
                    tokio::spawn(handle_client_stream(stream, core_clone));
                }
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod ownership_tests;
