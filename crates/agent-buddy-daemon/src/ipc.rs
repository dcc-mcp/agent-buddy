//! Async multi-instance IPC server (Windows Named Pipe / Unix Socket) and
//! single-instance lock + `Ping` adoption for `agent-buddy-daemon`.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_buddy_client::BuddyClient;
use agent_buddy_protocol::{
    BuddyCommand, BuddyEvent, DEFAULT_ENDPOINT, DaemonSnapshot, MAX_FRAME_BYTES, PROTOCOL_VERSION,
    PongAck, PresentationFrame, QuerySnapshotAck, TimestampedBuddyEvent, YieldOverlayAck,
    resolve_lock_path, resolve_runtime_dir,
};
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, watch};

use crate::reducer::{BuddyReducer, PresentationContext};
use crate::renderer::OverlayRenderer;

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
}

impl DaemonCore {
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
        })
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
        let now = now_ms();
        let mut guard = self
            .reducer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.tick_for_query(now);
        guard.snapshot(now, session)
    }

    pub fn tick_timers(&self) {
        let _publication = self.publication.lock().unwrap_or_else(|p| p.into_inner());
        let now = now_ms();

        let mut guard = self
            .reducer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let before_yield = guard.take_expired_yield() || guard.is_yielded();
        let changed = guard.tick(now);
        let after_yield = guard.is_yielded();
        // An arrival notice expiring or a delayed child being revealed must
        // republish a fresh snapshot even when no session field changed, so
        // the renderer can drop/add the transient presentation on time. The
        // sticky flag survives a read-only snapshot() observing the crossing.
        let replan_due = guard.take_replan_due();
        let snap = if changed || replan_due {
            Some(guard.snapshot(now, None))
        } else {
            None
        };
        let context = snap.as_ref().map(|_| guard.presentation_context());
        drop(guard);
        if before_yield && !after_yield {
            self.renderer.restore_overlay();
        }
        if let Some((snap, context)) = snap.zip(context) {
            self.publish_snapshot(snap, &context);
        }
    }

    /// Process a single JSONL frame and return `Some(response_jsonl)` for
    /// synchronous commands (`YieldOverlay`, `Query`, `Ping`).
    pub fn handle_jsonl(&self, line: &str) -> Result<Option<String>, serde_json::Error> {
        self.handle_command(serde_json::from_str(line)?, None, false)
    }

    fn publish_snapshot(&self, snapshot: DaemonSnapshot, context: &PresentationContext) {
        self.renderer.on_presentation(&snapshot, context);
        let _ = self.stream_tx.send(StreamMessage::Snapshot {
            seq: snapshot.seq,
            snapshot,
        });
    }

    fn handle_command(
        &self,
        envelope: PresentationFrame,
        owner: Option<u64>,
        owner_transport: bool,
    ) -> Result<Option<String>, serde_json::Error> {
        let now = now_ms();
        let tool_kind = envelope.active_tool();
        match envelope.frame.command {
            BuddyCommand::Emit { event, .. } => {
                let _publication = self.publication.lock().unwrap_or_else(|p| p.into_inner());
                let mut guard = self.reducer.lock().unwrap_or_else(|p| p.into_inner());
                let (event, publish_event) = guard.reduce_presented(event, owner, now, tool_kind);
                let snapshot = guard.snapshot(now, None);
                let context = guard.presentation_context();
                drop(guard);
                if publish_event {
                    self.renderer.on_presentation(&snapshot, &context);
                    let _ = self.stream_tx.send(StreamMessage::Event {
                        seq: snapshot.seq,
                        event,
                        snapshot,
                    });
                } else {
                    self.publish_snapshot(snapshot, &context);
                }
                Ok(None)
            }
            BuddyCommand::YieldOverlay { request, .. } => {
                let start = Instant::now();
                {
                    let mut guard = self
                        .reducer
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.request_yield(&request, now);
                }
                let budget =
                    Duration::from_millis(request.timeout_ms.unwrap_or(25).clamp(1, 5_000));
                let yielded = self.renderer.yield_overlay(request.hwnd, budget);
                let ack = YieldOverlayAck {
                    token: request.token,
                    yielded,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                };
                let mut json = serde_json::to_string(&ack)?;
                json.push('\n');
                Ok(Some(json))
            }
            BuddyCommand::RestoreOverlay { token, .. } => {
                let _publication = self.publication.lock().unwrap_or_else(|p| p.into_inner());
                let mut guard = self
                    .reducer
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let changed = guard.restore_yield(token, now);
                let still_yielded = guard.is_yielded();
                let snap = guard.snapshot(now, None);

                let context = guard.presentation_context();
                drop(guard);
                if !still_yielded {
                    self.renderer.restore_overlay();
                }
                if changed {
                    self.renderer.on_presentation(&snap, &context);
                    let _ = self.stream_tx.send(StreamMessage::Snapshot {
                        seq: snap.seq,
                        snapshot: snap,
                    });
                }
                Ok(None)
            }
            BuddyCommand::Query { token, session, .. } => {
                let snap = self.snapshot(session.as_deref());
                let ack = QuerySnapshotAck {
                    token,
                    snapshot: snap,
                };
                let mut json = serde_json::to_string(&ack)?;
                json.push('\n');
                Ok(Some(json))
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
                Ok(Some(json))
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

/// A stream opts in on its first marked start. EOF, I/O failure and task
/// cancellation all take the same release path.
struct IpcConnection<'a> {
    core: &'a DaemonCore,
    owner: Option<u64>,
}

impl IpcConnection<'_> {
    fn handle(&mut self, line: &str) -> Result<Option<String>, serde_json::Error> {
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
            self.owner
                .get_or_insert_with(|| self.core.next_owner.fetch_add(1, Ordering::Relaxed));
        }
        self.core.handle_command(envelope, self.owner, true)
    }
}

impl Drop for IpcConnection<'_> {
    fn drop(&mut self) {
        if let Some(owner) = self.owner {
            let _publication = self
                .core
                .publication
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            let now = now_ms();
            let mut guard = self.core.reducer.lock().unwrap_or_else(|p| p.into_inner());
            if guard.abandon(owner, now) {
                let snapshot = guard.snapshot(now, None);
                let context = guard.presentation_context();
                drop(guard);
                self.core.publish_snapshot(snapshot, &context);
            }
        }
    }
}

async fn handle_client_stream<S>(stream: S, core: Arc<DaemonCore>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut connection = IpcConnection {
        core: &core,
        owner: None,
    };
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
            Ok(Some(resp)) => {
                if let Err(err) = writer.write_all(resp.as_bytes()).await {
                    tracing::debug!("ipc client write error: {err}");
                    break;
                }
                if let Err(err) = writer.flush().await {
                    tracing::debug!("ipc client flush error: {err}");
                    break;
                }
            }
            Ok(None) => {}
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
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::{PipeMode, ServerOptions};

        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .pipe_mode(PipeMode::Byte)
            .max_instances(254)
            .create(&endpoint)?;

        loop {
            tokio::select! {
                res = server.connect() => {
                    res?;
                    let client_pipe = server;
                    // Immediately create the replacement pipe instance so N concurrent
                    // clients can connect without ERROR_PIPE_BUSY.
                    server = ServerOptions::new()
                        .first_pipe_instance(false)
                        .pipe_mode(PipeMode::Byte)
                        .max_instances(254)
                        .create(&endpoint)?;
                    let core_clone = Arc::clone(&core);
                    tokio::spawn(handle_client_stream(client_pipe, core_clone));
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

    #[cfg(not(windows))]
    {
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
