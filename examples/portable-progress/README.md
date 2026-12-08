# Portable progress: two ways to copy one file

A Node program and an **unmodified filesystem MCP server** copy the same synthetic 200,000-byte UTF-8 file. The [reporter](copy.mjs) accepts an `emit(event)` callback; pass a no-op and the operations are unchanged. No model, desktop application, resident daemon or display is required.

| Executor | What it can measure | When it reports `done` |
| --- | --- | --- |
| [Plain program](copy.mjs) | Bytes written: 0 → 65,536 → 131,072 → 196,608 → 200,000 | Destination closed; size and SHA-256 match the source |
| [MCP caller](mcp-copy.mjs) | Successful tool calls: 0 → 1 → 2 → 3 | Destination matches the source; `get_file_info` reports the measured size |

Each copy starts a v2 session. `status.detail` carries the exact count and unit (e.g. `65536/200000 bytes`); `status.progress` carries a fraction from 0 to 1. `busy` at 1 is **not** verified success. `done` follows independent verification; `failed` retains the last measured count and the operation rethrows its error. A tool failure is not counted. The MCP caller also emits an `orav` event with phase `act` and the allowlisted tool name after each successful call. A whole-file MCP tool does not expose byte-level progress.

The MCP client negotiates over stdio with the [reference filesystem server](https://github.com/modelcontextprotocol/servers/tree/main/src/filesystem), discovers `read_text_file`, `write_file` and `get_file_info`, then calls them. All files are created under one disposable directory, the server's only allowed root. Set `PORTABLE_PROGRESS_SCRATCH` to an existing directory to choose its parent. File contents and paths go to the filesystem tool to perform the copy, **not** to Agent Buddy.

## Reproduce

From the repository root with Node 24+ and npm:

```sh
npm ci --prefix examples/portable-progress --ignore-scripts
node examples/portable-progress/demo.mjs
npm --prefix examples/portable-progress test
```

To witness the run, also build the Rust daemon:

```sh
cargo build --target-dir target -p agent-buddy-daemon
```

**PowerShell:**

```powershell
$env:AGENT_BUDDY_TEST_DAEMON = (Resolve-Path 'target/debug/agent-buddy-daemon.exe').Path
node examples/portable-progress/demo.mjs --daemon $env:AGENT_BUDDY_TEST_DAEMON
npm --prefix examples/portable-progress test
```

**Linux/macOS:**

```sh
export AGENT_BUDDY_TEST_DAEMON="$PWD/target/debug/agent-buddy-daemon"
node examples/portable-progress/demo.mjs --daemon "$AGENT_BUDDY_TEST_DAEMON"
npm --prefix examples/portable-progress test
```

The [captured live run](observed.json) records two verified 200,000-byte copies with SHA-256 `d04b6a6dbc9aa3feac5833f0cbabc5102bee61c1908e13a505ff0a60130f843a`. The three tool calls produced three ORAV events; with two session starts and eleven status checkpoints the witness returned 16 events.

The [witness](observe.mjs) starts **only its own** `agent-buddy-daemon --stdio --headless`. It writes v2 `emit` frames and one tokened `query` to the same pipe, then closes stdin. The returned snapshot's `recent_events` is a bounded daemon history, not an SSE stream, a durable log, or a list of attempted sends. This fixture fits in the history. There is no HTTP listener. The [live test](example.test.mjs) compares all 16 decoded events in order, including exact sanitized detail and wire-precision fractions. Only that test skips when `AGENT_BUDDY_TEST_DAEMON` is unset.

Without `--daemon`, or with `AGENT_BUDDY_DISABLE=1`, the copies run unobserved. The legacy `DCC_BUDDY_DISABLE` is used only if `AGENT_BUDDY_DISABLE` is unset or blank. An unavailable requested daemon gives `mode: "unwitnessed"`, not a copy failure. Unset the disable flag for the live assertion. Output is a local test diagnostic, not a model/tool return or a token-usage measurement.
