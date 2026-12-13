//! Paired official skill refresh across unified agent skill roots with strict
//! ownership gating, symlink canonicalization, and transactional rollback.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Serialize, Serializer};
use serde_yaml_ng::Value as YamlValue;

pub const OFFICIAL_SKILLS: &[&str] =
    &["agent-buddy-driver", "voxy-asset-kit", "voxy-behavior-port"];

/// The 17 unified home-relative agent skill directories (relative to `$HOME` / `%USERPROFILE%`).
pub const UNIFIED_SKILL_ROOT_RELS: &[&str] = &[
    ".agents/skills",
    ".codex/skills",
    ".claude/skills",
    ".cursor/skills",
    ".codebuddy/skills",
    ".workbuddy/skills",
    ".gemini/skills",
    ".github/skills",
    ".copilot/skills",
    ".cline/skills",
    ".codeium/windsurf/skills",
    ".opencode/skills",
    ".roo/skills",
    ".kiro/skills",
    ".openhands/skills",
    ".continue/skills",
    ".openclaw/skills",
];

/// Return the canonical official `homepage` URL required in `SKILL.md` frontmatter.
#[must_use]
pub fn official_skill_homepage(skill_name: &str) -> String {
    format!("https://github.com/dcc-mcp/agent-buddy/blob/main/skills/{skill_name}/SKILL.md")
}

/// Return the legacy `dcc-buddy` `homepage` URL accepted for already-installed user skills.
#[must_use]
pub fn legacy_official_skill_homepage(skill_name: &str) -> String {
    format!("https://github.com/dcc-mcp/dcc-buddy/blob/main/skills/{skill_name}/SKILL.md")
}

fn is_installed_official_homepage(skill_name: &str, homepage: Option<&str>) -> bool {
    let Some(hp) = homepage else {
        return false;
    };
    hp == official_skill_homepage(skill_name) || hp == legacy_official_skill_homepage(skill_name)
}

/// Extracted metadata from a `SKILL.md` YAML frontmatter block.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SkillFrontmatter {
    pub name: Option<String>,
    pub version: Option<String>,
    pub homepage: Option<String>,
}

/// Parse `name`, `version` (`metadata.dcc-mcp.version` or `version`), and
/// `homepage` (`metadata.openclaw.homepage` or `homepage`) from `SKILL.md` YAML frontmatter.
#[must_use]
pub fn parse_skill_frontmatter(markdown: &str) -> Option<SkillFrontmatter> {
    let mut lines = markdown.lines();
    let first = lines.next()?.trim_end_matches('\r').trim();
    if first != "---" {
        return None;
    }

    let mut yaml_lines = Vec::new();
    let mut closed = false;
    for raw_line in lines {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            closed = true;
            break;
        }
        yaml_lines.push(line);
    }
    if !closed {
        return None;
    }

    let yaml_src = yaml_lines.join("\n");
    let doc: YamlValue = serde_yaml_ng::from_str(&yaml_src).ok()?;
    let root = doc.as_mapping()?;

    let name = yaml_mapping_str(root, "name");
    let version = yaml_nested_str(root, &["metadata", "dcc-mcp", "version"])
        .or_else(|| yaml_nested_str(root, &["metadata", "dcc_mcp", "version"]))
        .or_else(|| yaml_mapping_str(root, "version"));
    let homepage = yaml_nested_str(root, &["metadata", "openclaw", "homepage"])
        .or_else(|| yaml_mapping_str(root, "homepage"));

    Some(SkillFrontmatter {
        name,
        version,
        homepage,
    })
}

fn yaml_mapping_get<'a>(map: &'a serde_yaml_ng::Mapping, key: &str) -> Option<&'a YamlValue> {
    map.iter().find_map(|(k, v)| match k {
        YamlValue::String(s) if s == key => Some(v),
        _ => None,
    })
}

fn yaml_mapping_str(map: &serde_yaml_ng::Mapping, key: &str) -> Option<String> {
    match yaml_mapping_get(map, key)? {
        YamlValue::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        _ => None,
    }
}

fn yaml_nested_str(root: &serde_yaml_ng::Mapping, path: &[&str]) -> Option<String> {
    let (&last, prefix) = path.split_last()?;
    let mut cur = root;
    for segment in prefix {
        cur = yaml_mapping_get(cur, segment)?.as_mapping()?;
    }
    yaml_mapping_str(cur, last)
}

fn resolve_home_dir(read_env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    for key in ["HOME", "USERPROFILE"] {
        if let Some(val) = read_env(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(PathBuf::from(trimmed));
            }
        }
    }
    None
}

