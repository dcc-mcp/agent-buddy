//! `dcc-mcp-update-policy/v1`: async background release checks, persistent
//! user-owned update policy, verified self-update, and paired skill refresh.

pub mod install;
pub mod policy;
pub mod skill_sync;

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use agent_buddy_protocol::{config_env, resolve_runtime_dir};
use serde::{Deserialize, Serialize};
use serde_json::json;

use self::policy::{
    UPDATE_STATUS_SCHEMA, UpdatePolicy, UpdateStatus, atomic_write_bytes, default_policy_path,
    evaluate_update_status, load_policy_from, load_policy_or_default, parse_stable_version,
    save_policy_to, unix_now_secs,
};

pub const OFFICIAL_RELEASES_LATEST_URL: &str =
    "https://github.com/dcc-mcp/agent-buddy/releases/latest";
pub const OFFICIAL_DOWNLOAD_BASE_URL: &str =
    "https://github.com/dcc-mcp/agent-buddy/releases/download";
pub(crate) const OFFICIAL_TAG_URL_PREFIX: &str =
    "https://github.com/dcc-mcp/agent-buddy/releases/tag/";
const OFFICIAL_TAG_PATH_PREFIX: &str = "/dcc-mcp/agent-buddy/releases/tag/";

pub const CACHE_SUCCESS_TTL_SECS: u64 = 24 * 60 * 60;
pub const CACHE_FAILURE_BACKOFF_SECS: u64 = 60 * 60;
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(5);
pub const ENV_CACHE_PATH: &str = "AGENT_BUDDY_UPDATE_CACHE_PATH";
pub const WORKER_ARG: &str = "__update-check-worker";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyAction {
    Show,
    Set { policy: UpdatePolicy, yes: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateAction {
    Check,
    Apply,
    Policy(PolicyAction),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateOptions {
    pub action: UpdateAction,
    pub json: bool,
}

/// Cached latest-release check stored under `~/.dcc-mcp/cache/agent-buddy/latest-release.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseCache {
    pub schema_version: u32,
    pub checked_at: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ReleaseCache {
    /// True while within the 24h success TTL or 1h failure backoff window.
    #[must_use]
    pub fn is_fresh_at(&self, now_secs: u64) -> bool {
        if self.schema_version != 1 {
            return false;
        }
        let ttl = if self.ok {
            CACHE_SUCCESS_TTL_SECS
        } else {
            CACHE_FAILURE_BACKOFF_SECS
        };
        self.checked_at <= now_secs && now_secs - self.checked_at < ttl
    }
}

/// Parse CLI arguments for `agent-buddy update ...`.
pub fn parse_update_opts(args: &[String]) -> Result<crate::CliCommand, String> {
    let mut json = false;
    let mut check_flag = false;
    let mut apply_flag = false;
    let mut yes_flag = false;
    let mut positional: Vec<String> = Vec::new();

    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(crate::CliCommand::Help),
            "--json" => json = true,
            "--check" => check_flag = true,
            "--apply" => apply_flag = true,
            "--yes" | "-y" => yes_flag = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown argument for update: {other}"));
            }
            other => positional.push(other.to_owned()),
        }
    }

    if check_flag && apply_flag {
        return Err("update --check and --apply cannot be combined".to_owned());
    }

    if let Some(first) = positional.first().map(String::as_str) {
        if check_flag || apply_flag {
            return Err(format!("update {first} does not accept --check or --apply"));
        }
        match first {
            "check" => {
                if yes_flag {
                    return Err(
                        "--yes is only valid with `update policy set auto --yes`".to_owned()
                    );
                }
                if positional.len() > 1 {
                    return Err(format!(
                        "unexpected argument for update check: {}",
                        positional[1]
                    ));
                }
                return Ok(crate::CliCommand::Update(UpdateOptions {
                    action: UpdateAction::Check,
                    json,
                }));
            }
            "apply" => {
                if yes_flag {
                    return Err(
                        "--yes is only valid with `update policy set auto --yes`".to_owned()
                    );
                }
                if positional.len() > 1 {
                    return Err(format!(
                        "unexpected argument for update apply: {}",
                        positional[1]
                    ));
                }
                return Ok(crate::CliCommand::Update(UpdateOptions {
                    action: UpdateAction::Apply,
                    json,
                }));
            }
            "policy" => {
                let sub = positional.get(1).map(String::as_str).unwrap_or("show");
                let action = match sub {
                    "show" => {
                        if yes_flag {
                            return Err("update policy show does not accept --yes".to_owned());
                        }
                        if positional.len() > 2 {
                            return Err(format!(
                                "unexpected argument for update policy show: {}",
                                positional[2]
                            ));
                        }
                        PolicyAction::Show
                    }
                    "set" => {
                        let val = positional.get(2).ok_or_else(|| {
                            "update policy set requires <ask|auto|off>".to_owned()
                        })?;
                        if positional.len() > 3 {
                            return Err(format!(
                                "unexpected argument for update policy set: {}",
                                positional[3]
                            ));
                        }
                        let policy = val.parse::<UpdatePolicy>()?;
                        if policy == UpdatePolicy::Auto && !yes_flag {
                            return Err(
                                "setting update policy to 'auto' requires --yes confirmation (e.g. `agent-buddy update policy set auto --yes`)"
                                    .to_owned(),
                            );
                        }
                        PolicyAction::Set {
                            policy,
                            yes: yes_flag,
                        }
                    }
                    other => {
                        return Err(format!(
                            "unknown update policy subcommand: {other}; valid values: show, set"
                        ));
                    }
                };
                return Ok(crate::CliCommand::Update(UpdateOptions {
                    action: UpdateAction::Policy(action),
                    json,
                }));
            }
            other => return Err(format!("unknown update subcommand: {other}")),
        }
    }

    if yes_flag {
        return Err("--yes is only valid with `update policy set auto --yes`".to_owned());
    }

    let action = if apply_flag {
        UpdateAction::Apply
    } else {
        UpdateAction::Check
    };
    Ok(crate::CliCommand::Update(UpdateOptions { action, json }))
}

