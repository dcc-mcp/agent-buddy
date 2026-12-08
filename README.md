# Agent Body

Agent Body lets a program show what its agents are doing without embedding a renderer or installing a DCC plugin. A worker sends session and status events to a local daemon; a separate UI can observe them. The worker can run on Windows, macOS or Linux, with or without a desktop. **Voxy** is the bundled visual companion; **DCC Buddy** is a downstream DCC edition, not a prerequisite.

## Start here

1. Download the archive for your platform from the [v0.3.0 release](https://github.com/dcc-mcp/agent-buddy/releases/tag/v0.3.0), check its SHA-256, and put the extracted binaries on `PATH`. Alternatively, from a source checkout, `cargo install --path crates/agent-body-daemon --locked` installs both `agent-body` and `agent-body-daemon`.
2. Start the daemon. Use `--headless` to test the same API without opening an overlay:

   ```sh
   agent-body daemon --headless
   ```

3. In another terminal, report work from any host, then inspect the daemon:

   ```sh
   agent-body emit --session example --label Indexer --role lead --status busy --detail "Indexing files" --progress 0.5
   agent-body status --json
   ```

The CLI uses the native IPC transport. No window handle, host-specific SDK, network service or agent framework is required. The native Voxy cursor overlay is currently implemented on Windows. On macOS and Linux use the same IPC API and observer feeds; do not expect the Windows cursor overlay. Omit `--headless` on Windows to request it. See the [daemon guide](docs/USING-DAEMON.md) for platform-specific behavior.

## Choose an interface

| Caller | Install / entry point | What it does |
| --- | --- | --- |
| Rust | `agent-body-client` and `agent-body-protocol` 0.3; [client crate](crates/agent-body-client) | Emit v2 events and query the daemon over native IPC |
| Python | `python -m pip install ./python` or the release wheel; [`agent_body`](python/README.md) | Report sessions, status and interactions with no mandatory runtime dependencies |
| Node.js / TypeScript | `npm install ./js` or the release tarball; [`agent-body`](js/README.md) | Send events over a Windows named pipe or Unix socket |
| Browser | [`agent-body/web`](js/README.md) | Observe snapshots and server-sent events; not a write transport |
| C++17 | [`<agent_body/client.hpp>`](cpp/README.md), CMake target `agent_body::agent_body` | Report from a native application without a Rust or Python runtime |
| Other languages / shell | [`agent-body emit` or JSONL](examples/no-sdk/README.md) | Use the CLI or the v2 protocol directly |

The [release](https://github.com/dcc-mcp/agent-buddy/releases/tag/v0.3.0) ships the Python wheel and npm tarball alongside the native binaries. For installation **without a checkout**, pass the release asset URL directly to `pip` or `npm`; these commands do not depend on PyPI or the npm registry:

```sh
python -m pip install https://github.com/dcc-mcp/agent-buddy/releases/download/v0.3.0/agent_body-0.3.0-py3-none-any.whl
npm install https://github.com/dcc-mcp/agent-buddy/releases/download/v0.3.0/agent-body-0.3.0.tgz
```

### A host-independent Python worker

```python
from agent_body import BodyClient, BodyStatus

client = BodyClient.try_connect()
try:
    client.session_start("indexer", label="File indexer")
    client.emit_status("indexer", BodyStatus.BUSY, detail="Indexing files", progress=0.5)
    # Run your task here. Emit DONE only after checking its result.
    client.session_end("indexer")
finally:
    client.flush()  # Drain queued events before a short-lived worker exits.
    client.close()
```

Telemetry is best-effort: a disconnected or disabled client must not prevent the host from doing its real work. Use `AGENT_BODY_DISABLE=1` to opt out. Use `AGENT_BODY_ENDPOINT` when **both** producer and daemon should use a non-default local IPC endpoint.

### Observe without an SDK

With the default HTTP listener, open `http://127.0.0.1:9770/health` for the daemon identity and protocol version, or request `GET /v1/snapshot` for current state. `GET /v1/events` is an SSE stream; listen for the named `snapshot` and `buddy_event` events. `/v1/ws` is the read-only WebSocket feed. There is **no** HTTP `POST /v1/emit` or TCP writer. A web frontend on another origin needs its own trusted same-origin forwarding; do not expose the daemon publicly.

## Upgrading from Buddy

The package name and the wire protocol are versioned independently. This release is **Agent Body 0.3.0**, speaking **protocol 2**. Install the new package or binary names rather than expecting an update to an old package to rename itself. The GitHub repository still lives at `dcc-mcp/agent-buddy`.

| Old downstream spelling | Use now |
| --- | --- |
| `agent-buddy`, `agent-buddy-daemon` | `agent-body`, `agent-body-daemon` |
| `agent-buddy-client`, `agent-buddy-protocol` | `agent-body-client`, `agent-body-protocol` |
| Python `agent_buddy`; npm `agent-buddy`; C++ `agent_buddy` | Python `agent_body`; npm `agent-body`; C++ `agent_body` |
| `BuddyClient`, `BuddyRole`, `BuddyStatus` in Rust/Python | `BodyClient`, `BodyRole`, `BodyStatus` |
| `AGENT_BUDDY_ENDPOINT`, `AGENT_BUDDY_DISABLE` | `AGENT_BODY_ENDPOINT`, `AGENT_BODY_DISABLE` |

Existing **agent-buddy v2** clients retain their default endpoint: `\\.\pipe\agent-buddy-v1` on Windows and `~/.dcc-mcp/buddy.sock` on Unix. The `v1` in the pipe name and the `/v1/` HTTP prefix are historical transport names; neither means the daemon accepts v1 event payloads. The last public **dcc-buddy 0.2.2** used `\\.\pipe\dcc-buddy-v1` on Windows. To keep those clients, stop the old daemon and start `agent-body daemon --endpoint` with that old pipe path; set `AGENT_BODY_ENDPOINT` to the same value in new producers. When migrating configuration, prefer `AGENT_BODY_*`; nonempty settings take precedence over `AGENT_BUDDY_*`, then `DCC_BUDDY_*`. See the [release notes](CHANGELOG.md) and [中文接入指南](docs/integration/agent-guide.zh-CN.md).

## Visual assets and development

![Voxy desk choreography](docs/assets/voxy/desk-pose-study.webp)

- [Portability guide](docs/PORTABILITY.md) · [portable skills](skills/README.md) · [standalone atlas viewer](examples/portable/atlas-viewer.html)
- [Design handbook](docs/design/README.md) · [sprite and FX workbench](docs/design/sprites/index.html) · [brand kit](brand/README.md) · [illustrated specification](docs/agent-body-spec.html)
- [Protocol architecture RFC](docs/RFC-0001-agent-body-architecture.md) · [distribution RFC](docs/RFC-0002-product-distribution-and-cli.md)

From a checkout, run `vx just test` for Rust and Python, `npm --prefix js test` for Node, and `node --test docs/tests/*.test.cjs` for the design and portable kit contracts. The [C++ guide](cpp/README.md) contains the CMake/CTest commands. Licensed under [MIT](LICENSE).
