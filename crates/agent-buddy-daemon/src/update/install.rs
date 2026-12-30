//! Verified self-update: official release download, SHA-256 verification,
//! bounded/traversal-safe archive extraction, binary smoke test, transactional
//! binary replacement with rollback, and paired skill refresh.

use std::fs::{self, File};
use std::io::{self, Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_buddy_client::BuddyClient;
use agent_buddy_protocol::resolve_endpoint;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::policy::{
    UPDATE_STATUS_SCHEMA, UpdatePolicy, default_policy_path, load_policy_or_default, unix_now_secs,
};
use super::skill_sync::{self, RefreshedSkill, SkillSyncReport};
use super::{
    OFFICIAL_DOWNLOAD_BASE_URL, ReleaseCache, default_cache_path, fetch_latest_official_release,
    save_cache_to,
};

pub const MAX_CHECKSUMS_BYTES: u64 = 1024 * 1024;
pub const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_EXTRACTED_FILE_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_EXTRACTED_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_ARCHIVE_ENTRIES: usize = 2048;
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_REDIRECT_HOPS: usize = 5;

const ALLOWED_DOWNLOAD_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

/// Outcome emitted by `agent-buddy update apply [--json]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApplyReport {
    pub schema: String,
    pub updated: bool,
    pub previous_version: String,
    pub version: String,
    pub policy: UpdatePolicy,
    pub binaries_updated: Vec<String>,
    pub skills_refreshed: usize,
    pub skills_updated: Vec<RefreshedSkill>,
    pub reload_required: bool,
    pub daemon_restart_recommended: bool,
    pub daemon_stopped_before_update: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_error: Option<String>,
}

/// Resolve the official release target triple and archive extension for this host.
pub fn current_release_target() -> Result<(&'static str, &'static str), String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok(("x86_64-pc-windows-msvc", "zip")),
        ("linux", "x86_64") => Ok(("x86_64-unknown-linux-gnu", "tar.gz")),
        ("macos", "aarch64") => Ok(("aarch64-apple-darwin", "tar.gz")),
        ("macos", "x86_64") => Ok(("x86_64-apple-darwin", "tar.gz")),
        (os, arch) => Err(format!(
            "self-update is not supported on platform {os}/{arch}; download binaries manually from https://github.com/dcc-mcp/agent-buddy/releases"
        )),
    }
}

#[must_use]
pub fn expected_archive_name(version: &str, target: &str, ext: &str) -> String {
    format!("agent-buddy-{version}-{target}.{ext}")
}

#[must_use]
pub fn release_asset_url(version: &str, asset_name: &str) -> String {
    format!("{OFFICIAL_DOWNLOAD_BASE_URL}/v{version}/{asset_name}")
}

/// Check that a URL uses HTTPS and belongs to the official GitHub release host allowlist.
#[must_use]
pub fn is_allowed_download_url(url_str: &str) -> bool {
    let Some(rest) = url_str.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    ALLOWED_DOWNLOAD_HOSTS.contains(&host.as_str())
}

/// Download a bounded HTTPS response, validating every redirect hop against [`is_allowed_download_url`].
pub fn http_get_bounded(url: &str, max_bytes: u64, timeout: Duration) -> Result<Vec<u8>, String> {
    http_get_bounded_with(url, max_bytes, timeout, is_allowed_download_url)
}

pub(crate) fn http_get_bounded_with(
    url: &str,
    max_bytes: u64,
    timeout: Duration,
    allow_url: fn(&str) -> bool,
) -> Result<Vec<u8>, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(timeout)
        .redirects(0)
        .user_agent(concat!("agent-buddy/", env!("CARGO_PKG_VERSION")))
        .build();

    let mut current_url = url.to_owned();
    for hop in 0..=MAX_REDIRECT_HOPS {
        if !allow_url(&current_url) {
            return Err(format!("refusing untrusted download URL: {current_url}"));
        }
        let resp = match agent.get(&current_url).call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                return Err(format!(
                    "HTTP {code} downloading {current_url}: {}",
                    r.status_text()
                ));
            }
            Err(ureq::Error::Transport(err)) => {
                return Err(format!("network error downloading {current_url}: {err}"));
            }
        };

        let status = resp.status();
        if (300..400).contains(&status) {
            if hop == MAX_REDIRECT_HOPS {
                return Err(format!("too many redirects downloading {url}"));
            }
            let location = resp.header("location").ok_or_else(|| {
                format!("HTTP {status} redirect without Location from {current_url}")
            })?;
            current_url = resolve_redirect_url(&current_url, location)?;
            continue;
        }
        if status != 200 {
            return Err(format!(
                "unexpected HTTP {status} downloading {current_url}"
            ));
        }

        if let Some(len_str) = resp.header("content-length")
            && let Ok(len) = len_str.trim().parse::<u64>()
            && len > max_bytes
        {
            return Err(format!(
                "response from {current_url} ({len} bytes) exceeds size limit ({max_bytes} bytes)"
            ));
        }

        let mut buf = Vec::new();
        let mut reader = resp.into_reader().take(max_bytes.saturating_add(1));
        reader
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed reading response body from {current_url}: {e}"))?;
        if buf.len() as u64 > max_bytes {
            return Err(format!(
                "download from {current_url} exceeded size limit ({max_bytes} bytes)"
            ));
        }
        return Ok(buf);
    }

    Err(format!("redirect loop downloading {url}"))
}

