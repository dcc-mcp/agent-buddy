"""Measure native laser submissions in a closed window-review trace."""
import argparse
import csv
import json
import math
import re
from pathlib import Path

PROBE = re.compile(
    r"(\d+) laser row=\d+ visible_probes=(\d+) submitted_probes=(\d+) "
    r"visible=true submit_us=Some\((\d+)\)"
)


def read_probes(lines):
    stamps = set()
    closed = False
    for line in lines:
        match = PROBE.fullmatch(line.strip())
        if match:
            _, seen, submitted, stamp = map(int, match.groups())
            if min(seen, submitted) >= 3:
                if stamp in stamps:
                    raise ValueError("duplicate laser submission timestamp")
                stamps.add(stamp)
        if " packets attempted=" in line:
            closed = " lost=0 queue_dropped=0 gzip_finished=true" in line
    if not closed:
        raise ValueError("incomplete or lossy trace")
    return stamps


def summarize(rows, stamps, start, end):
    """Window by wall clock, measure elapsed time on monotonic submission clock."""
    if start >= end:
        raise ValueError("empty time range")
    spans = []
    previous = None
    counted = set()
    for row in rows:
        ts, us, _, progress, actors, _, _ = row
        if not start <= int(ts) <= end:
            previous = None
            continue
        fraction = float(progress)
        if fraction < 0:
            # A zero-actor row is an idle gap. An active row without proof is
            # an incomplete measurement and must not silently join the spans
            # on either side of the missing sample.
            if int(actors) != 0:
                raise ValueError("active scan lacks pixel proof")
            previous = None
            continue
        if not 0 <= fraction <= 1:
            raise ValueError("invalid scan progress")
        tick = int(us)
        if tick not in stamps or tick in counted or int(actors) != 1:
            raise ValueError("submission lacks unique, single-role pixel proof")
        if previous is None or fraction < previous:
            spans.append([])
        if spans[-1] and tick <= spans[-1][-1][1]:
            raise ValueError("non-increasing submission clock")
        spans[-1].append((int(ts) - start, tick))
        counted.add(tick)
        previous = fraction
    delta = sorted(
        b[1] - a[1] for span in spans for a, b in zip(span, span[1:])
    )
    total_us = sum(delta)
    return {
        "samples": len(counted),
        "spans": [
            {"start_ms": s[0][0], "end_ms": s[-1][0], "samples": len(s)} for s in spans
        ],
        "duration_ms": total_us / 1000,
        "intervals": len(delta),
        "fps": len(delta) * 1_000_000 / total_us if total_us else None,
        "p95_ms": delta[math.ceil(len(delta) * .95) - 1] / 1000 if delta else None,
        "max_ms": delta[-1] / 1000 if delta else None,
        "at_least_100ms": sum(x >= 100_000 for x in delta),
    }


def measure(path, start, end):
    with path.with_suffix(".scan.log").open(encoding="utf-8") as log:
        stamps = read_probes(log)
    with path.open(encoding="utf-8", newline="") as stream:
        return summarize(csv.reader(stream), stamps, start, end)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace_csv", type=Path)
    parser.add_argument("--start-ms", required=True, type=int)
    parser.add_argument("--end-ms", required=True, type=int)
    args = parser.parse_args()
    print(json.dumps(measure(args.trace_csv, args.start_ms, args.end_ms), indent=2))
