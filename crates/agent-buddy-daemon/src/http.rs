//! Read-only HTTP, SSE (`/v1/events`), and WebSocket (`/v1/ws`) server + atomic
//! `~/.dcc-mcp/buddy-daemon.json` discovery file lifecycle.

use std::convert::Infallible;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_buddy_protocol::{PROTOCOL_VERSION, resolve_discovery_path};
use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Json};
use axum::routing::get;
use futures_util::stream::Stream;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, watch};

use crate::ipc::{DAEMON_VERSION, DaemonCore, StreamMessage};

/// Runtime discovery payload written atomically to `~/.dcc-mcp/buddy-daemon.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiscoveryFile {
    pub pid: u32,
    pub endpoint: String,
    pub http_addr: String,
    pub ws_url: String,
    pub sse_url: String,
    pub snapshot_url: String,
    pub version: String,
    pub protocol_version: u32,
    #[serde(default)]
    pub headless: bool,
}

/// RAII guard removing the discovery file on clean daemon shutdown.
pub struct DiscoveryFileGuard {
    path: PathBuf,
}

impl DiscoveryFileGuard {
    pub fn write_atomic(path: PathBuf, endpoint: &str, http_addr: SocketAddr) -> io::Result<Self> {
        Self::write_for_renderer(path, endpoint, http_addr, false)
    }

    pub(crate) fn write_for_renderer(
        path: PathBuf,
        endpoint: &str,
        http_addr: SocketAddr,
        headless: bool,
    ) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let addr_str = http_addr.to_string();
        let payload = DiscoveryFile {
            pid: std::process::id(),
            endpoint: endpoint.to_owned(),
            http_addr: addr_str.clone(),
            ws_url: format!("ws://{addr_str}/v1/ws"),
            sse_url: format!("http://{addr_str}/v1/events"),
            snapshot_url: format!("http://{addr_str}/v1/snapshot"),
            version: DAEMON_VERSION.to_owned(),
            protocol_version: PROTOCOL_VERSION,
            headless,
        };
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| io::Error::other(format!("serialize discovery: {e}")))?;

        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        std::fs::write(&tmp, format!("{json}\n"))?;
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
        std::fs::rename(&tmp, &path)?;
        Ok(Self { path })
    }
}

impl Drop for DiscoveryFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn discovery_path_for_endpoint(endpoint: &str) -> PathBuf {
    let default_expanded =
        agent_buddy_protocol::expand_tilde(agent_buddy_protocol::DEFAULT_ENDPOINT);
    if endpoint == agent_buddy_protocol::DEFAULT_ENDPOINT || endpoint == default_expanded {
        resolve_discovery_path()
    } else {
        let hash = agent_buddy_protocol::endpoint_hash(endpoint);
        agent_buddy_protocol::resolve_runtime_dir().join(format!("buddy-daemon-{hash:016x}.json"))
    }
}

/// Read a single local discovery file. Returns `None` for a missing, malformed,
/// incompatible, or non-v2 record so callers never follow arbitrary data.
fn read_discovery_file(path: &Path) -> Option<DiscoveryFile> {
    let text = std::fs::read_to_string(path).ok()?;
    let info: DiscoveryFile = serde_json::from_str(&text).ok()?;
    (info.protocol_version == PROTOCOL_VERSION && !info.endpoint.trim().is_empty()).then_some(info)
}

/// Collect candidate IPC endpoints from local `buddy-daemon*.json` discovery
/// files, deduplicated and with the already-configured endpoint skipped.
///
/// Discovery files are a hint only: every candidate must still answer a v2 Ping
/// before it is adopted (see [`super::discover_reachable_daemon_in`]). This lets
/// `ensure`/`status` attach to a companion running on a non-default pipe or
/// socket without trusting arbitrary file contents or contacting a remote host.
pub fn discovered_endpoints(skip: &str) -> Vec<String> {
    discovered_endpoints_in(&agent_buddy_protocol::resolve_runtime_dir(), skip)
}

/// Directory-parametrized form of [`discovered_endpoints`] (also used by tests).
pub(crate) fn discovered_endpoints_in(dir: &Path, skip: &str) -> Vec<String> {
    endpoints_in(dir, skip, false)
}

pub(crate) fn desktop_endpoints_in(dir: &Path) -> Vec<String> {
    endpoints_in(dir, "", true)
}

fn endpoints_in(dir: &Path, skip: &str, desktop_only: bool) -> Vec<String> {
    let mut candidates = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return candidates;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("buddy-daemon") || !name.ends_with(".json") {
            continue;
        }
        let Some(info) = read_discovery_file(&entry.path()) else {
            continue;
        };
        if desktop_only && info.headless {
            continue;
        }
        let endpoint = agent_buddy_protocol::expand_tilde(&info.endpoint);
        if endpoint == skip || candidates.contains(&endpoint) {
            continue;
        }
        candidates.push(endpoint);
    }
    candidates
}

pub fn build_router(core: Arc<DaemonCore>) -> Router {
    Router::new()
        .route("/health", get(handle_health))
        .route("/v1/snapshot", get(handle_snapshot))
        .route("/v1/events", get(handle_sse))
        .route("/v1/ws", get(handle_ws))
        .with_state(core)
}