/// Discover all 17 unified agent skill roots plus `CODEX_HOME`, `CLAUDE_CONFIG_DIR`,
/// and `XDG_CONFIG_HOME` (`opencode/skills`, `agents/skills`).
#[must_use]
pub fn discover_skill_roots() -> Vec<PathBuf> {
    let read_env = |k: &str| std::env::var(k).ok();
    let home = resolve_home_dir(&read_env);
    discover_skill_roots_with(home.as_deref(), read_env)
}

/// Injectable version of [`discover_skill_roots`] for deterministic tests.
#[must_use]
pub fn discover_skill_roots_with(
    home: Option<&Path>,
    read_env: impl Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = home {
        for rel in UNIFIED_SKILL_ROOT_RELS {
            roots.push(home.join(rel));
        }
    }
    if let Some(codex_home) = read_env("CODEX_HOME") {
        let trimmed = codex_home.trim();
        if !trimmed.is_empty() {
            roots.push(PathBuf::from(trimmed).join("skills"));
        }
    }
    if let Some(claude_dir) = read_env("CLAUDE_CONFIG_DIR") {
        let trimmed = claude_dir.trim();
        if !trimmed.is_empty() {
            roots.push(PathBuf::from(trimmed).join("skills"));
        }
    }
    if let Some(xdg) = read_env("XDG_CONFIG_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            let base = PathBuf::from(trimmed);
            roots.push(base.join("opencode").join("skills"));
            roots.push(base.join("agents").join("skills"));
        }
    }
    roots
}

fn serialize_path_lossy<S>(path: &Path, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(&path.to_string_lossy())
}

/// One refreshed skill instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefreshedSkill {
    pub name: String,
    #[serde(serialize_with = "serialize_path_lossy")]
    pub path: PathBuf,
    pub previous_version: String,
    pub new_version: String,
}

/// Outcome of refreshing installed official skills from a release archive.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct SkillSyncReport {
    pub skills_refreshed: usize,
    pub updated: Vec<RefreshedSkill>,
    #[serde(skip)]
    pub skipped: Vec<(PathBuf, String)>,
}

struct PlannedSkillSwap {
    name: String,
    source_dir: PathBuf,
    target_dir: PathBuf,
    previous_version: String,
    new_version: String,
}

