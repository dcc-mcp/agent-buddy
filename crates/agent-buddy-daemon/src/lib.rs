//! Standalone cross-platform visual AI companion daemon & CLI (`agent-buddy-daemon` / `agent-buddy`).

mod desktop;
pub mod http;
pub mod ipc;
pub mod reducer;
pub mod renderer;
pub mod update;

use std::fs;
use std::io::{self, BufRead, Write};
use std::sync::Arc;
use std::time::Duration;

use agent_buddy_client::BuddyClient;
use agent_buddy_protocol::{
    BuddyCommand, BuddyEvent, BuddyGesture, BuddyRole, BuddyStatus, DEFAULT_ENDPOINT,
    DEFAULT_HTTP_ADDR, DaemonSnapshot, ENV_DISABLE, ENV_HEADLESS, ENV_HTTP_ADDR, PROTOCOL_VERSION,
    PongAck, PresentationFrame, SessionSnapshot, TargetRef, ToolKind,
    config_flag as env_flag_truthy, resolve_endpoint, resolve_endpoint_with_source,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::watch;

use crate::desktop::{DesktopLease, Owner, public_endpoints};
use crate::http::{DiscoveryFileGuard, bind_http, discovery_path_for_endpoint, serve_http};
use crate::ipc::{
    DAEMON_VERSION, DaemonCore, LockAcquisition, acquire_or_adopt, serve_ipc,
    try_acquire_guardian_lock,
};
use crate::renderer::{HeadlessRenderer, NativeOverlayRenderer, OverlayRenderer};

#[derive(Debug, Clone, PartialEq)]
pub struct DaemonOptions {
    pub endpoint: String,
    pub http_addr: String,
    pub stdio: bool,
    pub headless: bool,
    pub capture_visible: bool,
    pub guardian: bool,
    pub skin: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnsureOptions {
    pub endpoint: String,
    /// True when `--endpoint` was given explicitly: only that endpoint may be
    /// contacted or started, with no discovery fallback to another daemon.
    pub endpoint_explicit: bool,
    pub http_addr: String,
    pub skin: Option<String>,
    pub capture_visible: bool,
    pub guardian: bool,
    pub json: bool,
}

/// Optional CUA host binding supplied to `status --target` so a caller can
/// verify the companion observes the same bounded session target it is driving.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionBinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// Window handle / id in the host's native width (decimal or `0x`-prefixed hex input).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hwnd: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

impl SessionBinding {
    /// True when no target fields were supplied; such a query has nothing to verify.
    pub fn is_empty(&self) -> bool {
        self.session.is_none() && self.pid.is_none() && self.hwnd.is_none() && self.app.is_none()
    }
}

/// Outcome of comparing a requested [`SessionBinding`] with the target the
/// daemon actually reports for that session. The daemon is the source of truth:
/// a query flag alone is never reported as a match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum BindingVerification {
    /// No `--target` was supplied, so there is nothing to compare.
    NotRequested,
    /// The daemon reports a matching session and every supplied field agrees.
    Matched {
        /// Target as reported by the daemon (never echoed from the query flags).
        observed_target: TargetRef,
        /// True when the caller requested `app` but the daemon snapshot carried
        /// no application name. The match then rests on the daemon-reported
        /// session and pid/window handle; a daemon-reported *different* app is
        /// still a mismatch.
        #[serde(default, skip_serializing_if = "is_false")]
        app_unavailable: bool,
    },
    /// The daemon is reachable but reported no evidence for the requested target.
    Mismatch {
        /// Human-readable reason the observed state did not match the request.
        reason: String,
        /// Target reported by the daemon, when available.
        #[serde(skip_serializing_if = "Option::is_none")]
        observed_target: Option<TargetRef>,
    },
    /// The daemon could not be reached or did not answer; no claim can be made.
    Unverifiable {
        /// Why the daemon state could not be obtained.
        reason: String,
    },
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Compare requested fields against the daemon-reported target for a session.
/// All comparisons are strict; a field the caller did not supply is ignored.
fn verify_binding(
    requested: Option<&SessionBinding>,
    snapshot: Option<&DaemonSnapshot>,
) -> BindingVerification {
    let Some(requested) = requested else {
        return BindingVerification::NotRequested;
    };
    if requested.is_empty() {
        return BindingVerification::NotRequested;
    }
    let Some(snapshot) = snapshot else {
        return BindingVerification::Unverifiable {
            reason: "daemon did not return a snapshot".to_owned(),
        };
    };

    if let Some(session) = &requested.session {
        let Some(entry) = snapshot.sessions.iter().find(|s| &s.session == session) else {
            return BindingVerification::Mismatch {
                reason: format!("session {session} is not present in the daemon snapshot"),
                observed_target: None,
            };
        };
        return match observe_target(entry) {
            Some(observed) => match compare_target(requested, observed) {
                Ok(app_unavailable) => BindingVerification::Matched {
                    observed_target: observed.clone(),
                    app_unavailable,
                },
                Err(reason) => BindingVerification::Mismatch {
                    reason,
                    observed_target: Some(observed.clone()),
                },
            },
            None => BindingVerification::Unverifiable {
                reason: format!("session {session} has no daemon-reported target to compare"),
            },
        };
    }

    // No session was requested: the daemon-wide active focus is the only
    // remaining source of daemon-reported target evidence.
    match snapshot.active_focus.as_ref() {
        Some(observed) => match compare_target(requested, observed) {
            Ok(app_unavailable) => BindingVerification::Matched {
                observed_target: observed.clone(),
                app_unavailable,
            },
            Err(reason) => BindingVerification::Mismatch {
                reason,
                observed_target: Some(observed.clone()),
            },
        },
        None => BindingVerification::Unverifiable {
            reason: "daemon reports no active focus target to compare".to_owned(),
        },
    }
}

/// Collect the daemon-reported target owned by this specific session,
/// preferring the active interaction over the session's last reported target.
///
/// The daemon-wide `active_focus` is deliberately NOT used here: it can reflect
/// a different session's focus, so comparing it against a named session would
/// report a false match across sessions. When a named session has no target of
/// its own there is no evidence to verify, and the caller reports
/// `unverifiable`.
fn observe_target(entry: &SessionSnapshot) -> Option<&TargetRef> {
    entry
        .active_interaction
        .as_ref()
        .map(|i| &i.target)
        .or(entry.target.as_ref())
}

/// Compare every field the caller supplied with the daemon-reported target.
///
/// Returns `Ok(app_unavailable)`: true when the caller asked for `app` but the
/// daemon carried no application name. Such a request can still be confirmed
/// from stronger evidence (the daemon-reported session plus pid/window handle),
/// so the absence is reported as `app_unavailable` instead of a mismatch. A
/// daemon that *does* name a different app remains a strict mismatch, as does
/// any differing pid or window handle.
fn compare_target(requested: &SessionBinding, observed: &TargetRef) -> Result<bool, String> {
    if let Some(pid) = requested.pid
        && observed.pid != Some(pid)
    {
        return Err(format!(
            "pid mismatch: requested {pid}, daemon reports {:?}",
            observed.pid
        ));
    }
    if let Some(hwnd) = requested.hwnd
        && observed.hwnd != Some(hwnd)
    {
        return Err(format!(
            "window handle mismatch: requested {hwnd}, daemon reports {:?}",
            observed.hwnd
        ));
    }
    match (&requested.app, observed.app.as_deref()) {
        // A different daemon-reported app is a real mismatch.
        (Some(app), Some(observed_app)) if app != observed_app => Err(format!(
            "app mismatch: requested {app}, daemon reports {observed_app:?}"
        )),
        // The daemon omitted the app name: do not treat None as a mismatch,
        // but only confirm the link when stronger evidence was supplied
        // (session and/or pid/window). An `app`-only request has nothing else
        // to verify and must not become a match from flags alone.
        (Some(_), None)
            if requested.session.is_some()
                || requested.pid.is_some()
                || requested.hwnd.is_some() =>
        {
            Ok(true)
        }
        (Some(app), None) => Err(format!(
            "app mismatch: requested {app}, daemon reports no app and no other target field to verify"
        )),
        _ => Ok(false),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatusOptions {
    pub endpoint: String,
    /// True when `--endpoint` was given explicitly: only that endpoint is
    /// trusted, so a daemon found through discovery on another one is ignored.
    pub endpoint_explicit: bool,
    pub http_addr: Option<String>,
    pub json: bool,
    pub session_binding: Option<SessionBinding>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EmitOptions {
    pub endpoint: String,
    pub raw_json: Option<String>,
    pub status: Option<BuddyStatus>,
    pub tool_kind: Option<ToolKind>,
    pub session: Option<String>,
    pub role: BuddyRole,
    pub detail: Option<String>,
    pub progress: Option<f32>,
    pub label: Option<String>,
    /// One-shot `Express` gesture (presentation only).
    pub gesture: Option<BuddyGesture>,
    /// One-shot `Express` speech-bubble text.
    pub say: Option<String>,
    /// Optional lifetime for an `Express` gesture / bubble, in milliseconds.
    pub ttl_ms: Option<u64>,
    /// Screen point the cue is aimed at (`--at X,Y`): the body faces it.
    pub at: Option<(f64, f64)>,
    /// Target window handle (`--hwnd N`).
    pub hwnd: Option<u64>,
}

/// Sub-action of `agent-buddy skin`.
#[derive(Debug, Clone, PartialEq)]
pub enum SkinAction {
    /// List built-in presets, discovered `.skin.json` packs, and installed Codex pets.
    List,
    /// Validate one skin spec (preset, slug, `codex:<id>`, inline JSON, or path).
    Validate { spec: String },
    /// Print the resolved skin spec as JSON, including its provenance.
    Show { spec: String },
    /// Write a starter `agent-buddy.skin.v1` pack to `--output`.
    Init {
        output: String,
        id: String,
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkinOptions {
    pub action: SkinAction,
    pub json: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CliCommand {
    Version,
    Help,
    Manifest,
    Daemon(DaemonOptions),
    Ensure(EnsureOptions),
    Status(StatusOptions),
    Emit(EmitOptions),
    Hide,
    Unhide,
    Quit,
    Skin(SkinOptions),
    Update(update::UpdateOptions),
}

pub fn default_http_addr() -> String {
    agent_buddy_protocol::config_env(ENV_HTTP_ADDR)
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| DEFAULT_HTTP_ADDR.to_owned())
}

/// Pure, testable decision helper for whether `agent-buddy-daemon` should bypass
/// native GUI window/layer initialization and use [`HeadlessRenderer`].
pub fn detect_headless_environment(
    explicit_headless: bool,
    env_headless: bool,
    env_disable: bool,
    has_unix_display: bool,
    is_windows_session_zero: bool,
) -> bool {
    if explicit_headless || env_headless || env_disable || is_windows_session_zero {
        return true;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if !has_unix_display {
            return true;
        }
    }
    let _ = has_unix_display;
    false
}

/// Determines at runtime whether `agent-buddy-daemon` must run in zero-GUI
/// [`HeadlessRenderer`] mode (e.g. `--headless`, `AGENT_BUDDY_HEADLESS=1`,
/// headless Linux Docker/CI without `DISPLAY`/`WAYLAND_DISPLAY`, or Windows
/// non-interactive Session 0 services).
pub fn should_use_headless_renderer(explicit_headless: bool) -> bool {
    let env_headless =
        env_flag_truthy(ENV_HEADLESS) || !sidecarkit::suppression_report("AGENT_BUDDY").allow_ui;
    let env_disable = env_flag_truthy(ENV_DISABLE);
    let has_unix_display = std::env::var("DISPLAY")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
        || std::env::var("WAYLAND_DISPLAY")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);

    #[cfg(windows)]
    let is_windows_session_zero = {
        unsafe extern "system" {
            fn ProcessIdToSessionId(dwProcessId: u32, pSessionId: *mut u32) -> i32;
        }
        let mut session_id = u32::MAX;
        let ok = unsafe { ProcessIdToSessionId(std::process::id(), &mut session_id) != 0 };
        ok && session_id == 0
    };
    #[cfg(not(windows))]
    let is_windows_session_zero = false;

    detect_headless_environment(
        explicit_headless,
        env_headless,
        env_disable,
        has_unix_display,
        is_windows_session_zero,
    )
}

pub fn parse_cli_args<I: IntoIterator<Item = String>>(
    args: I,
    default_to_daemon: bool,
) -> Result<CliCommand, String> {
    let raw: Vec<String> = args.into_iter().skip(1).collect();
    if raw.is_empty() {
        if default_to_daemon {
            return Ok(CliCommand::Daemon(DaemonOptions {
                endpoint: resolve_endpoint(),
                http_addr: default_http_addr(),
                stdio: false,
                headless: false,
                capture_visible: env_flag_truthy("AGENT_BUDDY_CAPTURE_VISIBLE"),
                guardian: env_flag_truthy("AGENT_BUDDY_GUARDIAN"),
                skin: None,
            }));
        }
        return Ok(CliCommand::Help);
    }

    let first = raw[0].as_str();
    let (subcmd, rest) = match first {
        "-V" | "--version" => return Ok(CliCommand::Version),
        "-h" | "--help" | "help" => return Ok(CliCommand::Help),
        "manifest" => return Ok(CliCommand::Manifest),
        "daemon" | "ensure" | "status" | "emit" | "hide" | "unhide" | "quit" | "skin"
        | "update" => (first, &raw[1..]),
        _ if default_to_daemon => ("daemon", &raw[..]),
        other => return Err(format!("unknown subcommand or flag: {other}")),
    };

    match subcmd {
        "daemon" => parse_daemon_opts(rest),
        "ensure" => parse_ensure_opts(rest),
        "status" => parse_status_opts(rest),
        "emit" => parse_emit_opts(rest),
        "hide" => {
            if !rest.is_empty() {
                return Err("hide does not accept arguments".into());
            }
            Ok(CliCommand::Hide)
        }
        "unhide" => {
            if !rest.is_empty() {
                return Err("unhide does not accept arguments".into());
            }
            Ok(CliCommand::Unhide)
        }
        "quit" => {
            if !rest.is_empty() {
                return Err("quit does not accept arguments".into());
            }
            Ok(CliCommand::Quit)
        }
        "skin" => parse_skin_opts(rest),
        "update" => update::parse_update_opts(rest),
        _ => unreachable!(),
    }
}

fn take_opt_val(iter: &mut std::slice::Iter<'_, String>, flag: &str) -> Result<String, String> {
    iter.next()
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_daemon_opts(args: &[String]) -> Result<CliCommand, String> {
    let mut opts = DaemonOptions {
        endpoint: resolve_endpoint(),
        http_addr: default_http_addr(),
        stdio: false,
        headless: false,
        capture_visible: env_flag_truthy("AGENT_BUDDY_CAPTURE_VISIBLE"),
        guardian: env_flag_truthy("AGENT_BUDDY_GUARDIAN"),
        skin: None,
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-V" | "--version" => return Ok(CliCommand::Version),
            "-h" | "--help" => return Ok(CliCommand::Help),
            "--stdio" => opts.stdio = true,
            "--headless" => opts.headless = true,
            "--capture-visible" => opts.capture_visible = true,
            "--guardian" => opts.guardian = true,
            "--no-guardian" => opts.guardian = false,
            "--endpoint" => {
                opts.endpoint =
                    agent_buddy_protocol::expand_tilde(&take_opt_val(&mut iter, "--endpoint")?)
            }
            "--http-addr" => opts.http_addr = take_opt_val(&mut iter, "--http-addr")?,
            "--skin" => opts.skin = Some(take_opt_val(&mut iter, "--skin")?),
            other => {
                if let Some(v) = other.strip_prefix("--endpoint=") {
                    opts.endpoint = agent_buddy_protocol::expand_tilde(v);
                } else if let Some(v) = other.strip_prefix("--http-addr=") {
                    opts.http_addr = v.to_owned();
                } else if let Some(v) = other.strip_prefix("--skin=") {
                    opts.skin = Some(v.to_owned());
                } else {
                    return Err(format!("unknown argument for daemon: {other}"));
                }
            }
        }
    }
    Ok(CliCommand::Daemon(opts))
}

fn parse_ensure_opts(args: &[String]) -> Result<CliCommand, String> {
    let (endpoint, explicit) = resolve_endpoint_with_source();
    parse_ensure_opts_from(args, endpoint, explicit)
}

/// Core of [`parse_ensure_opts`] with an injected endpoint source so tests can
/// exercise env-configured endpoints without mutating process environment.
fn parse_ensure_opts_from(
    args: &[String],
    resolved_endpoint: String,
    endpoint_from_env: bool,
) -> Result<CliCommand, String> {
    // An endpoint set through AGENT_BUDDY_ENDPOINT (or its legacy spelling) is
    // authoritative, just like --endpoint: no cross-endpoint discovery fallback.
    let mut opts = EnsureOptions {
        endpoint: resolved_endpoint,
        endpoint_explicit: endpoint_from_env,
        http_addr: default_http_addr(),
        skin: None,
        capture_visible: env_flag_truthy("AGENT_BUDDY_CAPTURE_VISIBLE"),
        guardian: true,
        json: false,
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliCommand::Help),
            "--json" => opts.json = true,
            "--capture-visible" => opts.capture_visible = true,
            "--guardian" => opts.guardian = true,
            "--no-guardian" => opts.guardian = false,
            "--endpoint" => {
                opts.endpoint =
                    agent_buddy_protocol::expand_tilde(&take_opt_val(&mut iter, "--endpoint")?);
                opts.endpoint_explicit = true;
            }
            "--http-addr" => opts.http_addr = take_opt_val(&mut iter, "--http-addr")?,
            "--skin" => opts.skin = Some(take_opt_val(&mut iter, "--skin")?),
            other => {
                if let Some(v) = other.strip_prefix("--endpoint=") {
                    opts.endpoint = agent_buddy_protocol::expand_tilde(v);
                    opts.endpoint_explicit = true;
                } else if let Some(v) = other.strip_prefix("--http-addr=") {
                    opts.http_addr = v.to_owned();
                } else if let Some(v) = other.strip_prefix("--skin=") {
                    opts.skin = Some(v.to_owned());
                } else {
                    return Err(format!("unknown argument for ensure: {other}"));
                }
            }
        }
    }
    Ok(CliCommand::Ensure(opts))
}

/// Parse an unsigned id given as a decimal or `0x`-prefixed hexadecimal value.
fn parse_id(value: &str, flag: &str) -> Result<u64, String> {
    let trimmed = value.trim();
    let parsed = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16)
    } else {
        trimmed.parse::<u64>()
    };
    parsed.map_err(|_| format!("invalid {flag} id: {value}"))
}

/// Parse a target numeric id that must fit in `u32`, rejecting overflow instead
/// of silently truncating (e.g. `4294967297` must not become `1`).
fn parse_u32_id(value: &str, flag: &str) -> Result<u32, String> {
    let parsed = parse_id(value, flag)?;
    u32::try_from(parsed)
        .map_err(|_| format!("invalid {flag} id: {value} (must be <= {})", u32::MAX))
}

/// Accumulate `--target` key=value pairs into a [`SessionBinding`].
fn apply_binding_pair(binding: &mut SessionBinding, pair: &str) -> Result<(), String> {
    let (key, value) = pair
        .split_once('=')
        .ok_or_else(|| format!("invalid --target pair: {pair} (expected key=value)"))?;
    match key {
        "session" => binding.session = Some(value.to_owned()),
        "pid" => binding.pid = Some(parse_u32_id(value, "pid")?),
        "hwnd" | "window_id" => binding.hwnd = Some(parse_id(value, "hwnd")?),
        "app" => binding.app = Some(value.to_owned()),
        other => {
            return Err(format!(
                "unknown --target key: {other}; valid keys: session, pid, hwnd, app"
            ));
        }
    }
    Ok(())
}

fn parse_status_opts(args: &[String]) -> Result<CliCommand, String> {
    let (endpoint, explicit) = resolve_endpoint_with_source();
    parse_status_opts_from(args, endpoint, explicit)
}

/// Core of [`parse_status_opts`] with an injected endpoint source so tests can
/// exercise env-configured endpoints without mutating process environment.
fn parse_status_opts_from(
    args: &[String],
    resolved_endpoint: String,
    endpoint_from_env: bool,
) -> Result<CliCommand, String> {
    // An endpoint set through AGENT_BUDDY_ENDPOINT (or its legacy spelling) is
    // authoritative, just like --endpoint: no cross-endpoint discovery fallback.
    let mut opts = StatusOptions {
        endpoint: resolved_endpoint,
        endpoint_explicit: endpoint_from_env,
        http_addr: None,
        json: false,
        session_binding: None,
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliCommand::Help),
            "--json" => opts.json = true,
            "--endpoint" => {
                opts.endpoint =
                    agent_buddy_protocol::expand_tilde(&take_opt_val(&mut iter, "--endpoint")?);
                opts.endpoint_explicit = true;
            }
            "--http-addr" => opts.http_addr = Some(take_opt_val(&mut iter, "--http-addr")?),
            "--target" => {
                let spec = take_opt_val(&mut iter, "--target")?;
                let mut binding = SessionBinding::default();
                for pair in spec.split(',') {
                    apply_binding_pair(&mut binding, pair)?;
                }
                opts.session_binding = Some(binding);
            }
            other => {
                if let Some(v) = other.strip_prefix("--endpoint=") {
                    opts.endpoint = agent_buddy_protocol::expand_tilde(v);
                    opts.endpoint_explicit = true;
                } else if let Some(v) = other.strip_prefix("--http-addr=") {
                    opts.http_addr = Some(v.to_owned());
                } else if let Some(v) = other.strip_prefix("--target=") {
                    let mut binding = SessionBinding::default();
                    for pair in v.split(',') {
                        apply_binding_pair(&mut binding, pair)?;
                    }
                    opts.session_binding = Some(binding);
                } else {
                    return Err(format!("unknown argument for status: {other}"));
                }
            }
        }
    }
    Ok(CliCommand::Status(opts))
}

