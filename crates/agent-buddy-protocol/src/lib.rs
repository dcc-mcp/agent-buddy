//! Wire protocol types and endpoint definitions for `agent-buddy` (RFC-0002 v2).
//!
//! Frames are serialized as newline-delimited JSON (JSONL) over the local IPC
//! transport (`\\.\pipe\agent-buddy-v1` on Windows, `~/.dcc-mcp/buddy.sock` on
//! macOS/Linux).

pub mod roster;
pub mod skin;

pub use roster::{BuddyAccessory, BuddyRole, BuddyRoleSpec};

use serde::{Deserialize, Serialize};

/// Protocol schema version embedded in envelope frames.
pub const PROTOCOL_VERSION: u32 = 2;

/// Maximum JSONL frame size (256 KiB).
pub const MAX_FRAME_BYTES: usize = 262_144;

/// Environment variable that overrides the default IPC endpoint.
pub const ENV_ENDPOINT: &str = "AGENT_BUDDY_ENDPOINT";

/// Environment variable that disables DCC Buddy IPC (forces headless no-op).
pub const ENV_DISABLE: &str = "AGENT_BUDDY_DISABLE";

/// Environment variable that forces `agent-buddy-daemon` to use the zero-GUI headless renderer.
pub const ENV_HEADLESS: &str = "AGENT_BUDDY_HEADLESS";

/// Environment variable that overrides the read-only HTTP/WS/SSE bind address.
pub const ENV_HTTP_ADDR: &str = "AGENT_BUDDY_HTTP_ADDR";

/// Historical v2 IPC endpoint, deliberately unchanged so existing clients connect.
#[cfg(windows)]
pub const DEFAULT_ENDPOINT: &str = r"\\.\pipe\agent-buddy-v1";

/// Historical v2 IPC endpoint, deliberately unchanged so existing clients connect.
#[cfg(not(windows))]
pub const DEFAULT_ENDPOINT: &str = "~/.dcc-mcp/buddy.sock";

/// Default read-only HTTP/WS/SSE bind address.
pub const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:9770";

/// Default bounded wait budget (milliseconds) for atomic overlay handoff.
pub const DEFAULT_YIELD_TIMEOUT_MS: u64 = 15;

/// Default auto-restore fail-safe TTL (milliseconds) for a yielded overlay.
pub const DEFAULT_YIELD_TTL_MS: u64 = 500;

/// Default bounded wait budget (milliseconds) for synchronous Query/Ping probes.
pub const DEFAULT_QUERY_TIMEOUT_MS: u64 = 200;

/// Minimum interval (milliseconds) between surfacing consecutive `SessionStart` spawns.
pub const DEFAULT_SPAWN_STAGGER_MS: u64 = 220;

/// Auto-decay delay (milliseconds) from `Done` back to `Idle`.
pub const DEFAULT_DONE_DECAY_MS: u64 = 2_400;

/// Auto-decay delay (milliseconds) from `Failed` back to `Idle`.
pub const DEFAULT_FAILED_DECAY_MS: u64 = 6_000;

/// Safety TTL (milliseconds) for stuck `Interaction` (`Begin`/`Update`) states.
pub const DEFAULT_INTERACTION_TTL_MS: u64 = 5_000;

/// Default lifetime (milliseconds) of a one-shot `Express` gesture / speech bubble.
pub const DEFAULT_EXPRESSION_TTL_MS: u64 = 2_400;

/// Maximum lifetime (milliseconds) a producer may request for one `Express` gesture.
pub const MAX_EXPRESSION_TTL_MS: u64 = 15_000;

/// Maximum characters kept from an `Express` speech bubble text.
pub const MAX_EXPRESSION_TEXT_CHARS: usize = 96;

/// Bounded ring-buffer capacity for `DaemonSnapshot::recent_events`.
pub const RECENT_EVENTS_CAPACITY: usize = 128;

/// Read a nonempty `AGENT_BUDDY_*` setting, falling back to the published
/// `DCC_BUDDY_*` spelling. A canonical `0` explicitly overrides a legacy `1`.
pub fn config_env(name: &str) -> Option<String> {
    config_env_with(name, |key| std::env::var(key).ok())
}

fn config_env_with(name: &str, read: impl Fn(&str) -> Option<String>) -> Option<String> {
    let read = |key: &str| read(key).filter(|v| !v.trim().is_empty());
    read(name).or_else(|| {
        let suffix = name.strip_prefix("AGENT_BUDDY_")?;
        read(&format!("DCC_BUDDY_{suffix}"))
    })
}

/// Parse a boolea DCC Buddy setting. Blank or unrecognized values mean false.
pub fn config_flag(name: &str) -> bool {
    config_env(name).is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "yes" | "true" | "on"
        )
    })
}

/// FNV-1a 64 over the exact UTF-8 bytes of an expanded endpoint. This stable
/// algorithm is shared with the portable SDKs for long Unix socket paths and
/// with the daemon for per-endpoint discovery and lock filenames.
pub fn endpoint_hash(endpoint: &str) -> u64 {
    endpoint.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Resolve the active IPC endpoint, honoring `AGENT_BUDDY_ENDPOINT` and expanding
/// leading `~/` on Unix platforms.
pub fn resolve_endpoint() -> String {
    resolve_endpoint_with_source().0
}

/// Resolve the active IPC endpoint together with whether it was explicitly
/// configured through `AGENT_BUDDY_ENDPOINT` or its legacy `DCC_BUDDY_ENDPOINT`
/// spelling. An explicitly configured endpoint is authoritative: endpoint
/// discovery must not redirect it to a daemon on a different pipe or socket.
pub fn resolve_endpoint_with_source() -> (String, bool) {
    resolve_endpoint_with_source_in(|key| std::env::var(key).ok())
}

/// Environment-reader-parametrized form of [`resolve_endpoint_with_source`],
/// used by tests to exercise both spellings without mutating process env.
pub fn resolve_endpoint_with_source_in(read: impl Fn(&str) -> Option<String>) -> (String, bool) {
    let read_nonempty = |key: &str| read(key).filter(|v| !v.trim().is_empty());
    let configured = read_nonempty(ENV_ENDPOINT).or_else(|| read_nonempty("DCC_BUDDY_ENDPOINT"));
    match configured {
        Some(val) => (expand_tilde(val.trim()), true),
        None => (expand_tilde(DEFAULT_ENDPOINT), false),
    }
}

/// Resolve the `~/.dcc-mcp` runtime state directory.
///
/// Safe in rootless Docker / CI / Cloud sandboxes where `HOME` and `USERPROFILE`
/// may be unset or empty: falls back to `XDG_RUNTIME_DIR/dcc-mcp` and then
/// `std::env::temp_dir()/dcc-mcp`.
pub fn resolve_runtime_dir() -> std::path::PathBuf {
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(var) {
            let base = home.trim().trim_end_matches(['/', '\\']);
            if !base.is_empty() {
                return std::path::PathBuf::from(base).join(".dcc-mcp");
            }
        }
    }
    if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
        let base = xdg.trim().trim_end_matches(['/', '\\']);
        if !base.is_empty() {
            return std::path::PathBuf::from(base).join("dcc-mcp");
        }
    }
    std::env::temp_dir().join("dcc-mcp")
}

