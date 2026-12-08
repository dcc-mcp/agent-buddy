# Release notes

## 0.3.0 — Agent Buddy

- **Install names:** the CLI is `agent-buddy`; the companion service is `agent-buddy-daemon`. Rust crates use the `agent-buddy-` prefix, Python imports `agent_buddy`, Node imports `agent-buddy`, and C++ includes `<agent_buddy/client.hpp>`.
- **One host-independent contract:** producers send protocol v2 over a local Windows named pipe or Unix socket. A session ID and a status are enough for an ordinary CLI or worker; a DCC name, native window handle and renderer are optional. The HTTP/SSE/WebSocket interface is an observer, not a command channel.
- **Startup is explicit:** use `agent-buddy daemon` in the foreground, `agent-buddy ensure` for managed startup, or `--headless` on the daemon for API-only use. Merely connecting an SDK should not launch a GUI. Rust and Python hosts that intentionally relied on automatic startup can set `AGENT_BUDDY_AUTO_ENSURE=1`.
- **Daemon lifecycle:** sidecarkit 0.3.0 manages native daemon instances and guardian restarts. It does not change the v2 event format or introduce a dependency for Python, JavaScript or C++ consumers.
- **Compatibility:** prefer `AGENT_BUDDY_*` over legacy `DCC_BUDDY_*` settings. Preserve the existing agent-buddy native endpoints, discovery and v2 JSON wire spellings; do not rewrite them in deployed clients. Do not run old and new daemons on the same endpoint. Old examples using TCP writers, HTTP POST or v1 `action` / `progress` records are not compatible with the v2 daemon; send a `status` with optional `detail` and `progress` instead.
- **Distribution:** versioned platform archives and their install manifests, native binaries, the Python wheel and npm tarball are released together on [GitHub](https://github.com/dcc-mcp/agent-buddy/releases). C++ headers are available in the matching source tag. No change to the repository URL or to an external DCC package catalog is required.

See the [README](README.md) for install commands and the [daemon guide](docs/USING-DAEMON.md) for endpoint configuration.
