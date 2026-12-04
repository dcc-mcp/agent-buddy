//! Wire protocol types and endpoint definitions for `dcc-buddy`.
//!
//! Frames are serialized as newline-delimited JSON (JSONL) over the local IPC
//! transport (`\\.\pipe\dcc-buddy-v1` on Windows, `~/.dcc-mcp/buddy.sock` on
//! macOS/Linux).

pub mod roster;
pub use roster::{BuddyAccessory, BuddyRole, BuddyRoleSpec};

use serde::{Deserialize, Serialize};

/// Protocol schema version embedded in envelope frames.
pub const PROTOCOL_VERSION: u32 = 1;

/// Environment variable that overrides the default IPC endpoint.
pub const ENV_ENDPOINT: &str = "DCC_BUDDY_ENDPOINT";

/// Environment variable that disables buddy IPC (forces headless no-op).
pub const ENV_DISABLE: &str = "DCC_BUDDY_DISABLE";

/// Default IPC endpoint for the current target platform.
#[cfg(windows)]
pub const DEFAULT_ENDPOINT: &str = r"\\.\pipe\dcc-buddy-v1";

/// Default IPC endpoint for the current target platform.
#[cfg(not(windows))]
pub const DEFAULT_ENDPOINT: &str = "~/.dcc-mcp/buddy.sock";

/// Default bounded wait budget (milliseconds) for atomic overlay handoff.
pub const DEFAULT_YIELD_TIMEOUT_MS: u64 = 15;

/// Default auto-restore fail-safe TTL (milliseconds) for a yielded overlay.
pub const DEFAULT_YIELD_TTL_MS: u64 = 500;

/// Resolve the active IPC endpoint, honoring `DCC_BUDDY_ENDPOINT` and expanding
/// leading `~/` on Unix platforms.
pub fn resolve_endpoint() -> String {
    if let Ok(val) = std::env::var(ENV_ENDPOINT) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return expand_tilde(trimmed);
        }
    }
    expand_tilde(DEFAULT_ENDPOINT)
}

fn expand_tilde(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
            return format!("{}/{}", home.trim_end_matches(['/', '\\']), rest);
        }
    }
    path.to_string()
}

/// Closed-loop ORAV (Observe -> Reflect -> Act -> Verify) execution phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddyPhase {
    Standby,
    Observe,
    Reflect,
    Act,
    Verify,
}

/// Companion mood / status tint displayed on the top-bezel tab and cursors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddyMood {
    Idle,
    Curious,
    Focused,
    Success,
    Warning,
    Error,
}

/// Normalized or physical screen coordinate used by Voxel Hands and Param Rays.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenPoint {
    pub x: f64,
    pub y: f64,
}

/// One-way fire-and-forget lifecycle events emitted by DCC-MCP Gateway,
/// DCC-CUA Host, or `dcc-mcp-obs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BuddyEvent {
    /// ORAV phase transition event.
    Phase {
        phase: BuddyPhase,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mood: Option<BuddyMood>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dcc_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hwnd: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
    },
    /// Triggers a directional LiDAR laser scan across a window or desktop.
    LidarScan {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hwnd: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Moves a Voxel Hand / Swarm Cursor or draws a Precision Param Ray.
    CursorMove {
        agent_id: String,
        target: ScreenPoint,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        param_origin: Option<ScreenPoint>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Declares a privacy-blur / spotlight recording hint for `dcc-mcp-obs`.
    Spotlight {
        active: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        focus_hwnd: Option<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blur_hwnds: Vec<u64>,
    },
}

/// Request asking the daemon to atomically hide occluding overlays before a
/// `pixels_only` CUA capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YieldOverlayRequest {
    /// Target window handle (`None` means full desktop / all monitors).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hwnd: Option<u64>,
    /// Caller-generated correlation token echoed in [`YieldOverlayAck`].
    pub token: u64,
    /// Auto-restore fail-safe TTL in milliseconds.
    #[serde(default = "default_yield_ttl_ms")]
    pub ttl_ms: u64,
}

fn default_yield_ttl_ms() -> u64 {
    DEFAULT_YIELD_TTL_MS
}

/// Synchronous acknowledgment returned by the daemon once the overlay surface
/// has been hidden and flushed from the OS compositor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YieldOverlayAck {
    pub token: u64,
    pub yielded: bool,
    #[serde(default)]
    pub elapsed_ms: u64,
}