/// Resolve the runtime discovery file path (`~/.dcc-mcp/buddy-daemon.json`).
pub fn resolve_discovery_path() -> std::path::PathBuf {
    resolve_runtime_dir().join("buddy-daemon.json")
}

/// Resolve the single-instance lock file path (`~/.dcc-mcp/buddy-daemon.lock`).
pub fn resolve_lock_path() -> std::path::PathBuf {
    resolve_runtime_dir().join("buddy-daemon.lock")
}

/// Expand leading `~/` safely even in rootless containers without `HOME`, and
/// ensure Unix domain socket paths stay within `sockaddr_un.sun_path` bounds.
pub fn expand_tilde(path: &str) -> String {
    let expanded = if let Some(rest) = path.strip_prefix("~/") {
        let mut resolved = None;
        for var in ["HOME", "USERPROFILE"] {
            if let Ok(home) = std::env::var(var) {
                let base = home.trim().trim_end_matches(['/', '\\']);
                if !base.is_empty() {
                    resolved = Some(format!("{base}/{rest}"));
                    break;
                }
            }
        }
        resolved.unwrap_or_else(|| {
            if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
                let base = xdg.trim().trim_end_matches(['/', '\\']);
                if !base.is_empty() {
                    return format!("{base}/{rest}");
                }
            }
            let tmp = std::env::temp_dir();
            format!(
                "{}/{}",
                tmp.to_string_lossy().trim_end_matches(['/', '\\']),
                rest.trim_start_matches('.')
            )
        })
    } else {
        path.to_string()
    };

    #[cfg(not(windows))]
    {
        const UNIX_SUN_PATH_SAFE_MAX: usize = 103;
        if expanded.len() > UNIX_SUN_PATH_SAFE_MAX && !expanded.starts_with(r"\\.\pipe\") {
            let digest = endpoint_hash(&expanded);
            let tmp = std::env::temp_dir();
            let candidate = format!(
                "{}/agent-buddy-{digest:016x}.sock",
                tmp.to_string_lossy().trim_end_matches('/')
            );
            if candidate.len() <= UNIX_SUN_PATH_SAFE_MAX {
                return candidate;
            }
            return format!("/tmp/agent-buddy-{digest:016x}.sock");
        }
    }

    expanded
}

/// Core companion statuses defined by RFC-0002 §3.1 plus human handoff.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddyStatus {
    #[default]
    Idle,
    Capture,
    Search,
    Busy,
    /// Agent input is paused while a human has the pointer or keyboard.
    Waiting,
    Connecting,
    Done,
    Failed,
}

impl BuddyStatus {
    /// All canonical statuses in ascending priority order.
    pub const ALL: [Self; 8] = [
        Self::Idle,
        Self::Done,
        Self::Search,
        Self::Busy,
        Self::Waiting,
        Self::Capture,
        Self::Connecting,
        Self::Failed,
    ];

    /// Numeric priority used by the reducer:
    /// `Failed > Connecting > Capture > Waiting > Busy > Search > Done > Idle`.
    #[must_use]
    pub const fn priority(self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Done => 1,
            Self::Search => 2,
            Self::Busy => 3,
            Self::Waiting => 4,
            Self::Capture => 5,
            Self::Connecting => 6,
            Self::Failed => 7,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Capture => "capture",
            Self::Search => "search",
            Self::Busy => "busy",
            Self::Waiting => "waiting",
            Self::Connecting => "connecting",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    /// Canonical wire names for all statuses, in declaration order.
    #[must_use]
    pub fn value_names() -> &'static [&'static str] {
        &[
            "idle",
            "capture",
            "search",
            "busy",
            "waiting",
            "connecting",
            "done",
            "failed",
        ]
    }
}

impl std::str::FromStr for BuddyStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "idle" => Ok(Self::Idle),
            "capture" => Ok(Self::Capture),
            "search" => Ok(Self::Search),
            "busy" => Ok(Self::Busy),
            "waiting" => Ok(Self::Waiting),
            "connecting" => Ok(Self::Connecting),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            other => Err(format!(
                "unknown BuddyStatus: {other}; valid values: {}",
                Self::value_names().join(", ")
            )),
        }
    }
}

/// Closed-loop ORAV (Observe -> Reflect -> Act -> Verify) execution phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OravPhase {
    Observe,
    Reflect,
    Act,
    Verify,
}

impl OravPhase {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Observe => "observe",
            Self::Reflect => "reflect",
            Self::Act => "act",
            Self::Verify => "verify",
        }
    }
}

/// Lifecycle phase of an agent-attributed UI interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionPhase {
    Begin,
    Update,
    End,
    Cancel,
}

/// Normalized or physical screen coordinate used by Voxel Hands and Param Rays.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenPoint {
    pub x: f64,
    pub y: f64,
}

/// Screen-space rectangle for UI element targets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Coordinate space for [`TargetRef::rect`] and interaction coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordSpace {
    /// Physical desktop pixels (default for backward compatibility).
    #[default]
    ScreenPhysical,
    /// DPI-scaled logical desktop coordinates.
    ScreenLogical,
    /// Normalized `[0.0..=1.0]` coordinates relative to the target window's live OS bounds.
    WindowNormalized,
}

/// 3D viewport gizmo transform mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GizmoMode {
    Translate,
    Rotate,
    Scale,
}