async fn handle_health(State(core): State<Arc<DaemonCore>>) -> impl IntoResponse {
    Json(serde_json::json!({
        "ok": true,
        "service": "agent-buddy-daemon",
        "display_name": "DCC Buddy",
        "version": DAEMON_VERSION,
        "protocol_version": PROTOCOL_VERSION,
        "pid": std::process::id(),
        "http_addr": core.http_addr(),
    }))
}

async fn handle_snapshot(State(core): State<Arc<DaemonCore>>) -> impl IntoResponse {
    Json(core.snapshot(None))
}

async fn handle_sse(
    State(core): State<Arc<DaemonCore>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let initial = core.snapshot(None);
    let rx = core.subscribe();
    let stream = futures_util::stream::unfold(
        (
            Some(initial),
            None::<agent_buddy_protocol::DaemonSnapshot>,
            rx,
        ),
        move |(pending_initial, pending_snapshot, mut rx)| async move {
            if let Some(snap) = pending_initial {
                let data = serde_json::to_string(&snap).unwrap_or_else(|_| "{}".into());
                return Some((
                    Ok(Event::default().event("snapshot").data(data)),
                    (None, pending_snapshot, rx),
                ));
            }
            if let Some(snap) = pending_snapshot {
                let data = serde_json::to_string(&snap).unwrap_or_else(|_| "{}".into());
                return Some((
                    Ok(Event::default().event("snapshot").data(data)),
                    (None, None, rx),
                ));
            }
            loop {
                match rx.recv().await {
                    Ok(StreamMessage::Event {
                        event, snapshot, ..
                    }) => {
                        let data = serde_json::to_string(&event).unwrap_or_else(|_| "{}".into());
                        return Some((
                            Ok(Event::default().event("buddy_event").data(data)),
                            (None, Some(snapshot), rx),
                        ));
                    }
                    Ok(StreamMessage::Snapshot { snapshot, .. }) => {
                        let data = serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".into());
                        return Some((
                            Ok(Event::default().event("snapshot").data(data)),
                            (None, None, rx),
                        ));
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        },
    );
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn handle_ws(ws: WebSocketUpgrade, State(core): State<Arc<DaemonCore>>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| serve_ws_client(socket, core))
}

async fn serve_ws_client(mut socket: WebSocket, core: Arc<DaemonCore>) {
    let initial = core.snapshot(None);
    let init_msg = StreamMessage::Snapshot {
        seq: initial.seq,
        snapshot: initial,
    };
    if let Ok(json) = serde_json::to_string(&init_msg)
        && socket.send(Message::Text(json.into())).await.is_err()
    {
        return;
    }

    let mut rx = core.subscribe();
    loop {
        tokio::select! {
            msg = rx.recv() => {
                match msg {
                    Ok(frame) => {
                        if let Ok(json) = serde_json::to_string(&frame)
                            && socket.send(Message::Text(json.into())).await.is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = socket.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(_)) => {} // Strictly read-only stream
                    Some(Err(_)) => break,
                }
            }
        }
    }
}

/// Bind and serve the read-only HTTP/SSE/WS server until `shutdown` signals `true`.
pub async fn bind_http(bind_addr: &str) -> io::Result<(tokio::net::TcpListener, SocketAddr)> {
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    let local = listener.local_addr()?;
    Ok((listener, local))
}

pub async fn serve_http(
    listener: tokio::net::TcpListener,
    core: Arc<DaemonCore>,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    let router = build_router(core);
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            while !*shutdown.borrow() {
                if shutdown.changed().await.is_err() {
                    break;
                }
            }
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_discovery(dir: &Path, name: &str, endpoint: &str, protocol_version: u32) {
        let payload = serde_json::json!({
            "pid": 4242,
            "endpoint": endpoint,
            "http_addr": "127.0.0.1:9770",
            "ws_url": "ws://127.0.0.1:9770/v1/ws",
            "sse_url": "http://127.0.0.1:9770/v1/events",
            "snapshot_url": "http://127.0.0.1:9770/v1/snapshot",
            "version": "0.3.0",
            "protocol_version": protocol_version,
        });
        std::fs::write(dir.join(name), serde_json::to_string(&payload).unwrap()).unwrap();
    }

    #[test]
    fn discovered_endpoints_read_v2_files_skip_configured_and_ignore_invalid() {
        let dir =
            std::env::temp_dir().join(format!("agent-buddy-discovery-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Arbitrary non-empty endpoint strings are fine here: this test checks
        // file filtering, not native transport connectivity.
        let live = "/fake/agent-buddy-live.sock";
        write_discovery(&dir, "buddy-daemon-aa.json", live, PROTOCOL_VERSION);
        // Duplicate endpoint in a second file: deduplicated.
        write_discovery(&dir, "buddy-daemon-bb.json", live, PROTOCOL_VERSION);
        // Wrong protocol version: ignored.
        write_discovery(&dir, "buddy-daemon-cc.json", "/fake/stale.sock", 1);
        // Malformed JSON: ignored.
        std::fs::write(dir.join("buddy-daemon-dd.json"), "not json").unwrap();
        // Unrelated file: ignored even though it ends with .json.
        write_discovery(
            &dir,
            "other-state.json",
            "/fake/unrelated.sock",
            PROTOCOL_VERSION,
        );

        let found = discovered_endpoints_in(&dir, "/fake/configured.sock");
        assert_eq!(found, vec![live.to_owned()]);

        // The configured endpoint is skipped even when a discovery file names it.
        let found = discovered_endpoints_in(&dir, live);
        assert!(found.is_empty());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
