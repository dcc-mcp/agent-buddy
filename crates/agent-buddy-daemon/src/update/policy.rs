//! Persistent user-owned update policy (`dcc-mcp-update-policy/v1`) and same-major guard.

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use agent_buddy_protocol::{config_env, resolve_runtime_dir};
use serde::{Deserialize, Serialize};

pub const UPDATE_POLICY_SCHEMA_VERSION: u32 = 1;
pub const UPDATE_STATUS_SCHEMA: &str = "dcc-mcp-update-policy/v1";
pub const UPDATE_COMMAND: &str = "agent-buddy update --apply";
pub const POLICY_COMMAND: &str = "agent-buddy update policy set auto --yes";
pub const ENV_POLICY_PATH: &str = "AGENT_BUDDY_UPDATE_POLICY_PATH";

/// User-configured update policy (`ask` by default).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePolicy {
    #[default]
    Ask,
    Auto,
    Off,
}

impl UpdatePolicy {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Auto => "auto",
            Self::Off => "off",
        }
    }

    #[must_use]
    pub fn value_names() -> &'static [&'static str] {
        &["ask", "auto", "off"]
    }
}

impl fmt::Display for UpdatePolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for UpdatePolicy {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ask" => Ok(Self::Ask),
            "auto" => Ok(Self::Auto),
            "off" => Ok(Self::Off),
            other => Err(format!(
                "unknown update policy: {other}; valid values: {}",
                Self::value_names().join(", ")
            )),
        }
    }
}

/// On-disk persistent user policy record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyFile {
    pub schema_version: u32,
    pub policy: UpdatePolicy,
    #[serde(default)]
    pub updated_at: u64,
}

impl Default for PolicyFile {
    fn default() -> Self {
        Self {
            schema_version: UPDATE_POLICY_SCHEMA_VERSION,
            policy: UpdatePolicy::Ask,
            updated_at: 0,
        }
    }
}

/// Machine-readable update status surfaced in `status --json` and `update --check --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub schema: String,
    pub current_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub same_major: bool,
    pub policy: UpdatePolicy,
    pub effective_policy: UpdatePolicy,
    pub auto_eligible: bool,
    pub refreshes_skills: bool,
    pub update_command: String,
    pub policy_command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// Return current UNIX timestamp in seconds.
#[must_use]
pub fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Resolve the persistent user-owned update policy path.
#[must_use]
pub fn default_policy_path() -> PathBuf {
    default_policy_path_in(config_env, resolve_runtime_dir())
}