/// One-shot expressive gesture a producer asks a companion to perform.
///
/// Gestures are presentation-only: they never authorize input, never change the
/// reduced status, and never imply that an operation succeeded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddyGesture {
    /// Friendly paw/hand wave.
    #[default]
    Wave,
    /// Vertical "yes" nod.
    Nod,
    /// Horizontal "no" head shake.
    Shake,
    /// Single excited hop.
    Jump,
    /// Quick 360-degree twirl.
    Spin,
    /// Polite bow / squash.
    Bow,
    /// Celebration with raised paws.
    Cheer,
    /// Puzzled "thinking" look with a raised brow.
    Think,
    /// Affection (heart eyes).
    Love,
    /// Uncertain shrug.
    Shrug,
    /// Drift to sleep (closed eyes, slow breathing).
    Sleep,
    /// Wake up from sleep with a pop.
    Wake,
    /// Urgent attention ping.
    Attention,
    /// Sprint in place: anticipation, fast bob, speed lines, slowing at the end.
    Run,
    /// Burst of speed: wind-up squash, stretched launch, overshoot and settle.
    Dash,
    /// Decelerate: skid in from speed, dust puff, squash on arrival.
    Brake,
    /// Scan left and right with a magnifier (grep, web search, find).
    Search,
    /// Rhythmic typing bob with code glyph sparks.
    Code,
    /// Poke / press with a click ripple.
    Click,
    /// Jolt, shrink and debris poof (remove, uninstall).
    Delete,
    /// Wiping sweep with sparkles (cleanup, prune, tidy).
    Clean,
    /// Dial / slider wobble for parameter adjustments.
    Tweak,
    /// Pop with a keyframe diamond (set key, animate).
    Keyframe,
    /// Hammering strikes with sparks (compile, bake, render).
    Build,
    /// Slow reading scan with text lines (open page, read file).
    Read,
    /// Flinch with a sweat drop (error, retry).
    Oops,
    /// Slow full-body stretch (warm up).
    Stretch,
    /// Wide yawn before resting.
    Yawn,
    /// Step aside and raise a hand when control has moved to a human.
    Takeover,
    /// Stack a small queue of pending work items.
    Queue,
    /// Sweep a camera / scan beam across a target.
    Capture,
    /// Hold a magnifier over a read-back result.
    Verify,
    /// Pause with open palms while waiting for a safe continuation.
    Pause,
    /// Return from a pause and invite the next agent turn.
    Resume,
}

impl BuddyGesture {
    /// All canonical gestures in declaration order.
    pub const ALL: [Self; 34] = [
        Self::Wave,
        Self::Nod,
        Self::Shake,
        Self::Jump,
        Self::Spin,
        Self::Bow,
        Self::Cheer,
        Self::Think,
        Self::Love,
        Self::Shrug,
        Self::Sleep,
        Self::Wake,
        Self::Attention,
        Self::Run,
        Self::Dash,
        Self::Brake,
        Self::Search,
        Self::Code,
        Self::Click,
        Self::Delete,
        Self::Clean,
        Self::Tweak,
        Self::Keyframe,
        Self::Build,
        Self::Read,
        Self::Oops,
        Self::Stretch,
        Self::Yawn,
        Self::Takeover,
        Self::Queue,
        Self::Capture,
        Self::Verify,
        Self::Pause,
        Self::Resume,
    ];

    /// Canonical wire name for this gesture.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wave => "wave",
            Self::Nod => "nod",
            Self::Shake => "shake",
            Self::Jump => "jump",
            Self::Spin => "spin",
            Self::Bow => "bow",
            Self::Cheer => "cheer",
            Self::Think => "think",
            Self::Love => "love",
            Self::Shrug => "shrug",
            Self::Sleep => "sleep",
            Self::Wake => "wake",
            Self::Attention => "attention",
            Self::Run => "run",
            Self::Dash => "dash",
            Self::Brake => "brake",
            Self::Search => "search",
            Self::Code => "code",
            Self::Click => "click",
            Self::Delete => "delete",
            Self::Clean => "clean",
            Self::Tweak => "tweak",
            Self::Keyframe => "keyframe",
            Self::Build => "build",
            Self::Read => "read",
            Self::Oops => "oops",
            Self::Stretch => "stretch",
            Self::Yawn => "yawn",
            Self::Takeover => "takeover",
            Self::Queue => "queue",
            Self::Capture => "capture",
            Self::Verify => "verify",
            Self::Pause => "pause",
            Self::Resume => "resume",
        }
    }

    /// Canonical wire names for all gestures, in declaration order.
    #[must_use]
    pub fn value_names() -> &'static [&'static str] {
        &[
            "wave",
            "nod",
            "shake",
            "jump",
            "spin",
            "bow",
            "cheer",
            "think",
            "love",
            "shrug",
            "sleep",
            "wake",
            "attention",
            "run",
            "dash",
            "brake",
            "search",
            "code",
            "click",
            "delete",
            "clean",
            "tweak",
            "keyframe",
            "build",
            "read",
            "oops",
            "stretch",
            "yawn",
            "takeover",
            "queue",
            "capture",
            "verify",
            "pause",
            "resume",
        ]
    }

    /// Whether this gesture is a resting state rather than a transient animation.
    #[must_use]
    pub const fn is_sustained(self) -> bool {
        matches!(self, Self::Sleep)
    }
}

impl std::str::FromStr for BuddyGesture {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "wave" => Ok(Self::Wave),
            "nod" => Ok(Self::Nod),
            "shake" => Ok(Self::Shake),
            "jump" => Ok(Self::Jump),
            "spin" => Ok(Self::Spin),
            "bow" => Ok(Self::Bow),
            "cheer" => Ok(Self::Cheer),
            "think" => Ok(Self::Think),
            "love" => Ok(Self::Love),
            "shrug" => Ok(Self::Shrug),
            "sleep" => Ok(Self::Sleep),
            "wake" => Ok(Self::Wake),
            "attention" => Ok(Self::Attention),
            "run" => Ok(Self::Run),
            "dash" => Ok(Self::Dash),
            "brake" => Ok(Self::Brake),
            "search" => Ok(Self::Search),
            "code" => Ok(Self::Code),
            "click" => Ok(Self::Click),
            "delete" => Ok(Self::Delete),
            "clean" => Ok(Self::Clean),
            "tweak" => Ok(Self::Tweak),
            "keyframe" => Ok(Self::Keyframe),
            "build" => Ok(Self::Build),
            "read" => Ok(Self::Read),
            "oops" => Ok(Self::Oops),
            "stretch" => Ok(Self::Stretch),
            "yawn" => Ok(Self::Yawn),
            "takeover" => Ok(Self::Takeover),
            "queue" => Ok(Self::Queue),
            "capture" => Ok(Self::Capture),
            "verify" => Ok(Self::Verify),
            "pause" => Ok(Self::Pause),
            "resume" => Ok(Self::Resume),
            other => Err(format!(
                "unknown BuddyGesture: {other}; valid values: {}",
                Self::value_names().join(", ")
            )),
        }
    }
}

