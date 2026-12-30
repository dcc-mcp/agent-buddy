//! Thin, non-blocking IPC client SDK for `agent-buddy` (RFC-0002 v2).
//!
//! Embed DCC Buddy in a CLI, desktop app, agent loop, or DCC integration to
//! report progress without coupling the host to the daemon's async runtime.
//!
//! ```
//! use agent_buddy_client::BuddyClient;
//! use agent_buddy_protocol::BuddyStatus;
//!
//! // Not an installation step: emissions simply drop if no companion is available.
//! BuddyClient::global().status("build", BuddyStatus::Busy, Some("Compiling"), None, None);
//! ```
//!
//! - When `AGENT_BUDDY_DISABLE=1` is set or no daemon is listening, [`BuddyClient`]
//!   operates in headless no-op mode gated by a single relaxed atomic load (`< 2 ns`).
//! - Fire-and-forget [`BuddyClient::emit`] / [`BuddyClient::emit_with`] calls never
//!   block the caller; if the bounded outbound queue is full or the daemon
//!   disconnects, events are dropped silently and the client transitions to
//!   disconnected state.
//! - Transport is backed by [`ipckit::LocalFrameStream`] (Windows overlapped
//!   named pipes with `CancelIoEx` + `GetOverlappedResult` and POSIX non-blocking
//!   Unix domain sockets) so `YieldOverlay` strictly honors its 15 ms timeout
//!   budget across all platforms without hanging host threads.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use agent_buddy_protocol::{
    resolve_endpoint, BuddyCommand, BuddyEvent, BuddyGesture, BuddyRole, BuddyStatus,
    DaemonSnapshot, GizmoMode, InteractionKind, InteractionPhase, MarqueeShape, OravPhase, PongAck,
    PresentationFrame, QuerySnapshotAck, QuitAck, ScreenPoint, TargetRef, ToolKind, UserHideAck,
    YieldOverlayAck, YieldOverlayRequest, DEFAULT_QUERY_TIMEOUT_MS, DEFAULT_YIELD_TIMEOUT_MS,
    DEFAULT_YIELD_TTL_MS, ENV_DISABLE, MAX_FRAME_BYTES, PROTOCOL_VERSION,
};

const OUTBOUND_QUEUE_CAPACITY: usize = 256;
const RECONNECT_COOLDOWN_MS: u64 = 2_000;

/// Bounded attempts when opening an IPC transport. A Windows named-pipe listener
/// is rebuilt after each accept, so a client that connects immediately after
/// another (for example `emit`'s query followed by a `status` probe) can briefly
/// observe `ERROR_PIPE_BUSY` / `NotFound` while no spare instance is listening.
/// A few short retries close that window without blocking a genuinely absent
/// daemon for long.
const CONNECT_ATTEMPTS: u8 = 5;
const CONNECT_RETRY_BACKOFF_MS: u64 = 3;

/// Single-byte atomic fast-path state so both `BuddyClient::noop()` and a
/// cooling-down disconnected client exit `emit_with`/`emit` on one relaxed load
/// (`< 2 ns` on both x86_64 and Apple Silicon ARM64, avoiding `ldarb` barriers).
const STATE_IDLE_DISCONNECTED: u8 = 0;
const STATE_CONNECTED: u8 = 1;
const STATE_RETRY_READY: u8 = 2;

/// Trait abstracting the underlying IPC stream so unit tests can inject
/// deterministic in-memory transports alongside OS pipes/sockets.
pub trait BuddyTransport: Send + 'static {
    fn write_frame(&mut self, jsonl: &str) -> std::io::Result<()>;
    /// Write within the remaining request budget. Native streams enforce this timeout.
    fn write_frame_timeout(&mut self, jsonl: &str, _timeout: Duration) -> std::io::Result<()> {
        self.write_frame(jsonl)
    }
    fn read_line_timeout(&mut self, timeout: Duration) -> std::io::Result<Option<String>>;
}

/// Cross-platform OS stream transport backed by [`ipckit::LocalFrameStream`].
struct OsTransport {
    stream: ipckit::LocalFrameStream,
}

impl OsTransport {
    fn connect(endpoint: &str) -> std::io::Result<Self> {
        let stream = ipckit::LocalFrameStream::connect(endpoint).map_err(map_connect_error)?;
        Ok(Self { stream })
    }
}

/// Preserve the meaningful `io::ErrorKind` from an ipckit connect failure so
/// transient listener gaps can be classified and retried.
fn map_connect_error(err: ipckit::IpcError) -> std::io::Error {
    use ipckit::IpcError;
    match err {
        IpcError::Io(e) => e,
        IpcError::NotFound(name) => std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("IPC endpoint not found: {name}"),
        ),
        IpcError::PermissionDenied(name) => std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("IPC endpoint permission denied: {name}"),
        ),
        IpcError::Timeout => {
            std::io::Error::new(std::io::ErrorKind::TimedOut, "IPC connect timed out")
        }
        other => std::io::Error::other(other.to_string()),
    }
}