fn resolve_redirect_url(base: &str, location: &str) -> Result<String, String> {
    if location.starts_with("https://") || location.starts_with("http://") {
        return Ok(location.to_owned());
    }
    if location.starts_with('/')
        && let Some(scheme_end) = base.find("://")
    {
        let after_scheme = &base[scheme_end + 3..];
        let origin_end = after_scheme
            .find('/')
            .map(|i| scheme_end + 3 + i)
            .unwrap_or(base.len());
        return Ok(format!("{}{location}", &base[..origin_end]));
    }
    Err(format!(
        "invalid redirect location {location:?} from {base}"
    ))
}

/// Parse a `SHA256SUMS.txt` file and return the expected lowercase hex digest for `expected_filename`.
pub fn parse_sha256sums(contents: &str, expected_filename: &str) -> Result<String, String> {
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(rest) = parts.next() else {
            continue;
        };
        let fname = rest.trim().trim_start_matches('*').trim_start_matches("./");
        if fname == expected_filename {
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!(
                    "malformed SHA-256 digest for {expected_filename} in SHA256SUMS"
                ));
            }
            return Ok(hash.to_ascii_lowercase());
        }
    }
    Err(format!(
        "checksum for {expected_filename} not found in SHA256SUMS"
    ))
}

#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Verify SHA-256 of `data` against `expected_hex` BEFORE unpacking.
pub fn verify_sha256_bytes(data: &[u8], expected_hex: &str) -> Result<(), String> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected SHA-256 digest is malformed".to_owned());
    }
    let actual = sha256_hex(data);
    if actual != expected {
        return Err(format!(
            "SHA-256 verification failed: expected {expected}, got {actual}"
        ));
    }
    Ok(())
}

/// Validate that an archive member path is strictly relative and free of traversal (`..`),
/// drive prefixes, root slashes, or NUL bytes.
pub fn validate_archive_rel_path(raw_path: &str) -> Result<PathBuf, String> {
    if raw_path.is_empty() || raw_path.contains('\0') {
        return Err(format!("invalid empty or NUL archive path: {raw_path:?}"));
    }
    if raw_path.starts_with('/') || raw_path.starts_with('\\') {
        return Err(format!("refusing absolute archive path: {raw_path:?}"));
    }
    let normalized = raw_path.replace('\\', "/");
    let mut out = PathBuf::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." || segment.contains(':') {
            return Err(format!(
                "refusing unsafe archive path traversal or drive prefix: {raw_path:?}"
            ));
        }
        out.push(segment);
    }
    if out.as_os_str().is_empty() {
        return Err(format!("archive path resolves to empty: {raw_path:?}"));
    }
    for comp in out.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(format!(
                    "refusing non-normal archive component in {raw_path:?}"
                ));
            }
        }
    }
    Ok(out)
}

/// Safely extract a `.zip` archive with traversal, symlink, entry-count, and size limits.
pub fn extract_zip_safely(zip_bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("invalid zip archive: {e}"))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "archive has {} entries, exceeding limit {MAX_ARCHIVE_ENTRIES}",
            archive.len()
        ));
    }

    let mut total_written: u64 = 0;
    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("failed reading zip entry #{idx}: {e}"))?;

        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|mode| (mode & 0o17_0000) == 0o12_0000)
        {
            return Err(format!(
                "refusing symlink entry inside zip archive: {}",
                entry.name()
            ));
        }

        let raw_name = entry.name().to_owned();
        if raw_name.trim_end_matches(['/', '\\']).is_empty() {
            continue;
        }
        let rel = validate_archive_rel_path(&raw_name)?;
        let out_path = dest.join(&rel);

        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("failed creating dir {}: {e}", out_path.display()))?;
            continue;
        }

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed creating parent {}: {e}", parent.display()))?;
        }

        let remaining = MAX_EXTRACTED_TOTAL_BYTES.saturating_sub(total_written);
        let entry_cap = MAX_EXTRACTED_FILE_BYTES.min(remaining);
        let written = copy_bounded(&mut entry, &out_path, entry_cap, &raw_name)?;
        total_written = total_written.saturating_add(written);
        set_exec_mode_if_unix(&out_path, entry.unix_mode());
    }
    Ok(())
}

/// Safely extract a `.tar.gz` archive with traversal, symlink/hardlink, entry-count, and size limits.
pub fn extract_tar_gz_safely(tar_gz_bytes: &[u8], dest: &Path) -> Result<(), String> {
    let gz = flate2::read::GzDecoder::new(Cursor::new(tar_gz_bytes));
    let mut archive = tar::Archive::new(gz);
    let entries = archive
        .entries()
        .map_err(|e| format!("invalid tar.gz archive: {e}"))?;

    let mut count = 0usize;
    let mut total_written: u64 = 0;

    for entry_res in entries {
        count += 1;
        if count > MAX_ARCHIVE_ENTRIES {
            return Err(format!(
                "archive exceeds maximum entry limit ({MAX_ARCHIVE_ENTRIES})"
            ));
        }
        let mut entry = entry_res.map_err(|e| format!("failed reading tar entry: {e}"))?;
        let entry_type = entry.header().entry_type();
        let mode = entry.header().mode().ok();
        let raw_path = entry
            .path()
            .map_err(|e| format!("invalid tar entry path: {e}"))?
            .to_string_lossy()
            .into_owned();

        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(format!(
                "refusing symlink/hardlink entry inside tar.gz archive: {raw_path}"
            ));
        }
        if !(entry_type.is_file() || entry_type.is_dir()) {
            return Err(format!(
                "refusing unsupported tar entry type {entry_type:?} at {raw_path}"
            ));
        }
        if raw_path == "." || raw_path == "./" {
            continue;
        }

        let rel = validate_archive_rel_path(&raw_path)?;
        let out_path = dest.join(&rel);

        if entry_type.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("failed creating dir {}: {e}", out_path.display()))?;
            continue;
        }

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed creating parent {}: {e}", parent.display()))?;
        }

        let remaining = MAX_EXTRACTED_TOTAL_BYTES.saturating_sub(total_written);
        let entry_cap = MAX_EXTRACTED_FILE_BYTES.min(remaining);
        let written = copy_bounded(&mut entry, &out_path, entry_cap, &raw_path)?;
        total_written = total_written.saturating_add(written);
        set_exec_mode_if_unix(&out_path, mode);
    }
    Ok(())
}