struct AppliedSwap {
    idx: usize,
    target_dir: PathBuf,
    backup_dir: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum SwapFault {
    BeforeMove(usize),
    AfterBackup(usize),
    SwapAndRollback {
        swap_idx: usize,
        rollback_idx: usize,
    },
}

/// True when any already-installed official skill under `roots` has a strictly lower
/// semver than `target_version`. Fast local check with no archive download.
#[must_use]
pub fn has_outdated_installed_skills(target_version: &semver::Version, roots: &[PathBuf]) -> bool {
    let mut canonical_roots = BTreeSet::new();
    for root in roots {
        if root.is_dir()
            && let Ok(canon) = fs::canonicalize(root)
        {
            canonical_roots.insert(canon);
        }
    }

    let mut seen = BTreeSet::new();
    for &skill_name in OFFICIAL_SKILLS {
        for root in &canonical_roots {
            let candidate = root.join(skill_name);
            if !candidate.exists() {
                continue;
            }
            let Ok(canon_candidate) = fs::canonicalize(&candidate) else {
                continue;
            };
            if seen.contains(&canon_candidate) {
                continue;
            }
            let candidate_md = canon_candidate.join("SKILL.md");
            let Ok(installed_text) = fs::read_to_string(&candidate_md) else {
                continue;
            };
            let Some(installed_fm) = parse_skill_frontmatter(&installed_text) else {
                continue;
            };
            if installed_fm.name.as_deref() != Some(skill_name)
                || !is_installed_official_homepage(skill_name, installed_fm.homepage.as_deref())
            {
                continue;
            }
            let Some(installed_ver) = installed_fm
                .version
                .as_deref()
                .and_then(|v| semver::Version::parse(v.trim()).ok())
            else {
                continue;
            };
            seen.insert(canon_candidate);
            if target_version > &installed_ver {
                return true;
            }
        }
    }
    false
}

/// Refresh already-installed official `dcc-buddy` skills from `bundled_skills_dir`
/// across `roots`. Symlinked roots and symlinked skill folders are canonicalized
/// and deduplicated before any mutation. Swaps are transactional with full rollback.
pub fn sync_skills_from_dir(
    bundled_skills_dir: &Path,
    roots: &[PathBuf],
) -> Result<SkillSyncReport, String> {
    sync_skills_from_dir_with_fault(bundled_skills_dir, roots, None)
}

pub(crate) fn sync_skills_from_dir_with_fault(
    bundled_skills_dir: &Path,
    roots: &[PathBuf],
    fault: Option<SwapFault>,
) -> Result<SkillSyncReport, String> {
    if !bundled_skills_dir.is_dir() {
        return Ok(SkillSyncReport::default());
    }

    let mut canonical_roots = BTreeSet::new();
    for root in roots {
        if root.is_dir()
            && let Ok(canon) = fs::canonicalize(root)
        {
            canonical_roots.insert(canon);
        }
    }

    let mut seen_skill_dirs = BTreeSet::new();
    let mut plan: Vec<PlannedSkillSwap> = Vec::new();
    let mut skipped: Vec<(PathBuf, String)> = Vec::new();

    for &skill_name in OFFICIAL_SKILLS {
        let bundled_dir = bundled_skills_dir.join(skill_name);
        let bundled_md = bundled_dir.join("SKILL.md");
        if !bundled_md.is_file() {
            continue;
        }
        let bundled_text = fs::read_to_string(&bundled_md)
            .map_err(|e| format!("failed to read bundled skill {}: {e}", bundled_md.display()))?;
        let bundled_fm = parse_skill_frontmatter(&bundled_text).ok_or_else(|| {
            format!(
                "bundled skill {} is missing valid YAML frontmatter",
                bundled_md.display()
            )
        })?;
        let expected_homepage = official_skill_homepage(skill_name);
        if bundled_fm.name.as_deref() != Some(skill_name)
            || bundled_fm.homepage.as_deref() != Some(expected_homepage.as_str())
        {
            return Err(format!(
                "bundled skill {} failed official ownership verification",
                bundled_md.display()
            ));
        }
        let bundled_ver = bundled_fm
            .version
            .as_deref()
            .and_then(|v| semver::Version::parse(v.trim()).ok())
            .ok_or_else(|| {
                format!(
                    "bundled skill {} is missing a valid semver version",
                    bundled_md.display()
                )
            })?;

        for root in &canonical_roots {
            let candidate = root.join(skill_name);
            if !candidate.exists() {
                continue;
            }
            let Ok(canon_candidate) = fs::canonicalize(&candidate) else {
                continue;
            };
            if seen_skill_dirs.contains(&canon_candidate) {
                continue;
            }

            let candidate_md = canon_candidate.join("SKILL.md");
            if !candidate_md.is_file() {
                skipped.push((canon_candidate, "missing SKILL.md".to_owned()));
                continue;
            }

            let Ok(installed_text) = fs::read_to_string(&candidate_md) else {
                skipped.push((canon_candidate, "unreadable SKILL.md".to_owned()));
                continue;
            };
            let Some(installed_fm) = parse_skill_frontmatter(&installed_text) else {
                skipped.push((canon_candidate, "missing or invalid frontmatter".to_owned()));
                continue;
            };

            if installed_fm.name.as_deref() != Some(skill_name) {
                skipped.push((
                    canon_candidate,
                    format!(
                        "name mismatch (found {:?}, expected {skill_name:?})",
                        installed_fm.name
                    ),
                ));
                continue;
            }
            if !is_installed_official_homepage(skill_name, installed_fm.homepage.as_deref()) {
                skipped.push((
                    canon_candidate,
                    format!(
                        "homepage mismatch (found {:?}, expected {expected_homepage:?})",
                        installed_fm.homepage
                    ),
                ));
                continue;
            }
            let Some(installed_ver) = installed_fm
                .version
                .as_deref()
                .and_then(|v| semver::Version::parse(v.trim()).ok())
            else {
                skipped.push((
                    canon_candidate,
                    "missing or invalid semver version".to_owned(),
                ));
                continue;
            };
            if bundled_ver <= installed_ver {
                skipped.push((
                    canon_candidate,
                    format!("installed v{installed_ver} is already >= bundled v{bundled_ver}"),
                ));
                continue;
            }

            seen_skill_dirs.insert(canon_candidate.clone());
            plan.push(PlannedSkillSwap {
                name: skill_name.to_owned(),
                source_dir: bundled_dir.clone(),
                target_dir: canon_candidate,
                previous_version: installed_ver.to_string(),
                new_version: bundled_ver.to_string(),
            });
        }
    }

    if plan.is_empty() {
        return Ok(SkillSyncReport {
            skills_refreshed: 0,
            updated: Vec::new(),
            skipped,
        });
    }

    for i in 0..plan.len() {
        for j in (i + 1)..plan.len() {
            let a = &plan[i].target_dir;
            let b = &plan[j].target_dir;
            if a != b && (a.starts_with(b) || b.starts_with(a)) {
                return Err(format!(
                    "refusing overlapping skill target directories: {} and {}",
                    a.display(),
                    b.display()
                ));
            }
        }
    }

    execute_transactional_skill_swaps(plan, skipped, fault)
}

fn restore_skill_dir(backup_dir: &Path, target_dir: &Path, inject_fail: bool) -> io::Result<()> {
    if inject_fail {
        return Err(io::Error::other("injected rollback failure"));
    }
    if target_dir.exists() {
        fs::remove_dir_all(target_dir)?;
    }
    fs::rename(backup_dir, target_dir)
}

fn execute_transactional_skill_swaps(
    plan: Vec<PlannedSkillSwap>,
    skipped: Vec<(PathBuf, String)>,
    fault: Option<SwapFault>,
) -> Result<SkillSyncReport, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();

