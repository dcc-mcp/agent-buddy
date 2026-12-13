use std::path::Path;
use std::process::Command;

use agent_buddy_daemon::update::skill_sync::{official_skill_homepage, parse_skill_frontmatter};

fn buddy_bin() -> &'static str {
    env!("CARGO_BIN_EXE_agent-buddy")
}

#[test]
fn repo_skills_have_valid_official_frontmatter() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let skills_root = manifest_dir.join("../../skills");
    for skill in ["agent-buddy-driver", "voxy-asset-kit", "voxy-behavior-port"] {
        let content = std::fs::read_to_string(skills_root.join(skill).join("SKILL.md")).unwrap();
        let fm = parse_skill_frontmatter(&content).expect("frontmatter must parse");
        assert_eq!(fm.name.as_deref(), Some(skill));
        assert_eq!(fm.version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(
            fm.homepage.as_deref(),
            Some(official_skill_homepage(skill).as_str())
        );
    }
}

#[test]
fn update_policy_cli_enforces_yes_gate_and_persists_user_config() {
    let tmp = tempfile::tempdir().unwrap();
    let policy_path = tmp.path().join("policy.json");

    // Default show -> ask
    let out = Command::new(buddy_bin())
        .args(["update", "policy", "show", "--json"])
        .env("AGENT_BUDDY_UPDATE_POLICY_PATH", &policy_path)
        .env("CI", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["policy"], "ask");
    assert_eq!(json["schema_version"], 1);

    // Setting `auto` without `--yes` fails (exit 2)
    let denied = Command::new(buddy_bin())
        .args(["update", "policy", "set", "auto"])
        .env("AGENT_BUDDY_UPDATE_POLICY_PATH", &policy_path)
        .env("CI", "1")
        .output()
        .unwrap();
    assert_eq!(denied.status.code(), Some(2));
    assert!(!policy_path.exists());

    // Setting `auto --yes` persists
    let allowed = Command::new(buddy_bin())
        .args(["update", "policy", "set", "auto", "--yes", "--json"])
        .env("AGENT_BUDDY_UPDATE_POLICY_PATH", &policy_path)
        .env("CI", "1")
        .output()
        .unwrap();
    assert!(allowed.status.success(), "{:?}", allowed);
    let saved: serde_json::Value = serde_json::from_slice(&allowed.stdout).unwrap();
    assert_eq!(saved["policy"], "auto");

    let reread = Command::new(buddy_bin())
        .args(["update", "policy", "--json"])
        .env("AGENT_BUDDY_UPDATE_POLICY_PATH", &policy_path)
        .env("CI", "1")
        .output()
        .unwrap();
    assert!(reread.status.success());
    let reread_json: serde_json::Value = serde_json::from_slice(&reread.stdout).unwrap();
    assert_eq!(reread_json["policy"], "auto");
}

fn absent_endpoint(dir: &Path) -> String {
    #[cfg(windows)]
    {
        let _ = dir;
        format!(r"\\.\pipe\absent-update-test-pipe-{}", std::process::id())
    }
    #[cfg(not(windows))]
    {
        dir.join("absent.sock").to_string_lossy().into_owned()
    }
}