fn copy_bounded(
    reader: &mut impl Read,
    out_path: &Path,
    cap: u64,
    label: &str,
) -> Result<u64, String> {
    let mut file = File::create(out_path)
        .map_err(|e| format!("failed creating {}: {e}", out_path.display()))?;
    let mut limited = reader.take(cap.saturating_add(1));
    let mut buf = [0u8; 32 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = limited
            .read(&mut buf)
            .map_err(|e| format!("failed reading archive entry {label}: {e}"))?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > cap {
            let _ = file.flush();
            let _ = fs::remove_file(out_path);
            return Err(format!(
                "archive entry {label} exceeded extraction size limit ({cap} bytes)"
            ));
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("failed writing {}: {e}", out_path.display()))?;
    }
    file.flush()
        .map_err(|e| format!("failed flushing {}: {e}", out_path.display()))?;
    Ok(total)
}

fn set_exec_mode_if_unix(path: &Path, mode: Option<u32>) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = match mode {
            Some(m) if (m & 0o111) != 0 => 0o755,
            _ => {
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if matches!(name, "agent-buddy" | "agent-buddy-daemon") {
                    0o755
                } else {
                    return;
                }
            }
        };
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(perms));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

/// Smoke-test a staged binary with `--version`, requiring exit 0 and matching version.
pub fn smoke_test_binary(bin_path: &Path, expected_version: &str) -> Result<(), String> {
    if !bin_path.is_file() {
        return Err(format!("missing staged binary {}", bin_path.display()));
    }
    set_exec_mode_if_unix(bin_path, Some(0o755));
    let output = std::process::Command::new(bin_path)
        .arg("--version")
        .output()
        .map_err(|e| format!("failed running {} --version: {e}", bin_path.display()))?;
    if !output.status.success() {
        return Err(format!(
            "staged binary {} --version failed with status {}",
            bin_path.display(),
            output.status
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let reported = crate::parse_reported_daemon_version(&stdout).ok_or_else(|| {
        format!(
            "staged binary {} --version returned unparseable output: {:?}",
            bin_path.display(),
            stdout.trim()
        )
    })?;
    if reported != expected_version {
        return Err(format!(
            "staged binary {} reported version {reported}, expected {expected_version}",
            bin_path.display()
        ));
    }
    Ok(())
}

/// Stage `staged` into a unique temp file in `target`'s parent directory with final
/// permissions set before publishing, then replace `target` while retaining `backup`.
pub(crate) fn swap_file_with_backup(
    staged: &Path,
    target: &Path,
    backup: &Path,
) -> io::Result<bool> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("binary");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let publish_tmp = parent.join(format!(".{file_name}.stage-{}-{stamp}", std::process::id()));

    {
        let mut src = File::open(staged)?;
        let mut dst = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&publish_tmp)?;
        if let Err(err) = io::copy(&mut src, &mut dst).and_then(|_| dst.sync_all()) {
            drop(dst);
            let _ = fs::remove_file(&publish_tmp);
            return Err(err);
        }
    }
    set_exec_mode_if_unix(&publish_tmp, Some(0o755));

    let had_existing = target.exists();
    if had_existing && backup.exists() {
        let _ = fs::remove_file(backup);
    }

    #[cfg(unix)]
    {
        if had_existing
            && let Err(err) =
                fs::hard_link(target, backup).or_else(|_| fs::copy(target, backup).map(|_| ()))
        {
            let _ = fs::remove_file(&publish_tmp);
            return Err(err);
        }
        if let Err(err) = fs::rename(&publish_tmp, target) {
            let _ = fs::remove_file(&publish_tmp);
            if had_existing {
                let _ = fs::remove_file(backup);
            }
            return Err(err);
        }
    }

    #[cfg(not(unix))]
    {
        if had_existing && let Err(err) = fs::rename(target, backup) {
            let _ = fs::remove_file(&publish_tmp);
            return Err(err);
        }
        if let Err(err) = fs::rename(&publish_tmp, target) {
            let _ = fs::remove_file(&publish_tmp);
            if had_existing {
                let _ = fs::rename(backup, target);
            }
            return Err(err);
        }
    }

    Ok(had_existing)
}

pub(crate) fn rollback_file_from_backup(
    target: &Path,
    backup: &Path,
    had_existing: bool,
) -> io::Result<bool> {
    if !had_existing {
        if target.exists() {
            fs::remove_file(target)?;
            return Ok(true);
        }
        return Ok(false);
    }
    if target.exists() {
        fs::remove_file(target)?;
    }
    fs::rename(backup, target)?;
    Ok(true)
}

fn canonical_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub(crate) fn validate_daemon_bin_override_for_update_in(
    current_exe: &Path,
    read_env: impl Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let ext = std::env::consts::EXE_SUFFIX;
    let daemon_name = format!("agent-buddy-daemon{ext}");
    let bin_dir = current_exe
        .parent()
        .ok_or_else(|| format!("cannot determine bin dir for {}", current_exe.display()))?;
    let current_name = current_exe
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let expected_daemon = if current_name.eq_ignore_ascii_case(&daemon_name) {
        current_exe.to_path_buf()
    } else {
        bin_dir.join(&daemon_name)
    };

    let resolved = crate::resolve_daemon_binary_path_in(read_env);
    if resolved.exists() && canonical_or_self(&resolved) != canonical_or_self(&expected_daemon) {
        return Err(format!(
            "AGENT_BUDDY_DAEMON_BIN points to {} outside {}; self-update cannot safely update an external daemon binary alongside {}. Update {} manually from https://github.com/dcc-mcp/agent-buddy/releases or unset AGENT_BUDDY_DAEMON_BIN and re-run.",
            resolved.display(),
            bin_dir.display(),
            current_exe.display(),
            resolved.display(),
        ));
    }
    Ok(())
}

fn preflight_staged_binaries(
    staged_dir: &Path,
    current_exe: &Path,
    expected_version: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let ext = std::env::consts::EXE_SUFFIX;
    let cli_name = format!("agent-buddy{ext}");
    let daemon_name = format!("agent-buddy-daemon{ext}");

    let staged_cli = staged_dir.join(&cli_name);
    let staged_daemon = staged_dir.join(&daemon_name);

    smoke_test_binary(&staged_cli, expected_version)?;
    smoke_test_binary(&staged_daemon, expected_version)?;

    validate_daemon_bin_override_for_update_in(current_exe, agent_buddy_protocol::config_env)?;

    Ok((staged_cli, staged_daemon))
}

pub(crate) fn replace_pair_with_rollback(
    staged_cli: &Path,
    staged_daemon: &Path,
    current_exe: &Path,
    self_replacer: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<Vec<String>, String> {
    let ext = std::env::consts::EXE_SUFFIX;
    let cli_name = format!("agent-buddy{ext}");
    let daemon_name = format!("agent-buddy-daemon{ext}");

    let bin_dir = current_exe
        .parent()
        .ok_or_else(|| format!("cannot determine bin dir for {}", current_exe.display()))?;
    let current_name = current_exe
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let (self_staged, sibling_name, sibling_staged) =
        if current_name.eq_ignore_ascii_case(&daemon_name) {
            (staged_daemon, cli_name.as_str(), staged_cli)
        } else {
            (staged_cli, daemon_name.as_str(), staged_daemon)
        };

    let target_sibling = bin_dir.join(sibling_name);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let backup_sibling = bin_dir.join(format!(".{sibling_name}.bak-{pid}-{stamp}"));
    let backup_self = bin_dir.join(format!(
        ".{}.bak-{pid}-{stamp}",
        if current_name.is_empty() {
            cli_name.as_str()
        } else {
            current_name
        }
    ));

    let self_backup_bytes = if current_exe.exists() {
        fs::copy(current_exe, &backup_self).map_err(|e| {
            format!(
                "failed creating backup of current executable {}: {e}",
                current_exe.display()
            )
        })?;
        fs::read(&backup_self).ok()
    } else {
        None
    };

    let had_sibling = match swap_file_with_backup(sibling_staged, &target_sibling, &backup_sibling)
    {
        Ok(had) => had,
        Err(e) => {
            let _ = fs::remove_file(&backup_self);
            return Err(format!(
                "failed replacing {}: {e}",
                target_sibling.display()
            ));
        }
    };

    if let Err(err) = self_replacer(self_staged) {
        let mut restored = Vec::new();
        let mut restore_failed = Vec::new();

        match rollback_file_from_backup(&target_sibling, &backup_sibling, had_sibling) {
            Ok(true) => restored.push(target_sibling.display().to_string()),
            Ok(false) => {}
            Err(r_err) => restore_failed.push(format!(
                "{} (backup at {}): {r_err}",
                target_sibling.display(),
                backup_sibling.display()
            )),
        }

        if backup_self.exists() {
            if !current_exe.exists() {
                match fs::rename(&backup_self, current_exe) {
                    Ok(()) => {
                        set_exec_mode_if_unix(current_exe, Some(0o755));
                        restored.push(current_exe.display().to_string());
                    }
                    Err(r_err) => restore_failed.push(format!(
                        "{} (backup at {}): {r_err}",
                        current_exe.display(),
                        backup_self.display()
                    )),
                }
            } else {
                let untouched = self_backup_bytes
                    .as_ref()
                    .is_some_and(|orig| fs::read(current_exe).ok().as_ref() == Some(orig));
                if untouched {
                    let _ = fs::remove_file(&backup_self);
                } else {
                    match swap_file_with_backup(
                        &backup_self,
                        current_exe,
                        &backup_self.with_extension("restore"),
                    ) {
                        Ok(_) => {
                            let _ = fs::remove_file(backup_self.with_extension("restore"));
                            let _ = fs::remove_file(&backup_self);
                            restored.push(current_exe.display().to_string());
                        }
                        Err(r_err) => restore_failed.push(format!(
                            "{} (backup at {}): {r_err}",
                            current_exe.display(),
                            backup_self.display()
                        )),
                    }
                }
            }
        }

        let mut detail = format!(
            "failed replacing current executable {}: {err}",
            current_exe.display()
        );
        if !restored.is_empty() {
            detail.push_str(&format!(" (rolled back {})", restored.join(", ")));
        }
        if !restore_failed.is_empty() {
            detail.push_str(&format!(
                "; rollback incomplete for: {}",
                restore_failed.join("; ")
            ));
        }
        return Err(detail);
    }

    let _ = fs::remove_file(&backup_self);
    if had_sibling {
        // On Windows, a running daemon may hold the old backup file open until it exits.
        let _ = fs::remove_file(&backup_sibling);
    }

    Ok(vec![
        "agent-buddy".to_owned(),
        "agent-buddy-daemon".to_owned(),
    ])
}

fn stop_daemon_before_update() -> Result<bool, String> {
    let endpoint = resolve_endpoint();
    let client = BuddyClient::try_connect_admin(endpoint.clone());
    if !client.is_connected() {
        return Ok(false);
    }
    let Some(ack) = client.query_ack(None, Duration::from_millis(300)) else {
        return Err(
            "could not query agent-buddy-daemon activity before update; retry shortly".to_owned(),
        );
    };
    if ack.has_active_work || ack.snapshot.sessions.iter().any(crate::is_session_active) {
        return Err(
            "active agent-buddy-daemon work prevents update; finish or cancel it and retry"
                .to_owned(),
        );
    }
    let Some(quit_ack) = client.quit_if_idle(Duration::from_millis(1_500)) else {
        return Err(
            "running agent-buddy-daemon did not accept the graceful shutdown request before update (it may predate this CLI); stop or restart that daemon manually and retry"
                .to_owned(),
        );
    };
    if !quit_ack.ok {
        return match quit_ack.reason.as_deref() {
            Some("active_work") => Err(
                "active agent-buddy-daemon work prevents update; finish or cancel it and retry"
                    .to_owned(),
            ),
            _ => Err("agent-buddy-daemon did not accept graceful shutdown before update".into()),
        };
    }
    let pid = if quit_ack.pid != 0 {
        quit_ack.pid
    } else {
        crate::probe_daemon(&endpoint).map(|p| p.pid).unwrap_or(0)
    };
    // Allow headroom for the guardian's 2s health-check loop to observe child exit.
    crate::wait_for_daemon_exit(pid, &endpoint, Duration::from_millis(5_000)).map_err(|_| {
        "agent-buddy-daemon did not exit within the graceful shutdown window".to_owned()
    })?;
    Ok(true)
}

/// Execute `agent-buddy update apply [--json]`.
pub fn run_update_apply(json: bool) -> i32 {
    match apply_latest_update() {
        Ok(report) => {
            if let Some(ref err) = report.skills_error {
                let prefix = if report.binaries_updated.is_empty() {
                    format!("warning: binaries are at v{}", report.version)
                } else {
                    format!("warning: binaries were updated to v{}", report.version)
                };
                eprintln!("{prefix}, but paired skill refresh failed: {err}");
            }
            if json {
                match serde_json::to_string_pretty(&report) {
                    Ok(rendered) => println!("{rendered}"),
                    Err(err) => {
                        eprintln!("error: failed to serialize update report: {err}");
                        return 1;
                    }
                }
            } else if !report.updated {
                println!("agent-buddy v{} is already up to date.", report.version);
            } else {
                if report.daemon_stopped_before_update {
                    println!(
                        "Stopped the idle agent-buddy-daemon gracefully before replacing binaries."
                    );
                }
                if !report.binaries_updated.is_empty() {
                    println!(
                        "Updated DCC Buddy from v{} to v{} ({}).",
                        report.previous_version,
                        report.version,
                        report.binaries_updated.join(", ")
                    );
                } else {
                    println!("DCC Buddy binaries are already at v{}.", report.version);
                }
                if report.skills_refreshed > 0 {
                    println!(
                        "Refreshed {} paired skill(s); reload your agent session to pick up updated instructions.",
                        report.skills_refreshed
                    );
                }
                if report.daemon_restart_recommended {
                    println!(
                        "A running agent-buddy-daemon was detected; restart it when active work completes to run v{}.",
                        report.version
                    );
                }
            }
            if !report.updated && report.skills_error.is_some() {
                1
            } else {
                0
            }
        }
        Err(err) => {
            if json {
                match serde_json::to_string_pretty(&serde_json::json!({
                    "schema": UPDATE_STATUS_SCHEMA,
                    "updated": false,
                    "error": err,
                })) {
                    Ok(rendered) => println!("{rendered}"),
                    Err(ser_err) => {
                        eprintln!("error: {err} (failed to serialize JSON: {ser_err})");
                    }
                }
            } else {
                eprintln!("error: {err}");
            }
            1
        }
    }
}

fn apply_latest_update() -> Result<ApplyReport, String> {
    let current_ver_str = crate::ipc::DAEMON_VERSION;
    let current_ver = semver::Version::parse(current_ver_str)
        .map_err(|e| format!("invalid current version {current_ver_str}: {e}"))?;
    let policy = load_policy_or_default(&default_policy_path()).policy;

    let (latest_ver_str, tag) = fetch_latest_official_release()?;
    let latest_ver = semver::Version::parse(&latest_ver_str)
        .map_err(|e| format!("invalid latest version {latest_ver_str}: {e}"))?;

    let cache_path = default_cache_path();
    let _ = save_cache_to(
        &cache_path,
        &ReleaseCache {
            schema_version: 1,
            checked_at: unix_now_secs(),
            ok: true,
            latest_version: Some(latest_ver_str.clone()),
            tag: Some(tag.clone()),
            release_url: Some(format!("{}{tag}", super::OFFICIAL_TAG_URL_PREFIX)),
            error: None,
        },
    );

    let roots = skill_sync::discover_skill_roots();
    let needs_binary_update = latest_ver > current_ver;
    if !needs_binary_update && !skill_sync::has_outdated_installed_skills(&current_ver, &roots) {
        return Ok(ApplyReport {
            schema: UPDATE_STATUS_SCHEMA.to_owned(),
            updated: false,
            previous_version: current_ver_str.to_owned(),
            version: current_ver_str.to_owned(),
            policy,
            binaries_updated: Vec::new(),
            skills_refreshed: 0,
            skills_updated: Vec::new(),
            reload_required: false,
            daemon_restart_recommended: false,
            daemon_stopped_before_update: false,
            skills_error: None,
        });
    }

    let archive_version = if needs_binary_update {
        latest_ver_str.clone()
    } else {
        current_ver_str.to_owned()
    };

    let (target, ext) = current_release_target()?;
    let archive_name = expected_archive_name(&archive_version, target, ext);
    let checksums_url = release_asset_url(&archive_version, "SHA256SUMS.txt");
    let archive_url = release_asset_url(&archive_version, &archive_name);

    let checksums_bytes = http_get_bounded(&checksums_url, MAX_CHECKSUMS_BYTES, DOWNLOAD_TIMEOUT)?;
    let checksums_text = String::from_utf8(checksums_bytes)
        .map_err(|_| "SHA256SUMS.txt is not valid UTF-8".to_owned())?;
    let expected_sha256 = parse_sha256sums(&checksums_text, &archive_name)?;

    let archive_bytes = http_get_bounded(&archive_url, MAX_ARCHIVE_BYTES, DOWNLOAD_TIMEOUT)?;
    verify_sha256_bytes(&archive_bytes, &expected_sha256)?;

    let staging =
        tempfile::tempdir().map_err(|e| format!("failed creating staging tempdir: {e}"))?;
    if ext == "zip" {
        extract_zip_safely(&archive_bytes, staging.path())?;
    } else {
        extract_tar_gz_safely(&archive_bytes, staging.path())?;
    }

    let (daemon_stopped_before_update, binaries_updated) = if needs_binary_update {
        let current_exe = std::env::current_exe()
            .map_err(|e| format!("failed resolving current executable path: {e}"))?;
        // Complete non-mutating staged binary and override validation before stopping the daemon.
        let (staged_cli, staged_daemon) =
            preflight_staged_binaries(staging.path(), &current_exe, &latest_ver_str)?;
        let stopped = stop_daemon_before_update()?;
        let updated = replace_pair_with_rollback(&staged_cli, &staged_daemon, &current_exe, |p| {
            self_replace::self_replace(p)
        })?;
        (stopped, updated)
    } else {
        (false, Vec::new())
    };

    let bundled_skills = staging.path().join("skills");
    let sync_result = skill_sync::sync_skills_from_dir(&bundled_skills, &roots);
    let daemon_running = if needs_binary_update {
        crate::probe_daemon(&agent_buddy_protocol::resolve_endpoint()).is_some()
    } else {
        false
    };

    Ok(finalize_apply_after_binary_swap(
        current_ver_str,
        &archive_version,
        policy,
        binaries_updated,
        daemon_running,
        daemon_stopped_before_update,
        sync_result,
    ))
}

fn finalize_apply_after_binary_swap(
    previous_version: &str,
    new_version: &str,
    policy: UpdatePolicy,
    binaries_updated: Vec<String>,
    daemon_restart_recommended: bool,
    daemon_stopped_before_update: bool,
    sync_result: Result<SkillSyncReport, String>,
) -> ApplyReport {
    let (skills_refreshed, skills_updated, skills_error) = match sync_result {
        Ok(SkillSyncReport {
            skills_refreshed,
            updated,
            ..
        }) => (skills_refreshed, updated, None),
        Err(err) => (0, Vec::new(), Some(err)),
    };

    let updated = !binaries_updated.is_empty() || skills_refreshed > 0;
    ApplyReport {
        schema: UPDATE_STATUS_SCHEMA.to_owned(),
        updated,
        previous_version: previous_version.to_owned(),
        version: new_version.to_owned(),
        policy,
        binaries_updated,
        skills_refreshed,
        skills_updated,
        reload_required: skills_refreshed > 0,
        daemon_restart_recommended,
        daemon_stopped_before_update,
        skills_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    #[test]
    fn sha256sums_parser_and_verifier_accept_valid_and_reject_tampered() {
        let payload = b"official release bytes";
        let digest = sha256_hex(payload);
        let sums = format!(
            "0000000000000000000000000000000000000000000000000000000000000000  other.zip\n\
             {digest} *./agent-buddy-0.4.0-x86_64-pc-windows-msvc.zip\n"
        );
        let parsed =
            parse_sha256sums(&sums, "agent-buddy-0.4.0-x86_64-pc-windows-msvc.zip").unwrap();
        assert_eq!(parsed, digest);
        assert!(verify_sha256_bytes(payload, &parsed).is_ok());
        assert!(verify_sha256_bytes(b"tampered", &parsed).is_err());
        assert!(parse_sha256sums(&sums, "missing.zip").is_err());
    }

    #[test]
    fn url_allowlist_restricts_to_official_github_https_hosts() {
        assert!(is_allowed_download_url(
            "https://github.com/dcc-mcp/agent-buddy/releases/download/v0.4.0/SHA256SUMS.txt"
        ));
        assert!(is_allowed_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(!is_allowed_download_url(
            "http://github.com/dcc-mcp/agent-buddy"
        ));
        assert!(!is_allowed_download_url(
            "https://evil.example.com/archive.zip"
        ));
        assert!(!is_allowed_download_url(
            "https://github.com@evil.example.com/x"
        ));
    }

    #[test]
    fn archive_path_validator_blocks_traversal_and_absolute_paths() {
        assert_eq!(
            validate_archive_rel_path("skills/agent-buddy-driver/SKILL.md").unwrap(),
            PathBuf::from("skills/agent-buddy-driver/SKILL.md")
        );
        assert!(validate_archive_rel_path("../evil").is_err());
        assert!(validate_archive_rel_path("skills/../../evil").is_err());
        assert!(validate_archive_rel_path("/etc/passwd").is_err());
        assert!(validate_archive_rel_path(r"C:\Windows\System32\cmd.exe").is_err());
        assert!(validate_archive_rel_path("foo\0bar").is_err());
    }

    #[test]
    fn zip_extractor_rejects_traversal_and_symlinks_and_extracts_valid_files() {
        let mut bad_buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut bad_buf);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("../escape.txt", opts).unwrap();
            zw.write_all(b"boom").unwrap();
            zw.finish().unwrap();
        }
        let dest = tempfile::tempdir().unwrap();
        assert!(extract_zip_safely(&bad_buf.into_inner(), dest.path()).is_err());

        let mut symlink_buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut symlink_buf);
            let opts = zip::write::SimpleFileOptions::default();
            zw.add_symlink("link", "/etc/passwd", opts).unwrap();
            zw.finish().unwrap();
        }
        assert!(extract_zip_safely(&symlink_buf.into_inner(), dest.path()).is_err());

        let mut good_buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut good_buf);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("skills/agent-buddy-driver/SKILL.md", opts)
                .unwrap();
            zw.write_all(b"# driver").unwrap();
            zw.finish().unwrap();
        }
        extract_zip_safely(&good_buf.into_inner(), dest.path()).unwrap();
        assert_eq!(
            fs::read_to_string(dest.path().join("skills/agent-buddy-driver/SKILL.md")).unwrap(),
            "# driver"
        );
    }

    #[test]
    fn tar_gz_extractor_rejects_symlinks_and_traversal() {
        let mut tar_data = Vec::new();
        {
            let enc = GzEncoder::new(&mut tar_data, Compression::default());
            let mut builder = tar::Builder::new(enc);
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            header.set_cksum();
            builder
                .append_link(&mut header, "evil-link", "/etc/passwd")
                .unwrap();
            builder.finish().unwrap();
        }
        let dest = tempfile::tempdir().unwrap();
        assert!(extract_tar_gz_safely(&tar_data, dest.path()).is_err());
    }

    #[test]
    fn swap_file_with_backup_supports_transactional_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("agent-buddy-daemon.exe");
        let staged = dir.path().join("staged-daemon.exe");
        let backup = dir.path().join(".agent-buddy-daemon.exe.bak");

        fs::write(&target, b"old-binary").unwrap();
        fs::write(&staged, b"new-binary").unwrap();

        let had = swap_file_with_backup(&staged, &target, &backup).unwrap();
        assert!(had);
        assert_eq!(fs::read(&target).unwrap(), b"new-binary");

        assert!(rollback_file_from_backup(&target, &backup, had).unwrap());
        assert_eq!(fs::read(&target).unwrap(), b"old-binary");
    }

    #[test]
    fn daemon_bin_override_in_another_dir_fails_before_touching_binaries() {
        let tmp = tempfile::tempdir().unwrap();
        let bin_dir = tmp.path().join("bin");
        let external_dir = tmp.path().join("external");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&external_dir).unwrap();

        let ext = std::env::consts::EXE_SUFFIX;
        let current_exe = bin_dir.join(format!("agent-buddy{ext}"));
        let sibling_daemon = bin_dir.join(format!("agent-buddy-daemon{ext}"));
        let external_daemon = external_dir.join(format!("agent-buddy-daemon{ext}"));
        fs::write(&current_exe, b"cli").unwrap();
        fs::write(&sibling_daemon, b"daemon").unwrap();
        fs::write(&external_daemon, b"external-daemon").unwrap();

        // Unset -> ok
        assert!(validate_daemon_bin_override_for_update_in(&current_exe, |_| None).is_ok());

        // Same sibling -> ok
        let sibling_str = sibling_daemon.to_string_lossy().into_owned();
        assert!(
            validate_daemon_bin_override_for_update_in(&current_exe, |k| {
                (k == "AGENT_BUDDY_DAEMON_BIN").then(|| sibling_str.clone())
            })
            .is_ok()
        );

        // External existing daemon -> Err with manual instructions
        let ext_str = external_daemon.to_string_lossy().into_owned();
        let err = validate_daemon_bin_override_for_update_in(&current_exe, |k| {
            (k == "AGENT_BUDDY_DAEMON_BIN").then(|| ext_str.clone())
        })
        .unwrap_err();
        assert!(err.contains("AGENT_BUDDY_DAEMON_BIN"), "{err}");
        assert!(err.contains("releases"), "{err}");
    }

    #[test]
    fn pair_rollback_restores_both_cli_and_sibling_and_reports_only_restored() {
        let tmp = tempfile::tempdir().unwrap();
        let bin_dir = tmp.path().join("bin");
        let staged_dir = tmp.path().join("staged");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&staged_dir).unwrap();

        let ext = std::env::consts::EXE_SUFFIX;
        let cli = bin_dir.join(format!("agent-buddy{ext}"));
        let daemon = bin_dir.join(format!("agent-buddy-daemon{ext}"));
        let staged_cli = staged_dir.join(format!("agent-buddy{ext}"));
        let staged_daemon = staged_dir.join(format!("agent-buddy-daemon{ext}"));

        fs::write(&cli, b"old-cli").unwrap();
        fs::write(&daemon, b"old-daemon").unwrap();
        fs::write(&staged_cli, b"new-cli").unwrap();
        fs::write(&staged_daemon, b"new-daemon").unwrap();

        let cli_str = cli.to_string_lossy();
        let daemon_str = daemon.to_string_lossy();

        // Case 1: self_replacer moves/removes CLI before failing -> BOTH CLI and sibling restored
        let err_both = replace_pair_with_rollback(&staged_cli, &staged_daemon, &cli, |_| {
            let _ = fs::remove_file(&cli);
            Err(io::Error::other("injected self-replace crash"))
        })
        .unwrap_err();
        assert_eq!(fs::read(&cli).unwrap(), b"old-cli");
        assert_eq!(fs::read(&daemon).unwrap(), b"old-daemon");
        let rolled_both: Vec<&str> = err_both
            .split("(rolled back ")
            .nth(1)
            .and_then(|s| s.strip_suffix(')'))
            .expect("expected rolled back list")
            .split(", ")
            .collect();
        assert!(rolled_both.contains(&daemon_str.as_ref()), "{err_both}");
        assert!(rolled_both.contains(&cli_str.as_ref()), "{err_both}");

        // Case 2: self_replacer fails without modifying CLI -> only sibling is reported rolled back
        let err_sibling = replace_pair_with_rollback(&staged_cli, &staged_daemon, &cli, |_| {
            Err(io::Error::other("injected early error"))
        })
        .unwrap_err();
        assert_eq!(fs::read(&cli).unwrap(), b"old-cli");
        assert_eq!(fs::read(&daemon).unwrap(), b"old-daemon");
        let rolled_sibling: Vec<&str> = err_sibling
            .split("(rolled back ")
            .nth(1)
            .and_then(|s| s.strip_suffix(')'))
            .expect("expected rolled back list")
            .split(", ")
            .collect();
        assert_eq!(rolled_sibling, vec![daemon_str.as_ref()], "{err_sibling}");
    }

    #[test]
    fn skill_only_refresh_when_binaries_up_to_date_sets_updated_true_when_skills_sync() {
        let report = finalize_apply_after_binary_swap(
            "0.4.0",
            "0.4.0",
            UpdatePolicy::Ask,
            Vec::new(),
            false,
            false,
            Ok(SkillSyncReport {
                skills_refreshed: 1,
                updated: vec![skill_sync::RefreshedSkill {
                    name: "agent-buddy-driver".to_owned(),
                    path: PathBuf::from("/tmp/skills/agent-buddy-driver"),
                    previous_version: "0.3.0".to_owned(),
                    new_version: "0.4.0".to_owned(),
                }],
                skipped: Vec::new(),
            }),
        );
        assert!(report.updated);
        assert!(report.binaries_updated.is_empty());
        assert_eq!(report.skills_refreshed, 1);
        assert!(report.reload_required);
    }

    #[test]
    fn apply_report_keeps_updated_true_when_skill_sync_fails_after_binary_swap() {
        let report = finalize_apply_after_binary_swap(
            "0.3.0",
            "0.4.0",
            UpdatePolicy::Ask,
            vec!["agent-buddy".to_owned(), "agent-buddy-daemon".to_owned()],
            false,
            false,
            Err("permission denied syncing ~/.claude/skills/agent-buddy-driver".to_owned()),
        );
        assert!(report.updated);
        assert_eq!(report.version, "0.4.0");
        assert_eq!(report.skills_refreshed, 0);
        assert!(!report.reload_required);
        assert_eq!(
            report.skills_error.as_deref(),
            Some("permission denied syncing ~/.claude/skills/agent-buddy-driver")
        );
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["updated"], true);
        assert_eq!(
            json["skills_error"],
            "permission denied syncing ~/.claude/skills/agent-buddy-driver"
        );

        let ok_report = finalize_apply_after_binary_swap(
            "0.3.0",
            "0.4.0",
            UpdatePolicy::Auto,
            vec!["agent-buddy".to_owned(), "agent-buddy-daemon".to_owned()],
            true,
            true,
            Ok(SkillSyncReport {
                skills_refreshed: 1,
                updated: vec![skill_sync::RefreshedSkill {
                    name: "agent-buddy-driver".to_owned(),
                    path: PathBuf::from("/tmp/skills/agent-buddy-driver"),
                    previous_version: "0.3.0".to_owned(),
                    new_version: "0.4.0".to_owned(),
                }],
                skipped: Vec::new(),
            }),
        );
        assert!(ok_report.updated);
        assert_eq!(ok_report.skills_refreshed, 1);
        assert!(ok_report.reload_required);
        assert!(ok_report.skills_error.is_none());
        let ok_json = serde_json::to_value(&ok_report).unwrap();
        assert!(ok_json.get("skills_error").is_none());
    }
}
