# Agent Buddy · Python client

Report an agent's work to a local viewer. No DCC application, WebView, model API or callback framework is required. Runtime dependencies: Python standard library only. From the repository root: `python -m pip install ./python`.

```python
from agent_buddy import BuddyClient, ScreenPoint

buddy = BuddyClient.try_connect("tcp://127.0.0.1:9876")
# Report an observed action; this does not switch the tab or click anything.
buddy.emit_action("research", "cua", "tab_switch", label="Animation source",
                  target=ScreenPoint(0.64, 0.08))
# Example upload callback: emit the amount acknowledged, not elapsed time.
buddy.emit_progress("transfer", "copy-1", 65536, "running", total=200000, unit="bytes")
```

`emit` enqueues best-effort telemetry, not a tool command. `AGENT_BUDDY_DISABLE=1` forces a no-op on connection; don't branch your task on the return value. Reuse a client rather than opening a connection per tick. `AGENT_BUDDY_ENDPOINT` selects the native client endpoint when not passed explicitly. Use loopback TCP for a common path on Windows/macOS/Linux; a native Windows named-pipe server is not included in this checkout. A yield/restore ACK from the core is a daemon-state acknowledgement, not proof of clean screen pixels.
