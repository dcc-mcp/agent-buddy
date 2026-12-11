"""A source-checkout consumer, run with -S so no optional transport is required."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))
from agent_buddy import BuddyClient, BuddyRole, BuddyStatus

client = BuddyClient.try_connect()
try:
    if not client.session_start("python-worker", role=BuddyRole.CODE, label="Python worker"):
        raise RuntimeError("Python SDK did not connect/start the session")
    if not client.emit_status("python-worker", BuddyStatus.BUSY, progress=0.5):
        raise RuntimeError("Python SDK did not queue the status")
    if not client.express("python-worker", "cheer", text="hi from python", ttl_ms=15000):
        raise RuntimeError("Python SDK did not queue the express event")
    sys.stdin.buffer.read(1)  # EOF means the independent HTTP observer saw the write.
    result = client.query(session="python-worker", timeout_ms=1000)
    if result is None or [s.session for s in result.sessions] != ["python-worker"]:
        raise RuntimeError(f"unexpected filtered IPC query: {result!r}")
finally:
    client.close()
