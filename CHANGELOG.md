# Release notes

## 0.3.0 — Agent Body

- **Install names:** the CLI is `agent-body`; the companion service is `agent-body-daemon`. Rust crates use the `agent-body-` prefix, Python imports `agent_body`, Node imports `agent-body`, and C++ includes `<agent_body/client.hpp>`.
- **One host-independent contract:** producers send protocol v2 over a local Windows named pipe or Unix socket. A session ID and a status are enough for an ordinary CLI or worker; a DCC name, native window handle and renderer are optional. The HTTP/SSE/WebSocket interface is an observer, not a command channel.
- **Startup is explicit:** use `agent-body daemon` in the foreground, `agent-body ensure` for managed startup, or `--headless` on the daemon for API-only use. Merely connecting an SDK should not launch a GUI. Rust and Python hosts that intentionally relied on automatic startup can set `AGENT_BODY_AUTO_ENSURE=1`.
- **Compatibility:** prefer `AGENT_BODY_*` over the former `AGENT_BUDDY_*` settings. Preserve the existing agent-buddy native endpoints, discovery and v2 JSON wire spellings; do not rewrite them in deployed clients. Do not run old and new daemons on the same endpoint. Old examples using TCP writers, HTTP POST or v1 `action` / `progress` records are not compatible with the v2 daemon; send a `status` with optional `detail` and `progress` instead.
- **Distribution:** versioned platform archives and their install manifests, native binaries, the Python wheel and npm tarball are released together on [GitHub](https://github.com/dcc-mcp/agent-buddy/releases). C++ headers are available in the matching source tag. No change to the repository URL or to an external DCC package catalog is required.

See the [README](README.md) for install commands and the [daemon guide](docs/USING-DAEMON.md) for endpoint configuration.
