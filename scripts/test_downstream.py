"""Smoke-test the source SDKs against an isolated, already-built v2 daemon.

    python scripts/test_downstream.py --daemon target/debug/agent-buddy-daemon

Requires Python 3.8+ and Node 18+; no pip/npm installation, GUI or external services.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
from contextlib import closing, contextmanager
from http.client import HTTPConnection
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "scripts" / "downstream"
WAIT = 10


@contextmanager
def child(*args, **kwargs):
    process = subprocess.Popen(*args, **kwargs)
    try:
        yield process
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=3)
        if process.stdin:
            process.stdin.close()


def check_running(process):
    if process.poll() is not None:
        raise RuntimeError(f"{process.args[0]} exited early (code {process.returncode})")


def discover(home, daemon, endpoint):
    # Custom endpoints may use endpoint-specific filenames. Only trust the daemon
    # we created: never read global discovery, follow arbitrary URLs, or guess a port.
    deadline = time.monotonic() + WAIT
    while time.monotonic() < deadline:
        check_running(daemon)
        for path in (home / ".dcc-mcp").glob("buddy-daemon*.json"):
            try:
                info = json.loads(path.read_text(encoding="utf-8"))
            except FileNotFoundError:
                continue  # Atomic publication can race the directory listing.
            except PermissionError as err:
                # Windows file opens can report a sharing violation as bare EACCES.
                if os.name != "nt" or getattr(err, "winerror", None) not in (None, 32, 33):
                    raise
                continue  # Retry the normal read; do not change file permissions.
            if info.get("pid") != daemon.pid or info.get("endpoint") != endpoint:
                continue
            address = re.fullmatch(r"127\.0\.0\.1:(\d+)", info["http_addr"])
            if not address or not 1 <= int(address[1]) <= 65535 or info["protocol_version"] != 2:
                raise RuntimeError(f"invalid v2 loopback discovery: {info}")
            return int(address[1])
        time.sleep(0.025)
    raise RuntimeError(f"no discovery for child pid={daemon.pid} endpoint={endpoint}")


def get_json(port, path):
    with closing(HTTPConnection("127.0.0.1", port, timeout=2)) as conn:
        conn.request("GET", path)
        with conn.getresponse() as response:
            if response.status != 200:
                raise RuntimeError(f"GET {path}: HTTP {response.status}")
            return json.load(response)


def witness(cmd, env, cwd, port, daemon, expected):
    # Closing stdin releases the SDK only after the independent HTTP observer has
    # seen both events. No sleep-based flush or assumptions about async write timing.
    with child(cmd, env=env, cwd=cwd, stdin=subprocess.PIPE) as producer:
        deadline = time.monotonic() + WAIT
        while True:
            check_running(daemon)
            check_running(producer)
            snapshot = get_json(port, "/v1/snapshot")
            if snapshot["protocol_version"] != 2:
                raise RuntimeError(f"unexpected snapshot version {snapshot['protocol_version']}")
            sessions = snapshot["sessions"]
            if any(all(v(s.get(k)) if callable(v) else s.get(k) == v for k, v in expected.items()) for s in sessions):
                break
            if time.monotonic() >= deadline:
                raise RuntimeError(f"expected {expected}; observed sessions: {sessions}")
            time.sleep(0.025)
        producer.stdin.close()
        if producer.wait(timeout=WAIT) != 0:
            raise RuntimeError(f"{expected['session']} failed after delivery")
        print(f"observed {expected['session']}: {expected['role']}/{expected['status']}", flush=True)


@contextmanager
def live_daemon(daemon, env, home, endpoint):
    with child([daemon, "daemon", "--headless", "--no-guardian", "--endpoint", endpoint,
                "--http-addr", "127.0.0.1:0"], env=env, cwd=home, stdin=subprocess.DEVNULL) as proc:
        port = discover(home, proc, endpoint)
        health = get_json(port, "/health")
        if (health.get("pid") != proc.pid or health.get("protocol_version") != 2
                or health.get("service") != "agent-buddy-daemon"):
            raise RuntimeError(f"unexpected daemon health: {health}")
        yield proc, port


def run(daemon, node, home):
    # Short private socket paths also fit macOS; pipe names are globally unique on Windows.
    prefix = rf"\\.\pipe\agent-buddy-test-{uuid.uuid4().hex}-" if os.name == "nt" else str(home / "ipc-")
    first, second = prefix + "a", prefix + "b"
    env = {k: v for k, v in os.environ.items() if not k.startswith(("AGENT_BUDDY_", "DCC_BUDDY_"))}
    # A conflicting legacy value also checks that canonical settings win.
    env.update(HOME=str(home), USERPROFILE=str(home), XDG_RUNTIME_DIR=str(home),
               AGENT_BUDDY_ENDPOINT=prefix + "unused", AGENT_BUDDY_AUTO_ENSURE="0",
               AGENT_BUDDY_DISABLE="0", DCC_BUDDY_DISABLE="1")
    # Stage a downstream package layout under its declared name, not a test alias.
    package_name = json.loads((ROOT / "js" / "package.json").read_text(encoding="utf-8"))["name"]
    if package_name != "agent-buddy":
        raise RuntimeError(f"unexpected npm package name: {package_name}")
    shutil.copytree(ROOT / "js", home / "node_modules" / package_name,
                    ignore=shutil.ignore_patterns("node_modules", "test"))
    node_script = shutil.copy2(FIXTURES / "producer.mjs", home)
    # Same home and inherited endpoint, but distinct explicit --endpoint values.
    # A global sidecar identity would incorrectly adopt or evict the first daemon.
    with live_daemon(daemon, env, home, first) as (a, a_port):
        with live_daemon(daemon, env, home, second) as (b, b_port):
            if a.pid == b.pid or a_port == b_port:
                raise RuntimeError("explicit endpoints must own distinct processes and HTTP ports")
            witness([sys.executable, "-I", "-B", "-S", FIXTURES / "producer.py"],
                    {**env, "AGENT_BUDDY_ENDPOINT": first}, home, a_port, a,
                    dict(session="python-worker", role="code", label="Python worker", status="busy", progress=0.5,
                         expression=lambda e: bool(e) and e.get("gesture") == "cheer" and e.get("text") == "hi from python"))
            witness([node, node_script, f"http://127.0.0.1:{b_port}"],
                    {**env, "AGENT_BUDDY_ENDPOINT": second}, home, b_port, b,
                    dict(session="node-worker", role="rig", label="Node worker", status="search", progress=0.25,
                         expression=lambda e: bool(e) and e.get("gesture") == "cheer" and e.get("text") == "hi from node"))
            for port, session in ((a_port, "python-worker"), (b_port, "node-worker")):
                sessions = [s["session"] for s in get_json(port, "/v1/snapshot")["sessions"]]
                if sessions != [session]:
                    raise RuntimeError(f"expected only {session} at port {port}, saw {sessions}")
        check_running(a)
        if discover(home, a, first) != a_port or get_json(a_port, "/health")["pid"] != a.pid:
            raise RuntimeError("first daemon lost ownership after second daemon stopped")
        print(f"verified independent custom endpoints: pids {a.pid}, {b.pid}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--daemon", required=True, type=Path, help="built agent-buddy-daemon executable")
    args = parser.parse_args()
    if not args.daemon.is_file():
        parser.error(f"not a file: {args.daemon}")
    node = shutil.which("node")
    if not node:
        parser.error("Node 18+ must be on PATH")
    with tempfile.TemporaryDirectory(prefix="buddy-", dir=None if os.name == "nt" else "/tmp") as tmp:
        run(args.daemon.resolve(), node, Path(tmp))


if __name__ == "__main__":
    main()