fn parse_emit_opts(args: &[String]) -> Result<CliCommand, String> {
    let mut opts = EmitOptions {
        endpoint: resolve_endpoint(),
        raw_json: None,
        status: None,
        tool_kind: None,
        session: None,
        role: BuddyRole::Lead,
        detail: None,
        progress: None,
        label: None,
        gesture: None,
        say: None,
        ttl_ms: None,
        at: None,
        hwnd: None,
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliCommand::Help),
            "--endpoint" => {
                opts.endpoint =
                    agent_buddy_protocol::expand_tilde(&take_opt_val(&mut iter, "--endpoint")?)
            }
            "--json" => opts.raw_json = Some(take_opt_val(&mut iter, "--json")?),
            "--tool-kind" => {
                opts.tool_kind = Some(take_opt_val(&mut iter, "--tool-kind")?.parse()?);
            }
            "--status" => {
                let val = take_opt_val(&mut iter, "--status")?;
                opts.status = Some(val.parse::<BuddyStatus>()?);
            }
            "--session" => opts.session = Some(take_opt_val(&mut iter, "--session")?),
            "--role" => {
                let val = take_opt_val(&mut iter, "--role")?;
                opts.role = val.parse::<BuddyRole>()?;
            }
            "--detail" => opts.detail = Some(take_opt_val(&mut iter, "--detail")?),
            "--progress" => {
                let val = take_opt_val(&mut iter, "--progress")?;
                let p = val
                    .parse::<f32>()
                    .map_err(|_| format!("invalid --progress float: {val}"))?;
                opts.progress = Some(p.clamp(0.0, 1.0));
            }
            "--label" => opts.label = Some(take_opt_val(&mut iter, "--label")?),
            "--gesture" => {
                let val = take_opt_val(&mut iter, "--gesture")?;
                opts.gesture = Some(val.parse::<BuddyGesture>()?);
            }
            "--action" => {
                let val = take_opt_val(&mut iter, "--action")?;
                opts.gesture = Some(agent_buddy_protocol::gesture_for_action(&val).ok_or_else(
                    || {
                        format!(
                            "unknown --action {val}; run `agent-buddy manifest` for the verb table"
                        )
                    },
                )?);
            }
            "--say" => opts.say = Some(take_opt_val(&mut iter, "--say")?),
            "--at" => {
                let val = take_opt_val(&mut iter, "--at")?;
                opts.at = Some(parse_point(&val)?);
            }
            "--hwnd" => {
                let val = take_opt_val(&mut iter, "--hwnd")?;
                opts.hwnd = Some(val.parse().map_err(|_| format!("invalid --hwnd: {val}"))?);
            }
            "--ttl-ms" => {
                let val = take_opt_val(&mut iter, "--ttl-ms")?;
                opts.ttl_ms = Some(
                    val.parse::<u64>()
                        .map_err(|_| format!("invalid --ttl-ms integer: {val}"))?,
                );
            }
            other => {
                if let Some(v) = other.strip_prefix("--endpoint=") {
                    opts.endpoint = agent_buddy_protocol::expand_tilde(v);
                } else if let Some(v) = other.strip_prefix("--json=") {
                    opts.raw_json = Some(v.to_owned());
                } else if let Some(v) = other.strip_prefix("--status=") {
                    opts.status = Some(v.parse::<BuddyStatus>()?);
                } else if let Some(v) = other.strip_prefix("--tool-kind=") {
                    opts.tool_kind = Some(v.parse()?);
                } else if let Some(v) = other.strip_prefix("--session=") {
                    opts.session = Some(v.to_owned());
                } else if let Some(v) = other.strip_prefix("--role=") {
                    opts.role = v.parse::<BuddyRole>()?;
                } else if let Some(v) = other.strip_prefix("--detail=") {
                    opts.detail = Some(v.to_owned());
                } else if let Some(v) = other.strip_prefix("--progress=") {
                    let p = v
                        .parse::<f32>()
                        .map_err(|_| format!("invalid --progress float: {v}"))?;
                    opts.progress = Some(p.clamp(0.0, 1.0));
                } else if let Some(v) = other.strip_prefix("--label=") {
                    opts.label = Some(v.to_owned());
                } else if let Some(v) = other.strip_prefix("--gesture=") {
                    opts.gesture = Some(v.parse::<BuddyGesture>()?);
                } else if let Some(v) = other.strip_prefix("--say=") {
                    opts.say = Some(v.to_owned());
                } else if let Some(v) = other.strip_prefix("--ttl-ms=") {
                    opts.ttl_ms = Some(
                        v.parse::<u64>()
                            .map_err(|_| format!("invalid --ttl-ms integer: {v}"))?,
                    );
                } else {
                    return Err(format!("unknown argument for emit: {other}"));
                }
            }
        }
    }
    let has_express = opts.gesture.is_some() || opts.say.is_some();
    if opts.tool_kind.is_some()
        && (opts.raw_json.is_some()
            || has_express
            || opts.session.as_deref().is_none_or(|s| s.trim().is_empty())
            || !matches!(opts.status, Some(BuddyStatus::Busy | BuddyStatus::Search)))
    {
        return Err("--tool-kind requires --session and --status busy or search alone".into());
    }
    if opts.raw_json.is_none() && !has_express && (opts.status.is_none() || opts.session.is_none())
    {
        return Err(
            "emit requires --json <FRAME>, --status <STATUS> --session <ID>, or --session <ID> with --gesture/--say".into(),
        );
    }
    if has_express && opts.session.is_none() {
        return Err("emit --gesture/--say requires --session <ID>".into());
    }
    Ok(CliCommand::Emit(opts))
}

fn parse_skin_opts(args: &[String]) -> Result<CliCommand, String> {
    let mut json = false;
    let mut positional: Vec<String> = Vec::new();
    let mut output: Option<String> = None;
    let mut id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliCommand::Help),
            "--json" => json = true,
            "list" | "validate" | "show" | "init" if positional.is_empty() => {
                positional.push(arg.clone())
            }
            "--output" => output = Some(take_opt_val(&mut iter, "--output")?),
            "--id" => id = Some(take_opt_val(&mut iter, "--id")?),
            "--name" => name = Some(take_opt_val(&mut iter, "--name")?),
            other => {
                if let Some(v) = other.strip_prefix("--output=") {
                    output = Some(v.to_owned());
                } else if let Some(v) = other.strip_prefix("--id=") {
                    id = Some(v.to_owned());
                } else if let Some(v) = other.strip_prefix("--name=") {
                    name = Some(v.to_owned());
                } else if other.starts_with('-') {
                    return Err(format!("unknown argument for skin: {other}"));
                } else {
                    positional.push(other.to_owned());
                }
            }
        }
    }
    let verb = positional.first().map(String::as_str).unwrap_or("list");
    let action = match verb {
        "list" => SkinAction::List,
        "validate" => SkinAction::Validate {
            spec: positional
                .get(1)
                .cloned()
                .ok_or_else(|| "skin validate requires <SPEC>".to_owned())?,
        },
        "show" => SkinAction::Show {
            spec: positional
                .get(1)
                .cloned()
                .ok_or_else(|| "skin show requires <SPEC>".to_owned())?,
        },
        "init" => SkinAction::Init {
            output: output.ok_or_else(|| "skin init requires --output <PATH>".to_owned())?,
            id: id.unwrap_or_else(|| "studio.my-agent".to_owned()),
            name: name.unwrap_or_else(|| "My Agent".to_owned()),
        },
        other => {
            return Err(format!(
                "unknown skin subcommand: {other}; valid values: list, validate, show, init"
            ));
        }
    };
    Ok(CliCommand::Skin(SkinOptions { action, json }))
}

fn parse_point(val: &str) -> Result<(f64, f64), String> {
    let (x, y) = val
        .split_once(',')
        .ok_or_else(|| format!("invalid --at {val}; expected X,Y"))?;
    let parse = |v: &str| {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("invalid --at {val}; expected X,Y"))
    };
    Ok((parse(x)?, parse(y)?))
}

/// Build the optional aim target of an `Express` cue from `--at` / `--hwnd`.
fn express_target(opts: &EmitOptions) -> Option<agent_buddy_protocol::TargetRef> {
    if opts.at.is_none() && opts.hwnd.is_none() {
        return None;
    }
    Some(agent_buddy_protocol::TargetRef {
        hwnd: opts.hwnd,
        rect: opts.at.map(|(x, y)| agent_buddy_protocol::ScreenRect {
            x,
            y,
            width: 0.0,
            height: 0.0,
        }),
        ..Default::default()
    })
}

pub fn manifest_json() -> serde_json::Value {
    json!({
        "schema_version": 1,
        // Canonical companion identity required by Core's `components status` /
        // `components ensure dcc-buddy` contract probe. Crate, SDK and package
        // names intentionally stay `agent-buddy` for backward compatibility.
        "name": "dcc-buddy",
        "display_name": "DCC Buddy",
        "version": DAEMON_VERSION,
        "protocol_version": PROTOCOL_VERSION,
        "daemon": {
            "binary": "dcc-buddy-daemon",
            "default_endpoint": DEFAULT_ENDPOINT,
        },
        "enums": {
            "status": BuddyStatus::value_names(),
            "tool_kind": [ToolKind::Mcp, ToolKind::Cua],
            "role": BuddyRole::value_names(),
            "gesture": BuddyGesture::value_names(),
        },
        "actions": agent_buddy_protocol::SEMANTIC_ACTIONS
            .iter()
            .map(|(verb, gesture)| (verb.to_string(), json!(gesture.as_str())))
            .collect::<serde_json::Map<String, serde_json::Value>>(),
        "session_binding": {
            "status_flag": "--target",
            "json_field": "session_binding",
            "verification_field": "binding_verification",
            "target_fields": ["session", "pid", "hwnd", "app"],
            "verification_results": ["not_requested", "matched", "mismatch", "unverifiable"],
            "match_semantics": {
                "source": "daemon snapshot target only; query flags are never treated as a match on their own",
                "missing_app": "when app is requested but the daemon reports no application name, a match on session + pid + hwnd still succeeds and the matched result carries app_unavailable: true",
                "mismatch": "any daemon-reported pid/hwnd/app that differs from the request is a mismatch"
            },
        }
    })
}

pub fn run_cli(bin_name: &str, default_to_daemon: bool) -> i32 {
    // AppKit needs the main thread. The optional macOS exact-window renderer
    // is a private worker of ExecutionFrame, not an agent-facing IPC command.
    #[cfg(target_os = "macos")]
    if std::env::args().nth(1).as_deref() == Some("__macos-execution-frame") {
        return renderer::macos_frame::run_renderer(&std::env::args().skip(2).collect::<Vec<_>>());
    }
    if std::env::args().nth(1).as_deref() == Some(update::WORKER_ARG) {
        return update::run_update_check_worker();
    }
    let cmd = match parse_cli_args(std::env::args(), default_to_daemon) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("error: {err}");
            return 2;
        }
    };

    match cmd {
        CliCommand::Version => {
            println!("{bin_name} {DAEMON_VERSION}");
            0
        }
        CliCommand::Help => {
            print_help(bin_name);
            0
        }
        CliCommand::Manifest => {
            let pretty =
                serde_json::to_string_pretty(&manifest_json()).unwrap_or_else(|_| "{}".into());
            println!("{pretty}");
            0
        }
        CliCommand::Status(opts) => {
            update::maybe_spawn_background_check();
            run_status(opts)
        }
        CliCommand::Ensure(opts) => {
            update::maybe_spawn_background_check();
            let code = run_ensure(opts);
            update::emit_cached_update_hint_stderr(DAEMON_VERSION);
            code
        }
        CliCommand::Emit(opts) => run_emit(opts),
        CliCommand::Hide => run_hide(false),
        CliCommand::Unhide => run_unhide(false),
        CliCommand::Quit => run_quit(false),
        CliCommand::Skin(opts) => {
            update::maybe_spawn_background_check();
            let code = run_skin(opts);
            update::emit_cached_update_hint_stderr(DAEMON_VERSION);
            code
        }
        CliCommand::Update(opts) => update::run_update(opts),
        CliCommand::Daemon(opts) => {
            if opts.stdio {
                let _lease = if should_use_headless_renderer(opts.headless) {
                    None
                } else {
                    if let Some(owner) =
                        live_desktop_owner(&agent_buddy_protocol::resolve_runtime_dir())
                    {
                        eprintln!(
                            "{bin_name}: desktop companion already running at {} (pid {}); submit events there",
                            owner.endpoint, owner.pong.pid
                        );
                        return 1;
                    }
                    match DesktopLease::acquire(
                        Owner::Worker,
                        &agent_buddy_protocol::resolve_runtime_dir(),
                    ) {
                        Ok(lease) => Some(lease),
                        Err(err) => {
                            eprintln!("{bin_name}: desktop companion is unavailable: {err}");
                            return 1;
                        }
                    }
                };
                let renderer: Arc<dyn OverlayRenderer> =
                    if should_use_headless_renderer(opts.headless) {
                        Arc::new(HeadlessRenderer::new())
                    } else {
                        Arc::new(NativeOverlayRenderer::with_options(
                            opts.skin.as_deref(),
                            opts.capture_visible,
                        ))
                    };
                if let Err(err) = run_stdio_loop(DaemonCore::for_desktop(renderer)) {
                    eprintln!("{bin_name}: stdio loop error: {err}");
                    return 1;
                }
                return 0;
            }
            if opts.endpoint.is_empty() || opts.endpoint.contains("://") {
                eprintln!(
                    "{bin_name}: --endpoint must be a native pipe or Unix socket path, not a URL"
                );
                return 2;
            }
            if opts.guardian {
                return run_guardian_supervisor(opts, bin_name);
            }
            run_daemon(opts, bin_name)
        }
    }
}

