import subprocess
import tempfile
import unittest
from pathlib import Path

from ci_scope import ALL_OS, LINUX, changed_paths, plan


class ScopeTests(unittest.TestCase):
    def test_documentation_only_skips_platform_jobs(self):
        self.assertEqual(plan(["README.md", "docs/guide.md"]),
                         {"rust": [], "python": [], "node": []})

    def test_portable_sdk_plans_keep_real_daemon_on_linux(self):
        self.assertEqual(plan(["python/agent_buddy/choreo.py", "docs/guide.md"]),
                         {"rust": LINUX, "python": LINUX, "node": []})
        self.assertEqual(plan(["js/web.mjs"]),
                         {"rust": LINUX, "python": [], "node": LINUX})
        self.assertEqual(plan(["js/web.mjs", "python/tests/test_obs_privacy.py"]),
                         {"rust": LINUX, "python": LINUX, "node": LINUX})

    def test_native_shared_and_unknown_paths_keep_full_matrix(self):
        expected = {lane: ALL_OS for lane in ("rust", "python", "node")}
        for path in (
            "crates/daemon/src/main.rs", "cpp/CMakeLists.txt", "python/agent_buddy/client.py",
            "js/index.cjs", "js/package.json", "python/pyproject.toml", "Cargo.lock",
            "vx.toml", "justfile", "scripts/test_downstream.py", "assets/sprite.png",
            ".github/workflows/ci.yml", "release-please-config.json", "future/new",
        ):
            with self.subTest(path=path):
                self.assertEqual(plan(["docs/guide.md", path]), expected)
        self.assertEqual(plan(["docs/guide.md"], full=True), expected)
        self.assertEqual(plan([]), expected)

    def test_git_rename_includes_old_native_path(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            def git(*args):
                return subprocess.check_output(["git", "-C", str(root), *args]).decode().strip()
            git("init", "-q")
            git("config", "user.email", "fixture@example.invalid")
            git("config", "user.name", "Fixture")
            (root / "native.rs").write_text("fn main() {}", encoding="utf-8")
            git("add", ".")
            git("commit", "-qm", "base")
            base = git("rev-parse", "HEAD")
            (root / "native.rs").rename(root / "README.md")
            git("add", "-A")
            git("commit", "-qm", "rename")
            head = git("rev-parse", "HEAD")
            # Use the actual classifier diff from within the disposable repo.
            import os
            original = os.getcwd()
            try:
                os.chdir(root)
                paths = changed_paths(base, head)
            finally:
                os.chdir(original)
            self.assertCountEqual(paths, ["native.rs", "README.md"])
            self.assertEqual(plan(paths)["rust"], ALL_OS)


if __name__ == "__main__":
    unittest.main()
