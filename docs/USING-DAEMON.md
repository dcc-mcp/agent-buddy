# Using DCC Buddy

For the Windows companion, see [personal assistants, explicit pet skins and typed tool dispatch](PERSONAL-ASSISTANTS.md). The CLI and wire service retain their `agent-buddy` identifiers.

DCC Buddy reports what a local executor is doing. A shell command, background worker, editor extension or MCP tool can all be producers; none requires a DCC host, plugin, gateway, API key or desktop. The optional native overlay and read-only viewers consume the same per-session state. They do not run the underlying task.

## First run: a private headless session

Use the [installation guide](../README.md) for the CLI and daemon. From source, build with `cargo build -p agent-buddy-daemon`; the binaries are `agent-buddy` and `agent-buddy-daemon`. Start a private process:

```sh
agent-buddy daemon --headless --stdio
```

Paste these four lines into its standard input, one JSON object per line:

```jsonl
{"cmd":"ping","token":1}
{"cmd":"emit","protocol_version":2,"event":{"type":"session_start","session":"check","role":"code","label":"Inventory check"}}
{"cmd":"emit","protocol_version":2,"event":{"type":"status","session":"check","status":"busy","detail":"Checked 2 of 5 records","progress":0.4}}
{"cmd":"query","protocol_version":2,"session":"check","token":2}
```

Ping returns `pong: 1` with the daemon version. The two `emit` frames have no replies. The query returns `token: 2` and a snapshot; look for session `check` with `status: "busy"` and `progress: 0.4`. This demonstrates receipt, not verification of any inventory. Closing stdin ends the private daemon. Stdio mode does not start HTTP or listen for other SDK clients.

## Share state with other local processes

```sh
# Terminal A: listen for local clients, without drawing any windows.
agent-buddy daemon --headless

# Terminal B: sample an observed milestone, then inspect the reduced state.
agent-buddy emit --session check --role code --label "Inventory check" --status busy --detail "Checked 2 of 5 records" --progress 0.4
agent-buddy status --json
```

`--status` accepts `idle`, `capture`, `search`, `busy`, `waiting`, `connecting`, `done`, `failed`; `waiting` is the explicit human-control pause state. `--role` accepts `lead`, `model`, `rig`, `skin`, `anim`, `param`, `lookdev`, `code` (default `lead`). Invalid values print the candidate list. `agent-buddy manifest` exposes both enum lists under `enums`.

To verify the companion observes a specific CUA host target, pass `status --target session=<ID>,pid=<PID>,hwnd=<HEX_OR_DEC>,app=<NAME>`. The request is echoed in `status --json` as `session_binding`, but the authoritative result is `binding_verification`: the daemon compares every supplied field against the session target it reports, surfacing the daemon-reported target as `observed_target`. Results are `not_requested`, `matched`, `mismatch`, and `unverifiable`; only `matched` confirms the link. Flags are never treated as a match on their own, and an unreachable daemon yields `unverifiable`. `hwnd` accepts hex or decimal; `pid` must fit in `u32` (out-of-range values are rejected). This is query-only metadata: it does not change daemon state or the wire protocol.

On the `app` field: when the daemon reports an application name it is compared strictly, and a different name (or any differing `pid`/`hwnd`) is a `mismatch`. Some hosts, such as browser CUA tasks, do not report an application name in the snapshot. If `app` is requested but absent from the snapshot, a request that also supplies `session` and/or `pid`/`hwnd` can still be `matched` on those daemon-reported fields; the `matched` result then carries `app_unavailable: true` to explain that `app` could not be checked. An `app`-only query with no reported app and no other field is a `mismatch`, never a match from flags alone. These semantics are also published by `agent-buddy manifest` under `session_binding.match_semantics` and in `agent-buddy status --help`.

On a graphical workstation, omit `--headless` to request a native companion. `agent-buddy ensure --json` is an explicit request to start or adopt the local service on an interactive desktop; it is not required to use the SDK, passive design assets, or stdio. Use `agent-buddy-daemon daemon --headless --endpoint PATH` for an isolated telemetry test. An emitter can exit successfully even when its optional daemon is absent. Use a snapshot to verify receipt if that matters to a test.

| Connection | Default / use |
| --- | --- |
| Native IPC, Windows | `\\.\pipe\agent-buddy-v1` (existing pipe name) |
| Native IPC, macOS/Linux | `~/.dcc-mcp/buddy.sock` (existing Unix socket name) |
| Read-only HTTP | `http://127.0.0.1:9770` in normal daemon mode; `GET /health`, `GET /v1/snapshot`, `GET /v1/events` (SSE) and `/v1/ws` (WebSocket) |

One interactive worker owns the desktop overlay. On Windows the canonical and historical named pipes reach the same worker and return the same PID. A worker started at a custom endpoint also serves the public endpoint. A guardian supervises the elected worker and does not render a second companion.

Default `status` and `ensure` verify a discovered service with a protocol v2 Ping. An explicit endpoint stays pinned. If that endpoint is unavailable and another desktop owner exists, `ensure --json` reports `desktop_endpoint_conflict` with its PID and endpoint. A private `--headless` daemon has no overlay and can use its own transport for tests. The HTTP observer serves snapshots and events on loopback.

### Optional settings