/// A transient connect failure that is worth retrying: the pipe exists but all
/// instances are busy, or the listener is between replacement instances.
fn is_transient_connect_error(err: &std::io::Error) -> bool {
    match err.kind() {
        // ipckit maps ERROR_PIPE_BUSY exhaustion to TimedOut; a missing pipe or
        // socket (ERROR_FILE_NOT_FOUND / ENOENT) means the listener is starting.
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::NotFound => return true,
        _ => {}
    }
    #[cfg(windows)]
    {
        // ERROR_PIPE_BUSY (231), ERROR_FILE_NOT_FOUND (2), ERROR_NO_DATA (232),
        // when the raw code survives from the OS-level IpcError::Io variant.
        matches!(err.raw_os_error(), Some(231 | 2 | 232))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Open the emit + sync transport pair with bounded short retries. A transient
/// listener gap on either connection re-attempts the whole pair after a brief
/// backoff, so the client never ends up half-connected. Non-transient errors
/// (disabled endpoint, permission denied) fail immediately.
fn connect_transport_pair(endpoint: &str) -> Option<(OsTransport, OsTransport)> {
    connect_transport_pair_budget(endpoint, CONNECT_ATTEMPTS, CONNECT_RETRY_BACKOFF_MS)
}

/// Retry core of [`connect_transport_pair`], parametrized over the budget so
/// tests can exercise the same logic without depending on scheduler jitter.
fn connect_transport_pair_budget(
    endpoint: &str,
    attempts: u8,
    backoff_ms: u64,
) -> Option<(OsTransport, OsTransport)> {
    for attempt in 0..attempts {
        let emit = match OsTransport::connect(endpoint) {
            Ok(t) => Some(t),
            Err(err) if is_transient_connect_error(&err) => None,
            Err(_) => return None,
        };
        if let Some(emit) = emit {
            match OsTransport::connect(endpoint) {
                Ok(sync) => return Some((emit, sync)),
                Err(err) if is_transient_connect_error(&err) => {}
                Err(_) => return None,
            }
        }
        if attempt + 1 < attempts {
            std::thread::sleep(Duration::from_millis(backoff_ms));
        }
    }
    None
}

impl BuddyTransport for OsTransport {
    fn write_frame(&mut self, jsonl: &str) -> std::io::Result<()> {
        self.stream
            .write_all_timeout(jsonl.as_bytes(), ipckit::DEFAULT_WRITE_TIMEOUT)
    }

    fn write_frame_timeout(&mut self, jsonl: &str, timeout: Duration) -> std::io::Result<()> {
        self.stream
            .write_all_timeout(jsonl.as_bytes(), timeout.min(ipckit::DEFAULT_WRITE_TIMEOUT))
    }

    fn read_line_timeout(&mut self, timeout: Duration) -> std::io::Result<Option<String>> {
        self.stream.read_line_timeout(timeout, MAX_FRAME_BYTES)
    }
}

#[derive(Default)]
struct Ownership {
    supported: Option<bool>,
    actors: std::collections::HashSet<String>,
}

struct SyncConnection {
    transport: Option<Box<dyn BuddyTransport>>,
    ownership: Ownership,
}

struct ConnectedInner {
    detached: Arc<Mutex<Box<dyn BuddyTransport>>>,
    tx: mpsc::SyncSender<String>,
    sync: Mutex<SyncConnection>,
}

struct ReconnectState {
    endpoint: String,
    auto_ensure: bool,
    in_flight: AtomicBool,
}

/// Non-blocking visual companion client with automatic headless no-op fallback,
/// self-healing background reconnection, and optional guardian auto-ensure.
#[derive(Clone)]
pub struct BuddyClient {
    state: Arc<AtomicU8>,
    next_token: Arc<AtomicU64>,
    endpoint_str: Option<Arc<str>>,
    slot: Arc<RwLock<Option<Arc<ConnectedInner>>>>,
    reconnect: Option<Arc<ReconnectState>>,
}

static GLOBAL_CLIENT: OnceLock<BuddyClient> = OnceLock::new();

impl BuddyClient {
    /// Process-wide singleton initialized lazily via [`BuddyClient::try_connect`].
    pub fn global() -> &'static Self {
        GLOBAL_CLIENT.get_or_init(Self::try_connect)
    }

    /// Returns a permanently disconnected headless no-op client.
    pub fn noop() -> Self {
        Self {
            state: Arc::new(AtomicU8::new(STATE_IDLE_DISCONNECTED)),
            next_token: Arc::new(AtomicU64::new(1)),
            endpoint_str: None,
            slot: Arc::new(RwLock::new(None)),
            reconnect: None,
        }
    }

    /// Attaches to the configured native pipe or socket if sidecarkit permits it.
    /// A missing daemon is retried, not launched. Set `AGENT_BUDDY_AUTO_ENSURE=1`
    /// to allow guardian startup on an eligible interactive desktop. A headless
    /// client can attach to a running daemon without starting one.
    pub fn try_connect() -> Self {
        let policy = default_connect_policy(
            &sidecarkit::ProcessEnv,
            is_disabled_by_env(),
            agent_buddy_protocol::config_flag(agent_buddy_protocol::ENV_HEADLESS),
            agent_buddy_protocol::config_flag("AGENT_BUDDY_AUTO_ENSURE"),
        );
        match policy {
            ConnectPolicy::Disabled => Self::noop(),
            ConnectPolicy::AttachOnly => Self::connect_with_policy(resolve_endpoint(), false),
            ConnectPolicy::EnsureGuardian => Self::connect_with_policy(resolve_endpoint(), true),
        }
    }

    /// Attempts to connect to a specific IPC endpoint. Returns a self-healing
    /// disconnected client on initial miss (without auto-spawning a global daemon),
    /// or a permanent no-op client when `AGENT_BUDDY_DISABLE` is active.
    pub fn try_connect_to(endpoint: impl Into<String>) -> Self {
        if is_disabled_by_env() {
            return Self::noop();
        }
        Self::connect_with_policy(agent_buddy_protocol::expand_tilde(&endpoint.into()), false)
    }

    /// Connects to a specific IPC endpoint for administrative control (`hide`,
    /// `unhide`, `quit`, update preflight) without treating `AGENT_BUDDY_DISABLE`
    /// telemetry suppression as process absence.
    pub fn try_connect_admin(endpoint: impl Into<String>) -> Self {
        Self::connect_with_policy(agent_buddy_protocol::expand_tilde(&endpoint.into()), false)
    }

    fn connect_with_policy(endpoint: String, auto_ensure: bool) -> Self {
        // The observer HTTP address is not an IPC path. Don't retry or launch
        // a guardian for a misconfigured URL that the daemon itself rejects.
        if endpoint.trim().is_empty() || endpoint.contains("://") {
            return Self::noop();
        }
        let reconnect = Arc::new(ReconnectState {
            endpoint: endpoint.clone(),
            auto_ensure,
            in_flight: AtomicBool::new(false),
        });
        match connect_transport_pair(&endpoint) {
            Some((emit_transport, sync_transport)) => Self::from_transports_with_reconnect(
                endpoint,
                Box::new(emit_transport),
                Box::new(sync_transport),
                Some(reconnect),
            ),
            None => {
                let client = Self {
                    state: Arc::new(AtomicU8::new(STATE_RETRY_READY)),
                    next_token: Arc::new(AtomicU64::new(1)),
                    endpoint_str: Some(Arc::from(endpoint.as_str())),
                    slot: Arc::new(RwLock::new(None)),
                    reconnect: Some(reconnect),
                };
                if auto_ensure {
                    client.maybe_schedule_reconnect();
                }
                client
            }
        }
    }

    /// Builds a connected client from custom transports (useful for tests and
    /// embedded loopback bridges).
    pub fn from_transports(
        endpoint: impl Into<String>,
        emit_transport: Box<dyn BuddyTransport>,
        sync_transport: Box<dyn BuddyTransport>,
    ) -> Self {
        Self::from_transports_with_reconnect(endpoint.into(), emit_transport, sync_transport, None)
    }

    fn from_transports_with_reconnect(
        endpoint: String,
        emit_transport: Box<dyn BuddyTransport>,
        sync_transport: Box<dyn BuddyTransport>,
        reconnect: Option<Arc<ReconnectState>>,
    ) -> Self {
        let ep_arc: Arc<str> = Arc::from(endpoint.as_str());
        let disconnected_state = if reconnect.is_some() {
            STATE_RETRY_READY
        } else {
            STATE_IDLE_DISCONNECTED
        };
        let state = Arc::new(AtomicU8::new(disconnected_state));
        let Some(inner) =
            Self::spawn_connected_inner(emit_transport, sync_transport, &state, disconnected_state)
        else {
            return Self::noop();
        };
        state.store(STATE_CONNECTED, Ordering::Release);
        Self {
            state,
            next_token: Arc::new(AtomicU64::new(1)),
            endpoint_str: Some(ep_arc),
            slot: Arc::new(RwLock::new(Some(inner))),
            reconnect,
        }
    }

    fn spawn_connected_inner(
        emit_transport: Box<dyn BuddyTransport>,
        sync_transport: Box<dyn BuddyTransport>,
        state: &Arc<AtomicU8>,
        disconnected_state: u8,
    ) -> Option<Arc<ConnectedInner>> {
        let (tx, rx) = mpsc::sync_channel::<String>(OUTBOUND_QUEUE_CAPACITY);
        let detached = Arc::new(Mutex::new(emit_transport));
        let writer = Arc::clone(&detached);
        let worker_state = Arc::clone(state);
        std::thread::Builder::new()
            .name("agent-buddy-emit".into())
            .spawn(move || {
                while let Ok(frame) = rx.recv() {
                    if writer
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .write_frame(&frame)
                        .is_err()
                    {
                        worker_state.store(disconnected_state, Ordering::Release);
                        break;
                    }
                }
            })
            .ok()?;

        Some(Arc::new(ConnectedInner {
            detached,
            tx,
            sync: Mutex::new(SyncConnection {
                transport: Some(sync_transport),
                ownership: Ownership::default(),
            }),
        }))
    }

    #[inline]
    fn mark_disconnected(&self) {
        let next = if self.reconnect.is_some() {
            STATE_RETRY_READY
        } else {
            STATE_IDLE_DISCONNECTED
        };
        self.state.store(next, Ordering::Release);
    }

    #[cold]
    fn maybe_schedule_reconnect(&self) {
        let Some(ref reconn) = self.reconnect else {
            self.state.store(STATE_IDLE_DISCONNECTED, Ordering::Release);
            return;
        };
        if reconn
            .in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        let _ = self.state.compare_exchange(
            STATE_RETRY_READY,
            STATE_IDLE_DISCONNECTED,
            Ordering::AcqRel,
            Ordering::Relaxed,
        );

        let reconn_clone = Arc::clone(reconn);
        let state_clone = Arc::clone(&self.state);
        let slot_clone = Arc::clone(&self.slot);
        let spawned = std::thread::Builder::new()
            .name("agent-buddy-reconn".into())
            .spawn(move || {
                let ep = &reconn_clone.endpoint;
                let mut pair = connect_transport_pair(ep);
                if pair.is_none() && reconn_clone.auto_ensure {
                    try_spawn_guardian_daemon_silent(ep);
                    std::thread::sleep(Duration::from_millis(180));
                    pair = connect_transport_pair(ep);
                }
                let mut reconnected = false;
                if let Some((emit_t, sync_t)) = pair {
                    if let Some(inner) = Self::spawn_connected_inner(
                        Box::new(emit_t),
                        Box::new(sync_t),
                        &state_clone,
                        STATE_RETRY_READY,
                    ) {
                        if let Ok(mut guard) = slot_clone.write() {
                            *guard = Some(inner);
                            state_clone.store(STATE_CONNECTED, Ordering::Release);
                            reconnected = true;
                        }
                    }
                }
                if !reconnected {
                    std::thread::sleep(Duration::from_millis(RECONNECT_COOLDOWN_MS));
                    reconn_clone.in_flight.store(false, Ordering::Release);
                    let _ = state_clone.compare_exchange(
                        STATE_IDLE_DISCONNECTED,
                        STATE_RETRY_READY,
                        Ordering::Release,
                        Ordering::Relaxed,
                    );
                } else {
                    reconn_clone.in_flight.store(false, Ordering::Release);
                }
            });
        if spawned.is_err() {
            reconn.in_flight.store(false, Ordering::Release);
            let _ = self.state.compare_exchange(
                STATE_IDLE_DISCONNECTED,
                STATE_RETRY_READY,
                Ordering::Release,
                Ordering::Relaxed,
            );
        }
    }

    fn current_inner(&self) -> Option<Arc<ConnectedInner>> {
        self.slot.read().ok().and_then(|g| g.clone())
    }

    /// Fast atomic check (`< 2ns`) indicating whether a live daemon link is active.
    #[inline(always)]
    pub fn is_connected(&self) -> bool {
        self.state.load(Ordering::Relaxed) == STATE_CONNECTED
    }

    /// Returns the connected endpoint path, or `None` when disconnected / no-op.
    pub fn endpoint(&self) -> Option<&str> {
        if !self.is_connected() {
            return None;
        }
        self.endpoint_str.as_deref()
    }

    /// Zero-allocation headless no-op fire-and-forget emitter.
    ///
    /// When disconnected or disabled, returns `false` in `< 2 ns` without
    /// invoking `build` or allocating `String`/`TargetRef` payloads (scheduling a
    /// non-blocking background reconnect check at most once per 2 s when eligible).
    #[inline(always)]
    pub fn emit_with<F: FnOnce() -> BuddyEvent>(&self, build: F) -> bool {
        match self.state.load(Ordering::Relaxed) {
            STATE_IDLE_DISCONNECTED => false,
            STATE_CONNECTED => self.emit_connected(build()),
            _ => {
                self.maybe_schedule_reconnect();
                false
            }
        }
    }

    /// Fire-and-forget event emission. Never blocks; drops on full queue or
    /// disconnected daemon. Returns `true` if enqueued, `false` if no-op/dropped.
    #[inline(always)]
    pub fn emit(&self, event: BuddyEvent) -> bool {
        match self.state.load(Ordering::Relaxed) {
            STATE_IDLE_DISCONNECTED => false,
            STATE_CONNECTED => self.emit_connected(event),
            _ => {
                self.maybe_schedule_reconnect();
                false
            }
        }
    }

    #[cold]
    fn emit_connected(&self, event: BuddyEvent) -> bool {
        let Some(inner) = self.current_inner() else {
            return false;
        };
        let Ok(frame) = BuddyCommand::emit(event).to_jsonl() else {
            return false;
        };
        if frame.len() > MAX_FRAME_BYTES {
            return false;
        };
        match inner.tx.try_send(frame) {
            Ok(()) => true,
            Err(mpsc::TrySendError::Full(_)) => false,
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.mark_disconnected();
                self.maybe_schedule_reconnect();
                false
            }
        }
    }

    /// Ergonomic v2 helper: emit `BuddyEvent::SessionStart`.
    #[inline(always)]
    pub fn session_start(
        &self,
        session: &str,
        role: BuddyRole,
        parent: Option<&str>,
        label: &str,
        dcc_type: Option<&str>,
        target: Option<TargetRef>,
    ) -> bool {
        self.emit_with(|| BuddyEvent::SessionStart {
            session: session.to_owned(),
            role,
            parent: parent.map(str::to_owned),
            label: label.to_owned(),
            dcc_type: dcc_type.map(str::to_owned),
            target,
        })
    }

    /// Ergonomic v2 helper: emit `BuddyEvent::SessionEnd`.
    #[inline(always)]
    pub fn session_end(&self, session: &str) -> bool {
        self.emit_with(|| BuddyEvent::SessionEnd {
            session: session.to_owned(),
        })
    }

    /// Ergonomic v2 helper: emit `BuddyEvent::Status`.
    #[inline(always)]
    pub fn status(
        &self,
        session: &str,
        status: BuddyStatus,
        detail: Option<&str>,
        progress: Option<f32>,
        target: Option<TargetRef>,
    ) -> bool {
        self.emit_with(|| BuddyEvent::Status {
            session: session.to_owned(),
            status,
            detail: detail.map(str::to_owned),
            progress,
            target,
        })
    }

    /// Ergonomic v2 helper: emit `BuddyEvent::Interaction`.
    #[inline(always)]
    pub fn interaction(
        &self,
        session: &str,
        kind: InteractionKind,
        target: TargetRef,
        phase: InteractionPhase,
    ) -> bool {
        self.emit_with(|| BuddyEvent::Interaction {
            session: session.to_owned(),
            kind,
            target,
            phase,
        })
    }

    /// Ergonomic v2 helper: emit `BuddyEvent::Orav`.
    #[inline(always)]
    pub fn orav(
        &self,
        session: &str,
        phase: OravPhase,
        ok: Option<bool>,
        detail: Option<&str>,
        target: Option<TargetRef>,
    ) -> bool {
        self.emit_with(|| BuddyEvent::Orav {
            session: session.to_owned(),
            phase,
            ok,
            detail: detail.map(str::to_owned),
            target,
        })
    }

    /// Ergonomic v2 helper: emit `BuddyEvent::Focus`.
    #[inline(always)]
    pub fn focus(&self, session: &str, target: TargetRef) -> bool {
        self.emit_with(|| BuddyEvent::Focus {
            session: session.to_owned(),
            target,
        })
    }

    /// Ergonomic v2 helper: emit `BuddyEvent::Express` — a one-shot companion
    /// gesture and/or speech bubble. Presentation-only: it never changes the
    /// reduced status and never reports task success.
    #[inline(always)]
    pub fn express(
        &self,
        session: &str,
        gesture: BuddyGesture,
        text: Option<&str>,
        ttl_ms: Option<u64>,
    ) -> bool {
        self.emit_with(|| BuddyEvent::Express {
            session: session.to_owned(),
            gesture,
            text: text.map(str::to_owned),
            ttl_ms,
            target: None,
        })
    }

    /// Ergonomic v2 helper: emit a speech-bubble-only `BuddyEvent::Express`.
    #[inline(always)]
    pub fn say(&self, session: &str, text: &str, ttl_ms: Option<u64>) -> bool {
        self.express(session, BuddyGesture::Wave, Some(text), ttl_ms)
    }

    /// High-level semantic helper: select an object or UI element with an exterior
    /// selection reticle (`InteractionKind::Click { button: "left" }`, `Begin`).
    #[inline(always)]
    pub fn select_object(&self, session: &str, mut target: TargetRef, label: &str) -> bool {
        self.emit_with(|| {
            if !label.is_empty() {
                target.label = Some(label.to_owned());
            }
            BuddyEvent::Interaction {
                session: session.to_owned(),
                kind: InteractionKind::Click {
                    button: "left".to_owned(),
                },
                target,
                phase: InteractionPhase::Begin,
            }
        })
    }

    /// High-level semantic helper: emit a 3D viewport gizmo transform (`Translate` /
    /// `Rotate` / `Scale`) with optional axis (`"X"` / `"Y"` / `"Z"`) and delta fact chip.
    #[inline(always)]
    pub fn transform_gizmo(
        &self,
        session: &str,
        target: TargetRef,
        mode: GizmoMode,
        axis: Option<&str>,
        delta: Option<&str>,
        phase: InteractionPhase,
    ) -> bool {
        self.emit_with(|| BuddyEvent::Interaction {
            session: session.to_owned(),
            kind: InteractionKind::GizmoTransform {
                mode,
                axis: axis.map(str::to_owned),
                delta: delta.map(str::to_owned),
            },
            target,
            phase,
        })
    }

    /// High-level semantic helper: connect two node-graph sockets with a Bezier wire.
    #[inline(always)]
    pub fn wire_nodes(
        &self,
        session: &str,
        mut target: TargetRef,
        from: ScreenPoint,
        to: ScreenPoint,
        phase: InteractionPhase,
    ) -> bool {
        self.emit_with(|| {
            if target.anchor.is_none() {
                target.anchor = Some("node_graph".to_owned());
            }
            BuddyEvent::Interaction {
                session: session.to_owned(),
                kind: InteractionKind::Drag { from, to },
                target,
                phase,
            }
        })
    }

    /// High-level semantic helper: scrub a timeline playhead or continuous channel slider.
    #[inline(always)]
    pub fn scrub_timeline(
        &self,
        session: &str,
        mut target: TargetRef,
        value: f64,
        phase: InteractionPhase,
    ) -> bool {
        self.emit_with(|| {
            if target.anchor.is_none() {
                target.anchor = Some("timeline".to_owned());
            }
            BuddyEvent::Interaction {
                session: session.to_owned(),
                kind: InteractionKind::Scrub { value },
                target,
                phase,
            }
        })
    }

    /// High-level semantic helper: draw a dashed marquee selection box or freehand lasso.
    #[inline(always)]
    pub fn marquee_select(
        &self,
        session: &str,
        target: TargetRef,
        shape: MarqueeShape,
        phase: InteractionPhase,
    ) -> bool {
        self.emit_with(|| BuddyEvent::Interaction {
            session: session.to_owned(),
            kind: InteractionKind::MarqueeSelect { shape },
            target,
            phase,
        })
    }

    /// High-level semantic helper: type text or press a hotkey chord in an active input field.
    #[inline(always)]
    pub fn type_field(
        &self,
        session: &str,
        mut target: TargetRef,
        text_len: usize,
        phase: InteractionPhase,
    ) -> bool {
        self.emit_with(|| {
            if target.anchor.is_none() {
                target.anchor = Some("active_field".to_owned());
            }
            BuddyEvent::Interaction {
                session: session.to_owned(),
                kind: InteractionKind::Type { text_len },
                target,
                phase,
            }
        })
    }

    /// High-level semantic helper: relay/hand off a 3D asset, mesh, or material between DCC apps.
    #[inline(always)]
    pub fn relay_asset(
        &self,
        session: &str,
        target: TargetRef,
        from_app: &str,
        to_app: &str,
        asset_kind: Option<&str>,
        phase: InteractionPhase,
    ) -> bool {
        self.emit_with(|| BuddyEvent::Interaction {
            session: session.to_owned(),
            kind: InteractionKind::Relay {
                from_app: from_app.to_owned(),
                to_app: to_app.to_owned(),
                asset_kind: asset_kind.map(str::to_owned),
            },
            target,
            phase,
        })
    }

    /// Atomically asks the daemon to hide occluding overlays for `hwnd` (or all
    /// monitors when `None`) within `timeout` (default 15ms).
    ///
    /// In headless/disconnected mode, immediately returns `yielded: true` so CUA
    /// `pixels_only` captures proceed with zero delay.
    pub fn yield_overlay(&self, hwnd: Option<u64>, timeout: Duration) -> YieldOverlayAck {
        self.yield_overlay_with_ttl(hwnd, timeout, DEFAULT_YIELD_TTL_MS)
    }

    /// Yield the overlay for a caller-selected bounded TTL. This is used by the
    /// user-facing Hide command. CUA capture callers should use [`Self::yield_overlay`].
    pub fn yield_overlay_with_ttl(
        &self,
        hwnd: Option<u64>,
        timeout: Duration,
        ttl_ms: u64,
    ) -> YieldOverlayAck {
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        if !self.is_connected() {
            return YieldOverlayAck {
                token,
                yielded: true,
                elapsed_ms: 0,
            };
        }
        let Some(inner) = self.current_inner() else {
            return YieldOverlayAck {
                token,
                yielded: true,
                elapsed_ms: 0,
            };
        };

        let start = Instant::now();
        let req_timeout_ms = timeout.as_millis().clamp(1, 5_000) as u64;
        let cmd = BuddyCommand::YieldOverlay {
            protocol_version: PROTOCOL_VERSION,
            request: YieldOverlayRequest {
                hwnd,
                token,
                ttl_ms: ttl_ms.max(1),
                timeout_ms: Some(req_timeout_ms),
            },
        };
        let Ok(frame) = cmd.to_jsonl() else {
            return YieldOverlayAck {
                token,
                yielded: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
            };
        };

        let Ok(mut sync) = inner.sync.lock() else {
            return YieldOverlayAck {
                token,
                yielded: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
            };
        };

        let Some(transport) = sync.transport.as_mut() else {
            return YieldOverlayAck {
                token,
                yielded: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
            };
        };
        if transport.write_frame(&frame).is_err() {
            self.retire(&inner, &mut sync);
            return YieldOverlayAck {
                token,
                yielded: true,
                elapsed_ms: start.elapsed().as_millis() as u64,
            };
        }

        match Self::read_matching_ack(&mut **transport, token, "token", timeout) {
            Ok(Some(val)) => {
                if let Ok(mut ack) = serde_json::from_value::<YieldOverlayAck>(val) {
                    if ack.elapsed_ms == 0 {
                        ack.elapsed_ms = start.elapsed().as_millis() as u64;
                    }
                    return ack;
                }
                YieldOverlayAck {
                    token,
                    yielded: false,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                }
            }
            Ok(None) => YieldOverlayAck {
                token,
                yielded: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
            },
            Err(_) => {
                self.retire(&inner, &mut sync);
                YieldOverlayAck {
                    token,
                    yielded: true,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                }
            }
        }
    }

    fn read_matching_ack(
        transport: &mut dyn BuddyTransport,
        expected_token: u64,
        token_key: &str,
        timeout: Duration,
    ) -> std::io::Result<Option<serde_json::Value>> {
        Self::read_matching_ack_until(
            transport,
            expected_token,
            token_key,
            Instant::now() + timeout,
        )
    }

    fn read_matching_ack_until(
        transport: &mut dyn BuddyTransport,
        expected_token: u64,
        token_key: &str,
        deadline: Instant,
    ) -> std::io::Result<Option<serde_json::Value>> {
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            let rem = deadline.saturating_duration_since(now);
            let Some(line) = transport.read_line_timeout(rem)? else {
                return Ok(None);
            };
            if Instant::now() > deadline {
                return Ok(None);
            }
            let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
                return Ok(None);
            };
            let Some(frame_token) = val
                .get("token")
                .or_else(|| val.get("pong"))
                .and_then(|v| v.as_u64())
            else {
                return Ok(None);
            };
            if frame_token < expected_token {
                // Late reply from an earlier timed-out sync call (yield/query/ping); drain and keep reading.
                continue;
            }
            if frame_token == expected_token
                && val.get(token_key).and_then(|v| v.as_u64()) == Some(expected_token)
            {
                return Ok(Some(val));
            }
            return Ok(None);
        }
    }

    /// Convenience wrapper using the RFC default 15ms occlusion-handoff budget.
    pub fn yield_overlay_default(&self, hwnd: Option<u64>) -> YieldOverlayAck {
        self.yield_overlay(hwnd, Duration::from_millis(DEFAULT_YIELD_TIMEOUT_MS))
    }

    /// Releases a previously yielded overlay early.
    pub fn restore_overlay(&self, token: u64) -> bool {
        if !self.is_connected() {
            return false;
        }
        let Some(inner) = self.current_inner() else {
            return false;
        };
        let Ok(frame) = (BuddyCommand::RestoreOverlay {
            protocol_version: PROTOCOL_VERSION,
            token,
        })
        .to_jsonl() else {
            return false;
        };
        inner.tx.try_send(frame).is_ok()
    }

    /// Requests a daemon-owned persistent user hide (survives CLI disconnect).
    pub fn hide_overlay(&self, ttl_ms: u64, timeout: Duration) -> Option<UserHideAck> {
        if !self.is_connected() {
            return None;
        }
        let inner = self.current_inner()?;
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let req_timeout_ms = timeout.as_millis().clamp(1, 5_000) as u64;
        let cmd = BuddyCommand::HideOverlay {
            protocol_version: PROTOCOL_VERSION,
            token,
            ttl_ms: ttl_ms.max(1),
            timeout_ms: Some(req_timeout_ms),
        };
        let frame = cmd.to_jsonl().ok()?;
        let mut sync = inner.sync.lock().ok()?;
        let transport = sync.transport.as_mut()?;
        if transport.write_frame_timeout(&frame, timeout).is_err() {
            self.retire(&inner, &mut sync);
            return None;
        }
        match Self::read_matching_ack(&mut **transport, token, "token", timeout) {
            Ok(Some(val)) => serde_json::from_value(val).ok(),
            Ok(None) => None,
            Err(_) => {
                self.retire(&inner, &mut sync);
                None
            }
        }
    }

    /// Releases a daemon-owned persistent user hide across processes and waits for acknowledgement.
    pub fn unhide_overlay(&self, token: u64, timeout: Duration) -> Option<UserHideAck> {
        if !self.is_connected() {
            return None;
        }
        let inner = self.current_inner()?;
        let cmd = BuddyCommand::UnhideOverlay {
            protocol_version: PROTOCOL_VERSION,
            token,
        };
        let frame = cmd.to_jsonl().ok()?;
        let mut sync = inner.sync.lock().ok()?;
        let transport = sync.transport.as_mut()?;
        if transport.write_frame_timeout(&frame, timeout).is_err() {
            self.retire(&inner, &mut sync);
            return None;
        }
        match Self::read_matching_ack(&mut **transport, token, "token", timeout) {
            Ok(Some(val)) => serde_json::from_value(val).ok(),
            Ok(None) => None,
            Err(_) => {
                self.retire(&inner, &mut sync);
                None
            }
        }
    }

    /// Atomically asks the connected daemon to begin graceful shutdown if no work is active.
    pub fn quit_if_idle(&self, timeout: Duration) -> Option<QuitAck> {
        if !self.is_connected() {
            return None;
        }
        let inner = self.current_inner()?;
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let cmd = BuddyCommand::QuitIfIdle {
            protocol_version: PROTOCOL_VERSION,
            token,
        };
        let frame = cmd.to_jsonl().ok()?;
        let mut sync = inner.sync.lock().ok()?;
        let transport = sync.transport.as_mut()?;
        if transport.write_frame_timeout(&frame, timeout).is_err() {
            self.retire(&inner, &mut sync);
            return None;
        }
        match Self::read_matching_ack(&mut **transport, token, "token", timeout) {
            Ok(Some(val)) => serde_json::from_value(val).ok(),
            Ok(None) => None,
            Err(_) => {
                self.retire(&inner, &mut sync);
                None
            }
        }
    }

    /// Queries the live reduced daemon state snapshot within `timeout`.
    pub fn query(&self, session: Option<&str>, timeout: Duration) -> Option<DaemonSnapshot> {
        self.query_ack(session, timeout).map(|ack| ack.snapshot)
    }

    /// Queries the live daemon snapshot together with `has_active_work` (including queued spawns).
    pub fn query_ack(&self, session: Option<&str>, timeout: Duration) -> Option<QuerySnapshotAck> {
        if !self.is_connected() {
            return None;
        }
        let inner = self.current_inner()?;
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let cmd = BuddyCommand::Query {
            protocol_version: PROTOCOL_VERSION,
            token,
            session: session.map(str::to_owned),
        };
        let frame = cmd.to_jsonl().ok()?;
        let mut sync = inner.sync.lock().ok()?;
        let transport = sync.transport.as_mut()?;
        if transport.write_frame(&frame).is_err() {
            self.retire(&inner, &mut sync);
            return None;
        }
        match Self::read_matching_ack(&mut **transport, token, "token", timeout) {
            Ok(Some(val)) => serde_json::from_value(val).ok(),
            Ok(None) => None,
            Err(_) => {
                self.retire(&inner, &mut sync);
                None
            }
        }
    }

    /// Convenience wrapper using [`DEFAULT_QUERY_TIMEOUT_MS`].
    pub fn query_default(&self, session: Option<&str>) -> Option<DaemonSnapshot> {
        self.query(session, Duration::from_millis(DEFAULT_QUERY_TIMEOUT_MS))
    }

    /// Probes daemon liveness and returns [`PongAck`] (including `http_addr`).
    pub fn ping(&self, timeout: Duration) -> Option<PongAck> {
        if !self.is_connected() {
            return None;
        }
        let inner = self.current_inner()?;
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let frame = BuddyCommand::Ping { token }.to_jsonl().ok()?;
        let mut sync = inner.sync.lock().ok()?;
        let transport = sync.transport.as_mut()?;
        if transport.write_frame(&frame).is_err() {
            self.retire(&inner, &mut sync);
            return None;
        }
        match Self::read_matching_ack(&mut **transport, token, "pong", timeout) {
            Ok(Some(val)) => serde_json::from_value::<PongAck>(val).ok(),
            Ok(None) => None,
            Err(_) => {
                self.retire(&inner, &mut sync);
                None
            }
        }
    }

    /// Convenience wrapper using [`DEFAULT_QUERY_TIMEOUT_MS`].
    pub fn ping_default(&self) -> Option<PongAck> {
        self.ping(Duration::from_millis(DEFAULT_QUERY_TIMEOUT_MS))
    }

    /// Sends a detached event and waits for a ping barrier on the detached stream.
    pub fn emit_sync(&self, event: BuddyEvent, timeout: Duration) -> bool {
        self.emit_detached(event, None, timeout)
    }

    /// Mark a confirmed busy/search status on the detached stream. Use a separate
    /// session per concurrent call. Older v2 daemons receive an ordinary status.
    pub fn emit_tool_sync(&self, event: BuddyEvent, kind: ToolKind, timeout: Duration) -> bool {
        self.emit_detached(event, Some(kind), timeout)
    }

    fn emit_detached(&self, event: BuddyEvent, kind: Option<ToolKind>, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        if !self.is_connected() {
            return false;
        }
        let Some(inner) = self.current_inner() else {
            return false;
        };
        let frame = PresentationFrame::emit(event, false, kind);
        if kind.is_some() && frame.active_tool().is_none() {
            return false;
        }
        let Ok(frame) = frame.to_jsonl() else {
            return false;
        };
        if frame.len() > MAX_FRAME_BYTES {
            return false;
        }
        // Preserve the original synchronous route for detached-only/custom
        // clients. Once negotiation succeeds this stream can be permanently
        // marked by the daemon, even after its last actor ends.
        let mut sync = inner.sync.lock().unwrap_or_else(|p| p.into_inner());
        if sync.ownership.supported != Some(true) {
            let Some(stream) = sync.transport.as_deref_mut() else {
                return false;
            };
            return match self.write_and_confirm(stream, &frame, deadline) {
                Ok(confirmed) => confirmed,
                Err(_) => {
                    self.retire(&inner, &mut sync);
                    false
                }
            };
        }
        drop(sync);
        let result = {
            let mut stream = inner.detached.lock().unwrap_or_else(|p| p.into_inner());
            self.write_and_confirm(&mut **stream, &frame, deadline)
        };
        if result.is_err() {
            let mut sync = inner.sync.lock().unwrap_or_else(|p| p.into_inner());
            self.retire(&inner, &mut sync);
        }
        matches!(result, Ok(true))
    }

    /// Starts a connection-owned actor and reports its work in order. Use the
    /// same client for the actor's full lifetime, including its SessionEnd.
    pub fn emit_owned_sync(&self, event: BuddyEvent, timeout: Duration) -> bool {
        self.emit_owned(event, None, timeout)
    }

    /// As `emit_tool_sync`, on the same connection as an acknowledged owned start.
    pub fn emit_owned_tool_sync(
        &self,
        event: BuddyEvent,
        kind: ToolKind,
        timeout: Duration,
    ) -> bool {
        self.emit_owned(event, Some(kind), timeout)
    }

    fn emit_owned(&self, event: BuddyEvent, kind: Option<ToolKind>, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        if !self.is_connected() {
            if self.state.load(Ordering::Relaxed) == STATE_RETRY_READY {
                self.maybe_schedule_reconnect();
            }
            return false;
        }
        let Some(inner) = self.current_inner() else {
            return false;
        };
        let mut sync = inner.sync.lock().unwrap_or_else(|p| p.into_inner());
        let SyncConnection {
            transport,
            ownership,
        } = &mut *sync;
        let Some(stream) = transport.as_deref_mut() else {
            return false;
        };
        if Instant::now() >= deadline {
            return false;
        }
        if ownership.supported.is_none() {
            match self.sync_barrier(stream, deadline) {
                Ok(Some(pong)) => {
                    ownership.supported = Some(
                        pong["protocol_version"].as_u64() == Some(PROTOCOL_VERSION.into())
                            && pong["capabilities"].as_array().is_some_and(|list| {
                                list.iter()
                                    .any(|c| c == agent_buddy_protocol::CONNECTION_OWNED_CAPABILITY)
                            }),
                    );
                }
                _ => {
                    self.retire(&inner, &mut sync);
                    return false;
                }
            }
        }
        let Some(session) = event.session_id() else {
            return false;
        };
        let start = matches!(event, BuddyEvent::SessionStart { .. });
        if ownership.supported != Some(true) || (!start && !ownership.actors.contains(session)) {
            return false;
        }
        let frame = PresentationFrame::emit(event, start, kind);
        if kind.is_some() && frame.active_tool().is_none() {
            return false;
        }
        let Ok(line) = frame.to_jsonl() else {
            return false;
        };
        if line.len() > MAX_FRAME_BYTES || Instant::now() >= deadline {
            return false;
        }
        match self.write_and_confirm(stream, &line, deadline) {
            Ok(true) => {}
            Ok(false) => return false, // budget expired before the event write
            Err(_) => {
                self.retire(&inner, &mut sync);
                return false;
            }
        }
        match frame.frame.command {
            BuddyCommand::Emit {
                event: BuddyEvent::SessionStart { session, .. },
                ..
            } => {
                ownership.actors.insert(session);
            }
            BuddyCommand::Emit {
                event: BuddyEvent::SessionEnd { session },
                ..
            } => {
                ownership.actors.remove(&session);
            }
            _ => {}
        }
        true
    }

    fn retire(&self, inner: &Arc<ConnectedInner>, sync: &mut SyncConnection) {
        // Close before releasing the mutex, including when a query already holds an Arc.
        sync.transport.take();
        let mut slot = self.slot.write().unwrap_or_else(|p| p.into_inner());
        if slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, inner))
        {
            slot.take();
            self.mark_disconnected();
        }
    }

    fn write_and_confirm(
        &self,
        stream: &mut dyn BuddyTransport,
        line: &str,
        deadline: Instant,
    ) -> std::io::Result<bool> {
        let Some(budget) = deadline
            .checked_duration_since(Instant::now())
            .filter(|b| !b.is_zero())
        else {
            return Ok(false);
        };
        stream.write_frame_timeout(line, budget)?;
        let pong = self.sync_barrier(stream, deadline)?.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "event barrier was not acknowledged",
            )
        })?;
        serde_json::from_value::<PongAck>(pong)?;
        Ok(true)
    }

    fn sync_barrier(
        &self,
        stream: &mut dyn BuddyTransport,
        deadline: Instant,
    ) -> std::io::Result<Option<serde_json::Value>> {
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let ping = (BuddyCommand::Ping { token }).to_jsonl()?;
        let Some(budget) = deadline
            .checked_duration_since(Instant::now())
            .filter(|b| !b.is_zero())
        else {
            return Ok(None);
        };
        stream.write_frame_timeout(&ping, budget)?;
        Self::read_matching_ack_until(stream, token, "pong", deadline)
    }
}

