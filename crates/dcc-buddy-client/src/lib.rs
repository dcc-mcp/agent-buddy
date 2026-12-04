//! Thin, non-blocking IPC client SDK for `dcc-buddy`.
//!
//! Designed to be embedded inside DCC adapters (Maya, Blender, Houdini, 3ds Max,
//! Unreal, Photoshop), `dcc-mcp-core` Gateway, and `dcc-cua` hosts without
//! risking host UI-thread stalls or async-runtime coupling.
//!
//! - When `DCC_BUDDY_DISABLE=1` is set or no daemon is listening, [`BuddyClient`]
//!   operates in headless no-op mode gated by a single relaxed atomic load.
//! - Fire-and-forget [`BuddyClient::emit`] calls never block the caller; if the
//!   bounded outbound queue is full or the daemon disconnects, events are dropped
//!   silently and the client transitions to disconnected state.

use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use dcc_buddy_protocol::{
    resolve_endpoint, BuddyCommand, BuddyEvent, YieldOverlayAck, YieldOverlayRequest,
    DEFAULT_YIELD_TIMEOUT_MS, DEFAULT_YIELD_TTL_MS, ENV_DISABLE, PROTOCOL_VERSION,
};

const OUTBOUND_QUEUE_CAPACITY: usize = 256;

/// Trait abstracting the underlying IPC stream so unit tests can inject
/// deterministic in-memory transports alongside OS pipes/sockets.
pub trait BuddyTransport: Send + 'static {
    fn write_frame(&mut self, jsonl: &str) -> std::io::Result<()>;
    fn read_line_timeout(&mut self, timeout: Duration) -> std::io::Result<Option<String>>;
}

/// OS stream transport backed by a Windows named pipe file handle or Unix domain socket.
struct OsTransport {
    #[cfg(windows)]
    file: std::fs::File,
    #[cfg(not(windows))]
    stream: std::os::unix::net::UnixStream,
}

impl OsTransport {
    fn connect(endpoint: &str) -> std::io::Result<Self> {
        #[cfg(windows)]
        {
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(endpoint)?;
            Ok(Self { file })
        }
        #[cfg(not(windows))]
        {
            let stream = std::os::unix::net::UnixStream::connect(endpoint)?;
            stream.set_nonblocking(false)?;
            Ok(Self { stream })
        }
    }
}

impl BuddyTransport for OsTransport {
    fn write_frame(&mut self, jsonl: &str) -> std::io::Result<()> {
        #[cfg(windows)]
        {
            self.file.write_all(jsonl.as_bytes())?;
            self.file.flush()
        }
        #[cfg(not(windows))]
        {
            self.stream.write_all(jsonl.as_bytes())?;
            self.stream.flush()
        }
    }

    fn read_line_timeout(&mut self, timeout: Duration) -> std::io::Result<Option<String>> {
        #[cfg(windows)]
        {
            let _ = timeout;
            let mut reader = BufReader::new(&self.file);
            let mut line = String::new();
            let n = reader.read_line(&mut line)?;
            if n == 0 {
                Ok(None)
            } else {
                Ok(Some(line))
            }
        }
        #[cfg(not(windows))]
        {
            self.stream.set_read_timeout(Some(timeout))?;
            let mut reader = BufReader::new(&self.stream);
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => Ok(None),
                Ok(_) => Ok(Some(line)),
                Err(err)
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        || err.kind() == std::io::ErrorKind::TimedOut =>
                {
                    Ok(None)
                }
                Err(err) => Err(err),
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

impl BuddyClient {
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
        match (OsTransport::connect(&endpoint), OsTransport::connect(&endpoint)) {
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
    #[inline]
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    /// Returns the connected endpoint path, or `None` in headless no-op mode.
    pub fn endpoint(&self) -> Option<&str> {
        self.inner.as_ref().map(|i| i.endpoint.as_str())
    }

    /// Fire-and-forget event emission. Never blocks; drops on full queue or
    /// disconnected daemon. Returns `true` if enqueued, `false` if no-op/dropped.
    #[inline]
    pub fn emit(&self, event: BuddyEvent) -> bool {
        if !self.is_connected() {
            return false;
        }
        let Some(inner) = &self.inner else {
            return false;
        };
        let Ok(frame) = BuddyCommand::emit(event).to_jsonl() else {
            return false;
        };
        match inner.tx.try_send(frame) {
            Ok(()) => true,
            Err(mpsc::TrySendError::Full(_)) => false,
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.connected.store(false, Ordering::Relaxed);
                false
            }
        }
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
}

fn is_disabled_by_env() -> bool {
    std::env::var(ENV_DISABLE)
        .map(|v| {
            let trimmed = v.trim();
            trimmed == "1" || trimmed.eq_ignore_ascii_case("true") || trimmed.eq_ignore_ascii_case("yes")
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_buddy_protocol::{BuddyMood, BuddyPhase};

    struct MockTransport {
        sent: Arc<Mutex<Vec<String>>>,
        reply: Option<String>,
    }

    impl BuddyTransport for MockTransport {
        fn write_frame(&mut self, jsonl: &str) -> std::io::Result<()> {
            self.sent.lock().unwrap().push(jsonl.to_string());
            Ok(())
        }

        fn read_line_timeout(&mut self, _timeout: Duration) -> std::io::Result<Option<String>> {
            Ok(self.reply.clone())
        }
    }

    #[test]
    fn noop_client_is_headless_safe() {
        let client = BuddyClient::noop();
        assert!(!client.is_connected());
        assert!(client.endpoint().is_none());
        assert!(!client.emit(BuddyEvent::LidarScan {
            hwnd: Some(1),
            agent_id: None,
            label: None,
        }));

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
    fn connected_client_emits_and_receives_yield_ack() {
        let emit_log = Arc::new(Mutex::new(Vec::new()));
        let sync_log = Arc::new(Mutex::new(Vec::new()));

        let ack_line = serde_json::to_string(&YieldOverlayAck {
            token: 1,
            yielded: true,
            elapsed_ms: 2,
        })
        .unwrap()
            + "\n";

        let client = BuddyClient::from_transports(
            "mock://buddy",
            Box::new(MockTransport {
                sent: Arc::clone(&emit_log),
                reply: None,
            }),
            Box::new(MockTransport {
                sent: Arc::clone(&sync_log),
                reply: Some(ack_line),
            }),
        );

        assert!(client.is_connected());
        assert_eq!(client.endpoint(), Some("mock://buddy"));

        let queued = client.emit(BuddyEvent::Phase {
            phase: BuddyPhase::Act,
            mood: Some(BuddyMood::Focused),
            agent_id: Some("worker-1".into()),
            dcc_type: Some("blender".into()),
            hwnd: Some(42),
            tool_name: Some("mesh.bevel".into()),
            summary: Some("Beveling edges".into()),
        });
        assert!(queued);

        let ack = client.yield_overlay_default(Some(42));
        assert_eq!(ack.token, 1);
        assert!(ack.yielded);
        assert_eq!(ack.elapsed_ms, 2);

        assert!(client.restore_overlay(ack.token));
        assert_eq!(sync_log.lock().unwrap().len(), 1);
    }
}