fn print_help(bin_name: &str) {
    println!(
        "DCC Buddy ({bin_name} {DAEMON_VERSION})\n\n\
        USAGE:\n    \
        {bin_name} daemon [--endpoint <PATH>] [--http-addr <ADDR>] [--stdio] [--headless] [--capture-visible] [--guardian] [--skin <SPEC>]\n    \
        {bin_name} ensure [--endpoint <PATH>] [--http-addr <ADDR>] [--capture-visible] [--no-guardian] [--skin <SPEC>] [--json]\n    \
        {bin_name} status [--endpoint <PATH>] [--http-addr <ADDR>] [--target <KEY=VALUE,...>] [--json]\n    \
        {bin_name} emit [--endpoint <PATH>] (--json <FRAME> | --status <STATUS> --session <ID> [--role <ROLE>] [--detail <TEXT>] [--progress <0..1>] [--label <LABEL>] [--tool-kind mcp|cua])\n    \
        {bin_name} emit --session <ID> (--gesture <GESTURE> | --action <VERB> | --say <TEXT>) [--at <X,Y>] [--hwnd <N>] [--ttl-ms <MS>]\n    \
        {bin_name} hide | unhide | quit\n    \
        {bin_name} skin list [--json]\n    \
        {bin_name} skin validate <SPEC> [--json]\n    \
        {bin_name} skin show <SPEC> [--json]\n    \
        {bin_name} skin init --output <PATH> [--id <ID>] [--name <NAME>]\n    \
        {bin_name} update [check | apply] [--json]\n    \
        {bin_name} update [--check | --apply] [--json]\n    \
        {bin_name} update policy [show | set <ask|auto|off> [--yes]] [--json]\n    \
        {bin_name} manifest\n    \
        {bin_name} --version\n\n\
        ENUMS (also available via `{bin_name} manifest`):\n    \
        --status <STATUS>: {statuses}\n    \
        --tool-kind mcp|cua marks confirmed active busy/search work for the personal companion\n    \
        --role <ROLE>:    {roles}\n    \
        --gesture <GESTURE>: {gestures}\n\n\
        SESSION BINDING:\n    \
        status --target session=<ID>,pid=<PID>,hwnd=<HEX_OR_DEC>,app=<NAME> asks the daemon to\n    \
        verify the companion observes the given CUA host target. `status --json` echoes the\n    \
        request as session_binding and reports the daemon-derived result in binding_verification\n    \
        (not_requested | matched | mismatch | unverifiable); only matched confirms the link.\n    \
        A request is never treated as matched from flags alone; an unreachable daemon yields\n    \
        unverifiable. Each supplied field is compared strictly against the daemon-reported target;\n    \
        if `app` is given but the daemon reports no application name, verification falls back to the\n    \
        daemon-reported session + pid + hwnd and the JSON result carries app_unavailable: true. A\n    \
        daemon that names a different app, or any differing pid/hwnd, remains a mismatch. An\n    \
        `app`-only query with no daemon app name and no other field is a mismatch, never a match\n    \
        from flags alone.\n    \
        hwnd accepts `0x`-prefixed hex or decimal; pid must be <= 4294967295.\n    \
        Invalid enum values list these candidates.\n\n\
        CONFIGURATION:\n    \
        AGENT_BUDDY_ENDPOINT (native pipe or Unix socket), AGENT_BUDDY_HTTP_ADDR (read-only HTTP),\n    \
        AGENT_BUDDY_HEADLESS, AGENT_BUDDY_DISABLE, AGENT_BUDDY_SKIN. Nonempty AGENT_BUDDY_* values\n    \
        take precedence for shared settings. Windows defaults to a personal portrait for\n    \
        DCC_BUDDY_PROFILE=classic|fold|chick. Explicit skins and styles take priority.\n    \
        DCC_BUDDY_CHICK_BODY=classic|active selects the built-in chick silhouette.\n    \
        DCC_BUDDY_PORTRAIT=0 restores pets. Set 1 or auto for portraits. Use --headless for no overlay.\n    \
        DCC_BUDDY_REDUCED_MOTION=1 keeps PNG bodies still. Wire protocol v2 is unchanged.",
        statuses = BuddyStatus::value_names().join(", "),
        roles = BuddyRole::value_names().join(", "),
        gestures = BuddyGesture::value_names().join(", "),
    );
}

const USER_HIDE_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1_000;

fn user_hide_marker_path() -> std::path::PathBuf {
    agent_buddy_protocol::resolve_runtime_dir().join("buddy-overlay-hidden.json")
}

fn print_control_result(json_output: bool, value: serde_json::Value, message: &str) -> i32 {
    if json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into())
        );
    } else if value.get("ok").and_then(|v| v.as_bool()) == Some(true) {
        println!("{message}");
    } else if let Some(error) = value.get("error").and_then(|v| v.as_str()) {
        eprintln!("error: {error}");
    }
    if value.get("ok").and_then(|v| v.as_bool()) == Some(true) {
        0
    } else {
        1
    }
}

fn is_session_active(session: &agent_buddy_protocol::SessionSnapshot) -> bool {
    matches!(
        session.status,
        BuddyStatus::Capture
            | BuddyStatus::Search
            | BuddyStatus::Busy
            | BuddyStatus::Waiting
            | BuddyStatus::Connecting
    ) || session.active_interaction.is_some()
}

pub(crate) fn is_guardian_lock_held(endpoint: &str) -> bool {
    let lock_path = crate::ipc::guardian_lock_path_for_endpoint(endpoint);
    if !lock_path.exists() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(false)
            .share_mode(0)
            .open(&lock_path)
            .is_err()
    }
    #[cfg(not(windows))]
    {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(false)
            .open(&lock_path)
        {
            Ok(file) => file.try_lock().is_err(),
            Err(_) => false,
        }
    }
}

/// Wait for the recorded daemon PID (and its guardian lock, if present) to exit
/// without terminating any process. Returns a retryable timeout error on expiry.
pub(crate) fn wait_for_daemon_exit(
    pid: u32,
    endpoint: &str,
    timeout: Duration,
) -> Result<(), String> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let daemon_alive = pid != 0 && crate::reducer::is_process_alive(pid);
        let guardian_alive = is_guardian_lock_held(endpoint);
        if !daemon_alive && !guardian_alive {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err("shutdown_timeout".to_owned());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn run_hide(json_output: bool) -> i32 {
    let client = BuddyClient::try_connect_admin(resolve_endpoint());
    if !client.is_connected() {
        return print_control_result(
            json_output,
            json!({
                "ok": false, "hidden": false, "error": "agent-buddy-daemon is not running"
            }),
            "DCC Buddy daemon is not running.",
        );
    }
    let Some(ack) = client.hide_overlay(USER_HIDE_TTL_MS, Duration::from_millis(500)) else {
        return print_control_result(
            json_output,
            json!({
                "ok": false, "hidden": false,
                "error": "timed out waiting for overlay hide confirmation; run `agent-buddy unhide` if the overlay became hidden"
            }),
            "DCC Buddy could not confirm overlay hide; run `agent-buddy unhide` if it became hidden.",
        );
    };
    if !ack.ok || !ack.hidden {
        return print_control_result(
            json_output,
            json!({
                "ok": false, "hidden": false, "error": "daemon did not confirm overlay hide",
                "elapsed_ms": ack.elapsed_ms
            }),
            "DCC Buddy could not hide the overlay.",
        );
    }
    let marker = user_hide_marker_path();
    let persisted = json!({"schema": 1, "token": ack.token, "hidden": true});
    if let Some(parent) = marker.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(err) = fs::write(&marker, format!("{}\n", persisted)) {
        let _ = client.unhide_overlay(ack.token, Duration::from_millis(500));
        return print_control_result(
            json_output,
            json!({
                "ok": false, "hidden": false, "error": format!("failed to persist hide state: {err}")
            }),
            "DCC Buddy could not persist its hidden state.",
        );
    }
    print_control_result(
        json_output,
        json!({"ok": true, "schema": 1, "token": ack.token, "hidden": true}),
        "DCC Buddy overlay hidden. Background work is unchanged.",
    )
}

fn run_unhide(json_output: bool) -> i32 {
    let marker = user_hide_marker_path();
    let client = BuddyClient::try_connect_admin(resolve_endpoint());
    let token = match fs::read_to_string(&marker) {
        Ok(raw) => {
            let parsed = serde_json::from_str::<serde_json::Value>(&raw)
                .ok()
                .and_then(|v| v.get("token").and_then(|t| t.as_u64()));
            let Some(token) = parsed else {
                let _ = fs::remove_file(&marker);
                return print_control_result(
                    json_output,
                    json!({
                        "ok": false, "hidden": true, "error": "hide state is invalid; restart the daemon to restore visibility"
                    }),
                    "DCC Buddy hide state is invalid.",
                );
            };
            token
        }
        Err(_) => {
            if !client.is_connected() {
                return print_control_result(
                    json_output,
                    json!({
                        "ok": true, "hidden": false, "already_visible": true
                    }),
                    "DCC Buddy overlay is already visible.",
                );
            }
            // Also recover if a previous Hide timed out after the daemon applied it.
            match client.unhide_overlay(0, Duration::from_millis(500)) {
                Some(ack) if ack.ok && !ack.hidden => {
                    return print_control_result(
                        json_output,
                        json!({"ok": true, "hidden": false}),
                        "DCC Buddy overlay is visible.",
                    );
                }
                _ => {
                    return print_control_result(
                        json_output,
                        json!({
                            "ok": false, "hidden": true, "error": "daemon did not confirm overlay restore"
                        }),
                        "DCC Buddy could not restore the overlay.",
                    );
                }
            }
        }
    };
    if !client.is_connected() {
        return print_control_result(
            json_output,
            json!({
                "ok": false, "hidden": true, "error": "agent-buddy-daemon is not running"
            }),
            "DCC Buddy daemon is not running.",
        );
    }
    match client.unhide_overlay(token, Duration::from_millis(500)) {
        Some(ack) if ack.ok && !ack.hidden => {}
        _ => {
            return print_control_result(
                json_output,
                json!({
                    "ok": false, "hidden": true, "error": "daemon did not confirm overlay restore"
                }),
                "DCC Buddy could not restore the overlay.",
            );
        }
    }
    let _ = fs::remove_file(&marker);
    print_control_result(
        json_output,
        json!({"ok": true, "hidden": false}),
        "DCC Buddy overlay restored.",
    )
}

fn run_quit(json_output: bool) -> i32 {
    let endpoint = resolve_endpoint();
    let client = BuddyClient::try_connect_admin(endpoint.clone());
    if !client.is_connected() {
        return print_control_result(
            json_output,
            json!({
                "ok": true, "stopped": false, "already_stopped": true
            }),
            "DCC Buddy daemon is already stopped.",
        );
    }
    let Some(ack) = client.query_ack(None, Duration::from_millis(300)) else {
        return print_control_result(
            json_output,
            json!({
                "ok": false, "stopped": false,
                "error": "could not query daemon activity before quitting; retry shortly",
                "reason": "query_failed"
            }),
            "DCC Buddy could not verify whether work is active. Retry shortly.",
        );
    };
    if ack.has_active_work || ack.snapshot.sessions.iter().any(is_session_active) {
        return print_control_result(
            json_output,
            json!({
                "ok": false, "stopped": false, "error": "active work is in progress",
                "reason": "active_work"
            }),
            "DCC Buddy is busy. Finish or cancel active work before quitting.",
        );
    }
    let Some(quit_ack) = client.quit_if_idle(Duration::from_millis(1_500)) else {
        return print_control_result(
            json_output,
            json!({
                "ok": false, "stopped": false,
                "error": "running agent-buddy-daemon did not accept the graceful quit request (it may predate this CLI); stop or restart it manually and retry"
            }),
            "The running DCC Buddy daemon did not accept graceful quit (it may predate this CLI). Stop or restart it manually, then retry.",
        );
    };
    if !quit_ack.ok {
        let reason = quit_ack.reason.unwrap_or_else(|| "quit_refused".to_owned());
        let (error, message) = if reason == "active_work" {
            (
                "active work is in progress",
                "DCC Buddy is busy. Finish or cancel active work before quitting.",
            )
        } else {
            (
                "daemon did not accept graceful quit",
                "DCC Buddy did not accept a graceful quit request.",
            )
        };
        return print_control_result(
            json_output,
            json!({
                "ok": false, "stopped": false, "error": error, "reason": reason
            }),
            message,
        );
    }
    let pid = if quit_ack.pid != 0 {
        quit_ack.pid
    } else {
        probe_daemon(&endpoint).map(|p| p.pid).unwrap_or(0)
    };
    match wait_for_daemon_exit(pid, &endpoint, Duration::from_millis(5_000)) {
        Ok(()) => print_control_result(
            json_output,
            json!({"ok": true, "stopped": true}),
            "DCC Buddy quit cleanly.",
        ),
        Err(reason) => print_control_result(
            json_output,
            json!({
                "ok": false, "stopped": false, "error": "quit requested but daemon is still running",
                "reason": reason
            }),
            "DCC Buddy quit is still in progress. Retry after the graceful shutdown window.",
        ),
    }
}

fn run_stdio_loop(core: Arc<DaemonCore>) -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match core.handle_jsonl(&line) {
            Ok(Some(resp)) => {
                stdout.write_all(resp.as_bytes())?;
                stdout.flush()?;
            }
            Ok(None) => {}
            Err(err) => {
                eprintln!("agent-buddy-daemon: invalid frame: {err}");
            }
        }
    }
    Ok(())
}

/// A live companion found through the local discovery files.
struct DiscoveredDaemon {
    endpoint: String,
    pong: PongAck,
}

/// Probe a single endpoint and return its `Ping` acknowledgement only when a
/// real, protocol-compatible daemon answers. A successful local pipe/socket
/// connect is not enough, and `BuddyClient::ping` does not check the version:
/// stale or captured endpoints and incompatible processes must not be reported
/// as a running companion.
fn probe_daemon(endpoint: &str) -> Option<PongAck> {
    let client = BuddyClient::try_connect_to(endpoint);
    if !client.is_connected() {
        return None;
    }
    client
        .ping(Duration::from_millis(200))
        .filter(is_compatible_pong)
}

/// A `Pong` counts only when the responder speaks our wire protocol version.
fn is_compatible_pong(pong: &PongAck) -> bool {
    pong.protocol_version == PROTOCOL_VERSION
}

/// Locate a reachable companion daemon for `configured_endpoint` in a given
/// discovery directory.
///
/// The configured endpoint is always probed first. Discovery files are consulted
/// only when `allow_discovery` is true: that is the case for the default
/// endpoint (where `dcc-cua` may have started the companion on a different pipe
/// or socket) and never for an explicit `--endpoint` or an endpoint set through
/// the environment, which keep their original connect/start semantics. Every
/// discovered endpoint is verified with a compatible v2 `Ping` before being
/// returned, so file contents alone are never trusted.
fn discover_reachable_daemon_in(
    discovery_dir: &std::path::Path,
    configured_endpoint: &str,
    allow_discovery: bool,
) -> Option<DiscoveredDaemon> {
    if let Some(pong) = probe_daemon(configured_endpoint) {
        return Some(DiscoveredDaemon {
            endpoint: configured_endpoint.to_owned(),
            pong,
        });
    }
    if allow_discovery {
        for endpoint in crate::http::discovered_endpoints_in(discovery_dir, configured_endpoint) {
            if let Some(pong) = probe_daemon(&endpoint) {
                return Some(DiscoveredDaemon { endpoint, pong });
            }
        }
    }
    None
}

fn live_desktop_owner(dir: &std::path::Path) -> Option<DiscoveredDaemon> {
    // Also recognize pre-singleton companions during a rolling upgrade.
    let endpoints = public_endpoints();
    endpoints
        .iter()
        .chain(crate::http::desktop_endpoints_in(dir).iter())
        .find_map(|endpoint| {
            probe_daemon(endpoint).map(|pong| DiscoveredDaemon {
                endpoint: endpoint.clone(),
                pong,
            })
        })
}

fn report_adoption(opts: &EnsureOptions, found: &DiscoveredDaemon) -> i32 {
    if opts.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "running": true,
                "adopted": true,
                "discovered": found.endpoint != opts.endpoint,
                "pid": found.pong.pid,
                "version": found.pong.version,
                "http_addr": found.pong.http_addr,
                "endpoint": found.endpoint,
            }))
            .unwrap()
        );
    }
    0
}

fn report_endpoint_conflict(opts: &EnsureOptions, owner: &DiscoveredDaemon) -> i32 {
    if opts.json {
        println!(
            "{}",
            json!({"running":false,"error":"desktop_endpoint_conflict","endpoint":opts.endpoint,
            "owner_endpoint":owner.endpoint,"owner_pid":owner.pong.pid})
        );
    } else {
        eprintln!(
            "desktop companion already running at {} (pid {}); requested endpoint {}",
            owner.endpoint, owner.pong.pid, opts.endpoint
        );
    }
    1
}

fn compare_daemon_versions(local: &str, running: &str) -> Option<std::cmp::Ordering> {
    let local = semver::Version::parse(local.trim()).ok()?;
    let running = semver::Version::parse(running.trim()).ok()?;
    Some(local.cmp(&running))
}

fn newer_executable_version(installed: &str, running: &str) -> bool {
    compare_daemon_versions(installed, running) == Some(std::cmp::Ordering::Greater)
}

fn dev_takeover_requested() -> bool {
    env_flag_truthy("AGENT_BUDDY_TAKEOVER") || env_flag_truthy("AGENT_BUDDY_DEV_TAKEOVER")
}

fn should_replace_running_daemon(
    installed: Option<&str>,
    running: &str,
    force_takeover: bool,
) -> bool {
    force_takeover || installed.is_some_and(|v| newer_executable_version(v, running))
}

fn daemon_election_policy() -> sidecarkit::ElectionPolicy {
    sidecarkit::ElectionPolicy {
        force_kill_on_timeout: true,
        dev_takeover: dev_takeover_requested(),
        ..sidecarkit::ElectionPolicy::default()
    }
}

fn acquire_desktop_lease_with_retry(
    owner: Owner,
    dir: &std::path::Path,
    timeout: Duration,
) -> io::Result<DesktopLease> {
    DesktopLease::acquire_with_retry(owner, dir, timeout)
}