/// Semantic agent verbs and the gesture that best expresses each (canonical table).
/// Mirrored in the SDKs and checked by tests against `agent-buddy manifest`.
pub const SEMANTIC_ACTIONS: &[(&str, BuddyGesture)] = &[
    ("search", BuddyGesture::Search),
    ("web_search", BuddyGesture::Search),
    ("grep", BuddyGesture::Search),
    ("find", BuddyGesture::Search),
    ("lookup", BuddyGesture::Search),
    ("browse", BuddyGesture::Read),
    ("open_url", BuddyGesture::Read),
    ("navigate", BuddyGesture::Read),
    ("read", BuddyGesture::Read),
    ("read_file", BuddyGesture::Read),
    ("inspect", BuddyGesture::Read),
    ("click", BuddyGesture::Click),
    ("press", BuddyGesture::Click),
    ("tap", BuddyGesture::Click),
    ("select", BuddyGesture::Click),
    ("type", BuddyGesture::Code),
    ("edit", BuddyGesture::Code),
    ("write", BuddyGesture::Code),
    ("code", BuddyGesture::Code),
    ("refactor", BuddyGesture::Code),
    ("run", BuddyGesture::Run),
    ("execute", BuddyGesture::Run),
    ("run_script", BuddyGesture::Run),
    ("launch", BuddyGesture::Run),
    ("accelerate", BuddyGesture::Dash),
    ("speed_up", BuddyGesture::Dash),
    ("batch", BuddyGesture::Dash),
    ("upload", BuddyGesture::Dash),
    ("download", BuddyGesture::Dash),
    ("handoff", BuddyGesture::Dash),
    ("transfer", BuddyGesture::Dash),
    ("takeover", BuddyGesture::Takeover),
    ("human_takeover", BuddyGesture::Takeover),
    ("human_control", BuddyGesture::Takeover),
    ("queue", BuddyGesture::Queue),
    ("queued", BuddyGesture::Queue),
    ("capture", BuddyGesture::Capture),
    ("screenshot", BuddyGesture::Capture),
    ("verify", BuddyGesture::Verify),
    ("readback", BuddyGesture::Verify),
    ("pause", BuddyGesture::Pause),
    ("paused", BuddyGesture::Pause),
    ("resume_work", BuddyGesture::Resume),
    ("slow_down", BuddyGesture::Brake),
    ("settle", BuddyGesture::Brake),
    ("wait", BuddyGesture::Brake),
    ("delete", BuddyGesture::Delete),
    ("remove", BuddyGesture::Delete),
    ("uninstall", BuddyGesture::Delete),
    ("discard", BuddyGesture::Delete),
    ("clean", BuddyGesture::Clean),
    ("cleanup", BuddyGesture::Clean),
    ("prune", BuddyGesture::Clean),
    ("tidy", BuddyGesture::Clean),
    ("format", BuddyGesture::Clean),
    ("lint", BuddyGesture::Clean),
    ("tweak", BuddyGesture::Tweak),
    ("set_param", BuddyGesture::Tweak),
    ("adjust", BuddyGesture::Tweak),
    ("tune", BuddyGesture::Tweak),
    ("keyframe", BuddyGesture::Keyframe),
    ("set_key", BuddyGesture::Keyframe),
    ("animate", BuddyGesture::Keyframe),
    ("build", BuddyGesture::Build),
    ("compile", BuddyGesture::Build),
    ("bake", BuddyGesture::Build),
    ("render", BuddyGesture::Build),
    ("simulate", BuddyGesture::Build),
    ("install", BuddyGesture::Build),
    ("think", BuddyGesture::Think),
    ("plan", BuddyGesture::Think),
    ("reason", BuddyGesture::Think),
    ("error", BuddyGesture::Oops),
    ("fail", BuddyGesture::Oops),
    ("retry", BuddyGesture::Oops),
    ("oops", BuddyGesture::Oops),
    ("success", BuddyGesture::Cheer),
    ("done", BuddyGesture::Cheer),
    ("complete", BuddyGesture::Cheer),
    ("rest", BuddyGesture::Sleep),
    ("sleep", BuddyGesture::Sleep),
    ("wake", BuddyGesture::Wake),
    ("resume", BuddyGesture::Resume),
    ("stretch", BuddyGesture::Stretch),
    ("warmup", BuddyGesture::Stretch),
    ("yawn", BuddyGesture::Yawn),
    ("break", BuddyGesture::Yawn),
    ("greet", BuddyGesture::Wave),
    ("hello", BuddyGesture::Wave),
    ("confirm", BuddyGesture::Nod),
    ("approve", BuddyGesture::Nod),
    ("reject", BuddyGesture::Shake),
    ("deny", BuddyGesture::Shake),
    ("unsure", BuddyGesture::Shrug),
    ("ask", BuddyGesture::Shrug),
    ("thank", BuddyGesture::Bow),
    ("notify", BuddyGesture::Attention),
    ("need_input", BuddyGesture::Attention),
    ("like", BuddyGesture::Love),
];

/// Resolve a semantic verb (`search`, `delete`, `keyframe`, ...) to a gesture.
#[must_use]
pub fn gesture_for_action(verb: &str) -> Option<BuddyGesture> {
    let key = verb.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    SEMANTIC_ACTIONS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, g)| *g)
        // Every canonical gesture name (`dash`, `brake`, `bow`, ...) is also a valid verb.
        .or_else(|| key.parse::<BuddyGesture>().ok())
}

/// Active or recently expired one-shot expression tracked per session by the reducer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExpressionState {
    pub gesture: BuddyGesture,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Presentation-only aim for the cue. Stored separately from the session target so a
    /// point-only `Express` never replaces a window-bound work target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim: Option<TargetRef>,
    pub started_at_ms: u64,
    pub expires_at_ms: u64,
}

/// Region selection shape for [`InteractionKind::MarqueeSelect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarqueeShape {
    Box,
    Lasso,
}

/// Kind of agent-attributed input interaction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InteractionKind {
    Type {
        text_len: usize,
    },
    Click {
        button: String,
    },
    LongPress {
        hold_ms: u64,
    },
    Drag {
        from: ScreenPoint,
        to: ScreenPoint,
    },
    Scrub {
        value: f64,
    },
    GizmoTransform {
        mode: GizmoMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        axis: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta: Option<String>,
    },
    MarqueeSelect {
        shape: MarqueeShape,
    },
    Relay {
        from_app: String,
        to_app: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asset_kind: Option<String>,
    },
}

/// Target window / application / UI element reference.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TargetRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, alias = "window_id", skip_serializing_if = "Option::is_none")]
    pub hwnd: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<ScreenRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coord_space: Option<CoordSpace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
}

/// One-way fire-and-forget lifecycle events emitted by DCC-MCP Gateway,
/// `dccmcp` CLI, `dcc-cua` Host, Python DCC adapters, or `dcc-mcp-obs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BuddyEvent {
    SessionStart {
        session: String,
        #[serde(default)]
        role: BuddyRole,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dcc_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<TargetRef>,
    },
    SessionEnd {
        session: String,
    },
    Status {
        session: String,
        status: BuddyStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<TargetRef>,
    },
    Interaction {
        session: String,
        kind: InteractionKind,
        target: TargetRef,
        phase: InteractionPhase,
    },
    Orav {
        session: String,
        phase: OravPhase,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ok: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<TargetRef>,
    },
    Focus {
        session: String,
        target: TargetRef,
    },
    Spotlight {
        active: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        focus_hwnd: Option<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blur_hwnds: Vec<u64>,
    },
    /// One-shot companion expression: a gesture and/or a speech bubble.
    ///
    /// Presentation-only. An `Express` frame never changes the reduced status,
    /// never grants input authority, and never reports task success.
    Express {
        session: String,
        #[serde(default)]
        gesture: BuddyGesture,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttl_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<TargetRef>,
    },
}

