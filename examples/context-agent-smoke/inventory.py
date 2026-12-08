"""A small agent-executed task and an optional witness. Python 3.9+, stdlib only."""
from __future__ import annotations

import argparse
from collections import Counter
from contextlib import ExitStack
import csv
from http.client import HTTPConnection, HTTPException
import json
import os
from pathlib import Path
from queue import Empty, Queue
import re
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread


AGENT = "inventory-worker"
TASK = "inventory-check"
ACTION = {"type": "action", "agent_id": AGENT, "source": "cli", "kind": "command",
          "label": "Aggregate inventory"}
FIXTURE = "sku,qty\nA,4\nB,3\nA,8\nC,0\nB,5\nC,6\nA,1\nC,4\n"
# Independent hand tally; not computed by parsing the fixture a second time.
EXPECTED = {"A": 13, "B": 8, "C": 10}


def progress(n, status, total=None):
    event = {"type": "progress", "agent_id": AGENT, "task_id": TASK,
             "completed": n, "unit": "rows", "status": status}
    if total is not None:
        event["total"] = total
    return event


def run_inventory(emit):
    """Business code: the only integration points are the action and row checkpoints."""
    emit(ACTION)
    rows = 0
    quantities = Counter()
    try:
        with TemporaryDirectory() as tmp:
            data = Path(tmp) / "inventory.csv"
            data.write_text(FIXTURE, encoding="utf-8")
            with data.open(encoding="utf-8", newline="") as stream:
                for row in csv.DictReader(stream):
                    sku, qty = row["sku"], int(row["qty"])
                    if not sku or qty < 0:
                        raise ValueError("invalid inventory entry")
                    quantities[sku] += qty
                    rows += 1  # Count only successfully validated and aggregated rows.
                    if rows % 3 == 0:
                        emit(progress(rows, "running"))  # No up-front total from the stream.
        quantity = sum(quantities.values())
        if rows != 8 or dict(quantities) != EXPECTED or quantity != 31:
            raise ValueError("inventory failed independent verification")
    except Exception:
        emit(progress(rows, "failed"))
        raise  # Business failures must not be swallowed by the telemetry path.
    emit(progress(rows, "succeeded", total=rows))
    return {"rows": rows, "distinct_skus": len(quantities), "quantity_sum": quantity,
            "matches_independent_tally": True}


class Witness:
    """Test instrumentation only: own the daemon, read SSE, verify its snapshot."""
    def __init__(self, stack, binary):
        # Stdio for emits, kernel-assigned loopback port only for the observer.
        self.process = subprocess.Popen([str(binary), "--stdio", "--http", "127.0.0.1:0"],
                                        stdin=subprocess.PIPE, stderr=subprocess.PIPE,
                                        stdout=subprocess.DEVNULL)
        stack.callback(self.close)
        ready = Queue()
        Thread(target=lambda: ready.put(self.process.stderr.readline(512)), daemon=True).start()
        line = ready.get(timeout=3)
        match = re.fullmatch(rb"agent-buddy-daemon [\w.+-]+ HTTP/SSE bridge listening on http://127\.0\.0\.1:(\d+)\s*", line)
        if not match:
            raise ValueError("no private observer ready")
        self.port = int(match[1])
        connection = HTTPConnection("127.0.0.1", self.port, timeout=3)
        stack.callback(connection.close)
        connection.request("GET", "/v1/events")
        self.stream = connection.getresponse()
        stack.callback(self.stream.close)
        if self.stream.status != 200 or self.stream.readline(512).strip() != b": connected":
            raise ValueError("SSE subscription not ready")
        self.stream.readline(512)  # Blank separator after the connection comment.

    def close(self):
        try:
            self.process.stdin.close()  # EOF ends this child (no global service).
        except OSError:
            pass
        try:
            self.process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        finally:
            self.process.stderr.close()

    def emit(self, event):
        wire = {"cmd": "emit", "protocol_version": 1, "event": event}
        try:
            self.process.stdin.write((json.dumps(wire) + "\n").encode())
            self.process.stdin.flush()
        except OSError:
            pass  # Optional telemetry never changes task success.

    def evidence(self):
        # Validate what the Rust daemon decoded and re-serialized, not a local send log.
        expected = [ACTION, progress(3, "running"), progress(6, "running"),
                    progress(8, "succeeded", 8)]
        observed = []
        for wanted in expected:
            line = self.stream.readline(4096)
            if not line.startswith(b"data: ") or self.stream.readline(8).strip():
                raise ValueError("invalid SSE record")
            event = json.loads(line[6:])
            if event != wanted:
                raise ValueError("unexpected decoded event")
            observed.append(event)

        connection = HTTPConnection("127.0.0.1", self.port, timeout=3)
        try:
            connection.request("GET", "/v1/snapshot")
            response = connection.getresponse()
            if response.status != 200:
                raise ValueError("snapshot unavailable")
            snapshot = json.loads(response.read(65536))
        finally:
            connection.close()
        if (snapshot.get("protocol_version"), snapshot.get("events_processed")) != (1, len(observed)):
            raise ValueError("unexpected snapshot")
        return {"status": "observed", "transport": "stdio JSONL -> SSE",
                "protocol_version": snapshot["protocol_version"],
                "events_processed": snapshot["events_processed"], "observed": observed}


def main():
    root = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--daemon", type=Path, default=root / "target" / "debug" /
                        ("agent-buddy-daemon.exe" if os.name == "nt" else "agent-buddy-daemon"))
    parser.add_argument("--disabled", action="store_true", help="run only the business task")
    parser.add_argument("--evidence", type=Path, help="also save a sanitized witness report here")
    args = parser.parse_args()
    disabled = args.disabled or os.environ.get("AGENT_BUDDY_DISABLE", "").strip().lower() in {"1", "true", "yes"}
    telemetry = {"status": "disabled" if disabled else "unavailable"}
    with ExitStack() as stack:
        witness = None
        if not disabled:
            try:
                witness = Witness(stack, args.daemon.resolve())
            except (OSError, HTTPException, Empty, ValueError):
                pass
        task = run_inventory(witness.emit if witness else lambda event: None)
        if witness:
            try:
                telemetry = witness.evidence()
            except (OSError, HTTPException, ValueError):
                telemetry = {"status": "not_verified"}  # Never print private data on mismatch.
    # Keep the model-facing command result identical with telemetry on or off.
    print(json.dumps(task, separators=(",", ":")))
    if args.evidence is not None:
        report = {"task": task, "telemetry": telemetry}
        args.evidence.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
