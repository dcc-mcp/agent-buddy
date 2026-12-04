//! Thin, non-blocking IPC client SDK for `dcc-buddy` (RFC-0002 v2).
//!
//! Designed to be embedded inside DCC adapters (Maya, Blender, Houdini, 3ds Max,
//! Unreal, Photoshop), `dcc-mcp-core` Gateway, `dccmcp` CLI, and `dcc-cua` hosts
//! without risking host UI-thread stalls or async-runtime coupling.
//!
//! - When `DCC_BUDDY_DISABLE=1` is set or no daemon is listening, [`BuddyClient`]
//!   operates in headless no-op mode gated by a single relaxed atomic load (`< 2 ns`).
//! - Fire-and-forget [`BuddyClient::emit`] / [`BuddyClient::emit_with`] calls never
//!   block the caller; if the bounded outbound queue is full or the daemon
//!   disconnects, events are dropped silently and the client transitions to
//!   disconnected state.
//! - On Windows, [`OsTransport`] uses Win32 overlapped pipe I/O
//!   (`FILE_FLAG_OVERLAPPED`, bounded `WaitNamedPipeW <= 2 ms`, and `OVERLAPPED` +
//!   `WaitForSingleObject` + `CancelIoEx` + `GetOverlappedResult`) so
//!   `YieldOverlay` strictly honors its 15 ms timeout budget.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dcc_buddy_protocol::{
    resolve_endpoint, BuddyCommand, BuddyEvent, BuddyRole, BuddyStatus, DaemonSnapshot,
    InteractionKind, InteractionPhase, OravPhase, PongAck, QuerySnapshotAck, TargetRef,
    YieldOverlayAck, YieldOverlayRequest, DEFAULT_QUERY_TIMEOUT_MS, DEFAULT_YIELD_TIMEOUT_MS,
    DEFAULT_YIELD_TTL_MS, ENV_DISABLE, MAX_FRAME_BYTES, PROTOCOL_VERSION,
};

const OUTBOUND_QUEUE_CAPACITY: usize = 256;

/// Trait abstracting the underlying IPC stream so unit tests can inject
/// deterministic in-memory transports alongside OS pipes/sockets.
pub trait BuddyTransport: Send + 'static {
    fn write_frame(&mut self, jsonl: &str) -> std::io::Result<()>;
    fn read_line_timeout(&mut self, timeout: Duration) -> std::io::Result<Option<String>>;
}

#[cfg(windows)]
mod win_pipe {
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::time::{Duration, Instant};

