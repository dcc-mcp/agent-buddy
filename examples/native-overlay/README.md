# Native action overlay (optional)

A standalone **display-only** Qt Widgets subscriber for `agent-buddy`. It attaches to no application: three small, separate paint windows hold the action badge, its optional 16-pixel glyph and a progress badge. There is no full-surface window, screen tint, WebView, cursor movement, hotkey, hook or input injection. Installing an SDK or starting the daemon **never** enables this viewer.

### Run on an owner-controlled test surface

Use a local daemon built from this checkout, Python 3.10+ and a disposable window/region you own. Start the daemon before starting the viewer; start emitting events **after** the viewer prints `Connected to the local event stream`. From the repository root, in separate terminals:

```sh
cargo run -p agent-buddy-daemon -- --endpoint tcp://127.0.0.1:9876 --http 127.0.0.1:9877
```

```powershell
# Windows PowerShell. Installation is isolated from the agent SDK and host applications.
python -m venv examples/native-overlay/.venv
$py = '.\examples\native-overlay\.venv\Scripts\python.exe'
& $py -m pip install -r examples/native-overlay/requirements.txt
# Replace rig and the rectangle with your own. Never use a guessed application location.
& $py examples/native-overlay/overlay.py --agent rig --surface 100 100 960 540 --port 9877
```

The four values are **global Qt logical pixels**, `LEFT TOP WIDTH HEIGHT`, not raw display pixels. Normalized `(0,0)` is the top-left; `(1,1)` the last pixel at bottom-right. Use one stationary rectangle on a single display at a known scale. `--agent` selects exactly one emitter (nonblank ID, at most 128 UTF-8 bytes); because action events do not carry a surface ID, **that agent must only emit targets for this surface**. There is no host discovery, clipping to another app, foreground detection or automatic DPI/resize tracking. Topmost windows may remain above unrelated apps if you switch: **stop with Ctrl+C in the launching terminal** before moving, minimizing, switching away from, or closing the disposable surface. Restart with new bounds as needed. `AGENT_BUDDY_DISABLE=1` exits before loading Qt or subscribing.

Send a sample **observation**, not an instruction to the target application (PowerShell):

```powershell
$emit = 'http://127.0.0.1:9877/v1/emit'
Invoke-RestMethod -Method Post -Uri $emit -ContentType application/json -Body '{"type":"action","agent_id":"rig","source":"cua","kind":"click","target":{"x":0.68,"y":0.42}}'
Invoke-RestMethod -Method Post -Uri $emit -ContentType application/json -Body '{"type":"progress","agent_id":"rig","task_id":"bake","completed":3,"total":12,"status":"running"}'
```

| Incoming cue | What you see |
| --- | --- |
| `source: cua`, e.g. `click`, `scroll`, `tab_switch` | A small arrow points toward (not on top of) the reported coordinate. Consecutive CUA positions interpolate in 220 ms; `--reduced-motion` snaps instead. Missing target = text only in the corner, never a guessed location. |
| `source: cli` / `command` | Corner terminal badge; even a supplied target cannot turn this into a desktop pointer. |
| `source: mcp`, e.g. `tool_call`, `keyframe`, `verify` | Tool badge and an offset diamond for an explicitly located object. No coordinates = no object marker. |
| `type: progress` | Latest task in a separate free corner; `3 / 12` draws a measured bar. Unknown total shows only the observed count and **total unknown**, never a fake percentage. `0 / 0` is an empty task, not 100%. Running, succeeded, failed and cancelled are explicit; reaching the total alone is not success. |

The most recent action times out after 1.6 s, progress after 4 s without an accepted update (terminal included). Hiding a badge does not cancel a task. Within the last 64 distinct task IDs per process, the viewer rejects count rewinds and updates after a terminal state. Use a new ID on retry. On very small surfaces, progress yields if no unobstructed corner fits. A disconnection or bad SSE response closes the viewer; restart manually. There is no event replay or guarantee that all high-rate intermediate updates appear.

### Privacy, platform limits and clean captures

* The only network request is `GET http://127.0.0.1:PORT/v1/events`. No telemetry, remote URLs, redirects, durable history, screenshots, reading another process's windows, or recovery of command lines. The daemon stream itself contains all published events: bind to loopback and publish **only sanitized** metadata. Default rendering omits agent IDs, task IDs, units and labels. `--show-labels` opts into displaying plain-text, length-limited labels, units and task IDs; truncating text is **not** secret redaction.
* All three top-levels request Qt's `WindowTransparentForInput`, `WindowDoesNotAcceptFocus`, `WA_ShowWithoutActivating`, `WA_TransparentForMouseEvents` and `NoFocus` before first show. These are window-system requests, **not proof of click-through or focus behavior** under your compositor. Try ordinary clicks and keyboard focus manually on your disposable test surface before using the viewer elsewhere. Never depend on it to protect sensitive controls. It has no clickable controls of its own.
* Windows Qt (`windows`) is the primary reference backend. macOS (`cocoa`) and X11 (`xcb`) require an explicit `--allow-unverified-platform`; input pass-through, placement and Spaces/window-manager behavior there are **unverified**. Use `examples/native-overlay/.venv/bin/python` instead of the Windows interpreter path. Native Wayland, XWayland in Wayland sessions, headless and unknown backends are refused for a live run; no full-screen or input-capable fallback.
* A passive SSE subscriber does **not** receive the daemon's yield/restore commands. A `YieldOverlayAck` is **daemon state**, not confirmation that this renderer hid or a compositor presented a clean frame. For `pixels_only` verification, keep this process off for the entire capture, or stop it and verify disappearance outside this tool before recording. TTL/timeouts and click-through do not make pixels clean.

### Tests (no visible GUI)

```sh
python -m unittest discover -s examples/native-overlay -v
```

Pure routing, geometry, SSE and lifetime tests need only the standard library. With the example requirements installed, the additional smoke tests **force Qt offscreen**, exercise window flags, geometry, timer-driven visibility, and stream from a disposable loopback fixture. They do not capture anyone's desktop or verify a particular compositor.

On Windows, optionally run `python examples/native-overlay/check_windows_styles.py` in the example environment. It only realizes **its own three hidden HWNDs** and reads their extended style bits; no UI is shown, no input is sent, and no other windows are inspected. With Qt 6.12.1 on Windows all three had `WS_EX_LAYERED`, `WS_EX_TRANSPARENT` and `WS_EX_NOACTIVATE`. This verifies native window configuration, **not** actual click delivery, focus preservation, or composited pixels.