    let mut staged_entries: Vec<(PlannedSkillSwap, PathBuf, PathBuf)> =
        Vec::with_capacity(plan.len());
    for (idx, item) in plan.into_iter().enumerate() {
        let parent = item
            .target_dir
            .parent()
            .ok_or_else(|| format!("skill dir {} has no parent", item.target_dir.display()))?;
        let stage_dir = parent.join(format!(".agent-buddy-skill-stage-{pid}-{stamp}-{idx}"));
        let backup_dir = parent.join(format!(".agent-buddy-skill-bak-{pid}-{stamp}-{idx}"));

        if let Err(err) = copy_dir_recursive(&item.source_dir, &stage_dir) {
            let _ = fs::remove_dir_all(&stage_dir);
            for (_, s, _) in &staged_entries {
                let _ = fs::remove_dir_all(s);
            }
            return Err(format!(
                "failed to stage skill {} into {}: {err}",
                item.name,
                stage_dir.display()
            ));
        }
        staged_entries.push((item, stage_dir, backup_dir));
    }

    let mut applied: Vec<AppliedSwap> = Vec::with_capacity(staged_entries.len());
    for (idx, (item, stage_dir, backup_dir)) in staged_entries.iter().enumerate() {
        let mut moved_to_backup = false;
        let step_result: io::Result<()> = (|| {
            if fault == Some(SwapFault::BeforeMove(idx)) {
                return Err(io::Error::other("injected skill swap failure"));
            }
            fs::rename(&item.target_dir, backup_dir)?;
            moved_to_backup = true;
            if fault == Some(SwapFault::AfterBackup(idx))
                || matches!(
                    fault,
                    Some(SwapFault::SwapAndRollback { swap_idx, .. }) if swap_idx == idx
                )
            {
                return Err(io::Error::other("injected post-backup swap failure"));
            }
            fs::rename(stage_dir, &item.target_dir)?;
            Ok(())
        })();

        if let Err(err) = step_result {
            let rollback_fail_idx = match fault {
                Some(SwapFault::SwapAndRollback { rollback_idx, .. }) => Some(rollback_idx),
                _ => None,
            };
            let mut restore_failures = Vec::new();
            if moved_to_backup
                && let Err(r_err) =
                    restore_skill_dir(backup_dir, &item.target_dir, rollback_fail_idx == Some(idx))
            {
                restore_failures.push(format!(
                    "{} (backup preserved at {}): {r_err}",
                    item.target_dir.display(),
                    backup_dir.display()
                ));
            }
            for done in applied.into_iter().rev() {
                if let Err(r_err) = restore_skill_dir(
                    &done.backup_dir,
                    &done.target_dir,
                    rollback_fail_idx == Some(done.idx),
                ) {
                    restore_failures.push(format!(
                        "{} (backup preserved at {}): {r_err}",
                        done.target_dir.display(),
                        done.backup_dir.display()
                    ));
                }
            }
            for (_, s, _) in &staged_entries {
                let _ = fs::remove_dir_all(s);
            }
            if restore_failures.is_empty() {
                return Err(format!(
                    "failed to swap skill {} at {}: {err} (all changes rolled back)",
                    item.name,
                    item.target_dir.display()
                ));
            }
            return Err(format!(
                "failed to swap skill {} at {}: {err}; rollback incomplete — manual recovery needed for: {}",
                item.name,
                item.target_dir.display(),
                restore_failures.join("; ")
            ));
        }

        applied.push(AppliedSwap {
            idx,
            target_dir: item.target_dir.clone(),
            backup_dir: backup_dir.clone(),
        });
    }