    use dcc_buddy_protocol::MAX_FRAME_BYTES;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_PIPE_BUSY,
        GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED,
        FILE_SHARE_NONE, OPEN_EXISTING, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    };
    use windows::Win32::System::Pipes::{
        SetNamedPipeHandleState, WaitNamedPipeW, PIPE_READMODE_BYTE,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

    const CONNECT_WAIT_BUDGET_MS: u32 = 2;
    const WRITE_TIMEOUT_MS: u32 = 100;

    pub(super) struct WinOverlappedPipe {
        handle: HANDLE,
        read_buf: Vec<u8>,
    }

    // SAFETY: `HANDLE` is an OS kernel handle safe to move across threads when
    // externally synchronized (`&mut self` on `BuddyTransport`).
    unsafe impl Send for WinOverlappedPipe {}

    impl Drop for WinOverlappedPipe {
        fn drop(&mut self) {
            if !self.handle.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    struct EventGuard(HANDLE);

    impl Drop for EventGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    impl WinOverlappedPipe {
        pub(super) fn connect(endpoint: &str) -> io::Result<Self> {
            let wide = to_wide(endpoint);
            let flags = FILE_ATTRIBUTE_NORMAL
                | FILE_FLAG_OVERLAPPED
                | SECURITY_SQOS_PRESENT
                | SECURITY_IDENTIFICATION;

            let mut waited = false;
            let handle = loop {
                let res = unsafe {
                    CreateFileW(
                        PCWSTR(wide.as_ptr()),
                        GENERIC_READ.0 | GENERIC_WRITE.0,
                        FILE_SHARE_NONE,
                        None,
                        OPEN_EXISTING,
                        flags,
                        None,
                    )
                };
                match res {
                    Ok(h) => break h,
                    Err(err) => {
                        let code = err.code().0 as u32 & 0xFFFF;
                        if code == ERROR_PIPE_BUSY.0 && !waited {
                            waited = true;
                            let available = unsafe {
                                WaitNamedPipeW(PCWSTR(wide.as_ptr()), CONNECT_WAIT_BUDGET_MS)
                            };
                            if available.as_bool() {
                                continue;
                            }
                            return Err(io::Error::new(
                                io::ErrorKind::TimedOut,
                                "named pipe busy beyond 2 ms budget",
                            ));
                        }
                        if code == ERROR_FILE_NOT_FOUND.0 {
                            return Err(io::Error::new(
                                io::ErrorKind::NotFound,
                                "named pipe endpoint not found",
                            ));
                        }
                        return Err(io::Error::from_raw_os_error(code as i32));
                    }
                }
            };

            let mode = PIPE_READMODE_BYTE;
            unsafe {
                let _ = SetNamedPipeHandleState(handle, Some(&mode), None, None);
            }

            Ok(Self {
                handle,
                read_buf: Vec::with_capacity(512),
            })
        }

        pub(super) fn write_all_overlapped(&mut self, bytes: &[u8]) -> io::Result<()> {
            let mut offset = 0usize;
            while offset < bytes.len() {
                let event = unsafe { CreateEventW(None, true, false, None) }
                    .map_err(|e| io::Error::other(format!("CreateEventW: {e}")))?;
                let _guard = EventGuard(event);

                let mut ov = OVERLAPPED {
                    hEvent: event,
                    ..Default::default()
                };
                let mut written = 0u32;
                let slice = &bytes[offset..];
                let res = unsafe {
                    WriteFile(self.handle, Some(slice), Some(&mut written), Some(&mut ov))
                };
                match res {
                    Ok(()) => {
                        if written == 0 {
                            return Err(io::Error::new(
                                io::ErrorKind::WriteZero,
                                "pipe write returned 0 bytes",
                            ));
                        }
                        offset += written as usize;
                    }
                    Err(err) => {
                        let code = err.code().0 as u32 & 0xFFFF;
                        if code != ERROR_IO_PENDING.0 {
                            return Err(io::Error::from_raw_os_error(code as i32));
                        }
                        let wait = unsafe { WaitForSingleObject(event, WRITE_TIMEOUT_MS) };
                        if wait == WAIT_OBJECT_0 {
                            let mut transferred = 0u32;
                            unsafe {
                                GetOverlappedResult(self.handle, &ov, &mut transferred, true)
                            }
                            .map_err(|e| io::Error::other(format!("GetOverlappedResult: {e}")))?;
                            if transferred == 0 {
                                return Err(io::Error::new(
                                    io::ErrorKind::WriteZero,
                                    "overlapped pipe write transferred 0 bytes",
                                ));
                            }
                            offset += transferred as usize;
                        } else {
                            unsafe {
                                let _ = CancelIoEx(self.handle, Some(&ov));
                                let mut drained = 0u32;
                                let _ = GetOverlappedResult(self.handle, &ov, &mut drained, true);
                            }
                            return Err(io::Error::new(
                                io::ErrorKind::TimedOut,
                                "overlapped pipe write timed out",
                            ));
                        }
                    }
                }
            }
            Ok(())
        }

        pub(super) fn read_line_timeout(
            &mut self,
            timeout: Duration,
        ) -> io::Result<Option<String>> {
            if let Some(pos) = self.read_buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = self.read_buf.drain(..=pos).collect();
                let line = String::from_utf8(line_bytes)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                return Ok(Some(line));
            }

            let deadline = Instant::now() + timeout;
            let mut chunk = [0u8; 4096];

            loop {
                if self.read_buf.len() >= MAX_FRAME_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "frame exceeds MAX_FRAME_BYTES",
                    ));
                }

                let now = Instant::now();
                if now >= deadline {
                    return Ok(None);
                }
                let rem_ms = deadline
                    .saturating_duration_since(now)
                    .as_millis()
                    .min(u128::from(u32::MAX - 1)) as u32;
                let wait_ms = rem_ms.max(1);

                let event = unsafe { CreateEventW(None, true, false, None) }
                    .map_err(|e| io::Error::other(format!("CreateEventW: {e}")))?;
                let _guard = EventGuard(event);

                let mut ov = OVERLAPPED {
                    hEvent: event,
                    ..Default::default()
                };
                let mut read_bytes = 0u32;
                let res = unsafe {
                    ReadFile(
                        self.handle,
                        Some(&mut chunk),
                        Some(&mut read_bytes),
                        Some(&mut ov),
                    )
                };

                let n = match res {
                    Ok(()) => read_bytes as usize,
                    Err(err) => {
                        let code = err.code().0 as u32 & 0xFFFF;
                        if code == ERROR_MORE_DATA.0 {
                            read_bytes as usize
                        } else if code == ERROR_IO_PENDING.0 {
                            let wait = unsafe { WaitForSingleObject(event, wait_ms) };
                            if wait == WAIT_OBJECT_0 {
                                let mut transferred = 0u32;
                                match unsafe {
                                    GetOverlappedResult(self.handle, &ov, &mut transferred, true)
                                } {
                                    Ok(()) => transferred as usize,
                                    Err(e) => {
                                        let gcode = e.code().0 as u32 & 0xFFFF;
                                        if gcode == ERROR_MORE_DATA.0 {
                                            transferred as usize
                                        } else {
                                            return Err(io::Error::from_raw_os_error(gcode as i32));
                                        }
                                    }
                                }
                            } else if wait == WAIT_TIMEOUT {
                                unsafe {
                                    let _ = CancelIoEx(self.handle, Some(&ov));
                                    let mut drained = 0u32;
                                    let _ =
                                        GetOverlappedResult(self.handle, &ov, &mut drained, true);
                                    if drained > 0 {
                                        let len = (drained as usize).min(chunk.len());
                                        self.read_buf.extend_from_slice(&chunk[..len]);
                                    }
                                }
                                if let Some(pos) = self.read_buf.iter().position(|&b| b == b'\n') {
                                    let line_bytes: Vec<u8> = self.read_buf.drain(..=pos).collect();
                                    let line = String::from_utf8(line_bytes).map_err(|e| {
                                        io::Error::new(io::ErrorKind::InvalidData, e)
                                    })?;
                                    return Ok(Some(line));
                                }
                                return Ok(None);
                            } else {
                                unsafe {
                                    let _ = CancelIoEx(self.handle, Some(&ov));
                                    let mut drained = 0u32;
                                    let _ =
                                        GetOverlappedResult(self.handle, &ov, &mut drained, true);
                                }
                                return Err(io::Error::other("WaitForSingleObject failed"));
                            }
                        } else {
                            return Err(io::Error::from_raw_os_error(code as i32));
                        }
                    }
                };

                if n == 0 {
                    if self.read_buf.is_empty() {
                        return Ok(None);
                    }
                    let line_bytes = std::mem::take(&mut self.read_buf);
                    let line = String::from_utf8(line_bytes)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                    return Ok(Some(line));
                }

                self.read_buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = self.read_buf.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = self.read_buf.drain(..=pos).collect();
                    let line = String::from_utf8(line_bytes)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                    return Ok(Some(line));
                }
            }
        }
    }
}

