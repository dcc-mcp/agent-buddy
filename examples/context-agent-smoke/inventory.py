"""A small agent-executed task and an optional witness. Python 3.9+, stdlib only."""
from __future__ import annotations

import argparse
from collections import Counter
from contextlib import ExitStack
import csv
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory


SESSION = "inventory-check"
START = {"type": "session_start", "session": SESSION, "role": "code", "label": "Aggregate inventory"}
FIXTURE = "sku,qty\nA,4\nB,3\nA,8\nC,0\nB,5\nC,6\nA,1\nC,4\n"
# Independent hand tally; not computed by parsing the fixture a second time.
EXPECTED = {"A": 13, "B": 8, "C": 10}


def progress(n, status, total=None):
    # The total isn't known until the stream ends. Never guess a percentage.
    detail = f"{n} rows" if total is None else f"{n}/{total} rows"
    event = {"type": "status", "session": SESSION, "status": status, "detail": detail}
    if total:
        event["progress"] = n / total
    return event


def run_inventory(emit):
    """Business code: the only integration points are the session start and row checkpoints."""
    emit(START)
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
                        emit(progress(rows, "busy"))  # No up-front total from the stream.
        quantity = sum(quantities.values())
        if rows != 8 or dict(quantities) != EXPECTED or quantity != 31:
            raise ValueError("inventory failed independent verification")
    except Exception:
        emit(progress(rows, "failed"))
        raise  # Business failures must not be swallowed by the telemetry path.
    emit(progress(rows, "done", total=rows))
    return {"rows": rows, "distinct_skus": len(quantities), "quantity_sum": quantity,
            "matches_independent_tally": True}


class Witness:
    """Bounded private stdio witness. Emits are one-way; only query returns a reply."""
    def __init__(self, stack, binary):
        self.process = subprocess.Popen([str(binary), "--stdio", "--headless"], stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        stack.callback(self.close)

    def close(self):
        if self.process.poll() is None:
            self.process.kill()
        self.process.communicate()

    def emit(self, event):
        frame = {"cmd": "emit", "protocol_version": 2, "event": event}
        try:
            self.process.stdin.write((json.dumps(frame) + "\n").encode())
            self.process.stdin.flush()
        except OSError:
            pass  # Optional telemetry never changes task success.

    def evidence(self):
        # EOF closes just this child. The ordered query observes prior emits, not
        # a caller's log of attempted writes. No global service or network port.
        query = {"cmd": "query", "protocol_version": 2, "token": 1, "session": SESSION}
        out, _ = self.process.communicate((json.dumps(query) + "\n").encode(), timeout=5)
        ack = json.loads(out)
        snap = ack["snapshot"]
        if self.process.returncode != 0 or ack["token"] != query["token"] or snap["protocol_version"] != 2:
            raise ValueError("unexpected query response")
        observed = [entry["event"] for entry in snap["recent_events"]]
        wanted = [START, progress(3, "busy"), progress(6, "busy"), progress(8, "done", 8)]
        if observed != wanted or len(snap["sessions"]) != 1:
            raise ValueError("unexpected event history")
        session = snap["sessions"][0]
        if (session["session"], session["status"], session["detail"], session["progress"]) != (
                SESSION, "done", "8/8 rows", 1):
            raise ValueError("unexpected reduced session")
        return {"status": "observed", "transport": "stdio JSONL query", "protocol_version": 2,
                "observed": observed}


def main():
    root = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--daemon", type=Path, default=root / "target" / "debug" /
                        ("agent-body-daemon.exe" if os.name == "nt" else "agent-body-daemon"))
    parser.add_argument("--disabled", action="store_true", help="run only the business task")
    parser.add_argument("--evidence", type=Path, help="also save a sanitized witness report here")
    args = parser.parse_args()
    setting = (os.getenv("AGENT_BODY_DISABLE", "").strip() or os.getenv("AGENT_BUDDY_DISABLE", "").strip()
               or os.getenv("DCC_BUDDY_DISABLE", "").strip())
    disabled = args.disabled or setting.lower() in {"1", "true", "yes", "on"}
    telemetry = {"status": "disabled" if disabled else "unavailable"}
    with ExitStack() as stack:
        witness = None
        if not disabled:
            try:
                witness = Witness(stack, args.daemon.resolve())
            except OSError:
                pass
        task = run_inventory(witness.emit if witness else lambda event: None)
        if witness:
            try:
                telemetry = witness.evidence()
            except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError):
                telemetry = {"status": "not_verified"}  # Never print private data on mismatch.
    # Keep the model-facing command result identical with telemetry on or off.
    print(json.dumps(task, separators=(",", ":")))
    if args.evidence is not None:
        report = {"task": task, "telemetry": telemetry}
        args.evidence.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
