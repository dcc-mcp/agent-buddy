# Archived Qt overlay experiment (protocol v1)

This display-only prototype was written for an **earlier event format**. Its model expects `action` and `progress` records keyed by `agent_id` and `task_id`. Agent Buddy v2 publishes named `buddy_event` records and reduced `snapshot` events keyed by `session`; this prototype is **not a viewer for the current daemon**. Do not use its old HTTP port, fixtures or measured results as v2 setup instructions. For current producers and observers, see the [daemon guide](../../docs/USING-DAEMON.md) and [SDK/transport guide](../../docs/integration/skill-and-transports.md).

### What is reusable here?

The [geometry and routing model](model.py) draws a short-lived action badge, a 16-pixel glyph and a progress badge in an owner-supplied rectangle. The [widgets](widgets.py) request click-through, no-focus windows; they do not inject input, capture screenshots or discover applications. These are window-system requests, not evidence of clean composited pixels or correct focus behavior. Unknown totals never imply a percentage. A later integration would need to translate v2 sessions/statuses/targets, enforce surface ownership, and verify placement and capture behavior on each supported platform.

### Offline tests

```sh
python -m unittest discover -s examples/native-overlay -v
```

Pure model and SSE parser tests use only the standard library. Installing the [optional requirements](requirements.txt) enables tests that force Qt offscreen and use their own fixtures, not a desktop or Agent Buddy daemon. The [Windows style check](check_windows_styles.py) inspects only the test program’s hidden windows. Do not use these tests as evidence of current native host support.