fn eviction_reason_for_peer(peer_version: &str) -> sidecarkit::ShutdownReason {
    if compare_daemon_versions(DAEMON_VERSION, peer_version) == Some(std::cmp::Ordering::Greater) {
        let new_version = semver::Version::parse(DAEMON_VERSION)
            .unwrap_or_else(|_| semver::Version::new(0, 0, 0));
        sidecarkit::ShutdownReason::EvictedByNewer {
            new_version,
            new_pid: std::process::id(),
        }
    } else {
        sidecarkit::ShutdownReason::DevTakeover {
            new_pid: std::process::id(),
        }
    }
}

fn request_sidecar_eviction_for_endpoint(
    endpoint: &str,
    dir: &std::path::Path,
    reason: sidecarkit::ShutdownReason,
) -> bool {
    use sidecarkit::ControlTransport as _;

    let service = sidecar_service_name(endpoint);
    let ver =
        semver::Version::parse(DAEMON_VERSION).unwrap_or_else(|_| semver::Version::new(0, 0, 0));
    let Ok(spec) = sidecarkit::ServiceSpec::new(&service, ver, PROTOCOL_VERSION) else {
        return false;
    };
    let spec = spec
        .with_env_prefix(format!(
            "{}_CONTROL",
            service.replace('-', "_").to_ascii_uppercase()
        ))
        .with_runtime_dir(dir.to_path_buf());
    let transport = sidecarkit::IpcKitControlTransport::new();
    matches!(
        transport.request_shutdown(
            &spec.layout().control_endpoint,
            reason,
            Duration::from_millis(1500),
            Duration::from_millis(300),
        ),
        Ok(true)
    )
}

fn try_acquire_guardian_lock_with_retry(
    endpoint: &str,
    timeout: Duration,
) -> Option<crate::ipc::InstanceLockGuard> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Some(guard) = try_acquire_guardian_lock(endpoint) {
            return Some(guard);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn acquire_or_adopt_for_daemon(
    endpoint: &str,
    evicted_pid: Option<u32>,
    upgrading: bool,
) -> io::Result<LockAcquisition> {
    if !upgrading && evicted_pid.is_none() {
        return acquire_or_adopt(endpoint);
    }
    let deadline = std::time::Instant::now() + Duration::from_millis(2_000);
    let takeover = dev_takeover_requested();
    loop {
        match acquire_or_adopt(endpoint) {
            Ok(LockAcquisition::Adopted(pong))
                if (evicted_pid == Some(pong.pid)
                    || should_replace_running_daemon(
                        Some(DAEMON_VERSION),
                        &pong.version,
                        takeover,
                    ))
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(_) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(40));
            }
            other => return other,
        }
    }
}

/// Version of the daemon executable a restart would launch. A restart uses
/// [`resolve_daemon_binary_path`], which may be redirected by
/// `AGENT_BUDDY_DAEMON_BIN`; the CLI's compile-time `DAEMON_VERSION` is not a
/// proxy for that file. Query the selected binary for its own version. The last
/// whitespace-delimited token is accepted so both `agent-buddy-daemon 0.3.0`
/// and a bare `0.3.0` are understood. Returns `None` when the binary cannot be
/// run or reports no parseable version, so callers report "unknown" and never
/// recommend a restart based on a guess.
fn query_daemon_binary_version(binary: &std::path::Path) -> Option<String> {
    let output = std::process::Command::new(binary)
        .arg("--version")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_reported_daemon_version(&String::from_utf8_lossy(&output.stdout))
}

/// Extract a parseable semantic version from a `--version` response. The last
/// whitespace-delimited token is used so both `<name> <version>` and a bare
/// `<version>` are understood.
fn parse_reported_daemon_version(text: &str) -> Option<String> {
    let token = text.split_whitespace().last()?;
    semver::Version::parse(token).ok()?;
    Some(token.to_owned())
}

/// Resolve the selected daemon executable and its version, parametrized over
/// the environment reader and version query so tests can inject an overridden
/// binary and its reported version without spawning a real process.
fn installed_daemon_version_in(
    read: impl Fn(&str) -> Option<String>,
    query: impl Fn(&std::path::Path) -> Option<String>,
) -> Option<String> {
    let binary = resolve_daemon_binary_path_in(read);
    query(&binary)
}

fn run_status(opts: StatusOptions) -> i32 {
    run_status_in(&agent_buddy_protocol::resolve_runtime_dir(), opts)
}

/// Directory-parametrized form of [`run_status`] so two-endpoint regressions
/// can supply an isolated discovery directory (also exercised by tests).
/// Resolves the version of the daemon executable a restart would launch and
/// delegates to the injectable form.
fn run_status_in(discovery_dir: &std::path::Path, opts: StatusOptions) -> i32 {
    let installed = installed_daemon_version_in(
        agent_buddy_protocol::config_env,
        query_daemon_binary_version,
    );
    run_status_with_installed_version_in(discovery_dir, opts, installed)
}

/// Core of `status`, parametrized over the installed daemon version so tests
/// can inject a known value without spawning the selected binary. `None` means
/// the installed version could not be determined: it is reported as "unknown"
/// and never triggers a restart recommendation.
fn run_status_with_installed_version_in(
    discovery_dir: &std::path::Path,
    opts: StatusOptions,
    installed_version: Option<String>,
) -> i32 {
    let installed = installed_version.as_deref().unwrap_or("unknown");
    let update_notice =
        update::cached_update_notice(installed_version.as_deref().unwrap_or(DAEMON_VERSION));
    // An explicit `--endpoint` is authoritative: only that endpoint is trusted.
    // For the default endpoint, discovery files are a verified fallback so a
    // daemon started on a different pipe/socket is not reported as absent.
    let discovered =
        discover_reachable_daemon_in(discovery_dir, &opts.endpoint, !opts.endpoint_explicit);
    let (endpoint, pong) = match discovered {
        Some(d) => (d.endpoint, Some(d.pong)),
        None => (opts.endpoint.clone(), None),
    };

    if pong.is_none() {
        // The daemon is offline: no daemon-reported state exists, so a requested
        // binding can only be "unverifiable", never "matched".
        let verification = if opts.session_binding.as_ref().is_some_and(|b| !b.is_empty()) {
            BindingVerification::Unverifiable {
                reason: "daemon is not reachable at the configured endpoint".to_owned(),
            }
        } else {
            BindingVerification::NotRequested
        };
        if opts.json {
            let mut out = json!({
                "running": false,
                "endpoint": endpoint,
                "protocol_version": PROTOCOL_VERSION,
                "version": DAEMON_VERSION,
                "installed_version": installed,
                "restart_recommended": false,
                "session_binding": opts.session_binding,
                "binding_verification": verification,
            });
            if let Some(ref notice) = update_notice
                && let Some(obj) = out.as_object_mut()
            {
                obj.insert("update".to_owned(), json!(notice));
            }
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
        } else {
            println!("agent-buddy-daemon: not running (endpoint: {endpoint})");
            print_binding_verification(&verification);
            if let Some(ref notice) = update_notice {
                eprintln!("{}", update::format_update_hint(notice));
            }
        }
        return 1;
    }

    let client = BuddyClient::try_connect_to(&endpoint);
    let snapshot = client.query_default(None);
    let verification = verify_binding(opts.session_binding.as_ref(), snapshot.as_ref());
    let running = pong.as_ref().expect("reachable daemon").version.as_str();
    let restart_recommended = installed_version
        .as_deref()
        .is_some_and(|v| newer_executable_version(v, running));

    if opts.json {
        let mut out = json!({
            "running": true,
            "endpoint": endpoint,
            "discovered": endpoint != opts.endpoint,
            "protocol_version": pong.as_ref().map_or(PROTOCOL_VERSION, |p| p.protocol_version),
            "version": running,
            "installed_version": installed,
            "restart_recommended": restart_recommended,
            "pid": pong.as_ref().map(|p| p.pid),
            "http_addr": pong.as_ref().and_then(|p| p.http_addr.clone()).or(opts.http_addr),
            "session_binding": opts.session_binding,
            "binding_verification": verification,
            "snapshot": snapshot,
        });
        if let Some(ref notice) = update_notice
            && let Some(obj) = out.as_object_mut()
        {
            obj.insert("update".to_owned(), json!(notice));
        }
        println!("{}", serde_json::to_string_pretty(&out).unwrap());
    } else {
        match (&pong, snapshot) {
            (Some(p), Some(s)) => {
                println!(
                    "agent-buddy-daemon v{} (protocol v{}, pid {}, endpoint {}, http {:?}): {} active session(s), seq={}",
                    p.version,
                    p.protocol_version,
                    p.pid,
                    endpoint,
                    p.http_addr,
                    s.sessions.len(),
                    s.seq
                );
            }
            (Some(p), None) => {
                println!(
                    "agent-buddy-daemon v{} (protocol v{}, pid {}, endpoint {})",
                    p.version, p.protocol_version, p.pid, endpoint
                );
            }
            _ => unreachable!("pong was verified above"),
        }
        if restart_recommended {
            println!(
                "DCC Buddy v{installed} is installed; the daemon is still running v{running}. Restart the daemon when active work is finished to use the installed version."
            );
        }
        print_binding_verification(&verification);
        if let Some(ref notice) = update_notice {
            eprintln!("{}", update::format_update_hint(notice));
        }
    }
    0
}

fn print_binding_verification(verification: &BindingVerification) {
    match verification {
        BindingVerification::NotRequested => {}
        BindingVerification::Matched {
            observed_target,
            app_unavailable,
        } => {
            if *app_unavailable {
                println!(
                    "session binding: MATCH (daemon target: {observed_target:?}; app_unavailable: daemon reported no app name, matched on session/pid/window)"
                );
            } else {
                println!("session binding: MATCH (daemon target: {observed_target:?})");
            }
        }
        BindingVerification::Mismatch {
            reason,
            observed_target,
        } => {
            println!("session binding: MISMATCH ({reason}; daemon target: {observed_target:?})");
        }
        BindingVerification::Unverifiable { reason } => {
            println!("session binding: UNVERIFIABLE ({reason})");
        }
    }
}

fn run_emit(opts: EmitOptions) -> i32 {
    let mut tool_kind = opts.tool_kind;
    let events: Vec<BuddyEvent> = if let Some(ref raw) = opts.raw_json {
        if let Ok(envelope) = serde_json::from_str::<PresentationFrame>(raw) {
            tool_kind = envelope.active_tool();
            match envelope.frame.command {
                BuddyCommand::Emit { event, .. } => vec![event],
                _ => {
                    eprintln!("error: --json must describe a BuddyEvent or Emit command");
                    return 2;
                }
            }
        } else if let Ok(ev) = serde_json::from_str::<BuddyEvent>(raw) {
            vec![ev]
        } else {
            eprintln!("error: invalid --json BuddyEvent payload");
            return 2;
        }
    } else if opts.gesture.is_some() || opts.say.is_some() {
        // Presentation-only expression: a gesture and/or speech bubble.
        vec![BuddyEvent::Express {
            session: opts.session.clone().unwrap_or_default(),
            gesture: opts.gesture.unwrap_or_default(),
            text: opts.say.clone(),
            ttl_ms: opts.ttl_ms,
            target: express_target(&opts),
        }]
    } else {
        let session = opts.session.clone().unwrap();
        let status = opts.status.unwrap();
        let mut out = Vec::new();
        if let Some(label) = opts.label.clone() {
            out.push(BuddyEvent::SessionStart {
                session: session.clone(),
                role: opts.role,
                parent: None,
                label,
                dcc_type: None,
                target: None,
            });
        }
        out.push(BuddyEvent::Status {
            session,
            status,
            detail: opts.detail,
            progress: opts.progress,
            target: None,
        });
        out
    };

    let client = BuddyClient::try_connect_to(&opts.endpoint);
    if !client.is_connected() {
        return 0; // RFC-0002 zero-cost no-op when daemon is absent
    }
    let timeout = Duration::from_millis(200);
    // v2 carries roles only on SessionStart. Bootstrap an unlabelled specialist
    // once, without resetting a known session's label, parent or failure state.
    if opts.raw_json.is_none()
        && opts.role != BuddyRole::Lead
        && let [BuddyEvent::Status { session, .. }] = events.as_slice()
        && client
            .query(Some(session), timeout)
            .is_some_and(|s| s.sessions.is_empty())
    {
        client.emit_sync(
            BuddyEvent::SessionStart {
                session: session.clone(),
                label: session.clone(),
                role: opts.role,
                parent: None,
                dcc_type: None,
                target: None,
            },
            timeout,
        );
    }
    for ev in events {
        if let Some(kind) = tool_kind.filter(|_| matches!(ev, BuddyEvent::Status { .. })) {
            client.emit_tool_sync(ev, kind, timeout);
        } else {
            client.emit_sync(ev, timeout);
        }
    }
    0
}

/// `agent-buddy skin` — discover, validate, inspect, and scaffold companion skin packs.
fn run_skin(opts: SkinOptions) -> i32 {
    use crate::renderer::swarm_cursors::{
        CliConfigOverrides, config, discover_available_skins, load_skin_spec_source,
        resolve_cua_config,
    };
    use agent_buddy_protocol::skin::{BUDDY_SKIN_SCHEMA, SwarmSkinSpec};

    match opts.action {
        SkinAction::List => {
            let resolved = match resolve_cua_config(&CliConfigOverrides::default()) {
                Ok(cfg) => cfg,
                Err(err) => {
                    eprintln!("error: {err}");
                    return 2;
                }
            };
            let skins = discover_available_skins(&resolved);
            if opts.json {
                let pretty = serde_json::to_string_pretty(&skins).unwrap_or_else(|_| "[]".into());
                println!("{pretty}");
            } else {
                for skin in &skins {
                    let path = skin
                        .path
                        .as_ref()
                        .map(|p| format!("  ({})", p.display()))
                        .unwrap_or_default();
                    println!("{:<24} {:<18} {}{}", skin.id, skin.kind, skin.name, path);
                }
            }
            0
        }
        SkinAction::Validate { spec } => match load_skin_spec_source(&spec) {
            Ok(skin) => {
                if opts.json {
                    println!(
                        "{}",
                        json!({
                            "valid": true,
                            "id": skin.id,
                            "name": skin.name,
                            "body_shape": format!("{:?}", skin.body_shape),
                            "schema": skin.schema,
                        })
                    );
                } else {
                    println!("ok: {} ({}) — {}", skin.id, skin.name, skin.schema);
                }
                0
            }
            Err(err) => {
                if opts.json {
                    println!("{}", json!({ "valid": false, "error": err }));
                } else {
                    eprintln!("error: {err}");
                }
                2
            }
        },
        SkinAction::Show { spec } => {
            let resolved = match resolve_cua_config(&CliConfigOverrides::default()) {
                Ok(cfg) => cfg,
                Err(err) => {
                    eprintln!("error: {err}");
                    return 2;
                }
            };
            match crate::renderer::swarm_cursors::config::resolve_skin_from_config(&resolved) {
                Ok((skin, source, explicit)) if spec.is_empty() || spec == "active" => {
                    if opts.json {
                        let (settings, appearance) = resolved.native_settings(
                            skin.clone(),
                            explicit,
                            config::PortraitPreference::read(),
                        );
                        println!(
                            "{}",
                            json!({
                                "source": source, "explicit": explicit, "skin": skin,
                                "startup": {
                                    "portrait": appearance.portrait(),
                                    "appearance": appearance,
                                    "reduced_motion_requested": config::reduced_motion_requested(),
                                    "dock": settings.dock,
                                    "hud_title": settings.hud_title.or_else(|| skin.brand.hud_title.clone()),
                                    "cursor_scale": settings.cursor_scale,
                                    "font_scale": settings.font_scale,
                                    "adaptive_resolution": settings.adaptive_resolution,
                                }
                            })
                        );
                    } else {
                        let pretty =
                            serde_json::to_string_pretty(&skin).unwrap_or_else(|_| "{}".into());
                        println!("source: {source}");
                        println!("{pretty}");
                    }
                    0
                }
                _ => match load_skin_spec_source(&spec) {
                    Ok(skin) => {
                        let pretty =
                            serde_json::to_string_pretty(&skin).unwrap_or_else(|_| "{}".into());
                        println!("{pretty}");
                        0
                    }
                    Err(err) => {
                        eprintln!("error: {err}");
                        2
                    }
                },
            }
        }
        SkinAction::Init { output, id, name } => {
            let path = std::path::PathBuf::from(&output);
            if path.exists() {
                eprintln!(
                    "error: '{}' already exists; choose a new --output path",
                    path.display()
                );
                return 2;
            }
            let skin = SwarmSkinSpec {
                schema: BUDDY_SKIN_SCHEMA.to_owned(),
                id: id.clone(),
                name: name.clone(),
                author: None,
                version: Some("1.0.0".to_owned()),
                ..SwarmSkinSpec::voxy_default()
            }
            .normalized();
            let pretty = match serde_json::to_string_pretty(&skin) {
                Ok(v) => v,
                Err(err) => {
                    eprintln!("error: failed to serialize skin: {err}");
                    return 2;
                }
            };
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
                && let Err(err) = std::fs::create_dir_all(parent)
            {
                eprintln!("error: failed to create '{}': {err}", parent.display());
                return 2;
            }
            if let Err(err) = std::fs::write(&path, format!("{pretty}\n")) {
                eprintln!("error: failed to write '{}': {err}", path.display());
                return 2;
            }
            println!("wrote {}", path.display());
            println!("edit it, then validate with: agent-buddy skin validate {output}");
            0
        }
    }
}

fn configure_detached_no_window(cmd: &mut std::process::Command) {
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        unsafe extern "system" {
            fn GetStdHandle(nStdHandle: u32) -> *mut core::ffi::c_void;
            fn SetHandleInformation(
                hObject: *mut core::ffi::c_void,
                dwMask: u32,
                dwFlags: u32,
            ) -> i32;
        }
        const STD_INPUT_HANDLE: u32 = -10i32 as u32;
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        const STD_ERROR_HANDLE: u32 = -12i32 as u32;
        const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;
        // Clear HANDLE_FLAG_INHERIT on our own stdio handles before CreateProcessW so
        // callers capturing `agent-buddy ensure --json` via pipes never block on EOF!
        unsafe {
            for kind in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                let h = GetStdHandle(kind);
                if !h.is_null() && h != (-1isize as *mut core::ffi::c_void) {
                    let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
                }
            }
        }
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