/// Resolve the user-owned cache path (`~/.dcc-mcp/cache/agent-buddy/latest-release.json`).
#[must_use]
pub fn default_cache_path() -> PathBuf {
    default_cache_path_in(
        |key| std::env::var(key).ok(),
        config_env,
        resolve_runtime_dir(),
    )
}

pub(crate) fn default_cache_path_in(
    read_raw_env: impl Fn(&str) -> Option<String>,
    read_cfg_env: impl Fn(&str) -> Option<String>,
    runtime_dir: PathBuf,
) -> PathBuf {
    if let Some(explicit) = read_cfg_env(ENV_CACHE_PATH) {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(cache_root) = read_raw_env("DCC_MCP_CACHE_DIR") {
        let trimmed = cache_root.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed)
                .join("agent-buddy")
                .join("latest-release.json");
        }
    }
    runtime_dir
        .join("cache")
        .join("agent-buddy")
        .join("latest-release.json")
}

fn worker_lock_path_for(cache_path: &Path) -> PathBuf {
    cache_path.with_extension("lock")
}

/// True when passive background checks and notices must be suppressed.
#[must_use]
pub fn is_update_check_disabled(policy: UpdatePolicy) -> bool {
    is_update_check_disabled_in(|k| std::env::var(k).ok(), policy)
}