/// OS stream transport backed by a Windows overlapped named pipe or Unix domain socket.
struct OsTransport {
    #[cfg(windows)]
    pipe: win_pipe::WinOverlappedPipe,
    #[cfg(not(windows))]
    stream: std::os::unix::net::UnixStream,
    #[cfg(not(windows))]
    read_buf: Vec<u8>,
}

impl OsTransport {
    fn connect(endpoint: &str) -> std::io::Result<Self> {
        #[cfg(windows)]
        {
            let pipe = win_pipe::WinOverlappedPipe::connect(endpoint)?;
            Ok(Self { pipe })
        }
        #[cfg(not(windows))]
        {
            let stream = std::os::unix::net::UnixStream::connect(endpoint)?;
            stream.set_nonblocking(false)?;
            Ok(Self {
                stream,
                read_buf: Vec::with_capacity(512),
            })
        }
    }
}

impl BuddyTransport for OsTransport {
    fn write_frame(&mut self, jsonl: &str) -> std::io::Result<()> {
        #[cfg(windows)]
        {
            self.pipe.write_all_overlapped(jsonl.as_bytes())
        }
        #[cfg(not(windows))]
        {
            use std::io::Write;
            self.stream.write_all(jsonl.as_bytes())?;
            self.stream.flush()
        }
    }