fn is_disabled_by_env() -> bool {
    agent_buddy_protocol::config_flag(ENV_DISABLE)
}

#[derive(Debug, PartialEq, Eq)]
enum ConnectPolicy {
    Disabled,
    AttachOnly,
    EnsureGuardian,
}

// Sidecarkit reads the canonical HEADLESS flag before it checks CI/test hosts.
// Supply the protocol-resolved flag so its legacy spelling (and `on`) gets
// exactly the same attach-only behavior. Leave every other host check to it.
struct BuddyHost<'a> {
    env: &'a dyn sidecarkit::EnvSource,
    headless: bool,
}

impl sidecarkit::EnvSource for BuddyHost<'_> {
    fn get(&self, key: &str) -> Option<String> {
        if key == agent_buddy_protocol::ENV_HEADLESS {
            self.headless.then(|| "1".into())
        } else {
            self.env.get(key)
        }
    }

    fn current_exe_str(&self) -> Option<String> {
        self.env.current_exe_str()
    }

    fn is_headless_os_session(&self) -> Option<String> {
        self.env.is_headless_os_session()
    }
}

fn default_connect_policy(
    env: &dyn sidecarkit::EnvSource,
    disabled: bool,
    headless: bool,
    auto_ensure: bool,
) -> ConnectPolicy {
    if disabled {
        return ConnectPolicy::Disabled;
    }
    let report =
        sidecarkit::evaluate_suppression_with(Some("AGENT_BUDDY"), &BuddyHost { env, headless });
    if !report.allow_connect {
        ConnectPolicy::Disabled
    } else if auto_ensure
        && !headless
        && report.allow_auto_spawn
        && env.is_headless_os_session().is_none()
    {
        ConnectPolicy::EnsureGuardian
    } else {
        ConnectPolicy::AttachOnly
    }
}