fn resolve_daemon_binary_path() -> std::path::PathBuf {
    resolve_daemon_binary_path_in(agent_buddy_protocol::config_env)
}

/// Env-reader-parametrized form of [`resolve_daemon_binary_path`] so `status`
/// resolves the exact executable the launcher would use, and tests can inject
/// the `AGENT_BUDDY_DAEMON_BIN` override without mutating process environment.
pub(crate) fn resolve_daemon_binary_path_in(
    read: impl Fn(&str) -> Option<String>,
) -> std::path::PathBuf {
    if let Some(explicit) = read("AGENT_BUDDY_DAEMON_BIN") {
        let p = std::path::PathBuf::from(explicit.trim());
        if p.exists() {
            return p;
        }
    }
    let bin_name = if cfg!(windows) {
        "agent-buddy-daemon.exe"
    } else {
        "agent-buddy-daemon"
    };
    if let Ok(exe) = std::env::current_exe() {
        if exe
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("agent-buddy-daemon"))
        {
            return exe;
        }
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(bin_name);
            if sibling.exists() {
                return sibling;
            }
        }
    }
    std::path::PathBuf::from(bin_name)
}

// Explicit foreground execution (including headless stdio in CI) is separate from
// permission to create a background process. A forced sidecar mode does not cancel
// the product's disable/headless flags or its actual desktop availability check.
fn background_launch_suppressed() -> bool {
    should_use_headless_renderer(false) || !sidecarkit::can_auto_spawn("AGENT_BUDDY")
}

fn run_ensure(opts: EnsureOptions) -> i32 {
    run_ensure_in(&agent_buddy_protocol::resolve_runtime_dir(), opts)
}

/// Directory-parametrized form of [`run_ensure`] so two-endpoint regressions
/// can supply an isolated discovery directory (also exercised by tests).
fn run_ensure_in(discovery_dir: &std::path::Path, opts: EnsureOptions) -> i32 {
    // Adoption comes first: a companion already reachable at the target endpoint
    // must be reported as running even in a headless/suppressed environment (the
    // same policy the SDK uses — a headless client can attach without starting
    // one). For the default endpoint, discovery files find a companion started
    // on a different pipe/socket. An explicit `--endpoint` is authoritative and
    // keeps its original connect/start semantics: no cross-endpoint adoption.
    let takeover = dev_takeover_requested();
    let suppressed = background_launch_suppressed();
    let mut replacing: Option<(u32, String)> = None;

    if let Some(found) =
        discover_reachable_daemon_in(discovery_dir, &opts.endpoint, !opts.endpoint_explicit)
    {
        let installed = (!suppressed).then(|| {
            installed_daemon_version_in(
                agent_buddy_protocol::config_env,
                query_daemon_binary_version,
            )
        });
        if !suppressed
            && should_replace_running_daemon(
                installed.as_ref().and_then(|v| v.as_deref()),
                &found.pong.version,
                takeover,
            )
        {
            replacing = Some((found.pong.pid, found.pong.version.clone()));
        } else {
            return report_adoption(&opts, &found);
        }
    }

    // No live companion anywhere we can see (or we are upgrading an older one).
    // Only now does auto-start policy apply: a suppressed/headless host is a no-op.
    if suppressed {
        if opts.json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "running": false,
                    "skipped_headless": should_use_headless_renderer(false),
                    "launch_suppressed": true,
                    "endpoint": opts.endpoint,
                }))
                .unwrap()
            );
        }
        return 0;
    }

    if replacing.is_none()
        && let Some(owner) = live_desktop_owner(discovery_dir)
    {
        if opts.endpoint_explicit && owner.endpoint != opts.endpoint {
            return report_endpoint_conflict(&opts, &owner);
        }
        let installed = installed_daemon_version_in(
            agent_buddy_protocol::config_env,
            query_daemon_binary_version,
        );
        if should_replace_running_daemon(installed.as_deref(), &owner.pong.version, takeover) {
            replacing = Some((owner.pong.pid, owner.pong.version.clone()));
        } else {
            return report_adoption(&opts, &owner);
        }
    }
    let daemon_bin = resolve_daemon_binary_path();
    let mut cmd = std::process::Command::new(&daemon_bin);
    cmd.arg("daemon")
        .arg("--endpoint")
        .arg(&opts.endpoint)
        .arg("--http-addr")
        .arg(&opts.http_addr);
    cmd.arg(if opts.guardian {
        "--guardian"
    } else {
        "--no-guardian"
    });
    if opts.capture_visible {
        cmd.arg("--capture-visible");
    }
    if let Some(ref skin) = opts.skin {
        cmd.arg("--skin").arg(skin);
    }
    configure_detached_no_window(&mut cmd);

    if let Err(err) = cmd.spawn() {
        if opts.json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "running": false,
                    "error": err.to_string(),
                    "endpoint": opts.endpoint,
                }))
                .unwrap()
            );
        } else {
            eprintln!(
                "agent-buddy ensure: failed to spawn {}: {err}",
                daemon_bin.display()
            );
        }
        return 1;
    }

    let wait_budget = if replacing.is_some() {
        Duration::from_millis(4_500)
    } else {
        Duration::from_millis(2_000)
    };
    let deadline = std::time::Instant::now() + wait_budget;
    while std::time::Instant::now() < deadline {
        let probe = BuddyClient::try_connect_to(&opts.endpoint);
        if probe.is_connected()
            && let Some(pong) = probe.ping(Duration::from_millis(120))
            && replacing
                .as_ref()
                .is_none_or(|(old_pid, _)| pong.pid != *old_pid)
        {
            if opts.json {
                let mut out = json!({
                    "running": true,
                    "adopted": false,
                    "pid": pong.pid,
                    "version": pong.version,
                    "http_addr": pong.http_addr,
                    "endpoint": opts.endpoint,
                });
                if let Some((old_pid, old_ver)) = replacing {
                    out["upgraded"] = json!(true);
                    out["replaced_pid"] = json!(old_pid);
                    out["replaced_version"] = json!(old_ver);
                }
                println!("{}", serde_json::to_string_pretty(&out).unwrap());
            }
            return 0;
        }
        std::thread::sleep(Duration::from_millis(40));
    }

    if opts.endpoint_explicit
        && replacing.is_none()
        && let Some(owner) = live_desktop_owner(discovery_dir)
    {
        return report_endpoint_conflict(&opts, &owner);
    }
    if opts.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "running": false,
                "error": "timed out waiting for daemon ping",
                "endpoint": opts.endpoint,
            }))
            .unwrap()
        );
    }
    1
}

/// Guardian watchdog supervisor (`--guardian`): keeps `agent-buddy-daemon` alive
/// with periodic `Ping` health checks, exponential restart backoff, and a
/// crash-loop circuit breaker (stops after 5 rapid failures within 60 seconds).
fn run_guardian_supervisor(opts: DaemonOptions, _bin_name: &str) -> i32 {
    if background_launch_suppressed() {
        return 0;
    }
    let dir = agent_buddy_protocol::resolve_runtime_dir();
    let takeover = dev_takeover_requested();
    let mut upgrading = false;
    if let Some(existing) = live_desktop_owner(&dir) {
        match compare_daemon_versions(DAEMON_VERSION, &existing.pong.version) {
            Some(std::cmp::Ordering::Less) => {
                return sidecarkit::EXIT_EVICTED;
            }
            Some(std::cmp::Ordering::Greater) => {
                upgrading = true;
                let _ = request_sidecar_eviction_for_endpoint(
                    &existing.endpoint,
                    &dir,
                    eviction_reason_for_peer(&existing.pong.version),
                );
            }
            Some(std::cmp::Ordering::Equal) if takeover => {
                upgrading = true;
                let _ = request_sidecar_eviction_for_endpoint(
                    &existing.endpoint,
                    &dir,
                    eviction_reason_for_peer(&existing.pong.version),
                );
            }
            _ => return 0,
        }
    }
    let guardian_lease_budget = if upgrading {
        Duration::from_millis(3_500)
    } else {
        Duration::from_millis(100)
    };
    let _desktop_guardian =
        match acquire_desktop_lease_with_retry(Owner::Guardian, &dir, guardian_lease_budget) {
            Ok(lease) => lease,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => return 0,
            Err(err) => {
                eprintln!("cannot elect desktop guardian: {err}");
                return 1;
            }
        };
    let guardian_lock_budget = if upgrading {
        Duration::from_millis(1_500)
    } else {
        Duration::from_millis(0)
    };
    let Some(_guardian_lock) =
        try_acquire_guardian_lock_with_retry(&opts.endpoint, guardian_lock_budget)
    else {
        return 0;
    };

    let mut args = vec![
        "daemon".to_string(),
        "--no-guardian".to_string(),
        "--endpoint".to_string(),
        opts.endpoint.clone(),
        "--http-addr".to_string(),
        opts.http_addr.clone(),
    ];
    if opts.headless {
        args.push("--headless".to_string());
    }
    if opts.capture_visible {
        args.push("--capture-visible".to_string());
    }
    if let Some(ref skin) = opts.skin {
        args.push("--skin".to_string());
        args.push(skin.clone());
    }

    let endpoint = opts.endpoint;
    let stop_endpoint = endpoint.clone();
    let health_endpoint = endpoint;
    sidecarkit::Guardian::supervise(resolve_daemon_binary_path(), args)
        .config(sidecarkit::GuardianConfig {
            initial_backoff: Duration::from_millis(250),
            max_backoff: Duration::from_secs(5),
            stable_reset_duration: Duration::from_secs(15),
            max_rapid_restarts: 5,
            rapid_window: Duration::from_secs(60),
        })
        .stop_when(move || {
            background_launch_suppressed()
                || probe_daemon(&stop_endpoint).is_some_and(|p| {
                    compare_daemon_versions(DAEMON_VERSION, &p.version)
                        == Some(std::cmp::Ordering::Less)
                })
        })
        .health_check(Duration::from_secs(2), 3, move || {
            let hc = BuddyClient::try_connect_to(&health_endpoint);
            hc.is_connected() && hc.ping(Duration::from_millis(250)).is_some()
        })
        .run()
}

// Keep #15's default service name and control address for normal upgrades. Each
// distinct application endpoint must elect its own sidecar, even with a shared HOME.
fn sidecar_service_name(endpoint: &str) -> String {
    if endpoint == DEFAULT_ENDPOINT
        || endpoint == agent_buddy_protocol::expand_tilde(DEFAULT_ENDPOINT)
    {
        "agent-buddy".to_owned()
    } else {
        format!(
            "agent-buddy-{:016x}",
            agent_buddy_protocol::endpoint_hash(endpoint)
        )
    }
}

