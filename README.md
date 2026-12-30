# Agent Buddy (DCC Buddy Companion Daemon & Overlay)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/lockup-dark.svg">
  <img src="brand/lockup-light.svg" width="211" alt="DCC Buddy">
</picture>

[Website](https://dcc-mcp.github.io/) · [llms.txt](https://dcc-mcp.github.io/llms.txt) · [DCC Buddy Desktop (`dcc-mcp-desktop`)](https://github.com/dcc-mcp/dcc-mcp-desktop) · [Shared Chat UI (`dcc-assistant`)](https://github.com/dcc-mcp/dcc-assistant) · [DCC-CUA](https://github.com/dcc-mcp/dcc-cua)

**Agent Buddy** (part of the DCC Buddy product family) is a standalone desktop pet overlay, Voxy design system, and local status service (`agent-buddy` / `agent-buddy-daemon`). A worker sends session events and the companion shows what is happening. The host keeps the conversation, permissions and results. Workers run on Windows, macOS or Linux, with or without a desktop. The Windows overlay uses the Voxy cast.

The executable, packages, repository and IPC service keep their `agent-buddy` identifiers; the full desktop workspace lives in [`dcc-mcp-desktop`](https://github.com/dcc-mcp/dcc-mcp-desktop). The Studio features below require this source revision or a build that includes them. Check `agent-buddy manifest` for `enums.tool_kind`.

## Install

The official `dccmcp` CLI is the standard way to install and enable DCC Buddy on all platforms. The legacy `dcc-mcp-cli` command remains as a compatibility alias. Install the CLI from the [dcc-mcp-cli repository](https://github.com/dcc-mcp/dcc-mcp-cli), then ensure the companion component:

Linux and macOS:

```bash
curl -fL https://raw.githubusercontent.com/dcc-mcp/dcc-mcp-cli/main/scripts/install-cli.sh -o install-cli.sh
cat install-cli.sh
sh ./install-cli.sh
```

Windows PowerShell:

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/dcc-mcp/dcc-mcp-cli/main/scripts/install-cli.ps1 -OutFile .\install-cli.ps1
Get-Content -Raw .\install-cli.ps1
& .\install-cli.ps1
```

The installer places `dccmcp` on `PATH` and creates the `dcc-mcp-cli` compatibility alias beside it. Ensure the companion daemon on demand, then confirm it is running:

```bash
dccmcp components ensure agent-buddy
dccmcp components status agent-buddy --output json
```

Run `dccmcp update` to keep the CLI on the current release. The component flow is described in [RFC-0002](docs/RFC-0002-product-distribution-and-cli.md). The manual archive download and source build below remain available as a fallback for environments without the CLI.

## Daemon update status

Run `agent-buddy status --json` to compare the running daemon's `version` with
`installed_version`, the version of the daemon executable a restart would launch
(honoring `AGENT_BUDDY_DAEMON_BIN`). When `restart_recommended` is true, let
active work finish before restarting the daemon to use that executable. If the
selected executable's version cannot be determined, `installed_version` is
`unknown` and no restart is recommended. The status command leaves the running
daemon in place.

For a DCCMCP-managed `agent-buddy` installation, use `dccmcp components status
agent-buddy --output json` to inspect the package. If the CLI supports
`components check-update`, use it to compare with the latest release before
authorizing `dccmcp components ensure agent-buddy --yes`.

## Windows companion lifecycle

Use `agent-buddy hide` to hide the overlay while leaving background work
running, `agent-buddy unhide` to restore it, and `agent-buddy quit` to request a
graceful idle shutdown. Quit refuses while active work is present. Updates stop
an idle daemon gracefully before replacing binaries and report the result in
`update apply --json`. See [the lifecycle contract](docs/design/windows-companion-lifecycle.md).


## Start here

1. Install the official `dccmcp` CLI and ensure the companion component as described in [Install](#install). This is the standard setup path on every platform. If the CLI is unavailable, download the archive for your platform from the [v0.3.0 release](https://github.com/dcc-mcp/agent-buddy/releases/tag/v0.3.0), check its SHA-256, and put the extracted binaries on `PATH`. From a source checkout, `cargo install --path crates/agent-buddy-daemon --locked` installs both `agent-buddy` and `agent-buddy-daemon`.
2. Start the daemon. Use `--headless` to test the same API without opening an overlay:

   ```sh
   agent-buddy daemon --headless
   ```

3. In another terminal, report work from any host, then inspect the daemon:

   ```sh
   agent-buddy emit --session example --label Indexer --role lead --status busy --detail "Indexing files" --progress 0.5
   agent-buddy status --json
   ```

The CLI uses the native IPC transport. No window handle, host-specific SDK, network service or agent framework is required. The native Voxy cursor overlay is currently implemented on Windows. On macOS and Linux use the same IPC API and observer feeds; do not expect the Windows cursor overlay. Omit `--headless` on Windows to request it. See the [daemon guide](docs/USING-DAEMON.md) for platform-specific behavior.

### Emitter CLI: status, role and session binding

`emit --status` and `emit --role` accept the following canonical values (case-insensitive). These canonical names are the preferred, stable values; a few backwards-compatible aliases are also accepted for roles (for example `master`/`orchestrator` for `lead`, `sculpt` for `model`, `animation` for `anim`, `render` for `lookdev`, `script`/`docs` for `code`). An invalid value exits with code 2 and prints the full candidate list. The canonical lists are available from `agent-buddy manifest` under `enums` and from `agent-buddy --help`.

- **Status** (`--status`): `idle`, `capture`, `search`, `busy`, `waiting`, `connecting`, `done`, `failed`. `waiting` means human control is active and agent input is paused.
- **Role** (`--role`, optional, defaults to `lead`): `lead`, `model`, `rig`, `skin`, `anim`, `param`, `lookdev`, `code`
- **Gesture** (`--gesture`) includes social cues such as `wave` and `cheer`, travel cues such as `dash` and `brake`, work cues such as `search`, `code`, `tweak` and `keyframe`, plus `takeover`, `queue`, `capture`, `verify`, `pause` and `resume`. Run `agent-buddy manifest` for the complete list.

### Concurrent window activity

Use one stable session per logical worker. When multiple live connections
share a session, concurrent work in distinct exact windows can show a
companion at each window. The renderer coalesces repeated claims for the
same window, retires a companion when its work ends, and keeps the public
session inventory unchanged. A detached cue or an ambiguous process-only
target cannot create an additional window companion. This presentation
does not grant input access or change foreground ownership.

### Reviewing concurrent presentations on Windows

The `window_review` example accepts a private random pipe suffix and a list of
session, PID and HWND triples. It renders only the allowed sessions, without
installing a service or claiming the public daemon endpoints. Use a separate
read-only DCC-CUA recording task for the frontend and disable feedback on
that recorder so that it cannot add a duplicate companion.

Only the Windows `window-review` subcommand and `window_review` example built
with `--features window-review` can trace presentations. Set an absolute
`DCC_BUDDY_TRACE_DIR` to opt in. This leaves display affinity unchanged.
If `DCC_BUDDY_TRACE_START` names a marker file, pixel patches, timing samples
and probe events start when the file appears. Each per-window gzip stream contains only presented
companion pixels and hide markers. It may include UI labels. Store traces
with the same care as the recording. Records use little-endian Unix
milliseconds (u64), x/y/width/height, actor count, patch count and cumulative
queue drops (seven 32-bit fields). Each patch is four local 32-bit coordinates
(x, y, width, height) followed by tightly packed premultiplied BGRA. The
application video is separate. A patch is part of a layer and does not
represent an independent companion. A valid zero-patch record hides the layer.

### Personal assistants on the Windows overlay

![Xiao L, Xiao X and Xiao C in ten hand-drawn 2D states](docs/assets/voxy/assistant-cels.png)

The Windows pack contains 30 transparent 2D cel sheets. Above, cell 42 from each sheet follows the [example event order](examples/personal-assistant/scenes.jsonl). For 小C, set `DCC_BUDDY_PROFILE=chick` and optionally `DCC_BUDDY_CHICK_BODY=active` for the lighter silhouette. The [personal assistant guide](docs/PERSONAL-ASSISTANTS.md) explains both builds and fallback behavior.

**New Windows sessions default to a portrait for the lead.** With no saved skin or style, choose 小L (`DCC_BUDDY_PROFILE=classic`, the default), 小X (`fold`) or 小C (`chick`). During ordinary tool execution the portrait shows the executing pose. Only an active MCP or CUA call explicitly marked by its producer switches the lead to its own work pet. Older v2 producers continue to work without that marker.

Set `DCC_BUDDY_PORTRAIT=0` to return to pet mode or use `--headless` to disable the overlay. Unset the variable or use `auto` to restore the default. Explicit skins, saved styles and reduced motion are respected. Run `agent-buddy skin show active --json` to see the next startup choice under `startup.appearance`. This command leaves the running process untouched.

See the [typed dispatch contract](docs/PERSONAL-ASSISTANTS.md) for event precedence, ownership, expiry, capture and restored preferences.

### Choose a Voxy pet

![小L with 方糖 and 小X with 折角团](docs/assets/voxy/studio-cast.webp)

The Windows overlay ships with ten built-in Studio skins. Each has five transparent 256 px poses. Start a new daemon with the lead you want. An already running daemon keeps its current skin.

| Lead | Startup option | Motion while busy |
|---|---|---|
| 小L · 方糖, coding | `--skin voxy:classic` | Taps the keyboard in pairs |
| 小X · 折角团, art and project management | `--skin voxy:fold` | Sketches an arc |
| 小C, assistant and guest duck reviewer | `--skin voxy:chick` | Nods to the beat |

All three leads support [seven independent R2 specialists](docs/PERSONAL-ASSISTANTS.md#r2-specialists). The existing roles select 拓扑方糖 (`model`), 关节豆 (`rig`), 笔尖团 (`skin`), 帧章 (`anim`), 刻度团 (`param`), 灯滴 (`lookdev`) and 折页团 (`code`). A specialist keeps its own five poses during ordinary and marked work. To use one specialist for every role, choose its skin directly, for example `--skin voxy:rig`.

```sh
agent-buddy skin list
agent-buddy skin show active --json
agent-buddy skin validate voxy:fold
agent-buddy daemon --skin voxy:fold
```

Explicit CLI, environment, config and drop-in skins take priority over the personal profile. Use an explicit skin for choreographed pet recordings. Use `--skin voxy` for the previous vector renderer. With that skin, `DCC_BUDDY_PROFILE=classic` selects the original SubD cube and `fold` selects the vector dango. Existing `AGENT_BUDDY_PROFILE` takes precedence when both variables are set.

### Companion expressions

An agent can ask the companion for a one-shot gesture and/or a speech bubble. This is presentation only: it never changes the reduced status, never reports task success, and never grants input authority.

```sh
agent-buddy emit --session lead --gesture cheer --say "Mesh ready!"
agent-buddy emit --session lead --say "Checking the topology…" --ttl-ms 4000
```

Try `--gesture code` during an idle session. The companion glances up, brings out its work props, then settles back into the current status. A `done` or `failed` face stays visible throughout any gesture.

### Skin packs: build your own companion

The companion is a data-driven skin, not hard-coded art. Ship your own parametric body, PNG mascot, animated spritesheet, or a Codex pet — and put your own brand on it — with no Rust recompilation.

```sh
agent-buddy skin init --output .dcc-mcp/cua-skin.json --id studio.my-agent --name "My Agent"
agent-buddy skin validate .dcc-mcp/cua-skin.json
agent-buddy skin list
agent-buddy daemon --skin .dcc-mcp/cua-skin.json
```

See [Build your own companion](docs/EXTENSIBILITY.md) for the full contract, and
[`docs/schemas/agent-buddy-skin-v1.schema.json`](docs/schemas/agent-buddy-skin-v1.schema.json) for the formal schema.

### Choreographed recordings

For demo and showcase videos, a choreography file drives the companion on an exact, repeatable schedule instead of hoping live telemetry looks good:

```python
from agent_buddy.choreo import play_file

play_file("examples/choreography/studio-review.choreo.json", speed=1.0)
```

[The missing bounce](examples/choreography/studio-review.choreo.json) runs for 12 seconds. Watch the lead search for a missing key, settle into its own work rhythm, then test the landing. The [original brand showcase](examples/choreography/brand-showcase.choreo.json) also demonstrates specialist dispatch.

See [examples/choreography](examples/choreography/README.md) and
[`docs/schemas/agent-buddy-choreography-v1.schema.json`](docs/schemas/agent-buddy-choreography-v1.schema.json).

Verify that the companion observes the exact CUA host session you are driving with `status --target`. The request is echoed in `status --json` as `session_binding`, but the authoritative result is `binding_verification`: the daemon compares every supplied field against the session target it reports, and only `matched` confirms the link. There are four results — `not_requested`, `matched`, `mismatch`, and `unverifiable`. Echoing the query flags alone is never reported as a match, and an unreachable daemon yields `unverifiable`. `hwnd` accepts a `0x`-prefixed hex or decimal value; `pid` must fit in `u32` (out-of-range values are rejected).

The `app` field is compared strictly against the daemon-reported application name when one is present; a different name, or any differing `pid`/`hwnd`, is a `mismatch`. Some hosts (for example a browser CUA task) do not report an application name in the daemon snapshot. In that case a request that also supplies `session` and/or `pid`/`hwnd` can still `matched`: the `matched` result carries `app_unavailable: true` to explain that `app` could not be checked and the link was confirmed on the remaining daemon-reported fields. An `app`-only query with no daemon app name and no other field remains a `mismatch`, never a match from flags alone. The semantics are also published in `agent-buddy manifest` under `session_binding.match_semantics`.

```sh
agent-buddy status --json --target session=cua-42,pid=1234,hwnd=0x1A2B,app=maya
```

```json
{
  "running": true,
  "session_binding": {
    "session": "cua-42",
    "pid": 1234,
    "hwnd": 6699,
    "app": "maya"
  },
  "binding_verification": {
    "result": "matched",
    "observed_target": { "pid": 1234, "hwnd": 6699, "app": "maya" }
  }
}
```

When the daemon reports no application name (common for browser CUA tasks), the same query still matches on `session`/`pid`/`hwnd` and explains the skipped field:

```json
{
  "running": true,
  "binding_verification": {
    "result": "matched",
    "observed_target": { "pid": 1234, "hwnd": 6699 },
    "app_unavailable": true
  }
}
```

The reported `observed_target` comes from the daemon snapshot, not the query flags. Omit `--target` to leave `session_binding` as `null` and `binding_verification` as `not_requested`. This is query-only metadata: it does not alter daemon state or the wire protocol.

## Choose an interface

| Caller | Install / entry point | What it does |
| --- | --- | --- |
| Rust | `agent-buddy-client` and `agent-buddy-protocol` 0.3; [client crate](crates/agent-buddy-client) | Emit v2 events and query the daemon over native IPC |
| Python | `python -m pip install ./python` or the release wheel; [`agent_buddy`](python/README.md) | Report sessions, status and interactions with no mandatory runtime dependencies |
| Node.js / TypeScript | `npm install ./js` or the release tarball; [`agent-buddy`](js/README.md) | Send events over a Windows named pipe or Unix socket |
| Browser | [`agent-buddy/web`](js/README.md) | Observe snapshots and server-sent events; not a write transport |
| C++17 | [`<agent_buddy/client.hpp>`](cpp/README.md), CMake target `agent_buddy::agent_buddy` | Report from a native application without a Rust or Python runtime |
| Other languages / shell | [`agent-buddy emit` or JSONL](examples/no-sdk/README.md) | Use the CLI or the v2 protocol directly |

The [release](https://github.com/dcc-mcp/agent-buddy/releases/tag/v0.3.0) ships the Python wheel and npm tarball alongside the native binaries. For installation **without a checkout**, pass the release asset URL directly to `pip` or `npm`; these commands do not depend on PyPI or the npm registry:

```sh
python -m pip install https://github.com/dcc-mcp/agent-buddy/releases/download/v0.3.0/agent_buddy-0.3.0-py3-none-any.whl
npm install https://github.com/dcc-mcp/agent-buddy/releases/download/v0.3.0/agent-buddy-0.3.0.tgz
```

### A host-independent Python worker

```python
from agent_buddy import BuddyClient, BuddyStatus

client = BuddyClient.try_connect()
try:
    client.session_start("indexer", label="File indexer")
    client.emit_status("indexer", BuddyStatus.BUSY, detail="Indexing files", progress=0.5)
    # Run your task here. Emit DONE only after checking its result.
    client.session_end("indexer")
finally:
    client.flush()  # Drain queued events before a short-lived worker exits.
    client.close()
```

Telemetry is best-effort: a disconnected or disabled client must not prevent the host from doing its real work. Use `AGENT_BUDDY_DISABLE=1` to opt out. Use `AGENT_BUDDY_ENDPOINT` when **both** producer and daemon should use a non-default local IPC endpoint.

### Observe without an SDK

With the default HTTP listener, open `http://127.0.0.1:9770/health` for the daemon identity and protocol version, or request `GET /v1/snapshot` for current state. `GET /v1/events` is an SSE stream; listen for the named `snapshot` and `buddy_event` events. `/v1/ws` is the read-only WebSocket feed. There is **no** HTTP `POST /v1/emit` or TCP writer. A web frontend on another origin needs its own trusted same-origin forwarding; do not expose the daemon publicly.

## Upgrading from DCC Buddy 0.2.2

DCC Buddy 0.3.0 still speaks **wire protocol 2**. If you already use the `agent-buddy` source SDKs, keep the same package names and `BuddyClient` imports. If you use the last published `dcc-buddy` release, update your dependencies and launch commands:

| 0.2.2 identifiers | Compatible 0.3.0 identifiers |
| --- | --- |
| `dcc-buddy`, `dcc-buddy-daemon` | `agent-buddy`, `agent-buddy-daemon` |
| `dcc-buddy-client`, `dcc-buddy-protocol` | `agent-buddy-client`, `agent-buddy-protocol` |
| Python `from dcc_buddy import BuddyClient` | `from agent_buddy import BuddyClient` |
| `DCC_BUDDY_ENDPOINT`, `DCC_BUDDY_DISABLE` | `AGENT_BUDDY_ENDPOINT`, `AGENT_BUDDY_DISABLE` |

For existing shared settings, nonblank `AGENT_BUDDY_*` values still take priority over `DCC_BUDDY_*` aliases. The new portrait and reduced motion options use `DCC_BUDDY_*`. On Windows the current default is `\\.\pipe\agent-buddy-v1`, whereas 0.2.2 used `\\.\pipe\dcc-buddy-v1`. To keep unmodified 0.2.2 clients, stop the old daemon and explicitly select its pipe with `agent-buddy daemon --endpoint`; configure new producers to use the same pipe. The Unix default remains `~/.dcc-mcp/buddy.sock`. Neither `v1` in the pipe name nor the `/v1/` HTTP prefix changes the v2 event schema. See the [release notes](CHANGELOG.md) and [中文接入指南](docs/integration/agent-guide.zh-CN.md).

### Release maintainers: PyPI Trusted Publishing

The GitHub release assets above work without PyPI. For an index release, the owning PyPI organization must first confirm it controls the `agent-buddy` project (or can register it as a new project). Register the GitHub publisher with owner **`dcc-mcp`**, repository **`agent-buddy`**, workflow filename **`release.yml`**, and environment **`pypi`**. Configure the matching protected `pypi` GitHub environment, then set the repository Actions variable `PYPI_TRUSTED_PUBLISHING=true`. Leave it unset until ownership and registration are verified. No PyPI API token is used. Only a matching release tag can publish; the isolated publish job uploads the same wheel and source distribution built by CI after the GitHub release succeeds.

## Visual assets and development

![Voxy desk choreography](docs/assets/voxy/desk-pose-study.webp)

- [Portability guide](docs/PORTABILITY.md) · [portable skills](skills/README.md) · [standalone atlas viewer](examples/portable/atlas-viewer.html)
- [Build your own companion](docs/EXTENSIBILITY.md) · [choreographed recordings](examples/choreography/README.md)
- [Studio runtime and expressions](docs/PERSONAL-ASSISTANTS.md) · [brand kit](brand/README.md) · [legacy vector handbook](docs/design/README.md) · [sprite and FX workbench](docs/design/sprites/index.html) · [illustrated specification](docs/agent-buddy-spec.html)
- [Protocol architecture RFC](docs/RFC-0001-agent-buddy-architecture.md) · [distribution RFC](docs/RFC-0002-product-distribution-and-cli.md) · [virtual stage & skit RFC](docs/RFC-0003-virtual-stage-animations.md)

From a checkout, run `vx just test` for Rust and Python, `npm --prefix js test` for Node, and `node --test docs/tests/*.test.cjs` for the design and portable kit contracts. The [C++ guide](cpp/README.md) contains the CMake/CTest commands. Licensed under [MIT](LICENSE).