#[test]
fn status_surfaces_cached_update_and_hot_paths_stay_silent() {
    let tmp = tempfile::tempdir().unwrap();
    let policy_path = tmp.path().join("policy.json");
    let cache_path = tmp.path().join("latest-release.json");
    let absent_ep = absent_endpoint(tmp.path());

    // Seed an `auto` policy and a fresh cached same-major release `0.9.0`.
    let set_auto = Command::new(buddy_bin())
        .args(["update", "policy", "set", "auto", "--yes"])
        .env("AGENT_BUDDY_UPDATE_POLICY_PATH", &policy_path)
        .env("CI", "1")
        .output()
        .unwrap();
    assert!(set_auto.status.success());

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    std::fs::write(
        &cache_path,
        serde_json::json!({
            "schema_version": 1,
            "checked_at": now,
            "ok": true,
            "latest_version": "0.9.0",
            "tag": "v0.9.0",
            "release_url": "https://github.com/dcc-mcp/agent-buddy/releases/tag/v0.9.0"
        })
        .to_string(),
    )
    .unwrap();

    // `status --json` (without CI/disable vars) includes `update` object.
    let status_json = Command::new(buddy_bin())
        .args(["status", "--json", "--endpoint", &absent_ep])
        .env_remove("CI")
        .env_remove("DCC_MCP_DISABLE_UPDATE_CHECK")
        .env_remove("AGENT_BUDDY_NO_UPDATE_CHECK")
        .env_remove("DCC_BUDDY_NO_UPDATE_CHECK")
        .env("AGENT_BUDDY_UPDATE_POLICY_PATH", &policy_path)
        .env("AGENT_BUDDY_UPDATE_CACHE_PATH", &cache_path)
        .output()
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_slice(&status_json.stdout).unwrap();
    assert_eq!(parsed["update"]["schema"], "dcc-mcp-update-policy/v1");
    assert_eq!(parsed["update"]["latest_version"], "0.9.0");
    assert_eq!(parsed["update"]["policy"], "auto");
    assert_eq!(parsed["update"]["same_major"], true);
    assert_eq!(parsed["update"]["auto_eligible"], true);
    assert_eq!(parsed["update"]["refreshes_skills"], true);
    assert_eq!(
        parsed["update"]["update_command"],
        "agent-buddy update apply"
    );
    assert_eq!(
        parsed["update"]["policy_command"],
        "agent-buddy update policy set auto --yes"
    );

    // `status` text mode surfaces stderr hint.
    let status_text = Command::new(buddy_bin())
        .args(["status", "--endpoint", &absent_ep])
        .env_remove("CI")
        .env_remove("DCC_MCP_DISABLE_UPDATE_CHECK")
        .env_remove("AGENT_BUDDY_NO_UPDATE_CHECK")
        .env_remove("DCC_BUDDY_NO_UPDATE_CHECK")
        .env("AGENT_BUDDY_UPDATE_POLICY_PATH", &policy_path)
        .env("AGENT_BUDDY_UPDATE_CACHE_PATH", &cache_path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&status_text.stderr);
    assert!(
        stderr.contains("0.9.0"),
        "expected stderr hint, got {stderr:?}"
    );

    // `CI=true` suppresses `update` field and stderr hint.
    let status_ci = Command::new(buddy_bin())
        .args(["status", "--json", "--endpoint", &absent_ep])
        .env("CI", "true")
        .env("AGENT_BUDDY_UPDATE_POLICY_PATH", &policy_path)
        .env("AGENT_BUDDY_UPDATE_CACHE_PATH", &cache_path)
        .output()
        .unwrap();
    let ci_parsed: serde_json::Value = serde_json::from_slice(&status_ci.stdout).unwrap();
    assert!(ci_parsed.get("update").is_none());

    // Hot-path subcommands (`--version`, `--help`, `manifest`, `emit`) emit no update notice on stderr.
    for args in [
        &["--version"][..],
        &["--help"],
        &["manifest"],
        &[
            "emit",
            "--endpoint",
            &absent_ep,
            "--session",
            "s",
            "--status",
            "idle",
        ],
    ] {
        let out = Command::new(buddy_bin())
            .args(args)
            .env_remove("CI")
            .env_remove("DCC_MCP_DISABLE_UPDATE_CHECK")
            .env_remove("AGENT_BUDDY_NO_UPDATE_CHECK")
            .env_remove("DCC_BUDDY_NO_UPDATE_CHECK")
            .env("AGENT_BUDDY_UPDATE_POLICY_PATH", &policy_path)
            .env("AGENT_BUDDY_UPDATE_CACHE_PATH", &cache_path)
            .output()
            .unwrap();
        assert!(out.status.success(), "args={args:?} failed: {:?}", out);
        assert!(
            out.stderr.is_empty(),
            "args={args:?} emitted unexpected stderr: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Canonical subcommand forms (`update check --help`, `update apply --help`) and aliases work,
    // while conflicting subcommand+flag combinations are rejected with exit 2.
    for ok_args in [
        &["update", "check", "--help"][..],
        &["update", "apply", "--help"],
        &["update", "--check", "--help"],
        &["update", "--apply", "--help"],
    ] {
        let out = Command::new(buddy_bin()).args(ok_args).output().unwrap();
        assert!(out.status.success(), "{ok_args:?} failed: {:?}", out);
    }
    for bad_args in [
        &["update", "--check", "--apply"][..],
        &["update", "check", "--apply"],
        &["update", "apply", "--check"],
        &["update", "policy", "--check"],
    ] {
        let out = Command::new(buddy_bin()).args(bad_args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "{bad_args:?} should exit 2: {:?}",
            out
        );
    }
}
