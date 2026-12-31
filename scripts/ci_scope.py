"""Conservative PR-only platform scope. Unknown or shared changes keep full CI."""
import json
import os
import subprocess

ALL_OS = ["ubuntu-latest", "windows-latest", "macos-latest"]
LINUX = ["ubuntu-latest"]

# Only modules without OS-specific transport/build dependencies qualify.
PYTHON_PORTABLE = {
    "python/agent_buddy/choreo.py",
    "python/agent_buddy/obs_privacy.py",
    "python/tests/test_choreo.py",
    "python/tests/test_obs_privacy.py",
}
NODE_PORTABLE = {
    "js/web.mjs",
    "js/web.d.ts",
    "js/test/web.test.mjs",
    "js/index.d.ts",
    "js/index.d.cts",
    "js/type-tests/consumer.cts",
    "js/type-tests/consumer.mts",
    "js/type-tests/tsconfig.json",
}


def docs_only_path(path):
    return path == "README.md" or (path.startswith("docs/") and path.endswith(".md"))


def changed_paths(base, head):
    output = subprocess.check_output(
        ["git", "diff", "--name-only", "--no-renames", "-z", base + "..." + head, "--"]
    )
    return [os.fsdecode(path) for path in output.split(b"\0") if path]


def plan(paths, full=False):
    if full or not paths or any(
        not docs_only_path(p) and p not in PYTHON_PORTABLE and p not in NODE_PORTABLE
        for p in paths
    ):
        return {lane: ALL_OS for lane in ("rust", "python", "node")}
    python = any(p in PYTHON_PORTABLE for p in paths)
    node = any(p in NODE_PORTABLE for p in paths)
    return {
        "rust": LINUX if python or node else [],
        "python": LINUX if python else [],
        "node": LINUX if node else [],
    }


def main():
    full = os.environ["FULL_CI"] == "true"
    paths = [] if full else changed_paths(os.environ["PR_BASE"], os.environ["PR_HEAD"])
    matrix = plan(paths, full)
    print(json.dumps(matrix))
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        for lane, hosts in matrix.items():
            out.write(f"{lane}_run={str(bool(hosts)).lower()}\n")
            # A non-empty default keeps matrix syntax valid for skipped jobs.
            out.write(f"{lane}_os={json.dumps(hosts or LINUX)}\n")


if __name__ == "__main__":
    main()