The default Windows lead uses a portrait. Set `DCC_BUDDY_PORTRAIT=0` for the previous pet overlay or `DCC_BUDDY_REDUCED_MOTION=1` for still PNG bodies. Existing explicit skins and cursor styles retain priority. For shared settings the first nonblank `AGENT_BUDDY_*` value still takes priority over its `DCC_BUDDY_*` alias. Both refer to the same service.

- `AGENT_BUDDY_DISABLE=1` disables SDK reporting. Offline or disabled reporting must not fail the business task.
- `--headless` / `AGENT_BUDDY_HEADLESS=1` suppresses the daemon's GUI. This is separate from disabling emission.
- `AGENT_BUDDY_AUTO_ENSURE=1` opts eligible Rust/Python default-endpoint clients into trying to start the daemon on an interactive desktop. Leave it unset for an attach-only integration.
- In Rust, `BuddyClient::try_connect()` can return a no-op in CI and test processes. To exercise a daemon you started explicitly, pass its native endpoint to `BuddyClient::try_connect_to(endpoint)`; this never starts a guardian. Overriding sidecarkit's host detection does not override `AGENT_BUDDY_DISABLE`, the `AUTO_ENSURE` opt-in, or the interactive-desktop requirement for automatic startup.
- `--capture-visible` allows recording the native overlay when supported. A daemon `yield_overlay` acknowledgement is not proof that an unrelated viewer disappeared or that a screenshot is clean; verify the intended surface independently.

## Persistent IPC owners

A dispatcher can assign the same actor ID to cooperating producers. Each producer
holds one native pipe or Unix socket for its local scopes, sends one start with
the dispatcher role, parent and label, then sends an end after its last scope.
Repeated starts on one stream share one claim. Disconnect releases that stream's
claims. Independent work on another stream stays visible.

An attached specialist keeps its body and role chip at the window rim between
requests, including while its scalar status is idle. Short-lived request owners
can finish without retracting a longer-lived dispatcher job. A reported
interaction point takes precedence during the action. Releasing the job's last
owner retires the specialist; the remaining director can return to rest.

Rust callers use `BuddyClient::emit_owned_sync(event, timeout)` for **every**
event in that lifetime. The client checks the native pong on that same stream for
`protocol_version: 2` and `capabilities: ["connection_owned"]` before sending
an event. On earlier v2 daemons it returns false and leaves the existing actor
untouched. Treat telemetry as unavailable in that case. After reconnection,
start the local scopes again.

Raw clients perform that same ping check before writing. On a supported stream,
set `"connection_owned": true` on the **emit envelope** of the first
`session_start`. Send updates, ends, and any ordering barriers on that stream.
A matching pong after an emit confirms processing. An ordinary pong from an
older daemon confirms liveness only.

On a fresh native stream, plain emit envelopes retain detached lifetimes.
After the first marked start, all emits on that stream belong to its owner,
including unmarked updates and ends. Raw clients use a separate stream for
detached work. The Rust client and the one-shot CLI preserve this separation. A
start, update and end can arrive on three separate connections. Stdio and HTTP
retain their existing behavior. Scoped and detached starts may share one actor
ID; each lifetime releases only its own work.

A managed claim lasts until its stream ends the session or disconnects. If its
target process exits, the daemon clears that owner's dead binding and work.
The same claim can report a replacement target. PID-only updates retain a
window previously supplied by that owner. When other live owners provide a
single unambiguous window for the same PID, snapshots can display that window
for status, interaction and focus. That evidence expires with the supplying
owner.

## Windows presentation geometry

The renderer composites one coordinate plane per target. A frame is presented
through compact layered windows covering its painted groups, including text,
animation and frame edges. Empty groups have no visible native root. Window
bounds and hit-test evidence for one pane describe that pane only.

For capture, enumerate visible `DCC.Buddy.Overlay.v1` roots for the verified
renderer PID. `GetPropW(hwnd, L"DCC.Buddy.Compositor")` identifies their shared
compositor HWND. `GetPropW(hwnd, L"DCC.Buddy.TargetHwnd")` identifies the bound
host HWND and is absent for the desktop stage. Sample actual pane bounds and
z-order at exposure. Physical desktop recording sees the group together, and
the optional frame export retains the original full-canvas coordinates.

A visible compact root over a control still counts as an overlap for a
conservative input check. Cursor transparency alone does not establish that
the point is unobscured.

## Choose the reporting boundary

Use a distinct `session` per worker or independent operation. `role` selects an appearance; `code` and `lead` are suitable without a creative host. `parent`, `dcc_type` and `target` are optional; do not invent a DCC type, window handle or coordinate. Send `status` for work milestones (`idle`, `capture`, `search`, `busy`, `waiting`, `connecting`, `done`, `failed`) and optionally `orav` for observe/reflect/act/verify phases. Use `waiting` while a human has taken control, then return to `busy` only after the quiet-period and fresh-observation gates have passed. A phase is not evidence of success. Omit `progress` when the total is unknown; otherwise use a measured fraction from 0 to 1. Only report `done` after checking the actual output. Close the session with `session_end` when it is no longer needed.

See the [integration guide](integration/skill-and-transports.md) for Python, Node, browser, Rust and C++ entry points and the [Rust protocol](../crates/agent-buddy-protocol/src/lib.rs) for the wire types. To reuse only the mascot, start with the [offline Voxy kit](PORTABILITY.md) or [brand kit](../brand/README.md); neither uses a live daemon.