impl BuddyEvent {
    /// Actor addressed by this event, or None for a global spotlight.
    pub fn session_id(&self) -> Option<&str> {
        match self {
            Self::SessionStart { session, .. }
            | Self::SessionEnd { session }
            | Self::Status { session, .. }
            | Self::Interaction { session, .. }
            | Self::Orav { session, .. }
            | Self::Focus { session, .. }
            | Self::Express { session, .. } => Some(session),
            Self::Spotlight { .. } => None,
        }
    }
}

pub const CONNECTION_OWNED_CAPABILITY: &str = "connection_owned";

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
    /// Caller's maximum wait budget in milliseconds for compositor hide/flush.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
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

/// Synchronous response returned by [`BuddyCommand::Query`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuerySnapshotAck {
    pub token: u64,
    pub snapshot: DaemonSnapshot,
    /// True when any visible or queued-pending session still has active work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_active_work: bool,
}

/// Synchronous acknowledgment returned by [`BuddyCommand::HideOverlay`] and
/// [`BuddyCommand::UnhideOverlay`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserHideAck {
    pub token: u64,
    pub ok: bool,
    pub hidden: bool,
    #[serde(default)]
    pub elapsed_ms: u64,
}

/// Synchronous acknowledgment returned by [`BuddyCommand::QuitIfIdle`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuitAck {
    pub token: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub pid: u32,
}

/// Synchronous response returned by [`BuddyCommand::Ping`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PongAck {
    pub pong: u64,
    pub version: String,
    pub protocol_version: u32,
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_addr: Option<String>,
}

/// Active or recent UI interaction state tracked per session by the reducer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InteractionState {
    pub kind: InteractionKind,
    pub target: TargetRef,
    pub phase: InteractionPhase,
    pub started_at_ms: u64,
    pub updated_at_ms: u64,
}

/// Sequenced event entry stored in `DaemonSnapshot::recent_events`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimestampedBuddyEvent {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub event: BuddyEvent,
}

/// Per-session reduced state exposed in [`DaemonSnapshot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub session: String,
    pub role: BuddyRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dcc_type: Option<String>,
    pub status: BuddyStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orav_phase: Option<OravPhase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orav_ok: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_interaction: Option<InteractionState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<ExpressionState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<TargetRef>,
    pub spawned_at_ms: u64,
    pub updated_at_ms: u64,
}

/// Complete daemon snapshot returned by `Query`, `GET /v1/snapshot`, and WS/SSE initial frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonSnapshot {
    pub protocol_version: u32,
    pub seq: u64,
    pub timestamp_ms: u64,
    pub yielded: bool,
    #[serde(default)]
    pub aggregate_status: BuddyStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_focus: Option<TargetRef>,
    pub sessions: Vec<SessionSnapshot>,
    #[serde(default)]
    pub recent_events: Vec<TimestampedBuddyEvent>,
}

impl DaemonSnapshot {
    /// Compute the RFC-0002 cross-session priority status across `sessions`.
    pub fn compute_aggregate_status(sessions: &[SessionSnapshot]) -> BuddyStatus {
        sessions
            .iter()
            .map(|s| s.status)
            .max_by_key(|st| st.priority())
            .unwrap_or(BuddyStatus::Idle)
    }
}

/// Bidirectional command envelope exchanged over the JSONL IPC stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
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
    /// Requests a daemon-owned persistent user hide (not tied to the caller's connection).
    HideOverlay {
        #[serde(default = "default_protocol_version")]
        protocol_version: u32,
        token: u64,
        #[serde(default = "default_yield_ttl_ms")]
        ttl_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// Releases a daemon-owned persistent user hide across processes.
    UnhideOverlay {
        #[serde(default = "default_protocol_version")]
        protocol_version: u32,
        token: u64,
    },
    /// Atomically checks for active work and initiates graceful shutdown if idle.
    QuitIfIdle {
        #[serde(default = "default_protocol_version")]
        protocol_version: u32,
        token: u64,
    },
    /// Synchronous reduced-state query expecting [`QuerySnapshotAck`].
    Query {
        #[serde(default = "default_protocol_version")]
        protocol_version: u32,
        token: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
    },
    /// Lightweight liveness probe expecting [`PongAck`].
    Ping { token: u64 },
}

fn default_protocol_version() -> u32 {
    PROTOCOL_VERSION
}

/// Optional native IPC metadata. Plain v2 commands retain their detached lifetime.
#[derive(Debug, Serialize, Deserialize)]
pub struct IpcFrame {
    #[serde(flatten)]
    pub command: BuddyCommand,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub connection_owned: bool,
}

/// Producer-confirmed tool family, used only to select an overlay body.
/// A status, role, target, expression or ORAV phase cannot establish this on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Mcp,
    Cua,
}

impl std::str::FromStr for ToolKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "mcp" => Ok(Self::Mcp),
            "cua" => Ok(Self::Cua),
            _ => Err("expected --tool-kind mcp or cua".into()),
        }
    }
}

/// Optional v2 envelope extension. Keeping this outside BuddyEvent and IpcFrame
/// preserves existing Rust struct literals, event history and query decoders.
#[derive(Debug, Serialize, Deserialize)]
pub struct PresentationFrame {
    #[serde(flatten)]
    pub frame: IpcFrame,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_tool_kind"
    )]
    pub tool_kind: Option<ToolKind>,
}

// A future or malformed hint still delivers the underlying status, unmarked.
fn read_tool_kind<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<ToolKind>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

impl PresentationFrame {
    pub fn emit(event: BuddyEvent, connection_owned: bool, tool_kind: Option<ToolKind>) -> Self {
        Self {
            frame: IpcFrame {
                command: BuddyCommand::emit(event),
                connection_owned,
            },
            tool_kind,
        }
    }

    /// Only live, explicitly attributed v2 work can dispatch a personal pet.
    pub fn active_tool(&self) -> Option<ToolKind> {
        match &self.frame.command {
            BuddyCommand::Emit {
                protocol_version: PROTOCOL_VERSION,
                event:
                    BuddyEvent::Status {
                        session,
                        status: BuddyStatus::Busy | BuddyStatus::Search,
                        ..
                    },
            } if !session.trim().is_empty() => self.tool_kind,
            _ => None,
        }
    }