pub(crate) fn is_update_check_disabled_in(
    read_env: impl Fn(&str) -> Option<String>,
    policy: UpdatePolicy,
) -> bool {
    if policy == UpdatePolicy::Off {
        return true;
    }
    if let Some(ci) = read_env("CI") {
        let v = ci.trim().to_ascii_lowercase();
        if v == "true" || v == "1" {
            return true;
        }
    }
    for var in [
        "DCC_MCP_DISABLE_UPDATE_CHECK",
        "AGENT_BUDDY_NO_UPDATE_CHECK",
        "DCC_BUDDY_NO_UPDATE_CHECK",
    ] {
        if let Some(val) = read_env(var) {
            let v = val.trim().to_ascii_lowercase();
            if matches!(v.as_str(), "1" | "true" | "yes" | "on") {
                return true;
            }
        }
    }
    false
}

#[must_use]
pub fn load_cache_from(path: &Path) -> Option<ReleaseCache> {
    let raw = fs::read_to_string(path).ok()?;
    let parsed: ReleaseCache = serde_json::from_str(&raw).ok()?;
    (parsed.schema_version == 1).then_some(parsed)
}

pub fn save_cache_to(path: &Path, cache: &ReleaseCache) -> Result<(), String> {
    let mut json = serde_json::to_string_pretty(cache)
        .map_err(|e| format!("failed to serialize update cache: {e}"))?;
    json.push('\n');
    atomic_write_bytes(path, json.as_bytes())
        .map_err(|e| format!("failed to write update cache {}: {e}", path.display()))
}

/// Validate a redirect `Location` from GitHub `/releases/latest`, rejecting
/// non-official hosts/repositories and pre-releases.
pub fn parse_official_release_redirect(location: &str) -> Result<(String, String), String> {
    let trimmed = location.trim();
    let tag = trimmed
        .strip_prefix(OFFICIAL_TAG_URL_PREFIX)
        .or_else(|| trimmed.strip_prefix(OFFICIAL_TAG_PATH_PREFIX))
        .ok_or_else(|| format!("rejected non-official release redirect: {trimmed}"))?;

    if tag.is_empty()
        || tag.contains(['/', '?', '#', ' ', '\t', '\r', '\n'])
        || !tag.starts_with('v')
    {
        return Err(format!("rejected invalid official release tag: {tag:?}"));
    }

    let ver = parse_stable_version(tag)
        .ok_or_else(|| format!("rejected pre-release or non-semver tag: {tag}"))?;
    Ok((ver.to_string(), tag.to_owned()))
}

/// Query the official GitHub latest-release redirect endpoint without following redirects.
pub fn fetch_latest_official_release() -> Result<(String, String), String> {
    fetch_latest_release_at(
        OFFICIAL_RELEASES_LATEST_URL,
        CHECK_TIMEOUT,
        parse_official_release_redirect,
    )
}

pub(crate) fn fetch_latest_release_at(
    url: &str,
    timeout: Duration,
    parse_redirect: impl Fn(&str) -> Result<(String, String), String>,
) -> Result<(String, String), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(timeout)
        .redirects(0)
        .user_agent(concat!("agent-buddy/", env!("CARGO_PKG_VERSION")))
        .build();

    let resp = match agent.get(url).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            return Err(format!("HTTP {code} querying {url}: {}", r.status_text()));
        }
        Err(ureq::Error::Transport(err)) => {
            return Err(format!("network error querying {url}: {err}"));
        }
    };

    let status = resp.status();
    if !(300..400).contains(&status) {
        return Err(format!("expected redirect from {url}, got HTTP {status}"));
    }
    let location = resp
        .header("location")
        .ok_or_else(|| format!("HTTP {status} from {url} lacked Location header"))?;
    parse_redirect(location)
}