/// Bidirectional command envelope exchanged over the JSONL IPC stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum BuddyCommand {
    /// Fire-and-forget event frame (no response expected).
    Emit {
        #[serde(default = "default_protocol_version")]
        protocol_version: u32,
        event: BuddyEvent,
    },
    /// Synchronous occlusion-handoff request expecting [`YieldOverlayAck`].
    YieldOverlay {
        #[serde(default = "default_protocol_version")]
        protocol_version: u32,
        #[serde(flatten)]
        request: YieldOverlayRequest,
    },
    /// Restores a previously yielded overlay early.
    RestoreOverlay {
        #[serde(default = "default_protocol_version")]
        protocol_version: u32,
        token: u64,
    },
    /// Lightweight liveness probe.
    Ping { token: u64 },
}

fn default_protocol_version() -> u32 {
    PROTOCOL_VERSION
}

impl BuddyCommand {
    /// Wrap a [`BuddyEvent`] into a versioned `Emit` command.
    pub fn emit(event: BuddyEvent) -> Self {
        Self::Emit {
            protocol_version: PROTOCOL_VERSION,
            event,
        }
    }

    /// Encode this command as a single JSONL line (with trailing `\n`).
    pub fn to_jsonl(&self) -> Result<String, serde_json::Error> {
        let mut line = serde_json::to_string(self)?;
        line.push('\n');
        Ok(line)
    }

    /// Decode a JSONL line into a [`BuddyCommand`].
    pub fn from_jsonl(line: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(line.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_endpoint_matches_platform() {
        #[cfg(windows)]
        assert_eq!(DEFAULT_ENDPOINT, r"\\.\pipe\dcc-buddy-v1");
        #[cfg(not(windows))]
        assert_eq!(DEFAULT_ENDPOINT, "~/.dcc-mcp/buddy.sock");
    }

    #[test]
    fn phase_event_jsonl_roundtrip() {
        let cmd = BuddyCommand::emit(BuddyEvent::Phase {
            phase: BuddyPhase::Observe,
            mood: Some(BuddyMood::Curious),
            agent_id: Some("planner-1".into()),
            dcc_type: Some("maya".into()),
            hwnd: Some(0x1234),
            tool_name: Some("get_scene_info".into()),
            summary: Some("Inspecting viewport".into()),
        });

        let line = cmd.to_jsonl().expect("serialize");
        assert!(line.ends_with('\n'));
        let decoded = BuddyCommand::from_jsonl(&line).expect("deserialize");
        assert_eq!(cmd, decoded);
    }

    #[test]
    fn yield_overlay_roundtrip() {
        let req = YieldOverlayRequest {
            hwnd: Some(0xABCD),
            token: 42,
            ttl_ms: DEFAULT_YIELD_TTL_MS,
        };
        let cmd = BuddyCommand::YieldOverlay {
            protocol_version: PROTOCOL_VERSION,
            request: req.clone(),
        };

        let line = cmd.to_jsonl().expect("serialize");
        let decoded = BuddyCommand::from_jsonl(&line).expect("deserialize");
        assert_eq!(cmd, decoded);

        let ack = YieldOverlayAck {
            token: req.token,
            yielded: true,
            elapsed_ms: 4,
        };
        let ack_json = serde_json::to_string(&ack).expect("serialize ack");
        let ack_decoded: YieldOverlayAck = serde_json::from_str(&ack_json).expect("deserialize ack");
        assert_eq!(ack, ack_decoded);
    }

    #[test]
    fn cursor_and_spotlight_events_roundtrip() {
        let cursor = BuddyCommand::emit(BuddyEvent::CursorMove {
            agent_id: "swarm-2".into(),
            target: ScreenPoint { x: 640.0, y: 360.0 },
            param_origin: Some(ScreenPoint { x: 100.0, y: 40.0 }),
            label: Some("bevel.offset".into()),
        });
        assert_eq!(
            BuddyCommand::from_jsonl(&cursor.to_jsonl().unwrap()).unwrap(),
            cursor
        );

        let spotlight = BuddyCommand::emit(BuddyEvent::Spotlight {
            active: true,
            focus_hwnd: Some(99),
            blur_hwnds: vec![101, 202],
        });
        assert_eq!(
            BuddyCommand::from_jsonl(&spotlight.to_jsonl().unwrap()).unwrap(),
            spotlight
        );
    }
}
