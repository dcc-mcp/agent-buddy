# Agent Body · Python

Instrument an existing Python tool with local protocol-v2 telemetry. Install from the repository root with `python -m pip install ./python`. No model API, DCC, OBS client, native extension, or third-party runtime package is required.

```python
from agent_body import BodyClient, BodyRole

# Your tool still works when the desktop daemon is absent.
with BodyClient.try_connect() as body:
    with body.session("inventory", role=BodyRole.CODE, label="Count records") as task:
        records = ["one", "two", "three"]
        for completed, record in enumerate(records, start=1):
            # Instrument only work your tool has actually completed.
            print(record.upper())
            task.busy("Counting records", progress=completed / len(records))
    body.flush(timeout_s=0.5)
```

The session context emits `session_start`, then `done` (or `failed` with only the exception type), and finally `session_end`. It does not swallow exceptions. Publish sanitized labels, never commands, file contents or exception text. `progress` is a fraction in [0, 1]; omit it for an unknown total.

- Use `BodyClient.connect(endpoint, strict=True)` if a live daemon is required. `try_connect()` is best effort: disabled or disconnected emits return `False`. Connected emits enqueue without waiting for a renderer. `flush()` waits for queued writes, **not** a daemon acknowledgement. Independent sync requests such as `query(session="inventory")` and `ping()` have their own timeouts.
- Default IPC: `\\.\pipe\agent-buddy-v1` on Windows; `~/.dcc-mcp/buddy.sock` on macOS/Linux. These names and wire protocol **2** are intentionally unchanged. Pass a native endpoint to `try_connect(path)` or set `AGENT_BODY_ENDPOINT`. The daemon does not listen for JSONL over TCP.
- `AGENT_BODY_DISABLE=1` disables the client at connection time. By default it does **not** launch anything. `AGENT_BODY_AUTO_ENSURE=1` opts in to a local guardian for an implicit endpoint in an interactive environment; `AGENT_BODY_HEADLESS=1` suppresses launch. `AGENT_BODY_DAEMON_BIN` selects the executable. Nonblank `AGENT_BODY_*` values take precedence over matching `AGENT_BUDDY_*` settings, then `DCC_BUDDY_*`; `0` overrides an old `1`.
- Existing `agent_buddy` imports and `BuddyClient`, `BuddySession`, `BuddyStatus`, and `BuddyRole` remain aliases. Do not install the former distribution alongside this one in the same environment; both own the compatibility import path. From the older DCC-specific package, switch `from dcc_buddy` to `from agent_body`; this wheel does not install a `dcc_buddy` namespace.
- Existing OBS integrations can explicitly import `agent_body.obs_privacy`. Their persisted OBS scene names are unchanged. Neither `yield_overlay()` nor a daemon state ACK verifies captured pixels.

Run all Python tests from the repository root: `python -m unittest discover -s python/tests -v`.
