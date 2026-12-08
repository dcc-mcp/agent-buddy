# Agent Buddy · Python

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

The session context emits `session_start`, then `done` (or `failed` with only the exception type), and finally `session_end`. It does not swallow exceptions. Publish sanitized labels, never commands, file contents or exception text. `progress` is a fraction in [0, 1]; omit it for an unknown total.

- Use `BuddyClient.connect(endpoint, strict=True)` if a live daemon is required. `try_connect()` is best effort: disabled or disconnected emits return `False`. Connected emits enqueue without waiting for a renderer. `flush()` waits for queued writes, **not** a daemon acknowledgement. Independent sync requests such as `query(session="inventory")` and `ping()` have their own timeouts.
- Default IPC: `\\.\pipe\agent-buddy-v1` on Windows; `~/.dcc-mcp/buddy.sock` on macOS/Linux. These names and wire protocol **2** are intentionally unchanged. Pass a native endpoint to `try_connect(path)` or set `AGENT_BUDDY_ENDPOINT`. The daemon does not listen for JSONL over TCP.
- `AGENT_BUDDY_DISABLE=1` disables the client at connection time. By default it does **not** launch anything. `AGENT_BUDDY_AUTO_ENSURE=1` opts in to a local guardian for an implicit endpoint in an interactive environment; `AGENT_BUDDY_HEADLESS=1` suppresses launch. `AGENT_BUDDY_DAEMON_BIN` selects the executable. Nonblank `AGENT_BUDDY_*` values take precedence over matching `DCC_BUDDY_*` settings; `0` overrides an old `1`.
- From the older DCC-specific package, switch `from dcc_buddy` to `from agent_buddy`; this wheel does not install a `dcc_buddy` namespace.
- Existing OBS integrations can explicitly import `agent_buddy.obs_privacy`. Their persisted OBS scene names are unchanged. Neither `yield_overlay()` nor a daemon state ACK verifies captured pixels.

Run all Python tests from the repository root: `python -m unittest discover -s python/tests -v`.
