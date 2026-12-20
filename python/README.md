# DCC Buddy · Python

Instrument an existing Python tool with local protocol-v2 telemetry. Install from the repository root with `python -m pip install ./python`. No model API, DCC, OBS client, native extension, or third-party runtime package is required.

```python
from agent_buddy import BuddyClient, BuddyRole

# Your tool still works when the desktop daemon is absent.
with BuddyClient.try_connect() as buddy:
    with buddy.session("inventory", role=BuddyRole.CODE, label="Count records") as task:
        records = ["one", "two", "three"]
        for completed, record in enumerate(records, start=1):
            # Instrument only work your tool has actually completed.
            print(record.upper())
            task.busy("Counting records", progress=completed / len(records))
    buddy.flush(timeout_s=0.5)
```

An ordinary local session emits `session_start`, then `done` on normal exit or `failed` with only the exception type, and finally `session_end`. It does not swallow exceptions. Publish sanitized labels and omit commands, file contents and exception text. Use a fraction in [0, 1] for `progress` and omit it for an unknown total.

- Use `BuddyClient.connect(endpoint, strict=True)` if a live daemon is required. `try_connect()` is best effort: disabled or disconnected emits return `False`. Connected emits enqueue without waiting for a renderer. `flush()` waits for queued writes, **not** a daemon acknowledgement. Independent sync requests such as `query(session="inventory")` and `ping()` have their own timeouts.
- Default IPC: `\\.\pipe\agent-buddy-v1` on Windows; `~/.dcc-mcp/buddy.sock` on macOS/Linux. These names and wire protocol **2** are intentionally unchanged. Pass a native endpoint to `try_connect(path)` or set `AGENT_BUDDY_ENDPOINT`. The daemon does not listen for JSONL over TCP.
- `AGENT_BUDDY_DISABLE=1` disables the client at connection time. By default it does **not** launch anything. `AGENT_BUDDY_AUTO_ENSURE=1` opts in to a local guardian for an implicit endpoint in an interactive environment; `AGENT_BUDDY_HEADLESS=1` suppresses launch. `AGENT_BUDDY_DAEMON_BIN` selects the executable. Nonblank `AGENT_BUDDY_*` values take precedence over matching `DCC_BUDDY_*` settings; `0` overrides an old `1`.
- From the older DCC-specific package, switch `from dcc_buddy` to `from agent_buddy`; this wheel does not install a `dcc_buddy` namespace.
- Existing OBS integrations can explicitly import `agent_buddy.obs_privacy`. Their persisted OBS scene names are unchanged. Neither `yield_overlay()` nor a daemon state ACK verifies captured pixels.
- Ask the companion for a one-shot gesture and/or speech bubble with `express()` / `say()`. These are presentation only: they never change the reduced status, never report task success, and never grant input authority.

```python
from agent_buddy import BuddyClient, BuddyGesture

with BuddyClient.try_connect() as buddy:
    buddy.express("inventory", BuddyGesture.THINK, text="Checking the totals…")
    buddy.say("inventory", "All records counted.")
```

- For demo and showcase recordings, `agent_buddy.choreo` plays a deterministic JSON timeline of v2 events so companion visuals can be choreographed instead of hoping live telemetry looks good. See [examples/choreography](../examples/choreography/README.md).

### Dispatch a DCC worker

Create one child handle when the scheduler assigns the task. Keep that handle
for every CUA and MCP operation the child performs. Pass the scheduler's own
stable ID as `session_id` when available. Otherwise `child()` allocates an ID.

```python
from agent_buddy import BuddyClient, BuddyRole

director = BuddyClient.noop().session("cabinet-build")
modeler = director.child(BuddyRole.MODEL, label="Model")
camera = director.child(BuddyRole.ANIM, label="Camera")

# Pass this environment when launching the worker process.
modeler_env = modeler.worker_environment()
# Pass this metadata as tools/call params._meta for an in-process MCP client.
camera_meta = camera.mcp_metadata()
```

These handoffs carry the agent's ID, parent, role and label. DCC-CUA and
`dccmcp` bind the target from the authorized window or registered DCC instance.
Creating handles alone emits no activity. The producers report the work when
they dispatch the actual operations.

Run all Python tests from the repository root: `python -m unittest discover -s python/tests -v`.

## Optional tool attribution

Import `BuddyToolKind` from `agent_buddy`. Use `client.emit_status("job", "busy", tool_kind=BuddyToolKind.MCP)` or `session.busy(tool_kind=BuddyToolKind.CUA)` only for a confirmed active invocation. The source SDK attaches `tool_kind` to the v2 envelope for busy or search. Ordinary tools send a plain status and keep the executing portrait. Use distinct session IDs for concurrent calls, renew active markers before 12 seconds and report a result or end on exit. Existing readers ignore the extra field. See the [DCC Buddy integration contract](../docs/PERSONAL-ASSISTANTS.md#typed-dispatch-bridge).

### Delegation and application readback

For a voice request, wait for the dispatcher to confirm active work before calling `session.handoff(BuddyToolKind.CUA)` or `session.handoff(BuddyToolKind.MCP)`. The optional v2 envelope flag `companion_handoff: true` accompanies a marked `busy` event. Older daemons can display the ordinary busy status. The flag cannot start a call or authenticate its origin.

Use one scoped session per operation. For targeted work, take two independent observations, one at dispatch and one when reading the application result. Supply positive integer `pid`, `hwnd` (or `window_id`) and `process_start_ns` on both. The start value is the target process creation time in nanoseconds, using the same clock on both observations. A handoff also requires `worker_pid` and `worker_start_ns` for the process responsible for the work. Include the same `app` and `element_ref` when used. The SDK checks these values locally. Process creation times and worker identity are omitted from display frames.

After the application confirms the requested effect, call `session.orav("verify", ok=True, target=observed)` with the freshly observed target. Use `False` for a verified failure. A missing target, an identity change, a rejected dispatch or a contradictory completion prevents a success indication. Obtain a new binding and start a new session after a restart. Never copy dispatch data to fill in missing readback fields.

Inside a context manager, a positive check and an optional `session.done()` are provisional until normal exit. Their return values indicate local acceptance. A later failure, exception or new activity discards the previous positive check. Outside a context manager, finish a verified operation explicitly with `session.done()`. Untargeted local Python tasks retain their ordinary exit behavior.

The producer must obtain real process identities, correlate the readback and check the result. The SDK cannot authenticate producer assertions or inspect the host. The low-level event API accepts raw telemetry. Demo playback, transcription and input delivery cannot establish an application change.
