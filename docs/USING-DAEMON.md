# Using Agent Buddy

Agent Buddy reports what a local executor is doing. A shell command, background worker, editor extension or MCP tool can all be producers; none requires a DCC host, plugin, gateway, API key or desktop. The optional native overlay and read-only viewers consume the same per-session state. They do not run the underlying task.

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

`--status` accepts `idle`, `capture`, `search`, `busy`, `connecting`, `done`, `failed`; `--role` accepts `lead`, `model`, `rig`, `skin`, `anim`, `param`, `lookdev`, `code` (default `lead`). Invalid values print the candidate list. `agent-buddy manifest` exposes both enum lists under `enums`.

To verify the companion observes a specific CUA host target, pass `status --target session=<ID>,pid=<PID>,hwnd=<HEX_OR_DEC>,app=<NAME>`. The request is echoed in `status --json` as `session_binding`, but the authoritative result is `binding_verification`: the daemon compares every supplied field against the session target it reports, surfacing the daemon-reported target as `observed_target`. Results are `not_requested`, `matched`, `mismatch`, and `unverifiable`; only `matched` confirms the link. Flags are never treated as a match on their own, and an unreachable daemon yields `unverifiable`. `hwnd` accepts hex or decimal; `pid` must fit in `u32` (out-of-range values are rejected). This is query-only metadata: it does not change daemon state or the wire protocol.

On a graphical workstation, omit `--headless` to request a native companion. `agent-buddy ensure --json` is an explicit request to start or adopt the local service on an interactive desktop; it is not required to use the SDK, passive design assets, or stdio. For a private explicit instance, run `agent-buddy-daemon` directly. An emitter can exit successfully even when its optional daemon is absent. Use a snapshot to verify receipt if that matters to a test.

| Connection | Default / use |
| --- | --- |
| Native IPC, Windows | `\\.\pipe\agent-buddy-v1` (existing pipe name) |
| Native IPC, macOS/Linux | `~/.dcc-mcp/buddy.sock` (existing Unix socket name) |
| Read-only HTTP | `http://127.0.0.1:9770` in normal daemon mode; `GET /health`, `GET /v1/snapshot`, `GET /v1/events` (SSE) and `/v1/ws` (WebSocket) |

The historical endpoint names are wire compatibility identifiers, not prerequisites or version selectors. The previous public DCC Buddy release used `\\.\pipe\dcc-buddy-v1` on Windows, whereas the later Agent Buddy source used `\\.\pipe\agent-buddy-v1`. When mixing versions, explicitly configure both clients and daemon to use the same native endpoint; do not assume that different default Windows pipes meet. `--endpoint` / `AGENT_BUDDY_ENDPOINT` sets a pipe or socket **path**; it is not an HTTP base or a TCP URI. Keep the observer on loopback (`--http-addr` / `AGENT_BUDDY_HTTP_ADDR`). The SSE stream starts with a `snapshot`; the named `buddy_event` carries a sequenced event. HTTP is not an event submission API.

On the default endpoint, `agent-buddy status` and `agent-buddy ensure` first probe it and, if no live daemon answers, consult the local `buddy-daemon*.json` discovery files written by running daemons. They adopt the first candidate that answers a compatible v2 `Ping`, so a companion started on a different pipe or socket (for example by an installer or `dcc-cua`) is found instead of reported as absent. Discovery is a local hint only: a candidate is never trusted or adopted without a matching-protocol Ping. An explicitly configured target — through `--endpoint`, `AGENT_BUDDY_ENDPOINT`, or the legacy `DCC_BUDDY_ENDPOINT` — is authoritative and keeps its original semantics: only that endpoint is contacted or started, with no discovery fallback to a daemon on another endpoint. In JSON output an adopted endpoint that differs from the configured one is marked `"discovered": true` and the reported `"endpoint"` is the live one.

### Optional settings

Use the `AGENT_BUDDY_*` spelling for new configuration. For supported environment settings the first nonblank spelling wins: `AGENT_BUDDY_*`, then the public v0.2.2 `DCC_BUDDY_*` spelling, then the default. These are aliases for configuration, not extra listeners.

- `AGENT_BUDDY_DISABLE=1` disables SDK reporting. Offline or disabled reporting must not fail the business task.
- `--headless` / `AGENT_BUDDY_HEADLESS=1` suppresses the daemon's GUI. This is separate from disabling emission.
- `AGENT_BUDDY_AUTO_ENSURE=1` opts eligible Rust/Python default-endpoint clients into trying to start the daemon on an interactive desktop. Leave it unset for an attach-only integration.
- In Rust, `BuddyClient::try_connect()` can return a no-op in CI and test processes. To exercise a daemon you started explicitly, pass its native endpoint to `BuddyClient::try_connect_to(endpoint)`; this never starts a guardian. Overriding sidecarkit's host detection does not override `AGENT_BUDDY_DISABLE`, the `AUTO_ENSURE` opt-in, or the interactive-desktop requirement for automatic startup.
- `--capture-visible` allows recording the native overlay when supported. A daemon `yield_overlay` acknowledgement is not proof that an unrelated viewer disappeared or that a screenshot is clean; verify the intended surface independently.

## Choose the reporting boundary

Use a distinct `session` per worker or independent operation. `role` selects an appearance; `code` and `lead` are suitable without a creative host. `parent`, `dcc_type` and `target` are optional; do not invent a DCC type, window handle or coordinate. Send `status` for work milestones (`idle`, `capture`, `search`, `busy`, `connecting`, `done`, `failed`) and optionally `orav` for observe/reflect/act/verify phases. A phase is not evidence of success. Omit `progress` when the total is unknown; otherwise use a measured fraction from 0 to 1. Only report `done` after checking the actual output. Close the session with `session_end` when it is no longer needed.

See the [integration guide](integration/skill-and-transports.md) for Python, Node, browser, Rust and C++ entry points and the [Rust protocol](../crates/agent-buddy-protocol/src/lib.rs) for the wire types. To reuse only the mascot, start with the [offline Voxy kit](PORTABILITY.md) or [brand kit](../brand/README.md); neither uses a live daemon.