pub(crate) fn try_acquire_worker_lock(lock_path: &Path) -> io::Result<File> {
    if let Some(parent) = lock_path.parent() {
        fs::create_dir_all(parent)?;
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

/// Spawn a detached single-flight background update check if enabled and cache is missing/stale.
pub fn maybe_spawn_background_check() {
    let policy = load_policy_or_default(&default_policy_path()).policy;
    if is_update_check_disabled(policy) {
        return;
    }

    let cache_path = default_cache_path();
    let now = unix_now_secs();
    if load_cache_from(&cache_path).is_some_and(|c| c.is_fresh_at(now)) {
        return;
    }

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let stem = exe
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if stem != "agent-buddy" && stem != "agent-buddy-daemon" {
        return;
    }

    let lock_path = worker_lock_path_for(&cache_path);
    let Ok(guard) = try_acquire_worker_lock(&lock_path) else {
        return;
    };
    drop(guard);

    let mut cmd = std::process::Command::new(exe);
    cmd.arg(WORKER_ARG);
    crate::configure_detached_no_window(&mut cmd);
    let _ = cmd.spawn();
}

/// Entrypoint for the detached `__update-check-worker` subprocess.
pub fn run_update_check_worker() -> i32 {
    let policy = load_policy_or_default(&default_policy_path()).policy;
    if is_update_check_disabled(policy) {
        return 0;
    }

    let cache_path = default_cache_path();
    let lock_path = worker_lock_path_for(&cache_path);
    let Ok(_lock) = try_acquire_worker_lock(&lock_path) else {
        return 0;
    };

    let now = unix_now_secs();
    if load_cache_from(&cache_path).is_some_and(|c| c.is_fresh_at(now)) {
        return 0;
    }

    let cache_record = match fetch_latest_official_release() {
        Ok((ver, tag)) => ReleaseCache {
            schema_version: 1,
            checked_at: now,
            ok: true,
            latest_version: Some(ver),
            tag: Some(tag.clone()),
            release_url: Some(format!("{OFFICIAL_TAG_URL_PREFIX}{tag}")),
            error: None,
        },
        Err(err) => ReleaseCache {
            schema_version: 1,
            checked_at: now,
            ok: false,
            latest_version: None,
            tag: None,
            release_url: None,
            error: Some(err),
        },
    };
    let _ = save_cache_to(&cache_path, &cache_record);
    0
}

/// Read the cached update status when update checks are enabled and a newer stable release exists.
#[must_use]
pub fn cached_update_notice(current_version: &str) -> Option<UpdateStatus> {
    let policy = load_policy_or_default(&default_policy_path()).policy;
    if is_update_check_disabled(policy) {
        return None;
    }
    let cache_path = default_cache_path();
    let cache = load_cache_from(&cache_path)?;
    if !cache.ok {
        return None;
    }
    let status = evaluate_update_status(
        current_version,
        cache.latest_version.as_deref(),
        policy,
        Some(cache.checked_at),
        cache.release_url,
        None,
    );
    status.update_available.then_some(status)
}

/// Format a concise single-line update hint for `stderr`.
#[must_use]
pub fn format_update_hint(status: &UpdateStatus) -> String {
    let latest = status.latest_version.as_deref().unwrap_or("unknown");
    if status.auto_eligible {
        format!(
            "DCC Buddy v{latest} is available (current v{}; same-major updates are pre-approved for `{}` without asking). Run `{}` (also refreshes skills).",
            status.current_version, status.update_command, status.update_command
        )
    } else if !status.same_major {
        format!(
            "DCC Buddy v{latest} is available (current v{}; major upgrade requires confirmation). Run `{}` to update (and refresh skills).",
            status.current_version, status.update_command
        )
    } else {
        format!(
            "DCC Buddy v{latest} is available (current v{}). Run `{}` to update (and refresh skills), or `{}` so future same-major updates can run without asking first.",
            status.current_version, status.update_command, status.policy_command
        )
    }
}

/// Emit the cached update hint to `stderr` if an update is cached and checks are enabled.
pub fn emit_cached_update_hint_stderr(current_version: &str) {
    if let Some(status) = cached_update_notice(current_version) {
        eprintln!("{}", format_update_hint(&status));
    }
}

/// Execute `agent-buddy update ...`.
pub fn run_update(opts: UpdateOptions) -> i32 {
    match opts.action {
        UpdateAction::Check => run_update_check(opts.json),
        UpdateAction::Apply => install::run_update_apply(opts.json),
        UpdateAction::Policy(action) => run_update_policy(action, opts.json),
    }
}

fn run_update_check(json: bool) -> i32 {
    let current = crate::ipc::DAEMON_VERSION;
    let policy = load_policy_or_default(&default_policy_path()).policy;
    let cache_path = default_cache_path();
    let now = unix_now_secs();

    match fetch_latest_official_release() {
        Ok((latest, tag)) => {
            let release_url = format!("{OFFICIAL_TAG_URL_PREFIX}{tag}");
            let _ = save_cache_to(
                &cache_path,
                &ReleaseCache {
                    schema_version: 1,
                    checked_at: now,
                    ok: true,
                    latest_version: Some(latest.clone()),
                    tag: Some(tag),
                    release_url: Some(release_url.clone()),
                    error: None,
                },
            );
            let status = evaluate_update_status(
                current,
                Some(&latest),
                policy,
                Some(now),
                Some(release_url),
                None,
            );
            print_update_status(&status, json);
            0
        }
        Err(err) => {
            let _ = save_cache_to(
                &cache_path,
                &ReleaseCache {
                    schema_version: 1,
                    checked_at: now,
                    ok: false,
                    latest_version: None,
                    tag: None,
                    release_url: None,
                    error: Some(err.clone()),
                },
            );
            if json {
                let status =
                    evaluate_update_status(current, None, policy, Some(now), None, Some(err));
                println!("{}", serde_json::to_string_pretty(&status).unwrap());
            } else {
                eprintln!("error: {err}");
            }
            1
        }
    }
}

fn print_update_status(status: &UpdateStatus, json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(status).unwrap());
        return;
    }
    if status.update_available {
        let latest = status.latest_version.as_deref().unwrap_or("unknown");
        println!(
            "DCC Buddy v{latest} is available (current v{}, policy: {}, effective: {}, same_major: {}).",
            status.current_version, status.policy, status.effective_policy, status.same_major
        );
        println!(
            "Run `{}` to update binaries and paired skills.",
            status.update_command
        );
        if status.policy == UpdatePolicy::Ask {
            println!(
                "Or run `{}` to pre-approve future same-major `{}` runs without asking first.",
                status.policy_command, status.update_command
            );
        }
    } else {
        println!(
            "DCC Buddy v{} is up to date (policy: {}).",
            status.current_version, status.policy
        );
    }
}