pub(crate) fn default_policy_path_in(
    read_env: impl Fn(&str) -> Option<String>,
    runtime_dir: PathBuf,
) -> PathBuf {
    if let Some(explicit) = read_env(ENV_POLICY_PATH) {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    runtime_dir.join("update-policy").join("agent-buddy.json")
}

/// Write bytes atomically to `path` by writing a unique sibling temp file and renaming.
pub(crate) fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file.tmp");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!(".{file_name}.tmp-{}-{nanos}", std::process::id()));

    {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Load a [`PolicyFile`] from `path`, returning default `Ask` when missing.
pub fn load_policy_from(path: &Path) -> Result<PolicyFile, String> {
    if !path.exists() {
        return Ok(PolicyFile::default());
    }
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read policy file {}: {e}", path.display()))?;
    let parsed: PolicyFile = serde_json::from_str(&raw)
        .map_err(|e| format!("invalid policy JSON in {}: {e}", path.display()))?;
    if parsed.schema_version != UPDATE_POLICY_SCHEMA_VERSION {
        return Err(format!(
            "unsupported policy schema_version {} in {}",
            parsed.schema_version,
            path.display()
        ));
    }
    Ok(parsed)
}

/// Load policy safely, falling back to `Ask` on missing or unreadable files.
#[must_use]
pub fn load_policy_or_default(path: &Path) -> PolicyFile {
    load_policy_from(path).unwrap_or_default()
}

/// Persist `policy` atomically to `path` with the given UNIX timestamp.
pub fn save_policy_to(
    path: &Path,
    policy: UpdatePolicy,
    now_secs: u64,
) -> Result<PolicyFile, String> {
    let record = PolicyFile {
        schema_version: UPDATE_POLICY_SCHEMA_VERSION,
        policy,
        updated_at: now_secs,
    };
    let mut json = serde_json::to_string_pretty(&record)
        .map_err(|e| format!("failed to serialize policy: {e}"))?;
    json.push('\n');
    atomic_write_bytes(path, json.as_bytes())
        .map_err(|e| format!("failed to write policy file {}: {e}", path.display()))?;
    Ok(record)
}

/// Parse a stable release version string (`0.4.0` or `v0.4.0`). Pre-releases are rejected.
#[must_use]
pub fn parse_stable_version(raw: &str) -> Option<semver::Version> {
    let trimmed = raw.trim();
    let without_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let ver = semver::Version::parse(without_v).ok()?;
    if !ver.pre.is_empty() || !ver.build.is_empty() {
        return None;
    }
    Some(ver)
}

/// True only when `latest` is a stable version strictly greater than `current` on the same major.
#[must_use]
pub fn is_same_major_upgrade(current: &semver::Version, latest: &semver::Version) -> bool {
    latest > current && latest.pre.is_empty() && latest.major == current.major
}

/// Compute [`UpdateStatus`] applying the same-major guard to `Auto` policy.
#[must_use]
pub fn evaluate_update_status(
    current_version: &str,
    latest_version: Option<&str>,
    policy: UpdatePolicy,
    checked_at: Option<u64>,
    source_url: Option<String>,
    last_error: Option<String>,
) -> UpdateStatus {
    let current_ver = parse_stable_version(current_version)
        .or_else(|| semver::Version::parse(current_version.trim()).ok());
    let latest_ver = latest_version.and_then(parse_stable_version);

    let update_available = match (&current_ver, &latest_ver) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    };
    let same_major = match (&current_ver, &latest_ver) {
        (Some(cur), Some(lat)) => lat.major == cur.major,
        _ => false,
    };

    // Major upgrades always drop back to `ask`.
    let effective_policy = if policy == UpdatePolicy::Auto && update_available && !same_major {
        UpdatePolicy::Ask
    } else {
        policy
    };
    let auto_eligible = policy == UpdatePolicy::Auto && update_available && same_major;

    UpdateStatus {
        schema: UPDATE_STATUS_SCHEMA.to_owned(),
        current_version: current_version.to_owned(),
        latest_version: latest_ver.map(|v| v.to_string()),
        update_available,
        same_major,
        policy,
        effective_policy,
        auto_eligible,
        refreshes_skills: true,
        update_command: UPDATE_COMMAND.to_owned(),
        policy_command: POLICY_COMMAND.to_owned(),
        checked_at,
        source_url,
        last_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_defaults_to_ask_when_file_absent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("update-policy").join("agent-buddy.json");
        let loaded = load_policy_from(&path).unwrap();
        assert_eq!(loaded.schema_version, 1);
        assert_eq!(loaded.policy, UpdatePolicy::Ask);
        assert_eq!(loaded.updated_at, 0);
    }

    #[test]
    fn policy_roundtrips_json_and_rejects_bad_schema_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent-buddy.json");

        let saved = save_policy_to(&path, UpdatePolicy::Auto, 1_700_000_000).unwrap();
        assert_eq!(saved.policy, UpdatePolicy::Auto);
        let loaded = load_policy_from(&path).unwrap();
        assert_eq!(loaded, saved);

        fs::write(
            &path,
            r#"{"schema_version": 99, "policy": "auto", "updated_at": 1}"#,
        )
        .unwrap();
        assert!(load_policy_from(&path).is_err());
        // Safe reader never escalates to Auto on corrupt/unsupported policy.
        assert_eq!(load_policy_or_default(&path).policy, UpdatePolicy::Ask);
    }

    #[test]
    fn same_major_guard_allows_same_major_and_drops_major_upgrade_back_to_ask() {
        let same_major = evaluate_update_status(
            "0.3.0",
            Some("0.4.1"),
            UpdatePolicy::Auto,
            Some(100),
            None,
            None,
        );
        assert!(same_major.update_available);
        assert!(same_major.same_major);
        assert_eq!(same_major.policy, UpdatePolicy::Auto);
        assert_eq!(same_major.effective_policy, UpdatePolicy::Auto);
        assert!(same_major.auto_eligible);
        assert!(same_major.refreshes_skills);
        assert_eq!(same_major.update_command, "agent-buddy update --apply");
        assert_eq!(
            same_major.policy_command,
            "agent-buddy update policy set auto --yes"
        );

        let major_bump = evaluate_update_status(
            "0.3.0",
            Some("1.0.0"),
            UpdatePolicy::Auto,
            Some(100),
            None,
            None,
        );
        assert!(major_bump.update_available);
        assert!(!major_bump.same_major);
        assert_eq!(major_bump.policy, UpdatePolicy::Auto);
        assert_eq!(major_bump.effective_policy, UpdatePolicy::Ask);
        assert!(!major_bump.auto_eligible);

        let pre_release = evaluate_update_status(
            "0.3.0",
            Some("0.4.0-rc.1"),
            UpdatePolicy::Auto,
            Some(100),
            None,
            None,
        );
        assert!(!pre_release.update_available);
        assert!(!pre_release.auto_eligible);
        assert!(pre_release.latest_version.is_none());
    }

    #[test]
    fn policy_path_uses_env_override_or_runtime_dir() {
        let rt = PathBuf::from("/tmp/dcc-rt");
        assert_eq!(
            default_policy_path_in(|_| None, rt.clone()),
            rt.join("update-policy").join("agent-buddy.json")
        );
        assert_eq!(
            default_policy_path_in(
                |k| (k == ENV_POLICY_PATH).then(|| "/custom/policy.json".to_owned()),
                rt
            ),
            PathBuf::from("/custom/policy.json")
        );
    }
}