fn find_daemon_executable() -> Option<std::path::PathBuf> {
    if let Some(explicit) = agent_buddy_protocol::config_env("AGENT_BUDDY_DAEMON_BIN") {
        let p = std::path::PathBuf::from(explicit.trim());
        if p.exists() {
            return Some(p);
        }
    }
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.to_path_buf());
        }
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(std::path::PathBuf::from(local).join("dcc-mcp/bin"));
    }
    dirs.push(agent_buddy_protocol::resolve_runtime_dir().join("bin"));
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path).filter(|p| p.is_absolute()));
    }
    ["agent-buddy-daemon", "dcc-buddy-daemon"]
        .into_iter()
        .find_map(|stem| {
            let name = format!("{stem}{}", std::env::consts::EXE_SUFFIX);
            dirs.iter().map(|d| d.join(&name)).find(|p| p.is_file())
        })
}

fn try_spawn_guardian_daemon_silent(endpoint: &str) {
    let Some(bin) = find_daemon_executable() else {
        return;
    };
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("daemon")
        .arg("--guardian")
        .arg("--endpoint")
        .arg(endpoint)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd.spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct MockTransport {
        sent: Arc<Mutex<Vec<String>>>,
        replies: VecDeque<String>,
    }

    impl BuddyTransport for MockTransport {
        fn write_frame(&mut self, jsonl: &str) -> std::io::Result<()> {
            self.sent.lock().unwrap().push(jsonl.to_string());
            Ok(())
        }

        fn read_line_timeout(&mut self, _timeout: Duration) -> std::io::Result<Option<String>> {
            Ok(self.replies.pop_front())
        }
    }

    #[test]
    fn transient_connect_errors_are_classified_for_retry() {
        // ipckit maps Windows ERROR_PIPE_BUSY exhaustion to TimedOut.
        assert!(is_transient_connect_error(&std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "named pipe busy"
        )));
        assert!(!is_transient_connect_error(&std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "denied"
        )));
        #[cfg(windows)]
        {
            assert!(is_transient_connect_error(
                &std::io::Error::from_raw_os_error(231)
            ));
            assert!(is_transient_connect_error(
                &std::io::Error::from_raw_os_error(2)
            ));
            assert!(!is_transient_connect_error(
                &std::io::Error::from_raw_os_error(5)
            ));
        }
        #[cfg(not(windows))]
        assert!(is_transient_connect_error(&std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing socket"
        )));
    }

    #[test]
    fn connect_pair_retries_into_a_listener_that_starts_late() {
        // A client attempted before the listener exists must connect once the
        // listener comes online, within the bounded retry budget. This models
        // the emit->status sequence landing in a pipe rebuild window.
        let endpoint = if cfg!(windows) {
            format!(r"\\.\pipe\agent-buddy-retry-test-{}", std::process::id())
        } else {
            let dir = std::env::temp_dir();
            format!(
                "{}/agent-buddy-retry-{}.sock",
                dir.to_string_lossy().trim_end_matches('/'),
                std::process::id()
            )
        };

        let bind_endpoint = endpoint.clone();
        let listener = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1));
            let listener = ipckit::LocalFrameListener::bind(&bind_endpoint).expect("bind");
            // Keep the listener alive while the client retries, then accept the
            // two transports the pair opens.
            let _emit = listener.accept_timeout(Duration::from_secs(2));
            let _sync = listener.accept_timeout(Duration::from_secs(2));
        });

        // Use a generous retry budget so CI scheduling jitter cannot make this
        // test flaky; the production budget stays short via connect_transport_pair.
        let pair = connect_transport_pair_budget(&endpoint, 30, 10);
        assert!(
            pair.is_some(),
            "connect pair must succeed after a short retry"
        );
        listener.join().unwrap();
    }

    #[test]
    fn guardian_requires_both_an_opt_in_and_an_eligible_host() {
        use ConnectPolicy::{AttachOnly, Disabled, EnsureGuardian};
        let desktop = sidecarkit::MapEnv::default();
        let ci = desktop.clone().with_var("CI", "1");
        let forced = ci.clone().with_var("SIDECARKIT_MODE", "force");
        let session_zero = forced.clone().with_headless_session("noninteractive OS");
        assert_eq!(
            default_connect_policy(&desktop, false, false, false),
            AttachOnly
        );
        assert_eq!(
            default_connect_policy(&desktop, false, false, true),
            EnsureGuardian
        );
        assert_eq!(default_connect_policy(&ci, false, false, true), Disabled);
        assert_eq!(
            default_connect_policy(&forced, false, false, false),
            AttachOnly
        );
        assert_eq!(
            default_connect_policy(&forced, false, false, true),
            EnsureGuardian
        );
        assert_eq!(
            default_connect_policy(&session_zero, false, false, true),
            AttachOnly
        );
        assert_eq!(default_connect_policy(&forced, true, false, true), Disabled);
    }

    #[test]
    fn resolved_headless_setting_allows_only_attachment_even_under_force() {
        use ConnectPolicy::{AttachOnly, Disabled};
        // Emulate a resolved legacy HEADLESS=1 without changing the test process.
        let ci = sidecarkit::MapEnv::default().with_var("CI", "true");
        assert_eq!(default_connect_policy(&ci, false, true, true), AttachOnly);
        let forced = ci.clone().with_var("AGENT_BUDDY_MODE", "force");
        assert_eq!(
            default_connect_policy(&forced, false, true, true),
            AttachOnly
        );
        let off = ci.with_var("AGENT_BUDDY_MODE", "off");
        assert_eq!(default_connect_policy(&off, false, true, true), Disabled);
    }

    #[test]
    fn urls_and_empty_endpoints_are_permanent_noops() {
        for endpoint in ["http://127.0.0.1:9770", "tcp://localhost:9000", "  "] {
            let client = BuddyClient::connect_with_policy(endpoint.into(), false);
            assert!(!client.is_connected());
            assert!(client.reconnect.is_none());
        }
    }

    #[test]
    fn noop_client_is_headless_safe_and_skips_closure() {
        let client = BuddyClient::noop();
        assert!(!client.is_connected());
        assert!(client.endpoint().is_none());

        let mut called = false;
        let emitted = client.emit_with(|| {
            called = true;
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Busy,
                detail: None,
                progress: None,
                target: None,
            }
        });
        assert!(!emitted);
        assert!(!called);

        assert!(!client.status("s1", BuddyStatus::Search, Some("q"), None, None));
        assert!(client.query_default(None).is_none());
        assert!(client.ping_default().is_none());

        let ack = client.yield_overlay_default(Some(0xBEEF));
        assert!(ack.yielded);
        assert_eq!(ack.elapsed_ms, 0);
    }

    #[test]
    fn try_connect_to_missing_endpoint_falls_back_to_noop() {
        let client = BuddyClient::try_connect_to(r"\\.\pipe\agent-buddy-nonexistent-test-9999");
        assert!(!client.is_connected());
        let ack = client.yield_overlay_default(None);
        assert!(ack.yielded);
    }

    #[test]
    fn connected_client_emits_v2_and_handles_yield_query_ping() {
        let emit_log = Arc::new(Mutex::new(Vec::new()));
        let sync_log = Arc::new(Mutex::new(Vec::new()));

        let yield_ack = serde_json::to_string(&YieldOverlayAck {
            token: 1,
            yielded: true,
            elapsed_ms: 2,
        })
        .unwrap()
            + "\n";
        let query_ack = serde_json::to_string(&QuerySnapshotAck {
            token: 2,
            snapshot: DaemonSnapshot {
                protocol_version: PROTOCOL_VERSION,
                seq: 10,
                timestamp_ms: 1000,
                yielded: false,
                aggregate_status: BuddyStatus::Idle,
                active_focus: None,
                sessions: vec![],
                recent_events: vec![],
            },
            has_active_work: false,
        })
        .unwrap()
            + "\n";
        let pong_ack = serde_json::to_string(&PongAck {
            pong: 3,
            version: "0.2.0".into(),
            protocol_version: PROTOCOL_VERSION,
            pid: 999,
            http_addr: Some("127.0.0.1:9770".into()),
        })
        .unwrap()
            + "\n";

        let client = BuddyClient::from_transports(
            "mock://buddy",
            Box::new(MockTransport {
                sent: Arc::clone(&emit_log),
                replies: VecDeque::new(),
            }),
            Box::new(MockTransport {
                sent: Arc::clone(&sync_log),
                replies: VecDeque::from([yield_ack, query_ack, pong_ack]),
            }),
        );

        assert!(client.is_connected());
        assert_eq!(client.endpoint(), Some("mock://buddy"));

        assert!(client.session_start(
            "rig-1",
            BuddyRole::Rig,
            Some("lead"),
            "Rigging Agent",
            Some("maya"),
            None,
        ));
        assert!(client.status(
            "rig-1",
            BuddyStatus::Busy,
            Some("Binding skin"),
            Some(0.5),
            None,
        ));
        assert!(client.orav("rig-1", OravPhase::Act, None, Some("Apply"), None));
        assert!(client.interaction(
            "rig-1",
            InteractionKind::Click {
                button: "left".into(),
            },
            TargetRef::default(),
            InteractionPhase::Begin,
        ));
        assert!(client.focus(
            "rig-1",
            TargetRef {
                app: Some("maya".into()),
                ..Default::default()
            }
        ));

        let ack = client.yield_overlay_default(Some(42));
        assert_eq!(ack.token, 1);
        assert!(ack.yielded);
        assert_eq!(ack.elapsed_ms, 2);
        assert!(client.restore_overlay(ack.token));

        let snap = client.query_default(None).expect("snapshot");
        assert_eq!(snap.seq, 10);
        assert_eq!(snap.protocol_version, 2);

        let pong = client.ping_default().expect("pong");
        assert_eq!(pong.http_addr.as_deref(), Some("127.0.0.1:9770"));
        assert_eq!(pong.protocol_version, 2);

        assert!(client.session_end("rig-1"));
        assert_eq!(sync_log.lock().unwrap().len(), 3);
    }

    struct OptionalReplyTransport {
        sent: Arc<Mutex<Vec<String>>>,
        replies: VecDeque<Option<String>>,
    }

    impl BuddyTransport for OptionalReplyTransport {
        fn write_frame(&mut self, jsonl: &str) -> std::io::Result<()> {
            self.sent.lock().unwrap().push(jsonl.to_string());
            Ok(())
        }

        fn read_line_timeout(&mut self, _timeout: Duration) -> std::io::Result<Option<String>> {
            Ok(self.replies.pop_front().flatten())
        }
    }

    struct FailedRead;
    impl BuddyTransport for FailedRead {
        fn write_frame(&mut self, _: &str) -> std::io::Result<()> {
            Ok(())
        }
        fn read_line_timeout(&mut self, _: Duration) -> std::io::Result<Option<String>> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn failed_probe_closes_stream_even_while_another_caller_holds_the_inner() {
        let client =
            BuddyClient::from_transports("test", Box::new(FailedRead), Box::new(FailedRead));
        let waiting_query = client.current_inner().unwrap();
        let event = BuddyEvent::SessionStart {
            session: "a".into(),
            role: BuddyRole::Lead,
            label: "Actor".into(),
            parent: None,
            dcc_type: None,
            target: None,
        };
        assert!(!client.emit_owned_sync(event, Duration::from_secs(1)));
        assert!(!client.is_connected());
        assert!(waiting_query.sync.lock().unwrap().transport.is_none());
    }

    #[test]
    fn late_capability_reply_cannot_trigger_an_event_write() {
        struct SlowProbe(Arc<Mutex<Vec<String>>>);
        impl BuddyTransport for SlowProbe {
            fn write_frame(&mut self, line: &str) -> std::io::Result<()> {
                self.0.lock().unwrap().push(line.into());
                Ok(())
            }
            fn read_line_timeout(
                &mut self,
                remaining: Duration,
            ) -> std::io::Result<Option<String>> {
                std::thread::sleep(remaining + Duration::from_millis(2));
                Ok(Some(r#"{"pong":1,"version":"0.3.0","protocol_version":2,"pid":7,"capabilities":["connection_owned"]}"#.into()))
            }
        }
        let written = Arc::new(Mutex::new(Vec::new()));
        let client = BuddyClient::from_transports(
            "test",
            Box::new(FailedRead),
            Box::new(SlowProbe(written.clone())),
        );
        let event = BuddyEvent::SessionStart {
            session: "a".into(),
            role: BuddyRole::Lead,
            label: "A".into(),
            parent: None,
            dcc_type: None,
            target: None,
        };
        assert!(!client.emit_owned_sync(event, Duration::from_millis(10)));
        let frames = written.lock().unwrap();
        assert_eq!(frames.len(), 1);
        assert!(matches!(
            BuddyCommand::from_jsonl(&frames[0]).unwrap(),
            BuddyCommand::Ping { .. }
        ));
    }

    #[test]
    fn expired_event_budget_leaves_stream_and_claims_untouched() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let mock = || {
            Box::new(MockTransport {
                sent: sent.clone(),
                replies: VecDeque::new(),
            })
        };
        let client = BuddyClient::from_transports("test", mock(), mock());
        let event = BuddyEvent::SessionStart {
            session: "a".into(),
            role: BuddyRole::Lead,
            label: "Actor".into(),
            parent: None,
            dcc_type: None,
            target: None,
        };
        assert!(!client.emit_owned_sync(event, Duration::ZERO));
        assert!(sent.lock().unwrap().is_empty());
        assert!(client.is_connected());
    }
    #[test]
    fn stale_timed_out_yield_reply_is_drained_by_subsequent_ping_and_yield() {
        let emit_log = Arc::new(Mutex::new(Vec::new()));
        let sync_log = Arc::new(Mutex::new(Vec::new()));

        let late_yield_1 = serde_json::to_string(&YieldOverlayAck {
            token: 1,
            yielded: true,
            elapsed_ms: 19,
        })
        .unwrap()
            + "\n";
        let pong_2 = serde_json::to_string(&PongAck {
            pong: 2,
            version: "0.2.1".into(),
            protocol_version: PROTOCOL_VERSION,
            pid: 777,
            http_addr: None,
        })
        .unwrap()
            + "\n";
        let yield_3 = serde_json::to_string(&YieldOverlayAck {
            token: 3,
            yielded: true,
            elapsed_ms: 1,
        })
        .unwrap()
            + "\n";

        let client = BuddyClient::from_transports(
            "mock://drain",
            Box::new(MockTransport {
                sent: Arc::clone(&emit_log),
                replies: VecDeque::new(),
            }),
            Box::new(OptionalReplyTransport {
                sent: Arc::clone(&sync_log),
                replies: VecDeque::from([
                    None, // token=1 yield_overlay times out
                    Some(late_yield_1),
                    Some(pong_2),
                    Some(yield_3),
                ]),
            }),
        );

        let first = client.yield_overlay(Some(0x100), Duration::from_millis(5));
        assert_eq!(first.token, 1);
        assert!(!first.yielded);

        let pong = client
            .ping(Duration::from_millis(50))
            .expect("ping must drain stale token=1 yield ack");
        assert_eq!(pong.pong, 2);

        let third = client.yield_overlay(Some(0x100), Duration::from_millis(50));
        assert_eq!(third.token, 3);
        assert!(third.yielded);
    }

    #[test]
    fn ipckit_local_frame_stream_respects_15ms_timeout_on_silent_server() {
        let endpoint = if cfg!(windows) {
            format!(r"\\.\pipe\agent-buddy-timeout-test-{}", std::process::id())
        } else {
            let dir = std::env::temp_dir();
            format!(
                "{}/agent-buddy-timeout-{}.sock",
                dir.to_string_lossy().trim_end_matches('/'),
                std::process::id()
            )
        };

        let listener = ipckit::LocalFrameListener::bind(&endpoint).expect("bind silent listener");
        let acceptor = std::thread::spawn(move || {
            let _s1 = listener.accept_timeout(Duration::from_secs(2));
            let _s2 = listener.accept_timeout(Duration::from_secs(2));
            // Hold accepted streams open silently while client times out
            std::thread::sleep(Duration::from_millis(120));
        });

        let client = BuddyClient::try_connect_to(&endpoint);
        assert!(client.is_connected());

        let start = Instant::now();
        let ack = client.yield_overlay_default(Some(1234));
        let elapsed = start.elapsed();

        assert!(
            !ack.yielded,
            "silent server must time out instead of hanging"
        );
        assert!(
            elapsed < Duration::from_millis(100),
            "yield_overlay exceeded bounded timeout: {elapsed:?}"
        );

        let _ = acceptor.join();
    }

    #[test]
    fn disconnected_client_self_heals_when_daemon_comes_online() {
        let endpoint = if cfg!(windows) {
            format!(r"\\.\pipe\agent-buddy-reconn-test-{}", std::process::id())
        } else {
            let dir = std::env::temp_dir();
            format!(
                "{}/agent-buddy-reconn-{}.sock",
                dir.to_string_lossy().trim_end_matches('/'),
                std::process::id()
            )
        };

        // 1. Client created BEFORE daemon starts -> initially disconnected
        let client = BuddyClient::try_connect_to(&endpoint);
        assert!(!client.is_connected());

        // 2. Now bind listener (simulating daemon starting or restarting via guardian)
        let listener = ipckit::LocalFrameListener::bind(&endpoint).expect("bind reconn listener");
        let server = std::thread::spawn(move || {
            let mut emit_s = listener
                .accept_timeout(Duration::from_secs(3))
                .expect("accept emit");
            let _sync_s = listener
                .accept_timeout(Duration::from_secs(3))
                .expect("accept sync");
            emit_s
                .read_line_timeout(Duration::from_secs(2), MAX_FRAME_BYTES)
                .expect("read emitted line")
        });

        // Wait past initial 250ms retry backoff, then trigger non-blocking reconnect via emit()
        std::thread::sleep(Duration::from_millis(280));
        let _ = client.status("s1", BuddyStatus::Busy, Some("healed"), None, None);

        let deadline = Instant::now() + Duration::from_secs(2);
        while !client.is_connected() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(
            client.is_connected(),
            "client must self-heal once daemon starts"
        );
        assert!(client.status("s1", BuddyStatus::Done, Some("ok"), None, None));

        let received = server.join().unwrap();
        assert!(received.unwrap_or_default().contains("\"status\":\"done\""));
    }

    #[test]
    fn high_level_semantic_helpers_are_noop_when_disconnected_and_emit_exact_jsonl() {
        use agent_buddy_protocol::{CoordSpace, ScreenRect};

        // 1. Disconnected / noop client returns false without allocating or panicking
        let noop = BuddyClient::noop();
        assert!(!noop.select_object("s1", TargetRef::default(), "HeroMesh"));
        assert!(!noop.transform_gizmo(
            "s1",
            TargetRef::default(),
            GizmoMode::Rotate,
            Some("Y"),
            Some("旋转 Y +180°"),
            InteractionPhase::Update,
        ));
        assert!(!noop.wire_nodes(
            "s1",
            TargetRef::default(),
            ScreenPoint { x: 0.2, y: 0.3 },
            ScreenPoint { x: 0.7, y: 0.4 },
            InteractionPhase::Begin,
        ));
        assert!(!noop.scrub_timeline("s1", TargetRef::default(), 0.5, InteractionPhase::Update));
        assert!(!noop.marquee_select(
            "s1",
            TargetRef::default(),
            MarqueeShape::Box,
            InteractionPhase::Begin,
        ));
        assert!(!noop.type_field("s1", TargetRef::default(), 6, InteractionPhase::Begin));
        assert!(!noop.relay_asset(
            "s1",
            TargetRef::default(),
            "blender",
            "maya",
            Some("mesh"),
            InteractionPhase::Begin,
        ));

        // 2. Connected client emits exact expected JSONL frames for all 7 helpers
        let emit_log = Arc::new(Mutex::new(Vec::new()));
        let sync_log = Arc::new(Mutex::new(Vec::new()));
        let client = BuddyClient::from_transports(
            "mock://semantic",
            Box::new(MockTransport {
                sent: Arc::clone(&emit_log),
                replies: VecDeque::new(),
            }),
            Box::new(MockTransport {
                sent: Arc::clone(&sync_log),
                replies: VecDeque::new(),
            }),
        );

        let base_target = TargetRef {
            hwnd: Some(0x2002),
            app: Some("blender".into()),
            rect: Some(ScreenRect {
                x: 0.25,
                y: 0.20,
                width: 0.40,
                height: 0.50,
            }),
            coord_space: Some(CoordSpace::WindowNormalized),
            ..Default::default()
        };

        assert!(client.select_object("model-1", base_target.clone(), "HeroMesh"));
        assert!(client.transform_gizmo(
            "model-1",
            base_target.clone(),
            GizmoMode::Rotate,
            Some("Y"),
            Some("旋转 Y +180°"),
            InteractionPhase::Update,
        ));
        assert!(client.wire_nodes(
            "lookdev-1",
            base_target.clone(),
            ScreenPoint { x: 0.20, y: 0.35 },
            ScreenPoint { x: 0.65, y: 0.42 },
            InteractionPhase::Begin,
        ));
        assert!(client.scrub_timeline(
            "anim-1",
            base_target.clone(),
            0.75,
            InteractionPhase::Update,
        ));
        assert!(client.marquee_select(
            "model-1",
            base_target.clone(),
            MarqueeShape::Lasso,
            InteractionPhase::Begin,
        ));
        assert!(client.type_field(
            "code-1",
            TargetRef {
                label: Some("Ctrl+S".into()),
                ..base_target.clone()
            },
            6,
            InteractionPhase::Begin,
        ));
        assert!(client.relay_asset(
            "lead-1",
            base_target.clone(),
            "blender",
            "maya",
            Some("material"),
            InteractionPhase::Begin,
        ));

        // Wait for the background emit thread to drain all 7 frames
        let deadline = Instant::now() + Duration::from_secs(2);
        while emit_log.lock().unwrap().len() < 7 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }

        let frames = emit_log.lock().unwrap().clone();
        assert_eq!(frames.len(), 7, "expected 7 emitted semantic JSONL frames");
        let decoded: Vec<BuddyCommand> = frames
            .iter()
            .map(|line| BuddyCommand::from_jsonl(line).expect("parse emitted JSONL"))
            .collect();

        let expected = vec![
            BuddyCommand::emit(BuddyEvent::Interaction {
                session: "model-1".into(),
                kind: InteractionKind::Click {
                    button: "left".into(),
                },
                target: TargetRef {
                    label: Some("HeroMesh".into()),
                    ..base_target.clone()
                },
                phase: InteractionPhase::Begin,
            }),
            BuddyCommand::emit(BuddyEvent::Interaction {
                session: "model-1".into(),
                kind: InteractionKind::GizmoTransform {
                    mode: GizmoMode::Rotate,
                    axis: Some("Y".into()),
                    delta: Some("旋转 Y +180°".into()),
                },
                target: base_target.clone(),
                phase: InteractionPhase::Update,
            }),
            BuddyCommand::emit(BuddyEvent::Interaction {
                session: "lookdev-1".into(),
                kind: InteractionKind::Drag {
                    from: ScreenPoint { x: 0.20, y: 0.35 },
                    to: ScreenPoint { x: 0.65, y: 0.42 },
                },
                target: TargetRef {
                    anchor: Some("node_graph".into()),
                    ..base_target.clone()
                },
                phase: InteractionPhase::Begin,
            }),
            BuddyCommand::emit(BuddyEvent::Interaction {
                session: "anim-1".into(),
                kind: InteractionKind::Scrub { value: 0.75 },
                target: TargetRef {
                    anchor: Some("timeline".into()),
                    ..base_target.clone()
                },
                phase: InteractionPhase::Update,
            }),
            BuddyCommand::emit(BuddyEvent::Interaction {
                session: "model-1".into(),
                kind: InteractionKind::MarqueeSelect {
                    shape: MarqueeShape::Lasso,
                },
                target: base_target.clone(),
                phase: InteractionPhase::Begin,
            }),
            BuddyCommand::emit(BuddyEvent::Interaction {
                session: "code-1".into(),
                kind: InteractionKind::Type { text_len: 6 },
                target: TargetRef {
                    label: Some("Ctrl+S".into()),
                    anchor: Some("active_field".into()),
                    ..base_target.clone()
                },
                phase: InteractionPhase::Begin,
            }),
            BuddyCommand::emit(BuddyEvent::Interaction {
                session: "lead-1".into(),
                kind: InteractionKind::Relay {
                    from_app: "blender".into(),
                    to_app: "maya".into(),
                    asset_kind: Some("material".into()),
                },
                target: base_target,
                phase: InteractionPhase::Begin,
            }),
        ];

        assert_eq!(decoded, expected);
    }
}