    pub fn to_jsonl(&self) -> Result<String, serde_json::Error> {
        let mut line = serde_json::to_string(self)?;
        line.push('\n');
        Ok(line)
    }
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
    fn tool_metadata_is_optional_and_old_v2_commands_are_byte_compatible() {
        let event = BuddyEvent::Status {
            session: "a".into(),
            status: BuddyStatus::Busy,
            detail: Some("cua".into()),
            progress: None,
            target: None,
        };
        let plain = BuddyCommand::emit(event.clone());
        let legacy = plain.to_jsonl().unwrap();
        assert_eq!(
            PresentationFrame::emit(event.clone(), false, None)
                .to_jsonl()
                .unwrap(),
            legacy
        );
        assert_eq!(
            serde_json::from_str::<PresentationFrame>(&legacy)
                .unwrap()
                .active_tool(),
            None
        );
        for kind in [ToolKind::Cua, ToolKind::Mcp] {
            let line = PresentationFrame::emit(event.clone(), false, Some(kind))
                .to_jsonl()
                .unwrap();
            let current: PresentationFrame = serde_json::from_str(&line).unwrap();
            assert_eq!(current.active_tool(), Some(kind));
            assert_eq!(BuddyCommand::from_jsonl(&line).unwrap(), plain);
            assert_eq!(
                serde_json::from_str::<IpcFrame>(&line).unwrap().command,
                plain
            );
        }
        for hint in [
            serde_json::json!("unknown"),
            serde_json::json!(true),
            serde_json::json!({"name":"cua"}),
        ] {
            let mut raw = serde_json::to_value(&plain).unwrap();
            raw["tool_kind"] = hint;
            let read: PresentationFrame = serde_json::from_value(raw).unwrap();
            assert_eq!(read.active_tool(), None);
            assert_eq!(read.frame.command, plain);
        }
        let mut raw = serde_json::to_value(&plain).unwrap();
        raw["event"]["tool_kind"] = "mcp".into();
        assert!(serde_json::from_value::<PresentationFrame>(raw.clone())
            .unwrap()
            .active_tool()
            .is_none());
        raw["tool_kind"] = "mcp".into();
        raw["protocol_version"] = 3.into();
        assert!(serde_json::from_value::<PresentationFrame>(raw)
            .unwrap()
            .active_tool()
            .is_none());
    }

    #[test]
    fn default_endpoint_matches_platform() {
        #[cfg(windows)]
        assert_eq!(DEFAULT_ENDPOINT, r"\\.\pipe\agent-buddy-v1");
        #[cfg(not(windows))]
        assert_eq!(DEFAULT_ENDPOINT, "~/.dcc-mcp/buddy.sock");
        assert_eq!(PROTOCOL_VERSION, 2);
    }

    #[test]
    fn endpoint_source_marks_both_env_spellings_explicit() {
        let read = |key: &str| match key {
            "AGENT_BUDDY_ENDPOINT" | "DCC_BUDDY_ENDPOINT" => None,
            _ => None,
        };
        let (endpoint, explicit) = resolve_endpoint_with_source_in(read);
        assert_eq!(endpoint, expand_tilde(DEFAULT_ENDPOINT));
        assert!(!explicit);

        let read_canonical = |key: &str| match key {
            "AGENT_BUDDY_ENDPOINT" => Some("/canonical/b.sock".to_owned()),
            "DCC_BUDDY_ENDPOINT" => Some("/legacy/a.sock".to_owned()),
            _ => None,
        };
        assert_eq!(
            resolve_endpoint_with_source_in(read_canonical),
            ("/canonical/b.sock".to_owned(), true)
        );

        let read_legacy = |key: &str| match key {
            "DCC_BUDDY_ENDPOINT" => Some("/legacy/a.sock".to_owned()),
            _ => None,
        };
        assert_eq!(
            resolve_endpoint_with_source_in(read_legacy),
            ("/legacy/a.sock".to_owned(), true)
        );

        // A blank canonical value still falls through to the legacy spelling.
        let read_blank_canonical = |key: &str| match key {
            "AGENT_BUDDY_ENDPOINT" => Some("   ".to_owned()),
            "DCC_BUDDY_ENDPOINT" => Some("/legacy/a.sock".to_owned()),
            _ => None,
        };
        assert_eq!(
            resolve_endpoint_with_source_in(read_blank_canonical),
            ("/legacy/a.sock".to_owned(), true)
        );
    }

    #[test]
    fn config_names_prefer_nonempty_canonical_values() {
        let resolve = |canonical, legacy| {
            config_env_with(ENV_DISABLE, |key| match key {
                "AGENT_BUDDY_DISABLE" => Some(String::from(canonical)),
                "DCC_BUDDY_DISABLE" => Some(String::from(legacy)),
                _ => None,
            })
        };
        assert_eq!(resolve("0", "1").as_deref(), Some("0"));
        assert_eq!(resolve("  ", "1").as_deref(), Some("1"));
        assert_eq!(resolve("", " "), None);
        assert_eq!(endpoint_hash("hello"), 0xa430_d846_80aa_bd0b);
    }

    #[test]
    fn session_end_preserves_the_v2_wire_contract() {
        let command = BuddyCommand::emit(BuddyEvent::SessionEnd {
            session: "old".into(),
        });
        let wire = "{\"cmd\":\"emit\",\"protocol_version\":2,\"event\":{\"type\":\"session_end\",\"session\":\"old\"}}\n";
        assert_eq!(command.to_jsonl().unwrap(), wire);
        assert_eq!(BuddyCommand::from_jsonl(wire).unwrap(), command);
    }

    #[test]
    fn buddy_status_priority_matches_rfc_0002() {
        let ordered = [
            BuddyStatus::Failed,
            BuddyStatus::Connecting,
            BuddyStatus::Capture,
            BuddyStatus::Waiting,
            BuddyStatus::Busy,
            BuddyStatus::Search,
            BuddyStatus::Done,
            BuddyStatus::Idle,
        ];
        for pair in ordered.windows(2) {
            assert!(
                pair[0].priority() > pair[1].priority(),
                "{:?} should outrank {:?}",
                pair[0],
                pair[1]
            );
        }
        for s in BuddyStatus::ALL {
            assert_eq!(s.as_str().parse::<BuddyStatus>().unwrap(), s);
        }
    }

    #[test]
    fn status_parse_error_lists_valid_candidates() {
        for invalid in ["running", "succeeded", "busy!"] {
            let err = invalid.parse::<BuddyStatus>().unwrap_err();
            assert!(err.contains("unknown BuddyStatus"), "{err}");
            for name in BuddyStatus::value_names() {
                assert!(err.contains(name), "missing {name} in {err}");
            }
        }
        assert_eq!(BuddyStatus::value_names().len(), BuddyStatus::ALL.len());
    }