    fn read_line_timeout(&mut self, timeout: Duration) -> std::io::Result<Option<String>> {
        #[cfg(windows)]
        {
            self.pipe.read_line_timeout(timeout)
        }
        #[cfg(not(windows))]
        {
            use std::io::Read;
            if let Some(pos) = self.read_buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = self.read_buf.drain(..=pos).collect();
                let line = String::from_utf8(line_bytes)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                return Ok(Some(line));
            }
            let deadline = Instant::now() + timeout;
            let mut chunk = [0u8; 4096];
            loop {
                if self.read_buf.len() >= MAX_FRAME_BYTES {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "frame exceeds MAX_FRAME_BYTES",
                    ));
                }
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    return Ok(None);
                }
                self.stream.set_read_timeout(Some(rem))?;
                match self.stream.read(&mut chunk) {
                    Ok(0) => {
                        if self.read_buf.is_empty() {
                            return Ok(None);
                        }
                        let bytes = std::mem::take(&mut self.read_buf);
                        let line = String::from_utf8(bytes)
                            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                        return Ok(Some(line));
                    }
                    Ok(n) => {
                        self.read_buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = self.read_buf.iter().position(|&b| b == b'\n') {
                            let line_bytes: Vec<u8> = self.read_buf.drain(..=pos).collect();
                            let line = String::from_utf8(line_bytes).map_err(|e| {
                                std::io::Error::new(std::io::ErrorKind::InvalidData, e)
                            })?;
                            return Ok(Some(line));
                        }
                    }
                    Err(err)
                        if err.kind() == std::io::ErrorKind::WouldBlock
                            || err.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        return Ok(None);
                    }
                    Err(err) => return Err(err),
                }
            }
        }
    }
}

struct ConnectedInner {
    endpoint: String,
    tx: mpsc::SyncSender<String>,
    sync_transport: Mutex<Box<dyn BuddyTransport>>,
}

