# One inventory task, with progress on the side

The [stdlib Python executor](inventory.py) writes a temporary synthetic CSV, validates rows, aggregates by SKU, and checks every total against a hand tally. Its **only stdout result** is the business result: 8 rows, 3 distinct SKUs, 31 units, independent tally matched. No agent framework, network service, model or display is needed to replay it.

| Checkpoint | V2 event |
| --- | --- |
| Work begins | `session_start` with session `inventory-check` and label `Aggregate inventory` |
| 3 and 6 rows aggregated | `status: busy`, details `3 rows` and `6 rows`; `progress` omitted because the stream has no up-front total |
| EOF and tally verified | `status: done`, detail `8/8 rows`, `progress: 1` |
| Validation fails | `status: failed`, detail gives the last aggregated count; the business error still propagates |

## Reproduce

From the repository root (Python 3.9+, and Rust for a live witness):

```sh
cargo build -p agent-buddy-daemon --target-dir target
python examples/context-agent-smoke/inventory.py --evidence latest-run.json
python examples/context-agent-smoke/inventory.py --disabled
```

For a custom build, pass `--daemon PATH`. `AGENT_BUDDY_DISABLE=1` disables telemetry too; the legacy `DCC_BUDDY_DISABLE` is used only if the canonical setting is unset or blank. Try a nonexistent daemon path: the task should return the same stdout. Only an explicitly requested evidence file contains the optional trace; stdout, and hence the tool return in [the second host](../second-host/), stay unchanged.

The witness owns a single `agent-buddy-daemon --stdio --headless` child, with no listener, discovery or desktop capture. It sends four sanitized v2 `emit` commands followed by a tokened `query`. It validates the reply token, `protocol_version`, exact ordered `recent_events`, and the reduced session's final status, detail and progress. A successful task exit alone does **not** prove delivery: look for `telemetry.status == "observed"` in the report. A missing or incompatible daemon yields `unavailable` or `not_verified` instead. The small fixed fixture fits in the pipe and in the daemon's bounded history. A long-running producer should use bounded, non-blocking emission rather than relying on this smoke-test harness.

The [captured v2 report](observed-run.json) contains the four decoded events and business result from a live headless daemon. The explicitly disabled and missing-binary runs returned the same business result.

This is evidence about an instrumented executor, not a claim that a model implements instrumentation by itself, bills fewer tokens, or sends a separate model message for each checkpoint.