    #[test]
    fn all_v2_events_roundtrip_jsonl() {
        let target = TargetRef {
            pid: Some(4242),
            hwnd: Some(0x1A2B),
            app: Some("maya".into()),
            rect: Some(ScreenRect {
                x: 10.0,
                y: 20.0,
                width: 800.0,
                height: 600.0,
            }),
            element_ref: Some("perspView".into()),
            label: Some("Perspective".into()),
            coord_space: None,
            anchor: None,
        };

        let events = vec![
            BuddyEvent::SessionStart {
                session: "lead-1".into(),
                role: BuddyRole::Lead,
                parent: None,
                label: "Lead Orchestrator".into(),
                dcc_type: Some("maya".into()),
                target: Some(target.clone()),
            },
            BuddyEvent::SessionStart {
                session: "rig-1".into(),
                role: BuddyRole::Rig,
                parent: Some("lead-1".into()),
                label: "Rig Helper".into(),
                dcc_type: Some("maya".into()),
                target: None,
            },
            BuddyEvent::SessionEnd {
                session: "rig-1".into(),
            },
            BuddyEvent::Status {
                session: "lead-1".into(),
                status: BuddyStatus::Busy,
                detail: Some("Evaluating IK".into()),
                progress: Some(0.5),
                target: Some(target.clone()),
            },
            BuddyEvent::Interaction {
                session: "lead-1".into(),
                kind: InteractionKind::Type { text_len: 12 },
                target: target.clone(),
                phase: InteractionPhase::Begin,
            },
            BuddyEvent::Interaction {
                session: "lead-1".into(),
                kind: InteractionKind::Click {
                    button: "left".into(),
                },
                target: target.clone(),
                phase: InteractionPhase::End,
            },
            BuddyEvent::Interaction {
                session: "lead-1".into(),
                kind: InteractionKind::LongPress { hold_ms: 450 },
                target: target.clone(),
                phase: InteractionPhase::Update,
            },
            BuddyEvent::Interaction {
                session: "lead-1".into(),
                kind: InteractionKind::Drag {
                    from: ScreenPoint { x: 10.0, y: 20.0 },
                    to: ScreenPoint { x: 300.0, y: 400.0 },
                },
                target: target.clone(),
                phase: InteractionPhase::Begin,
            },
            BuddyEvent::Interaction {
                session: "lead-1".into(),
                kind: InteractionKind::Scrub { value: 42.5 },
                target: target.clone(),
                phase: InteractionPhase::Update,
            },
            BuddyEvent::Orav {
                session: "lead-1".into(),
                phase: OravPhase::Verify,
                ok: Some(true),
                detail: Some("Verified joint orient".into()),
                target: Some(target.clone()),
            },
            BuddyEvent::Focus {
                session: "lead-1".into(),
                target,
            },
            BuddyEvent::Spotlight {
                active: true,
                focus_hwnd: Some(99),
                blur_hwnds: vec![101, 202],
            },
        ];

        for event in events {
            let cmd = BuddyCommand::emit(event);
            let line = cmd.to_jsonl().expect("serialize");
            assert!(line.ends_with('\n'));
            let decoded = BuddyCommand::from_jsonl(&line).expect("deserialize");
            assert_eq!(cmd, decoded);
        }
    }

    #[test]
    fn target_ref_accepts_window_id_alias_and_optional_app() {
        let json = r#"{"pid":100,"window_id":999,"label":"Viewport"}"#;
        let parsed: TargetRef = serde_json::from_str(json).expect("deserialize alias");
        assert_eq!(parsed.pid, Some(100));
        assert_eq!(parsed.hwnd, Some(999));
        assert_eq!(parsed.app, None);
        assert_eq!(parsed.label.as_deref(), Some("Viewport"));
    }

    #[test]
    fn commands_and_acks_roundtrip() {
        let yield_cmd = BuddyCommand::YieldOverlay {
            protocol_version: PROTOCOL_VERSION,
            request: YieldOverlayRequest {
                hwnd: Some(0xABCD),
                token: 42,
                ttl_ms: DEFAULT_YIELD_TTL_MS,
                timeout_ms: Some(25),
            },
        };
        assert_eq!(
            BuddyCommand::from_jsonl(&yield_cmd.to_jsonl().unwrap()).unwrap(),
            yield_cmd
        );

        let query_cmd = BuddyCommand::Query {
            protocol_version: PROTOCOL_VERSION,
            token: 77,
            session: Some("lead-1".into()),
        };
        assert_eq!(
            BuddyCommand::from_jsonl(&query_cmd.to_jsonl().unwrap()).unwrap(),
            query_cmd
        );

        let ping_cmd = BuddyCommand::Ping { token: 88 };
        assert_eq!(
            BuddyCommand::from_jsonl(&ping_cmd.to_jsonl().unwrap()).unwrap(),
            ping_cmd
        );

        let pong = PongAck {
            pong: 88,
            version: "0.2.0".into(),
            protocol_version: PROTOCOL_VERSION,
            pid: 1234,
            http_addr: Some("127.0.0.1:9770".into()),
        };
        let pong_dec: PongAck =
            serde_json::from_str(&serde_json::to_string(&pong).unwrap()).unwrap();
        assert_eq!(pong, pong_dec);

        let snap = DaemonSnapshot {
            protocol_version: PROTOCOL_VERSION,
            seq: 5,
            timestamp_ms: 1700000000,
            yielded: false,
            aggregate_status: BuddyStatus::Capture,
            active_focus: Some(TargetRef {
                app: Some("blender".into()),
                ..Default::default()
            }),
            sessions: vec![SessionSnapshot {
                session: "lead".into(),
                role: BuddyRole::Lead,
                parent: None,
                label: "Lead".into(),
                dcc_type: Some("blender".into()),
                status: BuddyStatus::Capture,
                detail: Some("Snapshot".into()),
                progress: Some(0.75),
                orav_phase: Some(OravPhase::Observe),
                orav_ok: Some(true),
                active_interaction: Some(InteractionState {
                    kind: InteractionKind::Click {
                        button: "left".into(),
                    },
                    target: TargetRef::default(),
                    phase: InteractionPhase::Begin,
                    started_at_ms: 100,
                    updated_at_ms: 110,
                }),
                expression: None,
                target: None,
                spawned_at_ms: 10,
                updated_at_ms: 110,
            }],
            recent_events: vec![TimestampedBuddyEvent {
                seq: 5,
                timestamp_ms: 1700000000,
                event: BuddyEvent::Status {
                    session: "lead".into(),
                    status: BuddyStatus::Capture,
                    detail: None,
                    progress: None,
                    target: None,
                },
            }],
        };
        let qack = QuerySnapshotAck {
            token: 77,
            snapshot: snap,
            has_active_work: false,
        };
        let qack_dec: QuerySnapshotAck =
            serde_json::from_str(&serde_json::to_string(&qack).unwrap()).unwrap();
        assert_eq!(qack, qack_dec);
    }

    #[test]
    fn expand_tilde_never_leaves_literal_tilde_even_without_home() {
        let out = expand_tilde("~/.dcc-mcp/buddy.sock");
        assert!(
            !out.starts_with('~'),
            "expand_tilde must never leave literal leading '~': got {out}"
        );
    }

