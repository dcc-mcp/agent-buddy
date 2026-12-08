# Add Agent Buddy to an existing executor

[简体中文](agent-guide.zh-CN.md) · [Daemon quickstart](../USING-DAEMON.md) · [Copyable reporting skill](../../examples/skills/report-agent-work/SKILL.md)

A skill describes *what* to report; the executor already doing the work knows *when* it happened. Put reporting beside an existing work or verification callback. Do not introduce an extra model/tool call per progress tick, scan the machine for hosts, or send task contents to the viewer. A DCC adapter is one possible producer, not a requirement.

## A Python worker that verifies its own result

Install the [Python SDK](../../python/README.md) (from a checkout, `python -m pip install ./python`). Start `agent-buddy daemon --headless` in another terminal to observe reports. The task also works with reporting disabled or the daemon absent.

```python
from uuid import uuid4
from agent_buddy import BuddyClient, BuddyRole, BuddyStatus

session = f"audit-{uuid4().hex}"
buddy = BuddyClient.try_connect()
try:
    buddy.session_start(session, role=BuddyRole.CODE, label="Inventory check")
    counts = [4, 7, 2]
    quantity = 0
    for i, count in enumerate(counts, 1):
        quantity += count
        buddy.emit_status(session, BuddyStatus.BUSY,
                         detail=f"Checked {i} of {len(counts)} records",
                         progress=i / len(counts))
    if quantity != 13:  # independent fixture tally, not a daemon acknowledgement
        raise ValueError("Inventory check failed")
    buddy.emit_status(session, BuddyStatus.DONE, detail="Tally verified", progress=1.0)
    print(quantity)     # the business result; no telemetry in the tool response
except Exception:
    buddy.emit_status(session, BuddyStatus.FAILED, detail="Inventory check failed")
    raise
finally:
    buddy.session_end(session)
    buddy.flush()
    buddy.close()
```

Use one session ID per operation, not one per tick. Numerator and denominator are executor facts; v2 `status.progress` is a **fraction**, not a byte count or an MCP progress token. Omit the fraction for unknown or zero totals. Send a static or sanitized `detail` if a count, unit or action label helps readers. Report success only after checking the business postcondition. For high-rate workers, sample/coalesce in the host rather than reporting every write.

## Pick a transport

| Producer or observer | Entry point | Contract |
|---|---|---|
| Shell, CI, or an executor without a language SDK | [CLI / private stdio](../USING-DAEMON.md), [shell examples](../../examples/no-sdk/README.md) | Native pipe/socket for shared events; `agent-buddy daemon --stdio --headless` for a private JSONL process. |
| Python worker or plugin | [Python SDK](../../python/README.md), `from agent_buddy import BuddyClient` | `try_connect()`, `session_start()`, `emit_status()`, `emit_orav()`, `session_end()`; flush before a short-lived process exits. |
| Node tool runner or Electron main process | [Node SDK](../../js/README.md), `import { BuddyClient } from 'agent-buddy'` | `await BuddyClient.tryConnect()` attaches to native IPC. Report from the executor; a browser cannot open this socket. |
| Native agent or host | [Rust client](../../crates/agent-buddy-client) + [protocol](../../crates/agent-buddy-protocol), or [C++17 header](../../cpp/README.md) | Rust: `BuddyClient::try_connect()`; C++: `agent_buddy::BuddyClient::try_connect()`. Keep synchronous work off a GUI/render thread. |
| Web dashboard or passive observer | `WebBuddyClient` from `agent-buddy/web`, or a normal SSE client | **Read only**. `GET /health` (protocol 2), `/v1/snapshot`, `/v1/events` (named `snapshot` and `buddy_event`); `/v1/ws` is also available. Browser origin rules apply. |

An HTTP server is not an IPC endpoint; do not post task data to a local HTTP port. A trusted owner starts/selects the service. To verify a private producer without a desktop, use the [inventory example](../../examples/context-agent-smoke/README.md). A `query` reply shows what the reducer received, not whether the business task or a visual overlay succeeded. Local state is ephemeral and best effort, not a durable audit log.

## Model instructions

Copy the [short policy](agent-context.md) into your agent host's task instructions, or use the [example skill](../../examples/skills/report-agent-work/README.md). This does not install a hook, start a daemon, change permissions or require any particular framework. The [offline framework example](../../examples/second-host/README.md) separates model traffic from executor-local events; the [token-accounting guide](token-accounting.md) explains what to count.
