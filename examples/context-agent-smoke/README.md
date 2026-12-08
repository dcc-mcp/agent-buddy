# One ordinary agent task, with progress on the side

One tool-capable **Antigravity subagent** received this instruction alongside a task to create a small inventory CSV, aggregate it by SKU, and independently verify the result:

> Perform the authorized task as usual. In the executor emit a sanitized Buddy action before work and report absolute completed units from verified work with a stable task ID; omit unknown totals. Progress is optional best effort, never a reason to fail or a reason to send one model message per row; return only final evidence.

The agent implemented and ran [the executor](inventory.py) in that session. The CSV contained only synthetic data, was created in a temporary directory, and was removed after parsing. There was no DCC application, remote service, model API credential, or model call inside the row loop.

### What the daemon saw

[Captured witness report](observed-run.json), not a list of events the client *intended* to send:

| Observation | Result |
| --- | --- |
| First event | CLI action: “Aggregate inventory” |
| Running checkpoints | 3, then 6 validated and aggregated rows. No `total`. |
| Terminal checkpoint | 8/8 rows, `succeeded`, after comparison with the hand tally |
| Daemon read-back | All four decoded events matched on SSE; v1 snapshot counted four events |
| Task result | 8 rows, 3 distinct SKUs, 31 units; each per-SKU quantity also matched its independent expectation |

Enabled, explicitly disabled, and missing-binary runs returned the **same command output**: 79 UTF-8 bytes before the newline. This is a measurement of the executor result, **not** token accounting, a whole-session A/B comparison, or an estimate of model cost. It required executor instrumentation and permission to start the local daemon; plain chat text is not a telemetry transport. This tests one agent/host. Replaying the script tests the deterministic executor, not another agent or model.

### Reproduce

From the repository root (Python 3.9+):

```sh
cargo build -p agent-buddy-daemon
python examples/context-agent-smoke/inventory.py --evidence latest-run.json
python examples/context-agent-smoke/inventory.py --disabled
```

If Cargo uses a custom target directory, pass the built executable path via `--daemon`. `AGENT_BUDDY_DISABLE=1` also disables telemetry. For a witnessed run, check `telemetry.status == "observed"` in the requested output file; a successful inventory exit alone does **not** prove delivery. Try a nonexistent `--daemon` path to check that the business task still succeeds.

The witness starts only a child `agent-buddy-daemon --stdio --http 127.0.0.1:0`, subscribes to **that child's** announced loopback port, and writes newline-delimited `emit` commands to its stdin. After the last decoded SSE event, the snapshot supplies the independent event count. Only the optional report receives the event trace; stdout stays a single task result. This bounded smoke test uses four small writes to a fresh pipe. Production executors handling a long stream should use a bounded, non-blocking emitter.