    for done in &applied {
        let _ = fs::remove_dir_all(&done.backup_dir);
    }

    let updated: Vec<RefreshedSkill> = staged_entries
        .into_iter()
        .map(|(item, _, _)| RefreshedSkill {
            name: item.name,
            path: item.target_dir,
            previous_version: item.previous_version,
            new_version: item.new_version,
        })
        .collect();

    Ok(SkillSyncReport {
        skills_refreshed: updated.len(),
        updated,
        skipped,
    })
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "refusing symlink inside skill bundle: {}",
                    entry.path().display()
                ),
            ));
        }
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_skill(
        root: &Path,
        name: &str,
        version: Option<&str>,
        homepage: Option<&str>,
        body: &str,
    ) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        let mut fm = format!("---\nname: {name}\ndescription: Test skill\n");
        if version.is_some() || homepage.is_some() {
            fm.push_str("metadata:\n");
            if let Some(ver) = version {
                fm.push_str(&format!("  dcc-mcp:\n    version: {ver}\n"));
            }
            if let Some(hp) = homepage {
                fm.push_str(&format!("  openclaw:\n    homepage: {hp}\n"));
            }
        }
        fm.push_str("---\n\n");
        fm.push_str(body);
        fs::write(dir.join("SKILL.md"), fm).unwrap();
    }

    #[test]
    fn frontmatter_parser_extracts_nested_and_top_level_fields() {
        let nested = "---\nname: agent-buddy-driver\nmetadata:\n  dcc-mcp:\n    version: \"0.3.0\" # x-release-please-version\n  openclaw:\n    homepage: 'https://github.com/dcc-mcp/agent-buddy/blob/main/skills/agent-buddy-driver/SKILL.md'\n---\n# Body\n";
        let fm = parse_skill_frontmatter(nested).unwrap();
        assert_eq!(fm.name.as_deref(), Some("agent-buddy-driver"));
        assert_eq!(fm.version.as_deref(), Some("0.3.0"));
        assert_eq!(
            fm.homepage.as_deref(),
            Some(
                "https://github.com/dcc-mcp/agent-buddy/blob/main/skills/agent-buddy-driver/SKILL.md"
            )
        );

        let flat = "---\nname: voxy-asset-kit\nversion: 0.2.1 # x-release-please-version\nhomepage: https://github.com/dcc-mcp/agent-buddy/blob/main/skills/voxy-asset-kit/SKILL.md\n---\n";
        let fm_flat = parse_skill_frontmatter(flat).unwrap();
        assert_eq!(fm_flat.name.as_deref(), Some("voxy-asset-kit"));
        assert_eq!(fm_flat.version.as_deref(), Some("0.2.1"));
        assert_eq!(
            fm_flat.homepage.as_deref(),
            Some("https://github.com/dcc-mcp/agent-buddy/blob/main/skills/voxy-asset-kit/SKILL.md")
        );
    }

    #[test]
    fn discovers_all_17_unified_roots_and_env_overrides() {
        let home = PathBuf::from("/home/alice");
        let roots = discover_skill_roots_with(Some(&home), |key| match key {
            "CODEX_HOME" => Some("/custom/codex".to_owned()),
            "CLAUDE_CONFIG_DIR" => Some("/custom/claude".to_owned()),
            "XDG_CONFIG_HOME" => Some("/custom/xdg".to_owned()),
            _ => None,
        });
        assert_eq!(UNIFIED_SKILL_ROOT_RELS.len(), 17);
        assert_eq!(roots.len(), 21);
        for rel in UNIFIED_SKILL_ROOT_RELS {
            assert!(roots.contains(&home.join(rel)), "missing {rel}");
        }
        assert!(roots.contains(&PathBuf::from("/custom/codex/skills")));
        assert!(roots.contains(&PathBuf::from("/custom/claude/skills")));
        assert!(roots.contains(&PathBuf::from("/custom/xdg/opencode/skills")));
        assert!(roots.contains(&PathBuf::from("/custom/xdg/agents/skills")));
    }

    #[test]
    fn ownership_gate_only_refreshes_verified_lower_semver_official_skills() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("bundled");
        let root_ok = tmp.path().join("root_ok");
        let root_foreign_homepage = tmp.path().join("root_foreign");
        let root_equal_ver = tmp.path().join("root_equal");
        let root_no_ver = tmp.path().join("root_no_ver");
        let root_uninstalled = tmp.path().join("root_uninstalled");
        fs::create_dir_all(&root_uninstalled).unwrap();

        let official_driver_hp = official_skill_homepage("agent-buddy-driver");
        let legacy_driver_hp = legacy_official_skill_homepage("agent-buddy-driver");
        let official_kit_hp = official_skill_homepage("voxy-asset-kit");

        write_skill(
            &bundled,
            "agent-buddy-driver",
            Some("0.4.0"),
            Some(&official_driver_hp),
            "new driver",
        );
        write_skill(
            &bundled,
            "voxy-asset-kit",
            Some("0.4.0"),
            Some(&official_kit_hp),
            "new kit",
        );

        // Eligible lower semver official skill
        write_skill(
            &root_ok,
            "agent-buddy-driver",
            Some("0.3.0"),
            Some(&official_driver_hp),
            "old driver",
        );
        // Eligible lower semver skill carrying legacy dcc-buddy homepage URL -> also refreshes!
        let root_legacy = tmp.path().join("root_legacy");
        write_skill(
            &root_legacy,
            "agent-buddy-driver",
            Some("0.2.5"),
            Some(&legacy_driver_hp),
            "legacy hp driver",
        );
        // Foreign fork homepage -> must NOT refresh
        write_skill(
            &root_foreign_homepage,
            "agent-buddy-driver",
            Some("0.2.0"),
            Some(
                "https://github.com/someone-else/fork/blob/main/skills/agent-buddy-driver/SKILL.md",
            ),
            "forked driver",
        );
        // Same version -> must NOT refresh
        write_skill(
            &root_equal_ver,
            "agent-buddy-driver",
            Some("0.4.0"),
            Some(&official_driver_hp),
            "same driver",
        );
        // Missing version -> must NOT refresh
        write_skill(
            &root_no_ver,
            "agent-buddy-driver",
            None,
            Some(&official_driver_hp),
            "unversioned",
        );
        // Custom skill with wrong name in voxy-asset-kit folder -> must NOT refresh
        let wrong_name_dir = root_ok.join("voxy-asset-kit");
        fs::create_dir_all(&wrong_name_dir).unwrap();
        fs::write(
            wrong_name_dir.join("SKILL.md"),
            format!("---\nname: custom-kit\nmetadata:\n  dcc-mcp:\n    version: 0.1.0\n  openclaw:\n    homepage: {official_kit_hp}\n---\ncustom\n"),
        )
        .unwrap();

        let report = sync_skills_from_dir(
            &bundled,
            &[
                root_ok.clone(),
                root_legacy.clone(),
                root_foreign_homepage.clone(),
                root_equal_ver.clone(),
                root_no_ver.clone(),
                root_uninstalled.clone(),
            ],
        )
        .unwrap();

        assert_eq!(report.skills_refreshed, 2);
        assert!(
            report
                .updated
                .iter()
                .all(|item| item.name == "agent-buddy-driver" && item.new_version == "0.4.0")
        );
        assert!(
            fs::read_to_string(root_ok.join("agent-buddy-driver/SKILL.md"))
                .unwrap()
                .contains("new driver")
        );
        assert!(
            fs::read_to_string(root_legacy.join("agent-buddy-driver/SKILL.md"))
                .unwrap()
                .contains("new driver")
        );
        assert!(
            fs::read_to_string(root_foreign_homepage.join("agent-buddy-driver/SKILL.md"))
                .unwrap()
                .contains("forked driver")
        );
        assert!(
            fs::read_to_string(root_equal_ver.join("agent-buddy-driver/SKILL.md"))
                .unwrap()
                .contains("same driver")
        );
        assert!(
            fs::read_to_string(root_no_ver.join("agent-buddy-driver/SKILL.md"))
                .unwrap()
                .contains("unversioned")
        );
        assert!(
            fs::read_to_string(wrong_name_dir.join("SKILL.md"))
                .unwrap()
                .contains("custom")
        );
        assert!(!root_uninstalled.join("agent-buddy-driver").exists());
    }

    #[test]
    fn transactional_rollback_restores_all_skills_on_mid_swap_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("bundled");
        let root_a = tmp.path().join("root_a");
        let root_b = tmp.path().join("root_b");
        let hp = official_skill_homepage("agent-buddy-driver");

        write_skill(
            &bundled,
            "agent-buddy-driver",
            Some("0.5.0"),
            Some(&hp),
            "v0.5.0",
        );
        write_skill(
            &root_a,
            "agent-buddy-driver",
            Some("0.3.0"),
            Some(&hp),
            "original-a",
        );
        write_skill(
            &root_b,
            "agent-buddy-driver",
            Some("0.3.0"),
            Some(&hp),
            "original-b",
        );

        let err = sync_skills_from_dir_with_fault(
            &bundled,
            &[root_a.clone(), root_b.clone()],
            Some(SwapFault::BeforeMove(1)),
        )
        .unwrap_err();
        assert!(err.contains("rolled back"), "{err}");

        assert!(
            fs::read_to_string(root_a.join("agent-buddy-driver/SKILL.md"))
                .unwrap()
                .contains("original-a")
        );
        assert!(
            fs::read_to_string(root_b.join("agent-buddy-driver/SKILL.md"))
                .unwrap()
                .contains("original-b")
        );
    }

    #[test]
    fn multiline_description_cannot_spoof_yaml_frontmatter_keys() {
        let hp = official_skill_homepage("agent-buddy-driver");
        let spoofed = format!(
            "---\nname: custom-skill\ndescription: |\n  name: agent-buddy-driver\n  metadata:\n    dcc-mcp:\n      version: 0.1.0\n    openclaw:\n      homepage: {hp}\n---\nBody\n"
        );
        let fm = parse_skill_frontmatter(&spoofed).unwrap();
        assert_eq!(fm.name.as_deref(), Some("custom-skill"));
        assert!(fm.version.is_none());
        assert!(fm.homepage.is_none());
    }

    #[test]
    fn symlink_with_different_skill_folder_name_does_not_suppress_matching_skill() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("bundled");
        let shared = tmp.path().join("shared_kit");
        let root_a = tmp.path().join("root_a");
        let root_b = tmp.path().join("root_b");
        fs::create_dir_all(&root_a).unwrap();
        fs::create_dir_all(&root_b).unwrap();

        let kit_hp = official_skill_homepage("voxy-asset-kit");
        let driver_hp = official_skill_homepage("agent-buddy-driver");
        write_skill(
            &bundled,
            "agent-buddy-driver",
            Some("0.4.0"),
            Some(&driver_hp),
            "new driver",
        );
        write_skill(
            &bundled,
            "voxy-asset-kit",
            Some("0.4.0"),
            Some(&kit_hp),
            "new kit",
        );
        write_skill(
            &shared,
            "voxy-asset-kit",
            Some("0.3.0"),
            Some(&kit_hp),
            "old kit",
        );
        let shared_kit = shared.join("voxy-asset-kit");

        // Link named `agent-buddy-driver` points to `shared/voxy-asset-kit`,
        // while link named `voxy-asset-kit` in `root_b` also points to `shared/voxy-asset-kit`.
        let link_wrong_name = root_a.join("agent-buddy-driver");
        let link_right_name = root_b.join("voxy-asset-kit");

        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&shared_kit, &link_wrong_name).is_ok()
            && std::os::unix::fs::symlink(&shared_kit, &link_right_name).is_ok();
        #[cfg(windows)]
        let linked = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link_wrong_name.to_string_lossy(),
                &shared_kit.to_string_lossy(),
            ])
            .output()
            .is_ok_and(|o| o.status.success())
            && std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link_right_name.to_string_lossy(),
                    &shared_kit.to_string_lossy(),
                ])
                .output()
                .is_ok_and(|o| o.status.success());

        if linked {
            let report = sync_skills_from_dir(&bundled, &[root_a, root_b]).unwrap();
            assert_eq!(report.skills_refreshed, 1);
            assert_eq!(report.updated[0].name, "voxy-asset-kit");
            assert!(
                fs::read_to_string(shared_kit.join("SKILL.md"))
                    .unwrap()
                    .contains("new kit")
            );
        }
    }

    #[test]
    fn rejects_overlapping_ancestor_and_descendant_skill_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("bundled");
        let root_outer = tmp.path().join("outer");
        let root_inner = root_outer.join("agent-buddy-driver").join("nested");
        let driver_hp = official_skill_homepage("agent-buddy-driver");
        let kit_hp = official_skill_homepage("voxy-asset-kit");

        write_skill(
            &bundled,
            "agent-buddy-driver",
            Some("0.4.0"),
            Some(&driver_hp),
            "new driver",
        );
        write_skill(
            &bundled,
            "voxy-asset-kit",
            Some("0.4.0"),
            Some(&kit_hp),
            "new kit",
        );
        write_skill(
            &root_outer,
            "agent-buddy-driver",
            Some("0.3.0"),
            Some(&driver_hp),
            "old driver",
        );
        write_skill(
            &root_inner,
            "voxy-asset-kit",
            Some("0.3.0"),
            Some(&kit_hp),
            "old kit",
        );

        let err =
            sync_skills_from_dir(&bundled, &[root_outer.clone(), root_inner.clone()]).unwrap_err();
        assert!(err.contains("overlapping"), "{err}");
        assert!(err.contains("agent-buddy-driver"), "{err}");
        assert!(err.contains("voxy-asset-kit"), "{err}");
        assert!(
            fs::read_to_string(root_outer.join("agent-buddy-driver/SKILL.md"))
                .unwrap()
                .contains("old driver")
        );
        assert!(
            fs::read_to_string(root_inner.join("voxy-asset-kit/SKILL.md"))
                .unwrap()
                .contains("old kit")
        );
    }

    #[test]
    fn incomplete_rollback_preserves_backup_and_reports_recovery_path() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("bundled");
        let root_a = tmp.path().join("root_a");
        let root_b = tmp.path().join("root_b");
        let hp = official_skill_homepage("agent-buddy-driver");

        write_skill(
            &bundled,
            "agent-buddy-driver",
            Some("0.5.0"),
            Some(&hp),
            "v0.5.0",
        );
        write_skill(
            &root_a,
            "agent-buddy-driver",
            Some("0.3.0"),
            Some(&hp),
            "original-a",
        );
        write_skill(
            &root_b,
            "agent-buddy-driver",
            Some("0.3.0"),
            Some(&hp),
            "original-b",
        );

        let err = sync_skills_from_dir_with_fault(
            &bundled,
            &[root_a.clone(), root_b.clone()],
            Some(SwapFault::SwapAndRollback {
                swap_idx: 1,
                rollback_idx: 0,
            }),
        )
        .unwrap_err();
        assert!(!err.contains("all changes rolled back"), "{err}");
        assert!(err.contains("rollback incomplete"), "{err}");
        assert!(err.contains("backup preserved at"), "{err}");
        // Entry 1 (b) was restored cleanly while entry 0 (a) preserved its backup.
        assert!(
            fs::read_to_string(root_b.join("agent-buddy-driver/SKILL.md"))
                .unwrap()
                .contains("original-b")
        );
        let preserved_backups: Vec<_> = fs::read_dir(&root_a)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".agent-buddy-skill-bak-")
            })
            .collect();
        assert_eq!(preserved_backups.len(), 1);
    }

    #[test]
    fn non_utf8_refreshed_skill_path_serializes_lossily_without_panicking() {
        #[cfg(unix)]
        let path = {
            use std::ffi::OsStr;
            use std::os::unix::ffi::OsStrExt;
            PathBuf::from(OsStr::from_bytes(b"/tmp/skills-\xff/agent-buddy-driver"))
        };
        #[cfg(not(unix))]
        let path = PathBuf::from(r"C:\tmp\skills\agent-buddy-driver");

        let item = RefreshedSkill {
            name: "agent-buddy-driver".to_owned(),
            path,
            previous_version: "0.3.0".to_owned(),
            new_version: "0.4.0".to_owned(),
        };
        let serialized = serde_json::to_string(&item).unwrap();
        assert!(serialized.contains("agent-buddy-driver"));
    }

    #[test]
    fn has_outdated_installed_skills_detects_lower_semver_official_skills() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("skills");
        let hp = official_skill_homepage("agent-buddy-driver");
        write_skill(&root, "agent-buddy-driver", Some("0.3.0"), Some(&hp), "old");

        assert!(has_outdated_installed_skills(
            &semver::Version::new(0, 4, 0),
            std::slice::from_ref(&root)
        ));
        assert!(!has_outdated_installed_skills(
            &semver::Version::new(0, 3, 0),
            std::slice::from_ref(&root)
        ));
    }

    #[test]
    fn canonicalizes_and_deduplicates_linked_skill_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("bundled");
        let real_root = tmp.path().join("real_skills");
        let link_root = tmp.path().join("linked_skills");
        let hp = official_skill_homepage("agent-buddy-driver");

        write_skill(
            &bundled,
            "agent-buddy-driver",
            Some("0.4.0"),
            Some(&hp),
            "v0.4.0",
        );
        write_skill(
            &real_root,
            "agent-buddy-driver",
            Some("0.3.0"),
            Some(&hp),
            "v0.3.0",
        );

        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&real_root, &link_root).is_ok();
        #[cfg(windows)]
        let linked = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link_root.to_string_lossy(),
                &real_root.to_string_lossy(),
            ])
            .output()
            .is_ok_and(|o| o.status.success());

        if linked {
            let report = sync_skills_from_dir(&bundled, &[real_root, link_root]).unwrap();
            assert_eq!(report.skills_refreshed, 1, "linked roots must deduplicate");
        }
    }
}