fn run_daemon(opts: DaemonOptions, bin_name: &str) -> i32 {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let use_headless = should_use_headless_renderer(opts.headless);
    let dir = agent_buddy_protocol::resolve_runtime_dir();
    let takeover = dev_takeover_requested();
    let evict_candidate = if use_headless {
        None
    } else if let Some(existing) = live_desktop_owner(&dir) {
        match compare_daemon_versions(DAEMON_VERSION, &existing.pong.version) {
            Some(std::cmp::Ordering::Less) => {
                eprintln!(
                    "{bin_name}: newer desktop companion v{} already running at {} (pid {}); yielding",
                    existing.pong.version, existing.endpoint, existing.pong.pid
                );
                return sidecarkit::EXIT_EVICTED;
            }
            Some(std::cmp::Ordering::Greater) => Some(existing),
            Some(std::cmp::Ordering::Equal) if takeover => Some(existing),
            _ => {
                eprintln!(
                    "{bin_name}: desktop companion already running at {} (pid {})",
                    existing.endpoint, existing.pong.pid
                );
                return if probe_daemon(&opts.endpoint).is_some() {
                    0
                } else {
                    sidecarkit::EXIT_CONFIG_ERROR
                };
            }
        }
    } else {
        None
    };

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("{bin_name}: failed to initialize async runtime: {err}");
            return 1;
        }
    };

    let bin_name = bin_name.to_owned();
    let service = sidecar_service_name(&opts.endpoint);
    rt.block_on(
        sidecarkit::Sidecar::new(&service, DAEMON_VERSION, PROTOCOL_VERSION)
            // Never let the lifecycle library interpret AGENT_BUDDY_ENDPOINT as
            // *its* socket: its Unix election legitimately cleans up that socket.
            .env_prefix(format!(
                "{}_CONTROL",
                service.replace('-', "_").to_ascii_uppercase()
            ))
            .runtime_dir(agent_buddy_protocol::resolve_runtime_dir())
            .policy(daemon_election_policy())
            .run_async(|ctx| async move {
                // Sidecarkit 0.3 may invoke the callback with no lease if its
                // control plane failed. A detached, unmanageable worker is not OK.
                if ctx.lease().is_none() {
                    eprintln!("{bin_name}: sidecar election or control listener failed; not serving");
                    return sidecarkit::EXIT_CONFIG_ERROR;
                }

                let evicted_peer = ctx.evicted_peer().cloned();
                if evicted_peer.is_none()
                    && let Some(ref candidate) = evict_candidate
                    && candidate.endpoint != opts.endpoint
                {
                    let _ = request_sidecar_eviction_for_endpoint(
                        &candidate.endpoint,
                        &dir,
                        eviction_reason_for_peer(&candidate.pong.version),
                    );
                }

                let upgrading = evicted_peer.is_some() || evict_candidate.is_some();
                let evicted_pid = evicted_peer
                    .as_ref()
                    .map(|p| p.pid)
                    .or_else(|| evict_candidate.as_ref().map(|c| c.pong.pid));

                let _desktop_owner = if use_headless {
                    None
                } else {
                    let budget = if upgrading {
                        Duration::from_millis(2_500)
                    } else {
                        Duration::from_millis(150)
                    };
                    match acquire_desktop_lease_with_retry(Owner::Worker, &dir, budget) {
                        Ok(lease) => Some(lease),
                        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                            let terminated_older = if let Some(stale) = live_desktop_owner(&dir)
                                && stale.pong.pid != std::process::id()
                                && should_replace_running_daemon(
                                    Some(DAEMON_VERSION),
                                    &stale.pong.version,
                                    takeover,
                                ) {
                                let _ = sidecarkit::terminate_process_tree(stale.pong.pid);
                                true
                            } else {
                                false
                            };
                            if terminated_older {
                                match acquire_desktop_lease_with_retry(
                                    Owner::Worker,
                                    &dir,
                                    Duration::from_millis(2_000),
                                ) {
                                    Ok(lease) => Some(lease),
                                    Err(err2) if err2.kind() == io::ErrorKind::WouldBlock => {
                                        eprintln!(
                                            "{bin_name}: another process owns the desktop companion"
                                        );
                                        return 0;
                                    }
                                    Err(err2) => {
                                        eprintln!("{bin_name}: cannot elect desktop owner: {err2}");
                                        return 1;
                                    }
                                }
                            } else {
                                eprintln!(
                                    "{bin_name}: another process owns the desktop companion"
                                );
                                return 0;
                            }
                        }
                        Err(err) => {
                            eprintln!("{bin_name}: cannot elect desktop owner: {err}");
                            return 1;
                        }
                    }
                };

                let _lock_guard =
                    match acquire_or_adopt_for_daemon(&opts.endpoint, evicted_pid, upgrading) {
                        Ok(LockAcquisition::Acquired(guard)) => guard,
                        Ok(LockAcquisition::Adopted(pong)) => {
                            tracing::info!(
                                "adopted existing agent-buddy-daemon pid={} version={} http_addr={:?} at {}",
                                pong.pid,
                                pong.version,
                                pong.http_addr,
                                opts.endpoint
                            );
                            return 0;
                        }
                        Err(err) => {
                            eprintln!("{bin_name}: failed to acquire daemon lock: {err}");
                            return 1;
                        }
                    };

                let mut endpoints = vec![opts.endpoint.clone()];
                let mut alias_locks = Vec::new();
                if !use_headless {
                    for alias in public_endpoints()
                        .into_iter()
                        .filter(|alias| *alias != opts.endpoint)
                    {
                        match acquire_or_adopt_for_daemon(&alias, evicted_pid, upgrading) {
                            Ok(LockAcquisition::Acquired(guard)) => {
                                alias_locks.push(guard);
                                endpoints.push(alias);
                            }
                            Ok(LockAcquisition::Adopted(_)) => return 0,
                            Err(err) => {
                                eprintln!("{bin_name}: cannot claim desktop endpoint {alias}: {err}");
                                return 1;
                            }
                        }
                    }
                }
                if use_headless && !opts.headless {
                    tracing::info!(
                        "headless environment detected (no interactive display); using HeadlessRenderer"
                    );
                }
                let renderer: Arc<dyn OverlayRenderer> = if use_headless {
                    Arc::new(HeadlessRenderer::new())
                } else {
                    Arc::new(NativeOverlayRenderer::with_options(
                        opts.skin.as_deref(),
                        opts.capture_visible,
                    ))
                };
                let core = DaemonCore::for_desktop(renderer);
                let (shutdown_tx, shutdown_rx) = watch::channel(false);
                let (quit_tx, mut quit_rx) = watch::channel(false);
                core.attach_graceful_quit(quit_tx);

                let (http_listener, local_addr) = match bind_http(&opts.http_addr).await {
                    Ok(pair) => pair,
                    Err(err) => {
                        eprintln!(
                            "{bin_name}: failed to bind HTTP address {}: {err}",
                            opts.http_addr
                        );
                        return 1;
                    }
                };
                core.set_http_addr(Some(local_addr.to_string()));

                let disc_path = discovery_path_for_endpoint(&opts.endpoint);
                let _disc_guard = match DiscoveryFileGuard::write_for_renderer(
                    disc_path,
                    &opts.endpoint,
                    local_addr,
                    use_headless,
                ) {
                    Ok(g) => Some(g),
                    Err(err) => {
                        tracing::warn!("failed to write discovery file: {err}");
                        None
                    }
                };

                tracing::info!(
                    "agent-buddy-daemon {DAEMON_VERSION} (protocol v{PROTOCOL_VERSION}) listening on ipc={} http={}",
                    opts.endpoint,
                    local_addr
                );

                let tick_core = Arc::clone(&core);
                let mut tick_shutdown = shutdown_rx.clone();
                let tick_task = tokio::spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_millis(50));
                    loop {
                        tokio::select! {
                            _ = interval.tick() => tick_core.tick_timers(),
                            _ = tick_shutdown.changed() => {
                                if *tick_shutdown.borrow() {
                                    break;
                                }
                            }
                        }
                    }
                });

                let mut ipc_tasks = tokio::task::JoinSet::new();
                for endpoint in endpoints {
                    ipc_tasks.spawn(serve_ipc(endpoint, Arc::clone(&core), shutdown_rx.clone()));
                }
                let http_task = tokio::spawn(serve_http(
                    http_listener,
                    Arc::clone(&core),
                    shutdown_rx.clone(),
                ));

                let exit_code = tokio::select! {
                    _ = tokio::signal::ctrl_c() => {
                        tracing::info!("received ctrl-c, shutting down");
                        0
                    }
                    _ = ctx.shutdown() => {
                        tracing::info!("received sidecarkit shutdown/eviction signal");
                        ctx.recommended_exit_code()
                    }
                    _ = quit_rx.changed() => {
                        tracing::info!("received atomic graceful quit request");
                        0
                    }
                    res = ipc_tasks.join_next() => {
                        eprintln!("{bin_name}: IPC server stopped unexpectedly: {res:?}");
                        1
                    }
                    res = http_task => {
                        eprintln!("{bin_name}: HTTP server stopped unexpectedly: {res:?}");
                        1
                    }
                };

                let _ = shutdown_tx.send(true);
                let _ = tick_task.await;
                while ipc_tasks.join_next().await.is_some() {}
                drop(_disc_guard);
                drop(alias_locks);
                drop(_lock_guard);
                drop(_desktop_owner);
                exit_code
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_buddy_protocol::{PongAck, YieldOverlayAck, YieldOverlayRequest};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn sidecar_election_matches_the_requested_endpoint() {
        assert_eq!(
            sidecar_service_name(&agent_buddy_protocol::expand_tilde(DEFAULT_ENDPOINT)),
            "agent-buddy"
        );
        let a = sidecar_service_name("/example/agent-a.sock");
        assert_ne!(a, "agent-buddy");
        assert_ne!(a, sidecar_service_name("/example/agent-b.sock"));
        assert_eq!(a, sidecar_service_name("/example/agent-a.sock"));
    }

    #[test]
    fn pending_restart_requires_a_newer_compatible_version_string() {
        assert!(newer_executable_version("1.10.0", "1.9.0"));
        assert!(!newer_executable_version("1.9.0", "1.10.0"));
        assert!(!newer_executable_version("1.10.0", "1.10.0"));
        assert!(!newer_executable_version("1.10.0", "unknown"));
    }

    #[test]
    fn daemon_bin_override_selects_an_existing_executable() {
        // An existing override is selected; a missing or nonexistent override
        // falls back to normal sibling/name resolution. The canonical-to-legacy
        // spelling fallback itself is config_env's responsibility.
        let dir = std::env::temp_dir();
        let fake = dir.join(format!("agent-buddy-test-bin-{}", std::process::id()));
        std::fs::write(&fake, b"not-executable").unwrap();
        let fake_path = fake.to_string_lossy().into_owned();

        let read_override =
            |key: &str| (key == "AGENT_BUDDY_DAEMON_BIN").then(|| fake_path.clone());
        assert_eq!(resolve_daemon_binary_path_in(read_override), fake);

        let read_missing = |key: &str| {
            (key == "AGENT_BUDDY_DAEMON_BIN")
                .then(|| dir.join("does-not-exist").to_string_lossy().into_owned())
        };
        assert_ne!(resolve_daemon_binary_path_in(read_missing), fake);

        let _ = std::fs::remove_file(&fake);
    }

    #[test]
    fn installed_version_uses_the_selected_binary_not_the_cli_constant() {
        // With a DAEMON_BIN override, the restarted daemon uses that binary's
        // version, not the CLI's compile-time DAEMON_VERSION. An older selected
        // binary must not be reported as an upgrade target.
        let dir = std::env::temp_dir();
        let fake = dir.join(format!(
            "agent-buddy-test-version-bin-{}",
            std::process::id()
        ));
        std::fs::write(&fake, b"stub").unwrap();
        let fake_path = fake.to_string_lossy().into_owned();
        let read = |key: &str| (key == "AGENT_BUDDY_DAEMON_BIN").then(|| fake_path.clone());

        // The selected binary reports 0.2.0 while the CLI is newer: status must
        // take 0.2.0 as installed_version and not recommend a restart when the
        // running daemon already matches it.
        let installed = installed_daemon_version_in(read, |binary| {
            assert_eq!(binary, &fake);
            Some("0.2.0".to_owned())
        });
        assert_eq!(installed.as_deref(), Some("0.2.0"));
        assert_ne!(installed.as_deref(), Some(DAEMON_VERSION));
        assert!(
            !installed
                .as_deref()
                .is_some_and(|v| newer_executable_version(v, "0.2.0"))
        );

        let _ = std::fs::remove_file(&fake);
    }

    #[test]
    fn unknown_installed_version_never_recommends_restart() {
        let dir = std::env::temp_dir();
        let fake = dir.join(format!(
            "agent-buddy-test-unknown-bin-{}",
            std::process::id()
        ));
        std::fs::write(&fake, b"stub").unwrap();
        let fake_path = fake.to_string_lossy().into_owned();
        let read = |key: &str| (key == "AGENT_BUDDY_DAEMON_BIN").then(|| fake_path.clone());

        // A selected binary whose version cannot be determined reports "unknown".
        let installed = installed_daemon_version_in(read, |_| None);
        assert!(installed.is_none());
        assert!(
            !installed
                .as_deref()
                .is_some_and(|v| newer_executable_version(v, "0.1.0"))
        );

        let _ = std::fs::remove_file(&fake);
    }

    #[test]
    fn version_query_parses_last_token_and_rejects_bad_output() {
        // The version is the last whitespace token; a bare version also works.
        assert_eq!(
            parse_reported_daemon_version("agent-buddy-daemon 1.2.3\n"),
            Some("1.2.3".to_owned())
        );
        assert_eq!(
            parse_reported_daemon_version("1.2.3"),
            Some("1.2.3".to_owned())
        );
        assert_eq!(parse_reported_daemon_version("garbage\n"), None);
        assert_eq!(parse_reported_daemon_version(""), None);
    }

    #[test]
    fn cli_parses_daemon_status_emit_and_manifest() {
        assert_eq!(
            parse_cli_args(["agent-buddy".into(), "manifest".into()], false).unwrap(),
            CliCommand::Manifest
        );
        assert_eq!(
            parse_cli_args(
                [
                    "agent-buddy".into(),
                    "daemon".into(),
                    "--headless".into(),
                    "--http-addr".into(),
                    "127.0.0.1:0".into(),
                    "--skin".into(),
                    "voxy".into(),
                ],
                false
            )
            .unwrap(),
            CliCommand::Daemon(DaemonOptions {
                endpoint: resolve_endpoint(),
                http_addr: "127.0.0.1:0".into(),
                stdio: false,
                headless: true,
                capture_visible: false,
                guardian: false,
                skin: Some("voxy".into()),
            })
        );
        assert_eq!(
            parse_cli_args(
                [
                    "agent-buddy".into(),
                    "emit".into(),
                    "--status".into(),
                    "busy".into(),
                    "--session".into(),
                    "rig-1".into(),
                    "--role".into(),
                    "rig".into(),
                    "--progress".into(),
                    "0.75".into(),
                    "--label".into(),
                    "Rig Agent".into(),
                ],
                false
            )
            .unwrap(),
            CliCommand::Emit(EmitOptions {
                tool_kind: None,
                endpoint: resolve_endpoint(),
                raw_json: None,
                status: Some(BuddyStatus::Busy),
                session: Some("rig-1".into()),
                role: BuddyRole::Rig,
                detail: None,
                progress: Some(0.75),
                label: Some("Rig Agent".into()),
                gesture: None,
                say: None,
                ttl_ms: None,
                at: None,
                hwnd: None,
            })
        );

        let m = manifest_json();
        assert_eq!(m["schema_version"], 1);
        assert_eq!(m["name"], "dcc-buddy");
        assert_eq!(m["protocol_version"], 2);
        assert_eq!(m["daemon"]["binary"], "dcc-buddy-daemon");
        assert_eq!(m["enums"]["status"], json!(BuddyStatus::value_names()));
        assert_eq!(m["enums"]["role"], json!(BuddyRole::value_names()));
        assert_eq!(m["session_binding"]["status_flag"], "--target");
        assert_eq!(m["session_binding"]["json_field"], "session_binding");
        assert_eq!(
            m["session_binding"]["verification_field"],
            "binding_verification"
        );
        // `app` matching semantics are documented for tool consumers.
        assert!(
            m["session_binding"]["match_semantics"]["missing_app"]
                .as_str()
                .unwrap()
                .contains("app_unavailable")
        );
    }

    #[test]
    fn cli_parses_hide_unhide_and_quit_lifecycle_commands() {
        assert_eq!(
            parse_cli_args(vec!["agent-buddy".into(), "hide".into()], false).unwrap(),
            CliCommand::Hide
        );
        assert_eq!(
            parse_cli_args(vec!["agent-buddy".into(), "unhide".into()], false).unwrap(),
            CliCommand::Unhide
        );
        assert_eq!(
            parse_cli_args(vec!["agent-buddy".into(), "quit".into()], false).unwrap(),
            CliCommand::Quit
        );
        assert!(
            parse_cli_args(
                vec!["agent-buddy".into(), "quit".into(), "--force".into()],
                false
            )
            .is_err()
        );
    }

    #[test]
    fn status_target_binding_parses_decimal_and_hex_window_ids() {
        assert_eq!(
            parse_cli_args(
                [
                    "agent-buddy".into(),
                    "status".into(),
                    "--json".into(),
                    "--target".into(),
                    "session=cua-42,pid=1234,hwnd=0x1A2B,app=maya".into(),
                ],
                false
            )
            .unwrap(),
            CliCommand::Status(StatusOptions {
                endpoint: resolve_endpoint(),
                endpoint_explicit: resolve_endpoint_with_source().1,
                http_addr: None,
                json: true,
                session_binding: Some(SessionBinding {
                    session: Some("cua-42".into()),
                    pid: Some(1234),
                    hwnd: Some(0x1A2B),
                    app: Some("maya".into()),
                }),
            })
        );
        // Decimal hwnd and the `window_id` alias are accepted.
        let CliCommand::Status(opts) = parse_cli_args(
            [
                "agent-buddy".into(),
                "status".into(),
                "--target=window_id=6699".into(),
            ],
            false,
        )
        .unwrap() else {
            panic!("expected status");
        };
        assert_eq!(opts.session_binding.unwrap().hwnd, Some(6699));
    }

    #[test]
    fn status_target_binding_rejects_invalid_input() {
        assert!(
            parse_cli_args(
                [
                    "agent-buddy".into(),
                    "status".into(),
                    "--target".into(),
                    "session".into()
                ],
                false
            )
            .is_err()
        );
        assert!(
            parse_cli_args(
                [
                    "agent-buddy".into(),
                    "status".into(),
                    "--target".into(),
                    "pid=not-a-number".into(),
                ],
                false
            )
            .is_err()
        );
        assert!(
            parse_cli_args(
                [
                    "agent-buddy".into(),
                    "status".into(),
                    "--target".into(),
                    "unknown=x".into(),
                ],
                false
            )
            .is_err()
        );
        // PID must fit in u32; an out-of-range value must be rejected rather
        // than silently truncated (4294967297 must not become 1).
        let err = parse_cli_args(
            [
                "agent-buddy".into(),
                "status".into(),
                "--target".into(),
                "pid=4294967297".into(),
            ],
            false,
        )
        .unwrap_err();
        assert!(err.contains("pid"), "{err}");
        assert!(
            parse_cli_args(
                [
                    "agent-buddy".into(),
                    "status".into(),
                    "--target".into(),
                    "pid=0x100000000".into(),
                ],
                false,
            )
            .is_err()
        );
        // The maximum valid u32 PID is still accepted.
        let CliCommand::Status(opts) = parse_cli_args(
            [
                "agent-buddy".into(),
                "status".into(),
                "--target".into(),
                "pid=4294967295".into(),
            ],
            false,
        )
        .unwrap() else {
            panic!("expected status");
        };
        assert_eq!(opts.session_binding.unwrap().pid, Some(u32::MAX));
    }

    fn session_snapshot(session: &str, target: Option<TargetRef>) -> SessionSnapshot {
        SessionSnapshot {
            session: session.to_owned(),
            role: BuddyRole::Lead,
            parent: None,
            label: String::new(),
            dcc_type: None,
            status: BuddyStatus::Busy,
            detail: None,
            progress: None,
            orav_phase: None,
            orav_ok: None,
            active_interaction: None,
            expression: None,
            target,
            spawned_at_ms: 0,
            updated_at_ms: 0,
        }
    }

    fn snapshot_with_target(session: &str, target: TargetRef) -> DaemonSnapshot {
        DaemonSnapshot {
            protocol_version: PROTOCOL_VERSION,
            seq: 1,
            timestamp_ms: 0,
            yielded: false,
            aggregate_status: BuddyStatus::Busy,
            active_focus: None,
            sessions: vec![session_snapshot(session, Some(target))],
            recent_events: Vec::new(),
        }
    }

    #[test]
    fn binding_verification_distinguishes_match_mismatch_and_unverifiable() {
        let daemon_target = TargetRef {
            pid: Some(1234),
            hwnd: Some(0x1A2B),
            app: Some("maya".to_owned()),
            ..Default::default()
        };
        let snapshot = snapshot_with_target("cua-42", daemon_target.clone());

        // A matching request is verified from daemon-reported state, and the
        // reported target (not the query flags) is what gets surfaced.
        let request = SessionBinding {
            session: Some("cua-42".to_owned()),
            pid: Some(1234),
            hwnd: Some(0x1A2B),
            app: Some("maya".to_owned()),
        };
        let verification = verify_binding(Some(&request), Some(&snapshot));
        assert_eq!(
            verification,
            BindingVerification::Matched {
                observed_target: daemon_target.clone(),
                app_unavailable: false,
            }
        );

        // The daemon is the source of truth: echoing the query alone is not a
        // match when the reported pid/window differs.
        let wrong_pid = SessionBinding {
            pid: Some(9999),
            ..request.clone()
        };
        let verification = verify_binding(Some(&wrong_pid), Some(&snapshot));
        assert!(matches!(verification, BindingVerification::Mismatch { .. }));

        let wrong_window = SessionBinding {
            hwnd: Some(0xDEAD),
            ..request.clone()
        };
        let verification = verify_binding(Some(&wrong_window), Some(&snapshot));
        assert!(matches!(verification, BindingVerification::Mismatch { .. }));

        // A session the daemon does not report cannot be confirmed.
        let unknown_session = SessionBinding {
            session: Some("does-not-exist".to_owned()),
            ..request.clone()
        };
        let verification = verify_binding(Some(&unknown_session), Some(&snapshot));
        assert!(matches!(verification, BindingVerification::Mismatch { .. }));

        // No snapshot (daemon unreachable / no answer) is explicitly
        // unverifiable, never a match.
        let verification = verify_binding(Some(&request), None);
        assert!(matches!(
            verification,
            BindingVerification::Unverifiable { .. }
        ));

        // With no --target there is nothing to verify.
        assert_eq!(
            verify_binding(None, Some(&snapshot)),
            BindingVerification::NotRequested
        );
        assert_eq!(
            verify_binding(Some(&SessionBinding::default()), Some(&snapshot)),
            BindingVerification::NotRequested
        );
    }

    #[test]
    fn binding_verification_never_borrows_another_sessions_focus() {
        // Session B owns the daemon-wide focus and its own target. Session A
        // is present but has no target of its own.
        let b_target = TargetRef {
            pid: Some(5678),
            hwnd: Some(0xBEEF),
            app: Some("maya".to_owned()),
            ..Default::default()
        };
        let mut snapshot = snapshot_with_target("cua-B", b_target.clone());
        snapshot.sessions.insert(0, session_snapshot("cua-A", None));
        snapshot.active_focus = Some(b_target.clone());

        // Passing B's pid/window while asking about A must NOT be reported as
        // matched: A has no daemon-reported target, so there is no evidence.
        let cross_session = SessionBinding {
            session: Some("cua-A".to_owned()),
            pid: Some(5678),
            hwnd: Some(0xBEEF),
            ..Default::default()
        };
        let verification = verify_binding(Some(&cross_session), Some(&snapshot));
        assert!(
            matches!(verification, BindingVerification::Unverifiable { .. }),
            "cross-session evidence must not match: {verification:?}"
        );

        // Asking about B itself still matches against B's own target, proving
        // the session-scoped path remains functional with multiple sessions.
        let own_session = SessionBinding {
            session: Some("cua-B".to_owned()),
            pid: Some(5678),
            hwnd: Some(0xBEEF),
            ..Default::default()
        };
        assert_eq!(
            verify_binding(Some(&own_session), Some(&snapshot)),
            BindingVerification::Matched {
                observed_target: b_target,
                app_unavailable: false,
            }
        );
    }

    #[test]
    fn missing_daemon_app_still_matches_on_session_pid_and_hwnd() {
        // Reproduces the CUA case: a live dcc-cua browser session reports a
        // precise pid/window but no application name in the daemon snapshot.
        let daemon_target = TargetRef {
            pid: Some(1234),
            hwnd: Some(0x1A2B),
            app: None,
            ..Default::default()
        };
        let snapshot = snapshot_with_target("mcp-task-cua-1", daemon_target.clone());
        let request = SessionBinding {
            session: Some("mcp-task-cua-1".to_owned()),
            pid: Some(1234),
            hwnd: Some(0x1A2B),
            app: Some("chrome".to_owned()),
        };

        assert_eq!(
            verify_binding(Some(&request), Some(&snapshot)),
            BindingVerification::Matched {
                observed_target: daemon_target,
                app_unavailable: true,
            }
        );

        // The matched JSON result surfaces the explanation and omits the flag
        // for ordinary matches, keeping the existing payload shape stable.
        let json = serde_json::to_value(verify_binding(Some(&request), Some(&snapshot))).unwrap();
        assert_eq!(json["result"], "matched");
        assert_eq!(json["app_unavailable"], true);
        assert!(json["observed_target"]["app"].is_null());

        let no_app_request = SessionBinding {
            app: None,
            ..request.clone()
        };
        let json =
            serde_json::to_value(verify_binding(Some(&no_app_request), Some(&snapshot))).unwrap();
        assert_eq!(json["result"], "matched");
        assert!(json.get("app_unavailable").is_none());
    }

    #[test]
    fn daemon_app_when_present_is_still_compared_strictly() {
        // A daemon that DOES name an app must still reject a different one;
        // app_unavailable is only for a daemon that reports no app at all.
        let daemon_target = TargetRef {
            pid: Some(1234),
            hwnd: Some(0x1A2B),
            app: Some("firefox".to_owned()),
            ..Default::default()
        };
        let snapshot = snapshot_with_target("mcp-task-cua-1", daemon_target);
        let request = SessionBinding {
            session: Some("mcp-task-cua-1".to_owned()),
            pid: Some(1234),
            hwnd: Some(0x1A2B),
            app: Some("chrome".to_owned()),
        };
        let verification = verify_binding(Some(&request), Some(&snapshot));
        assert!(matches!(verification, BindingVerification::Mismatch { .. }));
        assert!(matches!(
            verification,
            BindingVerification::Mismatch { ref reason, .. } if reason.contains("app mismatch")
        ));

        // A pid/window difference remains a mismatch even though app is absent.
        let snapshot = snapshot_with_target(
            "mcp-task-cua-1",
            TargetRef {
                pid: Some(1234),
                hwnd: Some(0x1A2B),
                app: None,
                ..Default::default()
            },
        );
        let wrong_pid = SessionBinding {
            pid: Some(9999),
            ..request
        };
        assert!(matches!(
            verify_binding(Some(&wrong_pid), Some(&snapshot)),
            BindingVerification::Mismatch { .. }
        ));
    }

    #[test]
    fn app_only_request_without_daemon_app_is_not_a_match() {
        // There must be no match from flags alone: app-only with no reported
        // app and no pid/hwnd evidence cannot confirm a binding.
        let mut snapshot = snapshot_with_target(
            "mcp-task-cua-1",
            TargetRef {
                pid: Some(1234),
                hwnd: Some(0x1A2B),
                app: None,
                ..Default::default()
            },
        );
        // No session requested: compare against the daemon-wide active focus.
        snapshot.active_focus = Some(TargetRef {
            pid: Some(1234),
            hwnd: Some(0x1A2B),
            app: None,
            ..Default::default()
        });
        let app_only = SessionBinding {
            app: Some("chrome".to_owned()),
            ..Default::default()
        };
        assert!(matches!(
            verify_binding(Some(&app_only), Some(&snapshot)),
            BindingVerification::Mismatch { .. }
        ));
    }

    #[test]
    fn cli_tool_attribution_is_explicit_and_limited_to_active_work() {
        let parse = |args: &[&str]| {
            parse_emit_opts(&args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        for (flag, expected) in [("mcp", ToolKind::Mcp), ("cua", ToolKind::Cua)] {
            let CliCommand::Emit(opts) =
                parse(&["--session", "s", "--status", "busy", "--tool-kind", flag]).unwrap()
            else {
                panic!()
            };
            assert_eq!(opts.tool_kind, Some(expected));
        }
        assert!(parse(&["--session=s", "--status=search", "--tool-kind=cua"]).is_ok());
        for args in [
            &["--session=s", "--status=busy", "--tool-kind=other"][..],
            &["--session=s", "--status=done", "--tool-kind=mcp"],
            &["--session=s", "--status=capture", "--tool-kind=cua"],
            &["--session=s", "--status=busy", "--say=x", "--tool-kind=mcp"],
            &["--session=s", "--gesture=code", "--tool-kind=mcp"],
            &["--json={}", "--tool-kind=mcp"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn emit_parse_errors_list_enum_candidates() {
        for (status, expected) in [("running", "BuddyStatus"), ("succeeded", "BuddyStatus")] {
            let err = parse_cli_args(
                [
                    "agent-buddy".into(),
                    "emit".into(),
                    "--status".into(),
                    status.into(),
                    "--session".into(),
                    "s".into(),
                ],
                false,
            )
            .unwrap_err();
            assert!(err.contains(expected), "{err}");
            assert!(err.contains("valid values"), "{err}");
            for name in BuddyStatus::value_names() {
                assert!(err.contains(name), "missing {name} in {err}");
            }
        }
        let err = parse_cli_args(
            [
                "agent-buddy".into(),
                "emit".into(),
                "--status".into(),
                "busy".into(),
                "--session".into(),
                "s".into(),
                "--role".into(),
                "qa".into(),
            ],
            false,
        )
        .unwrap_err();
        assert!(err.contains("BuddyRole"), "{err}");
        for name in BuddyRole::value_names() {
            assert!(err.contains(name), "missing {name} in {err}");
        }
    }

    #[test]
    fn status_and_ensure_track_explicit_endpoint() {
        // Model an implicit endpoint even when the suite itself uses a private pipe.
        let status_default =
            parse_status_opts_from(&["--json".into()], resolve_endpoint(), false).unwrap();
        assert_eq!(
            status_default,
            CliCommand::Status(StatusOptions {
                endpoint: resolve_endpoint(),
                endpoint_explicit: false,
                http_addr: None,
                json: true,
                session_binding: None,
            })
        );

        let ensure_explicit = parse_cli_args(
            [
                "agent-buddy".into(),
                "ensure".into(),
                "--endpoint".into(),
                "/explicit/b.sock".into(),
            ],
            false,
        )
        .unwrap();
        match ensure_explicit {
            CliCommand::Ensure(opts) => {
                assert_eq!(opts.endpoint, "/explicit/b.sock");
                assert!(opts.endpoint_explicit);
            }
            _ => panic!("expected ensure command"),
        }

        // The `--endpoint=` form marks the endpoint explicit too, for both
        // subcommands and both spellings of the value.
        let status_explicit = parse_cli_args(
            [
                "agent-buddy".into(),
                "status".into(),
                "--endpoint=/explicit/b.sock".into(),
            ],
            false,
        )
        .unwrap();
        match status_explicit {
            CliCommand::Status(opts) => {
                assert_eq!(opts.endpoint, "/explicit/b.sock");
                assert!(opts.endpoint_explicit);
            }
            _ => panic!("expected status command"),
        }

        let ensure_default = parse_ensure_opts_from(&[], resolve_endpoint(), false).unwrap();
        match ensure_default {
            CliCommand::Ensure(opts) => assert!(!opts.endpoint_explicit),
            _ => panic!("expected ensure command"),
        }
    }

    #[test]
    fn env_configured_endpoint_locks_status_and_ensure_target() {
        // Both env spellings, when they set the endpoint, mark the target
        // authoritative exactly like --endpoint (no discovery fallback).
        for env_value in [
            ("AGENT_BUDDY_ENDPOINT", "/env/b.sock"),
            ("DCC_BUDDY_ENDPOINT", "/legacy/b.sock"),
        ] {
            let (endpoint, explicit) =
                agent_buddy_protocol::resolve_endpoint_with_source_in(|key| {
                    (key == env_value.0).then(|| env_value.1.to_owned())
                });
            assert_eq!(endpoint, env_value.1);
            assert!(explicit, "{} must mark the endpoint explicit", env_value.0);

            let status =
                parse_status_opts_from(&["--json".into()], endpoint.clone(), explicit).unwrap();
            match status {
                CliCommand::Status(opts) => {
                    assert_eq!(opts.endpoint, env_value.1);
                    assert!(opts.endpoint_explicit);
                }
                _ => panic!("expected status command"),
            }

            let ensure = parse_ensure_opts_from(&[], endpoint.clone(), explicit).unwrap();
            match ensure {
                CliCommand::Ensure(opts) => {
                    assert_eq!(opts.endpoint, env_value.1);
                    assert!(opts.endpoint_explicit);
                }
                _ => panic!("expected ensure command"),
            }
        }
    }

    #[test]
    fn pong_probe_accepts_only_current_protocol_version() {
        let mut pong = PongAck {
            pong: 1,
            version: DAEMON_VERSION.to_owned(),
            protocol_version: PROTOCOL_VERSION,
            pid: std::process::id(),
            http_addr: None,
        };
        assert!(is_compatible_pong(&pong));
        pong.protocol_version = PROTOCOL_VERSION - 1;
        assert!(!is_compatible_pong(&pong));
    }

    #[test]
    fn daemon_core_handles_v2_emit_yield_restore_query_and_ping() {
        let renderer = Arc::new(HeadlessRenderer::new());
        let core = DaemonCore::new(renderer.clone());
        core.set_http_addr(Some("127.0.0.1:9770".into()));

        let start = BuddyCommand::emit(BuddyEvent::SessionStart {
            session: "rig-1".into(),
            role: BuddyRole::Rig,
            parent: None,
            label: "Rig Helper".into(),
            dcc_type: Some("maya".into()),
            target: None,
        })
        .to_jsonl()
        .unwrap();
        assert_eq!(core.handle_jsonl(&start).unwrap(), None);

        let status = BuddyCommand::emit(BuddyEvent::Status {
            session: "rig-1".into(),
            status: BuddyStatus::Capture,
            detail: Some("Snapshot".into()),
            progress: Some(0.5),
            target: None,
        })
        .to_jsonl()
        .unwrap();
        assert_eq!(core.handle_jsonl(&status).unwrap(), None);

        let yield_cmd = BuddyCommand::YieldOverlay {
            protocol_version: PROTOCOL_VERSION,
            request: YieldOverlayRequest {
                hwnd: Some(0xABCD),
                token: 7,
                ttl_ms: 500,
                timeout_ms: Some(25),
            },
        }
        .to_jsonl()
        .unwrap();
        let resp = core.handle_jsonl(&yield_cmd).unwrap().unwrap();
        let ack: YieldOverlayAck = serde_json::from_str(resp.trim()).unwrap();
        assert!(ack.yielded);
        assert!(renderer.is_yielded());

        let query_cmd = BuddyCommand::Query {
            protocol_version: PROTOCOL_VERSION,
            token: 8,
            session: None,
        }
        .to_jsonl()
        .unwrap();
        let qresp = core.handle_jsonl(&query_cmd).unwrap().unwrap();
        let qack: agent_buddy_protocol::QuerySnapshotAck =
            serde_json::from_str(qresp.trim()).unwrap();
        assert_eq!(qack.snapshot.sessions.len(), 1);
        assert_eq!(qack.snapshot.sessions[0].status, BuddyStatus::Capture);
        assert!(qack.snapshot.yielded);

        let restore_cmd = BuddyCommand::RestoreOverlay {
            protocol_version: PROTOCOL_VERSION,
            token: 7,
        }
        .to_jsonl()
        .unwrap();
        assert_eq!(core.handle_jsonl(&restore_cmd).unwrap(), None);
        assert!(!renderer.is_yielded());

        let ping_cmd = BuddyCommand::Ping { token: 9 }.to_jsonl().unwrap();
        let presp = core.handle_jsonl(&ping_cmd).unwrap().unwrap();
        let pong: PongAck = serde_json::from_str(presp.trim()).unwrap();
        assert_eq!(pong.pong, 9);
        assert_eq!(pong.protocol_version, 2);
        assert_eq!(pong.http_addr.as_deref(), Some("127.0.0.1:9770"));
    }

    #[test]
    fn cua_session_without_daemon_app_matches_with_app_in_target() {
        // End-to-end reproduction of the reported CUA case: a live session
        // started by a browser task reports a precise pid/window in its target
        // but no application name. `status --target ...app=chrome` used to be
        // judged `mismatch: app mismatch: requested chrome, daemon reports None`.
        let renderer = Arc::new(HeadlessRenderer::new());
        let core = DaemonCore::new(renderer);

        // Feed the daemon a session-scoped target with session, pid and hwnd but
        // no app, exactly as the daemon snapshot reports for the CUA task.
        let start = BuddyCommand::emit(BuddyEvent::SessionStart {
            session: "mcp-task-cua-1".into(),
            role: BuddyRole::Lead,
            parent: None,
            label: "CUA browser".into(),
            dcc_type: None,
            target: None,
        })
        .to_jsonl()
        .unwrap();
        assert_eq!(core.handle_jsonl(&start).unwrap(), None);

        let target_cmd = BuddyCommand::emit(BuddyEvent::Status {
            session: "mcp-task-cua-1".into(),
            status: BuddyStatus::Done,
            detail: None,
            progress: None,
            target: Some(TargetRef {
                pid: Some(1234),
                hwnd: Some(0x1A2B),
                app: None,
                ..Default::default()
            }),
        })
        .to_jsonl()
        .unwrap();
        assert_eq!(core.handle_jsonl(&target_cmd).unwrap(), None);

        let snapshot = core.snapshot(None);
        let session = snapshot
            .sessions
            .iter()
            .find(|s| s.session == "mcp-task-cua-1")
            .expect("session present in daemon snapshot");
        assert_eq!(session.status, BuddyStatus::Done);
        assert_eq!(
            observe_target(session).and_then(|t| t.pid),
            Some(1234),
            "daemon reports the CUA pid"
        );
        assert!(
            observe_target(session)
                .and_then(|t| t.app.as_deref())
                .is_none(),
            "daemon reports no app name for the CUA session"
        );

        // With app=chrome the binding now matches on session+pid+hwnd and the
        // result explicitly explains the missing application name.
        let request = SessionBinding {
            session: Some("mcp-task-cua-1".to_owned()),
            pid: Some(1234),
            hwnd: Some(0x1A2B),
            app: Some("chrome".to_owned()),
        };
        let verification = verify_binding(Some(&request), Some(&snapshot));
        assert_eq!(
            verification,
            BindingVerification::Matched {
                observed_target: observe_target(session).unwrap().clone(),
                app_unavailable: true,
            }
        );
        let json = serde_json::to_value(&verification).unwrap();
        assert_eq!(json["result"], "matched");
        assert_eq!(json["app_unavailable"], true);
    }

    #[tokio::test]
    async fn ipc_server_lock_adoption_and_http_endpoints_work_end_to_end() {
        #[cfg(windows)]
        let endpoint = format!(r"\\.\pipe\agent-buddy-daemon-e2e-{}", std::process::id());
        #[cfg(not(windows))]
        let endpoint = std::env::temp_dir()
            .join(format!(
                "agent-buddy-daemon-e2e-{}.sock",
                std::process::id()
            ))
            .to_string_lossy()
            .into_owned();

        let _lock = match acquire_or_adopt(&endpoint).expect("acquire lock") {
            LockAcquisition::Acquired(g) => g,
            LockAcquisition::Adopted(_) => panic!("expected fresh lock acquisition"),
        };

        let renderer = Arc::new(HeadlessRenderer::new());
        let core = DaemonCore::new(renderer);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let (http_listener, local_addr) = bind_http("127.0.0.1:0").await.unwrap();
        core.set_http_addr(Some(local_addr.to_string()));

        let ipc_task = tokio::spawn(serve_ipc(
            endpoint.clone(),
            Arc::clone(&core),
            shutdown_rx.clone(),
        ));
        let http_task = tokio::spawn(serve_http(
            http_listener,
            Arc::clone(&core),
            shutdown_rx.clone(),
        ));

        // Give listener a moment to register pipe/socket
        tokio::time::sleep(Duration::from_millis(30)).await;

        // Second process trying to acquire same endpoint adopts the live daemon via Ping
        let ep_clone = endpoint.clone();
        let adopted = tokio::task::spawn_blocking(move || acquire_or_adopt(&ep_clone))
            .await
            .unwrap()
            .unwrap();
        match adopted {
            LockAcquisition::Adopted(pong) => {
                assert_eq!(pong.protocol_version, 2);
                assert_eq!(
                    pong.http_addr.as_deref(),
                    Some(local_addr.to_string().as_str())
                );
            }
            LockAcquisition::Acquired(_) => panic!("second acquirer must adopt existing daemon"),
        }

        // Connect two concurrent BuddyClients (tests multi-instance pipe server)
        let ep1 = endpoint.clone();
        let ep2 = endpoint.clone();
        let (c1, c2) = tokio::task::spawn_blocking(move || {
            let c1 = BuddyClient::try_connect_to(ep1);
            let c2 = BuddyClient::try_connect_to(ep2);
            (c1, c2)
        })
        .await
        .unwrap();
        assert!(c1.is_connected());
        assert!(c2.is_connected());

        let ok = tokio::task::spawn_blocking(move || {
            let emitted = c1.emit_sync(
                BuddyEvent::Status {
                    session: "gw-1".into(),
                    status: BuddyStatus::Search,
                    detail: Some("Searching Maya".into()),
                    progress: None,
                    target: None,
                },
                Duration::from_millis(200),
            );
            let ack = c2.yield_overlay_default(Some(0x1234));
            let snap = c2.query_default(None);
            c2.restore_overlay(ack.token);
            (emitted, ack, snap)
        })
        .await
        .unwrap();

        assert!(ok.0);
        assert!(ok.1.yielded);
        let snap = ok.2.expect("snapshot");
        assert_eq!(snap.sessions.len(), 1);
        assert_eq!(snap.sessions[0].status, BuddyStatus::Search);

        // Verify HTTP GET /health and /v1/snapshot over raw TCP
        let mut health_stream = tokio::net::TcpStream::connect(local_addr).await.unwrap();
        health_stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut health_resp = String::new();
        health_stream
            .read_to_string(&mut health_resp)
            .await
            .unwrap();
        assert!(health_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(health_resp.contains("\"protocol_version\":2"));

        let mut stream = tokio::net::TcpStream::connect(local_addr).await.unwrap();
        stream
            .write_all(b"GET /v1/snapshot HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).await.unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        let body = resp.split("\r\n\r\n").nth(1).unwrap();
        let http_snap: DaemonSnapshot = serde_json::from_str(body).unwrap();
        assert_eq!(http_snap.sessions.len(), 1);
        assert_eq!(http_snap.sessions[0].session, "gw-1");

        // Verify SSE /v1/events initial snapshot + live buddy_event push
        let mut sse_stream = tokio::net::TcpStream::connect(local_addr).await.unwrap();
        sse_stream
            .write_all(
                b"GET /v1/events HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\n\r\n",
            )
            .await
            .unwrap();
        let mut sse_buf = vec![0u8; 4096];
        let mut sse_text = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !sse_text.contains("event: snapshot") && tokio::time::Instant::now() < deadline {
            let n = tokio::time::timeout(Duration::from_millis(500), sse_stream.read(&mut sse_buf))
                .await
                .unwrap()
                .unwrap();
            assert!(n > 0);
            sse_text.push_str(&String::from_utf8_lossy(&sse_buf[..n]));
        }
        assert!(sse_text.contains("text/event-stream"));
        assert!(sse_text.contains("event: snapshot"));

        // Verify WebSocket /v1/ws initial snapshot + live event push
        let mut ws_stream = tokio::net::TcpStream::connect(local_addr).await.unwrap();
        ws_stream
            .write_all(
                b"GET /v1/ws HTTP/1.1\r\n\
                  Host: localhost\r\n\
                  Upgrade: websocket\r\n\
                  Connection: Upgrade\r\n\
                  Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                  Sec-WebSocket-Version: 13\r\n\r\n",
            )
            .await
            .unwrap();
        let mut ws_buf = vec![0u8; 8192];
        let mut ws_raw = Vec::new();
        let ws_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !String::from_utf8_lossy(&ws_raw).contains("\"type\":\"snapshot\"")
            && tokio::time::Instant::now() < ws_deadline
        {
            let n = tokio::time::timeout(Duration::from_millis(500), ws_stream.read(&mut ws_buf))
                .await
                .unwrap()
                .unwrap();
            assert!(n > 0);
            ws_raw.extend_from_slice(&ws_buf[..n]);
        }
        let ws_head = String::from_utf8_lossy(&ws_raw);
        assert!(ws_head.contains("101 Switching Protocols"));
        assert!(ws_head.contains("\"type\":\"snapshot\""));

        // Emit a new event and verify both SSE and WS receive live updates
        let ep3 = endpoint.clone();
        let pushed = tokio::task::spawn_blocking(move || {
            let c3 = BuddyClient::try_connect_to(ep3);
            c3.emit_sync(
                BuddyEvent::Status {
                    session: "sse-ws-live".into(),
                    status: BuddyStatus::Done,
                    detail: Some("Live stream verified".into()),
                    progress: None,
                    target: None,
                },
                Duration::from_millis(200),
            )
        })
        .await
        .unwrap();
        assert!(pushed);

        let mut live_sse = String::new();
        let live_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !live_sse.contains("sse-ws-live") && tokio::time::Instant::now() < live_deadline {
            let n = tokio::time::timeout(Duration::from_millis(500), sse_stream.read(&mut sse_buf))
                .await
                .unwrap()
                .unwrap();
            if n == 0 {
                break;
            }
            live_sse.push_str(&String::from_utf8_lossy(&sse_buf[..n]));
        }
        assert!(live_sse.contains("event: buddy_event"));
        assert!(live_sse.contains("sse-ws-live"));

        let mut live_ws = Vec::new();
        let ws_live_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !String::from_utf8_lossy(&live_ws).contains("sse-ws-live")
            && tokio::time::Instant::now() < ws_live_deadline
        {
            let n = tokio::time::timeout(Duration::from_millis(500), ws_stream.read(&mut ws_buf))
                .await
                .unwrap()
                .unwrap();
            if n == 0 {
                break;
            }
            live_ws.extend_from_slice(&ws_buf[..n]);
        }
        let live_ws_str = String::from_utf8_lossy(&live_ws);
        assert!(live_ws_str.contains("\"type\":\"event\""));
        assert!(live_ws_str.contains("sse-ws-live"));

        drop(sse_stream);
        drop(ws_stream);

        let _ = shutdown_tx.send(true);
        let _ = ipc_task.await;
        let _ = http_task.await;
    }

    #[test]
    fn headless_detection_covers_flags_env_and_session_zero() {
        assert!(detect_headless_environment(true, false, false, true, false));
        assert!(detect_headless_environment(false, true, false, true, false));
        assert!(detect_headless_environment(false, false, true, true, false));
        assert!(detect_headless_environment(false, false, false, true, true));
        #[cfg(all(unix, not(target_os = "macos")))]
        assert!(detect_headless_environment(
            false, false, false, false, false
        ));
        #[cfg(any(windows, target_os = "macos"))]
        assert!(!detect_headless_environment(
            false, false, false, false, false
        ));
    }

    #[tokio::test]
    async fn ensure_status_discover_daemon_on_nondefault_endpoint() {
        // A companion daemon running on a non-default endpoint publishes a
        // discovery file. ensure/status configured for a different endpoint must
        // still find it via Ping-verified discovery, matching what dcc-cua sees.
        #[cfg(windows)]
        let live_endpoint = format!(r"\\.\pipe\agent-buddy-discover-e2e-{}", std::process::id());
        #[cfg(not(windows))]
        let live_endpoint = std::env::temp_dir()
            .join(format!(
                "agent-buddy-discover-e2e-{}.sock",
                std::process::id()
            ))
            .to_string_lossy()
            .into_owned();
        #[cfg(windows)]
        let configured_endpoint = format!(
            r"\\.\pipe\agent-buddy-configured-absent-{}",
            std::process::id()
        );
        #[cfg(not(windows))]
        let configured_endpoint = std::env::temp_dir()
            .join(format!(
                "agent-buddy-configured-absent-{}.sock",
                std::process::id()
            ))
            .to_string_lossy()
            .into_owned();

        let _lock = match acquire_or_adopt(&live_endpoint).expect("acquire lock") {
            LockAcquisition::Acquired(g) => g,
            LockAcquisition::Adopted(_) => panic!("expected fresh lock acquisition"),
        };

        let core = DaemonCore::new(Arc::new(HeadlessRenderer::new()));
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let ipc_task = tokio::spawn(serve_ipc(
            live_endpoint.clone(),
            Arc::clone(&core),
            shutdown_rx.clone(),
        ));
        // Wait until the IPC listener actually answers a Ping. A fixed short sleep is
        // racy on loaded CI runners and made this discovery assertion flake.
        let live_ready = live_endpoint.clone();
        for _ in 0..40 {
            let ready = tokio::task::spawn_blocking({
                let ep = live_ready.clone();
                move || probe_daemon(&ep).is_some()
            })
            .await
            .unwrap();
            if ready {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }

        // Publish a v2 discovery record in an isolated directory.
        let disc_dir =
            std::env::temp_dir().join(format!("agent-buddy-discover-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&disc_dir);
        std::fs::create_dir_all(&disc_dir).unwrap();
        let disc = serde_json::json!({
            "pid": std::process::id(),
            "endpoint": live_endpoint,
            "http_addr": "127.0.0.1:9770",
            "ws_url": "ws://127.0.0.1:9770/v1/ws",
            "sse_url": "http://127.0.0.1:9770/v1/events",
            "snapshot_url": "http://127.0.0.1:9770/v1/snapshot",
            "version": DAEMON_VERSION,
            "protocol_version": PROTOCOL_VERSION,
        });
        std::fs::write(
            disc_dir.join("buddy-daemon-test.json"),
            serde_json::to_string(&disc).unwrap(),
        )
        .unwrap();

        // With a different configured endpoint, raw connect fails but discovery
        // finds and Ping-verifies the live daemon. Probe on a blocking thread so
        // the single-threaded test runtime can still drive the IPC listener.
        let configured_probe = configured_endpoint.clone();
        let live_probe = live_endpoint.clone();
        let (configured_probe, live_probe) = tokio::task::spawn_blocking(move || {
            (probe_daemon(&configured_probe), probe_daemon(&live_probe))
        })
        .await
        .unwrap();
        assert!(configured_probe.is_none());
        assert!(live_probe.map(|p| p.pid) == Some(std::process::id()));

        // The default endpoint (no explicit --endpoint) may adopt via discovery.
        let disc_dir_probe = disc_dir.clone();
        let cfg_probe = configured_endpoint.clone();
        let found = tokio::task::spawn_blocking(move || {
            discover_reachable_daemon_in(&disc_dir_probe, &cfg_probe, true)
        })
        .await
        .unwrap()
        .expect("must discover the live daemon");
        assert_eq!(found.endpoint, live_endpoint);
        assert_eq!(found.pong.protocol_version, PROTOCOL_VERSION);

        // CLI regression: `status` with the implicit/default endpoint adopts the
        // live daemon found through discovery; `status --endpoint <other>` does
        // not, even though a discovery record for the live endpoint exists.
        let disc_dir_status = disc_dir.clone();
        let implicit_endpoint = configured_endpoint.clone();
        let implicit_status = tokio::task::spawn_blocking(move || {
            run_status_in(
                &disc_dir_status,
                StatusOptions {
                    endpoint: implicit_endpoint,
                    endpoint_explicit: false,
                    http_addr: None,
                    json: false,
                    session_binding: None,
                },
            )
        })
        .await
        .unwrap();
        assert_eq!(implicit_status, 0, "implicit endpoint adopts via discovery");

        let disc_dir_explicit = disc_dir.clone();
        let explicit_endpoint = configured_endpoint.clone();
        let explicit_status = tokio::task::spawn_blocking(move || {
            run_status_in(
                &disc_dir_explicit,
                StatusOptions {
                    endpoint: explicit_endpoint,
                    endpoint_explicit: true,
                    http_addr: None,
                    json: false,
                    session_binding: None,
                },
            )
        })
        .await
        .unwrap();
        assert_eq!(
            explicit_status, 1,
            "explicit endpoint must not report the other daemon as running"
        );

        // Env-var regression: an endpoint locked through AGENT_BUDDY_ENDPOINT
        // or DCC_BUDDY_ENDPOINT behaves exactly like an explicit --endpoint.
        // Both subcommands must refuse to adopt the daemon on the other endpoint.
        for env_name in ["AGENT_BUDDY_ENDPOINT", "DCC_BUDDY_ENDPOINT"] {
            let (env_endpoint, env_explicit) =
                agent_buddy_protocol::resolve_endpoint_with_source_in(|key| {
                    (key == env_name).then(|| configured_endpoint.clone())
                });
            assert!(env_explicit);
            assert_eq!(env_endpoint, configured_endpoint);

            let disc_dir_env_status = disc_dir.clone();
            let env_status_endpoint = env_endpoint.clone();
            let env_status = tokio::task::spawn_blocking(move || {
                run_status_in(
                    &disc_dir_env_status,
                    StatusOptions {
                        endpoint: env_status_endpoint,
                        endpoint_explicit: env_explicit,
                        http_addr: None,
                        json: false,
                        session_binding: None,
                    },
                )
            })
            .await
            .unwrap();
            assert_eq!(
                env_status, 1,
                "{env_name} must not report the other daemon as running"
            );

            // `ensure` with the env-locked endpoint must likewise not adopt A.
            // Call the pure adoption decision through the injected resolver to
            // avoid spawning any process in the test.
            let disc_dir_env_ensure = disc_dir.clone();
            let env_ensure_endpoint = env_endpoint.clone();
            let adopted = tokio::task::spawn_blocking(move || {
                discover_reachable_daemon_in(
                    &disc_dir_env_ensure,
                    &env_ensure_endpoint,
                    !env_explicit,
                )
            })
            .await
            .unwrap();
            assert!(
                adopted.is_none(),
                "{env_name} must not adopt the other daemon"
            );
        }

        // An explicit --endpoint is authoritative: discovery must not redirect
        // it to the live daemon on the other endpoint.
        let disc_dir_explicit_probe = disc_dir.clone();
        let cfg_explicit = configured_endpoint.clone();
        assert!(
            tokio::task::spawn_blocking(move || {
                discover_reachable_daemon_in(&disc_dir_explicit_probe, &cfg_explicit, false)
            })
            .await
            .unwrap()
            .is_none()
        );

        // A stale discovery record pointing at a dead endpoint is not adopted.
        let disc_stale = serde_json::json!({
            "pid": 1,
            "endpoint": r"\\.\pipe\agent-buddy-discover-absent-9999",
            "http_addr": "127.0.0.1:9770",
            "ws_url": "ws://127.0.0.1:9770/v1/ws",
            "sse_url": "http://127.0.0.1:9770/v1/events",
            "snapshot_url": "http://127.0.0.1:9770/v1/snapshot",
            "version": DAEMON_VERSION,
            "protocol_version": PROTOCOL_VERSION,
        });
        std::fs::write(
            disc_dir.join("buddy-daemon-stale.json"),
            serde_json::to_string(&disc_stale).unwrap(),
        )
        .unwrap();
        std::fs::remove_file(disc_dir.join("buddy-daemon-test.json")).unwrap();
        let disc_dir_stale = disc_dir.clone();
        let cfg_stale = configured_endpoint.clone();
        assert!(
            tokio::task::spawn_blocking(move || {
                discover_reachable_daemon_in(&disc_dir_stale, &cfg_stale, true)
            })
            .await
            .unwrap()
            .is_none()
        );

        let _ = shutdown_tx.send(true);
        let _ = ipc_task.await;
        std::fs::remove_dir_all(&disc_dir).unwrap();
    }

    #[test]
    fn version_arbitration_and_replace_policy() {
        use std::cmp::Ordering;

        assert_eq!(
            compare_daemon_versions("0.4.0", "0.3.0"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_daemon_versions("0.3.0", "0.3.0"),
            Some(Ordering::Equal)
        );
        assert_eq!(
            compare_daemon_versions("0.2.9", "0.3.0"),
            Some(Ordering::Less)
        );
        assert_eq!(compare_daemon_versions("invalid", "0.3.0"), None);

        assert!(should_replace_running_daemon(Some("0.4.0"), "0.3.0", false));
        assert!(!should_replace_running_daemon(
            Some("0.3.0"),
            "0.3.0",
            false
        ));
        assert!(!should_replace_running_daemon(
            Some("0.2.0"),
            "0.3.0",
            false
        ));
        assert!(!should_replace_running_daemon(None, "0.3.0", false));
        assert!(should_replace_running_daemon(Some("0.3.0"), "0.3.0", true));
        assert!(should_replace_running_daemon(None, "0.3.0", true));

        let policy = daemon_election_policy();
        assert!(policy.force_kill_on_timeout);
    }

    #[test]
    fn desktop_lease_retry_succeeds_after_holder_drops() {
        let scope = format!("buddy-retry-{}", std::process::id());
        let dir = std::env::temp_dir().join(&scope);
        let _ = std::fs::remove_dir_all(&dir);
        let scope_holder = scope.clone();
        let dir_holder = dir.clone();

        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let lease = DesktopLease::claim_with_retry(
                &scope_holder,
                Owner::Worker,
                &dir_holder,
                Duration::from_millis(50),
            )
            .unwrap();
            tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(120));
            drop(lease);
        });
        rx.recv().unwrap();

        let acquired = DesktopLease::claim_with_retry(
            &scope,
            Owner::Worker,
            &dir,
            Duration::from_millis(1_000),
        )
        .expect("retry should succeed once holder drops lease");
        drop(acquired);
        handle.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidecar_higher_version_evicts_lower_version_with_exit_evicted() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-evict-test-{}-{}",
            std::process::id(),
            crate::ipc::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let service = format!("buddy-evict-{}", std::process::id());
        let dir_old = dir.clone();
        let svc_old = service.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();

        let old_handle = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(
                sidecarkit::Sidecar::new(&svc_old, "0.3.0", PROTOCOL_VERSION)
                    .env_prefix("BUDDY_EVICT_TEST_CONTROL")
                    .runtime_dir(dir_old)
                    .policy(daemon_election_policy())
                    .run_async(|ctx| async move {
                        assert!(ctx.lease().is_some());
                        ready_tx.send(()).unwrap();
                        let _ = ctx.shutdown().await;
                        ctx.recommended_exit_code()
                    }),
            )
        });
        ready_rx.recv().unwrap();

        let policy = daemon_election_policy();
        let dir_new = dir.clone();
        let dir_for_lower = dir.clone();
        let svc_new = service.clone();
        let svc_for_lower = service;
        let rt_new = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let new_exit = rt_new.block_on(
            sidecarkit::Sidecar::new(&svc_new, "0.4.0", PROTOCOL_VERSION)
                .env_prefix("BUDDY_EVICT_TEST_CONTROL")
                .runtime_dir(dir_new)
                .policy(policy.clone())
                .run_async(|ctx| async move {
                    let evicted = ctx.evicted_peer().expect("0.4.0 must evict 0.3.0");
                    assert_eq!(evicted.version, semver::Version::new(0, 3, 0));

                    // Lower version 0.2.0 must yield immediately with EXIT_EVICTED (42).
                    let lower_exit = std::thread::spawn(move || {
                        let rt_low = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .unwrap();
                        rt_low.block_on(
                            sidecarkit::Sidecar::new(&svc_for_lower, "0.2.0", PROTOCOL_VERSION)
                                .env_prefix("BUDDY_EVICT_TEST_CONTROL")
                                .runtime_dir(dir_for_lower)
                                .policy(daemon_election_policy())
                                .run_async(|_| async move { 0 }),
                        )
                    })
                    .join()
                    .unwrap();
                    assert_eq!(lower_exit, sidecarkit::EXIT_EVICTED);
                    0
                }),
        );
        assert_eq!(new_exit, 0);
        let old_exit = old_handle.join().unwrap();
        assert_eq!(old_exit, sidecarkit::EXIT_EVICTED);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