/// Non-blocking visual companion client with automatic headless no-op fallback.
#[derive(Clone)]
pub struct BuddyClient {
    connected: Arc<AtomicBool>,
    next_token: Arc<AtomicU64>,
    inner: Option<Arc<ConnectedInner>>,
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
            connected: Arc::new(AtomicBool::new(false)),
            next_token: Arc::new(AtomicU64::new(1)),
            inner: None,
        }
    }

    /// Attempts to connect to the default platform endpoint (`DCC_BUDDY_ENDPOINT`
    /// or `DEFAULT_ENDPOINT`). Never fails: if disabled or no daemon is running,
    /// returns a zero-cost headless no-op client.
    pub fn try_connect() -> Self {
        if is_disabled_by_env() {
            return Self::noop();
        }
        Self::try_connect_to(resolve_endpoint())
    }

    /// Attempts to connect to a specific IPC endpoint. Returns a no-op client on
    /// failure or when `DCC_BUDDY_DISABLE` is active.
    pub fn try_connect_to(endpoint: impl Into<String>) -> Self {
        if is_disabled_by_env() {
            return Self::noop();
        }
        let endpoint = endpoint.into();
        match (
            OsTransport::connect(&endpoint),
            OsTransport::connect(&endpoint),
        ) {
            (Ok(emit_transport), Ok(sync_transport)) => {
                Self::from_transports(endpoint, Box::new(emit_transport), Box::new(sync_transport))
            }
            _ => Self::noop(),
        }
    }

    /// Builds a connected client from custom transports (useful for tests and
    /// embedded loopback bridges).
    pub fn from_transports(
        endpoint: impl Into<String>,
        mut emit_transport: Box<dyn BuddyTransport>,
        sync_transport: Box<dyn BuddyTransport>,
    ) -> Self {
        let connected = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::sync_channel::<String>(OUTBOUND_QUEUE_CAPACITY);

        let worker_connected = Arc::clone(&connected);
        let _ = std::thread::Builder::new()
            .name("dcc-buddy-emit".into())
            .spawn(move || {
                while let Ok(frame) = rx.recv() {
                    if emit_transport.write_frame(&frame).is_err() {
                        worker_connected.store(false, Ordering::Relaxed);
                        break;
                    }
                }
            });

        Self {
            connected,
            next_token: Arc::new(AtomicU64::new(1)),
            inner: Some(Arc::new(ConnectedInner {
                endpoint: endpoint.into(),
                tx,
                sync_transport: Mutex::new(sync_transport),
            })),
        }
    }

    /// Fast atomic check (`< 2ns`) indicating whether a live daemon link is active.
    #[inline(always)]
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    /// Returns the connected endpoint path, or `None` in headless no-op mode.
    pub fn endpoint(&self) -> Option<&str> {
        self.inner.as_ref().map(|i| i.endpoint.as_str())
    }

    /// Zero-allocation headless no-op fire-and-forget emitter.
    ///
    /// When disconnected or disabled, returns `false` in `< 2 ns` without
    /// invoking `build` or allocating `String`/`TargetRef` payloads.
    #[inline(always)]
    pub fn emit_with<F: FnOnce() -> BuddyEvent>(&self, build: F) -> bool {
        if !self.is_connected() {
            return false;
        }
        self.emit(build())
    }

    /// Fire-and-forget event emission. Never blocks; drops on full queue or
    /// disconnected daemon. Returns `true` if enqueued, `false` if no-op/dropped.
    #[inline(always)]
    pub fn emit(&self, event: BuddyEvent) -> bool {
        if !self.is_connected() {
            return false;
        }
        self.emit_connected(event)
    }

    #[cold]
    fn emit_connected(&self, event: BuddyEvent) -> bool {
        let Some(inner) = &self.inner else {
            return false;
        };
        let Ok(frame) = BuddyCommand::emit(event).to_jsonl() else {
            return false;
        };
        if frame.len() > MAX_FRAME_BYTES {
            return false;
        }
        match inner.tx.try_send(frame) {
            Ok(()) => true,
            Err(mpsc::TrySendError::Full(_)) => false,
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.connected.store(false, Ordering::Relaxed);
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

    /// Atomically asks the daemon to hide occluding overlays for `hwnd` (or all
    /// monitors when `None`) within `timeout` (default 15ms).
    ///
    /// In headless/disconnected mode, immediately returns `yielded: true` so CUA
    /// `pixels_only` captures proceed with zero delay.
    pub fn yield_overlay(&self, hwnd: Option<u64>, timeout: Duration) -> YieldOverlayAck {
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        if !self.is_connected() {
            return YieldOverlayAck {
                token,
                yielded: true,
                elapsed_ms: 0,
            };
        }
        let Some(inner) = &self.inner else {
            return YieldOverlayAck {
                token,
                yielded: true,
                elapsed_ms: 0,
            };
        };

        let start = Instant::now();
        let cmd = BuddyCommand::YieldOverlay {
            protocol_version: PROTOCOL_VERSION,
            request: YieldOverlayRequest {
                hwnd,
                token,
                ttl_ms: DEFAULT_YIELD_TTL_MS,
            },
        };
        let Ok(frame) = cmd.to_jsonl() else {
            return YieldOverlayAck {
                token,
                yielded: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
            };
        };

        let Ok(mut transport) = inner.sync_transport.lock() else {
            return YieldOverlayAck {
                token,
                yielded: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
            };
        };

        if transport.write_frame(&frame).is_err() {
            self.connected.store(false, Ordering::Relaxed);
            return YieldOverlayAck {
                token,
                yielded: true,
                elapsed_ms: start.elapsed().as_millis() as u64,
            };
        }

        match transport.read_line_timeout(timeout) {
            Ok(Some(line)) => {
                if let Ok(mut ack) = serde_json::from_str::<YieldOverlayAck>(line.trim()) {
                    if ack.token == token {
                        if ack.elapsed_ms == 0 {
                            ack.elapsed_ms = start.elapsed().as_millis() as u64;
                        }
                        return ack;
                    }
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
                self.connected.store(false, Ordering::Relaxed);
                YieldOverlayAck {
                    token,
                    yielded: true,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                }
            }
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
        let Some(inner) = &self.inner else {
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

    /// Queries the live reduced daemon state snapshot within `timeout`.
    pub fn query(&self, session: Option<&str>, timeout: Duration) -> Option<DaemonSnapshot> {
        if !self.is_connected() {
            return None;
        }
        let inner = self.inner.as_ref()?;
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let cmd = BuddyCommand::Query {
            protocol_version: PROTOCOL_VERSION,
            token,
            session: session.map(str::to_owned),
        };
        let frame = cmd.to_jsonl().ok()?;
        let mut transport = inner.sync_transport.lock().ok()?;
        if transport.write_frame(&frame).is_err() {
            self.connected.store(false, Ordering::Relaxed);
            return None;
        }
        match transport.read_line_timeout(timeout) {
            Ok(Some(line)) => {
                let ack: QuerySnapshotAck = serde_json::from_str(line.trim()).ok()?;
                (ack.token == token).then_some(ack.snapshot)
            }
            Ok(None) => None,
            Err(_) => {
                self.connected.store(false, Ordering::Relaxed);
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
        let inner = self.inner.as_ref()?;
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let frame = BuddyCommand::Ping { token }.to_jsonl().ok()?;
        let mut transport = inner.sync_transport.lock().ok()?;
        if transport.write_frame(&frame).is_err() {
            self.connected.store(false, Ordering::Relaxed);
            return None;
        }
        match transport.read_line_timeout(timeout) {
            Ok(Some(line)) => {
                let ack: PongAck = serde_json::from_str(line.trim()).ok()?;
                (ack.pong == token).then_some(ack)
            }
            Ok(None) => None,
            Err(_) => {
                self.connected.store(false, Ordering::Relaxed);
                None
            }
        }
    }

    /// Convenience wrapper using [`DEFAULT_QUERY_TIMEOUT_MS`].
    pub fn ping_default(&self) -> Option<PongAck> {
        self.ping(Duration::from_millis(DEFAULT_QUERY_TIMEOUT_MS))
    }

    /// Sends a [`BuddyEvent`] on the synchronous channel followed by a `Ping`
    /// barrier so one-shot CLI callers (`dcc-buddy emit`) know the daemon has
    /// reduced the event before exiting.
    pub fn emit_sync(&self, event: BuddyEvent, timeout: Duration) -> bool {
        if !self.is_connected() {
            return false;
        }
        let Some(inner) = &self.inner else {
            return false;
        };
        let Ok(emit_frame) = BuddyCommand::emit(event).to_jsonl() else {
            return false;
        };
        if emit_frame.len() > MAX_FRAME_BYTES {
            return false;
        }
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let Ok(ping_frame) = (BuddyCommand::Ping { token }).to_jsonl() else {
            return false;
        };
        let Ok(mut transport) = inner.sync_transport.lock() else {
            return false;
        };
        if transport.write_frame(&emit_frame).is_err()
            || transport.write_frame(&ping_frame).is_err()
        {
            self.connected.store(false, Ordering::Relaxed);
            return false;
        }
        match transport.read_line_timeout(timeout) {
            Ok(Some(line)) => serde_json::from_str::<PongAck>(line.trim())
                .map(|ack| ack.pong == token)
                .unwrap_or(false),
            Ok(None) => false,
            Err(_) => {
                self.connected.store(false, Ordering::Relaxed);
                false
            }
        }
    }
}

fn is_disabled_by_env() -> bool {
    std::env::var(ENV_DISABLE)
        .map(|v| {
            let trimmed = v.trim();
            trimmed == "1"
                || trimmed.eq_ignore_ascii_case("true")
                || trimmed.eq_ignore_ascii_case("yes")
        })
        .unwrap_or(false)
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
        let client = BuddyClient::try_connect_to(r"\\.\pipe\dcc-buddy-nonexistent-test-9999");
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
                active_focus: None,
                sessions: vec![],
                recent_events: vec![],
            },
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

    #[cfg(windows)]
    #[test]
    fn windows_overlapped_pipe_respects_15ms_timeout_on_silent_server() {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX};
        use windows::Win32::System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
            PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
        };

        let pipe_name = format!(r"\\.\pipe\dcc-buddy-timeout-test-{}", std::process::id());
        let wide: Vec<u16> = OsStr::new(&pipe_name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        // Create two pipe instances (one for emit_transport, one for sync_transport)
        // that accept connections and never send any reply back.
        let mut handles = Vec::new();
        for _ in 0..2 {
            let h = unsafe {
                CreateNamedPipeW(
                    PCWSTR(wide.as_ptr()),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    PIPE_UNLIMITED_INSTANCES,
                    4096,
                    4096,
                    0,
                    None,
                )
            };
            assert!(!h.is_invalid());
            handles.push(h);
        }

        let server_handles: Vec<usize> = handles.iter().map(|h| h.0 as usize).collect();
        let acceptor = std::thread::spawn(move || {
            for raw in server_handles {
                let h = windows::Win32::Foundation::HANDLE(raw as *mut _);
                let _ = unsafe { ConnectNamedPipe(h, None) };
            }
        });

        let client = BuddyClient::try_connect_to(&pipe_name);
        assert!(client.is_connected());

        let start = Instant::now();
        let ack = client.yield_overlay_default(Some(1234));
        let elapsed = start.elapsed();

        assert!(
            !ack.yielded,
            "silent server must time out instead of hanging"
        );
        assert!(
            elapsed < Duration::from_millis(80),
            "yield_overlay exceeded bounded timeout: {elapsed:?}"
        );

        let _ = acceptor.join();
        for h in handles {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}