    #[test]
    fn express_gesture_roundtrips_and_parses_by_name() {
        for gesture in BuddyGesture::ALL {
            let cmd = BuddyCommand::emit(BuddyEvent::Express {
                session: "lead".into(),
                gesture,
                text: Some("hello".into()),
                ttl_ms: Some(1_500),
                target: None,
            });
            let line = cmd.to_jsonl().expect("serialize express");
            assert_eq!(BuddyCommand::from_jsonl(&line).unwrap(), cmd);
            assert_eq!(gesture.as_str().parse::<BuddyGesture>().unwrap(), gesture);
        }
        assert_eq!(BuddyGesture::value_names().len(), BuddyGesture::ALL.len());
        // Only `sleep` is a resting state; every other gesture is transient.
        for gesture in BuddyGesture::ALL {
            assert_eq!(
                gesture.is_sustained(),
                gesture == BuddyGesture::Sleep,
                "{gesture:?} sustained flag"
            );
        }
    }

    #[test]
    fn express_omits_absent_optional_fields_on_the_wire() {
        let cmd = BuddyCommand::emit(BuddyEvent::Express {
            session: "lead".into(),
            gesture: BuddyGesture::Wave,
            text: None,
            ttl_ms: None,
            target: None,
        });
        let line = cmd.to_jsonl().unwrap();
        assert!(!line.contains("\"text\""), "absent text must be omitted");
        assert!(
            !line.contains("\"ttl_ms\""),
            "absent ttl_ms must be omitted"
        );
        assert!(line.contains("\"type\":\"express\""));
        assert!(line.contains("\"gesture\":\"wave\""));
    }

    #[test]
    fn gesture_parse_error_lists_valid_candidates() {
        for invalid in ["dance", "wave!", ""] {
            let err = invalid.parse::<BuddyGesture>().unwrap_err();
            assert!(err.contains("unknown BuddyGesture"), "{err}");
            for name in BuddyGesture::value_names() {
                assert!(err.contains(name), "missing {name} in {err}");
            }
        }
    }

    #[test]
    fn coord_space_and_target_ref_extensions_roundtrip_and_preserve_backward_compat() {
        assert_eq!(CoordSpace::default(), CoordSpace::ScreenPhysical);

        // Legacy JSON without coord_space or anchor still deserializes cleanly
        let legacy_json = r#"{"pid":7,"hwnd":42,"app":"blender","rect":{"x":10,"y":20,"width":300,"height":200},"label":"Viewport"}"#;
        let legacy: TargetRef = serde_json::from_str(legacy_json).expect("legacy TargetRef");
        assert_eq!(legacy.coord_space, None);
        assert_eq!(legacy.anchor, None);
        let reencoded = serde_json::to_string(&legacy).expect("serialize legacy");
        assert!(!reencoded.contains("coord_space"));
        assert!(!reencoded.contains("anchor"));

        // New fields roundtrip with snake_case coord_space
        for (space, expected_wire) in [
            (CoordSpace::ScreenPhysical, "\"screen_physical\""),
            (CoordSpace::ScreenLogical, "\"screen_logical\""),
            (CoordSpace::WindowNormalized, "\"window_normalized\""),
        ] {
            let wire = serde_json::to_string(&space).expect("serialize CoordSpace");
            assert_eq!(wire, expected_wire);
            let dec: CoordSpace = serde_json::from_str(&wire).expect("deserialize CoordSpace");
            assert_eq!(dec, space);
        }

        let target = TargetRef {
            hwnd: Some(0x9999),
            app: Some("maya".into()),
            rect: Some(ScreenRect {
                x: 0.2,
                y: 0.15,
                width: 0.5,
                height: 0.6,
            }),
            coord_space: Some(CoordSpace::WindowNormalized),
            anchor: Some("viewport".into()),
            ..Default::default()
        };
        let encoded = serde_json::to_string(&target).expect("serialize TargetRef");
        assert!(encoded.contains("\"coord_space\":\"window_normalized\""));
        assert!(encoded.contains("\"anchor\":\"viewport\""));
        let decoded: TargetRef = serde_json::from_str(&encoded).expect("deserialize TargetRef");
        assert_eq!(decoded, target);
    }

    #[test]
    fn semantic_interaction_kinds_roundtrip_jsonl() {
        let target = TargetRef {
            hwnd: Some(1234),
            app: Some("blender".into()),
            rect: Some(ScreenRect {
                x: 0.25,
                y: 0.25,
                width: 0.3,
                height: 0.35,
            }),
            coord_space: Some(CoordSpace::WindowNormalized),
            anchor: Some("viewport".into()),
            label: Some("HeroCube".into()),
            ..Default::default()
        };

        let cases = vec![
            InteractionKind::GizmoTransform {
                mode: GizmoMode::Translate,
                axis: Some("X".into()),
                delta: Some("移动 X +1.5m".into()),
            },
            InteractionKind::GizmoTransform {
                mode: GizmoMode::Rotate,
                axis: Some("Y".into()),
                delta: Some("旋转 Y +180°".into()),
            },
            InteractionKind::GizmoTransform {
                mode: GizmoMode::Scale,
                axis: None,
                delta: None,
            },
            InteractionKind::MarqueeSelect {
                shape: MarqueeShape::Box,
            },
            InteractionKind::MarqueeSelect {
                shape: MarqueeShape::Lasso,
            },
            InteractionKind::Relay {
                from_app: "blender".into(),
                to_app: "maya".into(),
                asset_kind: Some("mesh".into()),
            },
            InteractionKind::Relay {
                from_app: "maya".into(),
                to_app: "unreal".into(),
                asset_kind: None,
            },
        ];

        for kind in cases {
            let cmd = BuddyCommand::emit(BuddyEvent::Interaction {
                session: "model-1".into(),
                kind,
                target: target.clone(),
                phase: InteractionPhase::Update,
            });
            let line = cmd.to_jsonl().expect("serialize semantic op");
            let decoded = BuddyCommand::from_jsonl(&line).expect("deserialize semantic op");
            assert_eq!(cmd, decoded);
        }

        // Verify exact snake_case wire tags & optional-field omission
        let gizmo_min = serde_json::to_string(&InteractionKind::GizmoTransform {
            mode: GizmoMode::Scale,
            axis: None,
            delta: None,
        })
        .unwrap();
        assert_eq!(gizmo_min, r#"{"kind":"gizmo_transform","mode":"scale"}"#);

        let marquee_wire = serde_json::to_string(&InteractionKind::MarqueeSelect {
            shape: MarqueeShape::Lasso,
        })
        .unwrap();
        assert_eq!(marquee_wire, r#"{"kind":"marquee_select","shape":"lasso"}"#);

        let relay_min = serde_json::to_string(&InteractionKind::Relay {
            from_app: "blender".into(),
            to_app: "maya".into(),
            asset_kind: None,
        })
        .unwrap();
        assert_eq!(
            relay_min,
            r#"{"kind":"relay","from_app":"blender","to_app":"maya"}"#
        );
    }
}