fn run_update_policy(action: PolicyAction, json: bool) -> i32 {
    let path = default_policy_path();
    match action {
        PolicyAction::Show => match load_policy_from(&path) {
            Ok(file) => {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "schema": UPDATE_STATUS_SCHEMA,
                            "schema_version": file.schema_version,
                            "policy": file.policy,
                            "updated_at": file.updated_at,
                            "path": path,
                        }))
                        .unwrap()
                    );
                } else {
                    println!(
                        "policy: {} (schema_version={}, updated_at={}, path={})",
                        file.policy,
                        file.schema_version,
                        file.updated_at,
                        path.display()
                    );
                }
                0
            }
            Err(err) => {
                if json {
                    println!(
                        "{}",
                        json!({
                            "schema": UPDATE_STATUS_SCHEMA,
                            "error": err,
                        })
                    );
                } else {
                    eprintln!("error: {err}");
                }
                1
            }
        },
        PolicyAction::Set { policy, yes: _ } => {
            let now = unix_now_secs();
            match save_policy_to(&path, policy, now) {
                Ok(file) => {
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({
                                "schema": UPDATE_STATUS_SCHEMA,
                                "schema_version": file.schema_version,
                                "policy": file.policy,
                                "updated_at": file.updated_at,
                                "path": path,
                            }))
                            .unwrap()
                        );
                    } else {
                        println!(
                            "update policy set to {} (path={})",
                            file.policy,
                            path.display()
                        );
                    }
                    0
                }
                Err(err) => {
                    if json {
                        println!(
                            "{}",
                            json!({
                                "schema": UPDATE_STATUS_SCHEMA,
                                "error": err,
                            })
                        );
                    } else {
                        eprintln!("error: {err}");
                    }
                    1
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn cli_parses_update_and_policy_commands_with_yes_gate() {
        assert_eq!(
            parse_update_opts(&[]).unwrap(),
            crate::CliCommand::Update(UpdateOptions {
                action: UpdateAction::Check,
                json: false,
            })
        );
        // Canonical subcommands
        assert_eq!(
            parse_update_opts(&["check".into(), "--json".into()]).unwrap(),
            crate::CliCommand::Update(UpdateOptions {
                action: UpdateAction::Check,
                json: true,
            })
        );
        assert_eq!(
            parse_update_opts(&["apply".into(), "--json".into()]).unwrap(),
            crate::CliCommand::Update(UpdateOptions {
                action: UpdateAction::Apply,
                json: true,
            })
        );
        // Backward-compatible flag aliases
        assert_eq!(
            parse_update_opts(&["--check".into(), "--json".into()]).unwrap(),
            crate::CliCommand::Update(UpdateOptions {
                action: UpdateAction::Check,
                json: true,
            })
        );
        assert_eq!(
            parse_update_opts(&["--apply".into(), "--json".into()]).unwrap(),
            crate::CliCommand::Update(UpdateOptions {
                action: UpdateAction::Apply,
                json: true,
            })
        );
        // Reject conflicting combinations and extra positionals
        assert!(parse_update_opts(&["--check".into(), "--apply".into()]).is_err());
        assert!(parse_update_opts(&["check".into(), "--check".into()]).is_err());
        assert!(parse_update_opts(&["check".into(), "--apply".into()]).is_err());
        assert!(parse_update_opts(&["apply".into(), "--check".into()]).is_err());
        assert!(parse_update_opts(&["apply".into(), "--apply".into()]).is_err());
        assert!(parse_update_opts(&["policy".into(), "--check".into()]).is_err());
        assert!(parse_update_opts(&["policy".into(), "--apply".into()]).is_err());
        assert!(parse_update_opts(&["check".into(), "extra".into()]).is_err());
        assert!(parse_update_opts(&["apply".into(), "extra".into()]).is_err());

        // `policy` defaults to `show`
        assert_eq!(
            parse_update_opts(&["policy".into(), "--json".into()]).unwrap(),
            crate::CliCommand::Update(UpdateOptions {
                action: UpdateAction::Policy(PolicyAction::Show),
                json: true,
            })
        );
        // `policy set auto` without `--yes` must fail
        let err = parse_update_opts(&["policy".into(), "set".into(), "auto".into()]).unwrap_err();
        assert!(err.contains("--yes"), "{err}");

        // `policy set auto --yes` succeeds
        assert_eq!(
            parse_update_opts(&[
                "policy".into(),
                "set".into(),
                "auto".into(),
                "--yes".into(),
                "--json".into(),
            ])
            .unwrap(),
            crate::CliCommand::Update(UpdateOptions {
                action: UpdateAction::Policy(PolicyAction::Set {
                    policy: UpdatePolicy::Auto,
                    yes: true,
                }),
                json: true,
            })
        );

        // `ask` and `off` do not require `--yes`
        assert_eq!(
            parse_update_opts(&["policy".into(), "set".into(), "off".into()]).unwrap(),
            crate::CliCommand::Update(UpdateOptions {
                action: UpdateAction::Policy(PolicyAction::Set {
                    policy: UpdatePolicy::Off,
                    yes: false,
                }),
                json: false,
            })
        );
    }

    #[test]
    fn cache_ttl_respects_24h_success_and_1h_failure_backoff() {
        let ok_cache = ReleaseCache {
            schema_version: 1,
            checked_at: 1_000_000,
            ok: true,
            latest_version: Some("0.4.0".to_owned()),
            tag: Some("v0.4.0".to_owned()),
            release_url: Some(format!("{OFFICIAL_TAG_URL_PREFIX}v0.4.0")),
            error: None,
        };
        assert!(ok_cache.is_fresh_at(1_000_000));
        assert!(ok_cache.is_fresh_at(1_000_000 + CACHE_SUCCESS_TTL_SECS - 1));
        assert!(!ok_cache.is_fresh_at(1_000_000 + CACHE_SUCCESS_TTL_SECS));

        let err_cache = ReleaseCache {
            schema_version: 1,
            checked_at: 1_000_000,
            ok: false,
            latest_version: None,
            tag: None,
            release_url: None,
            error: Some("timeout".to_owned()),
        };
        assert!(err_cache.is_fresh_at(1_000_000 + CACHE_FAILURE_BACKOFF_SECS - 1));
        assert!(!err_cache.is_fresh_at(1_000_000 + CACHE_FAILURE_BACKOFF_SECS));

        // Future timestamp (clock skew) is not treated as fresh.
        assert!(!ok_cache.is_fresh_at(999_999));
    }

    #[test]
    fn official_redirect_validator_accepts_stable_official_and_rejects_prerelease_or_foreign() {
        assert_eq!(
            parse_official_release_redirect(
                "https://github.com/dcc-mcp/agent-buddy/releases/tag/v0.4.2"
            )
            .unwrap(),
            ("0.4.2".to_owned(), "v0.4.2".to_owned())
        );
        assert_eq!(
            parse_official_release_redirect("/dcc-mcp/agent-buddy/releases/tag/v0.4.2").unwrap(),
            ("0.4.2".to_owned(), "v0.4.2".to_owned())
        );
        assert!(
            parse_official_release_redirect(
                "https://github.com/dcc-mcp/agent-buddy/releases/tag/v0.4.2-rc.1"
            )
            .is_err()
        );
        assert!(
            parse_official_release_redirect(
                "https://github.com/evil-org/agent-buddy/releases/tag/v0.4.2"
            )
            .is_err()
        );
        assert!(
            parse_official_release_redirect(
                "https://evil.example.com/dcc-mcp/agent-buddy/releases/tag/v0.4.2"
            )
            .is_err()
        );
    }

    #[test]
    fn disable_flags_and_policy_off_suppress_background_checks() {
        assert!(!is_update_check_disabled_in(|_| None, UpdatePolicy::Ask));
        assert!(is_update_check_disabled_in(|_| None, UpdatePolicy::Off));
        for (var, val) in [
            ("CI", "true"),
            ("CI", "1"),
            ("DCC_MCP_DISABLE_UPDATE_CHECK", "1"),
            ("AGENT_BUDDY_NO_UPDATE_CHECK", "1"),
            ("DCC_BUDDY_NO_UPDATE_CHECK", "1"),
        ] {
            assert!(
                is_update_check_disabled_in(
                    |k| (k == var).then(|| val.to_owned()),
                    UpdatePolicy::Auto
                ),
                "{var}={val} must disable update checks"
            );
        }
    }

    #[test]
    fn mock_http_redirect_check_parses_location_without_following() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let resp = "HTTP/1.1 302 Found\r\n\
                        Location: https://github.com/dcc-mcp/agent-buddy/releases/tag/v0.5.0\r\n\
                        Content-Length: 0\r\n\
                        Connection: close\r\n\r\n";
            stream.write_all(resp.as_bytes()).unwrap();
        });

        let res = fetch_latest_release_at(
            &format!("http://{addr}/releases/latest"),
            Duration::from_secs(2),
            parse_official_release_redirect,
        )
        .unwrap();
        assert_eq!(res, ("0.5.0".to_owned(), "v0.5.0".to_owned()));
        server.join().unwrap();
    }
}
