# Portable progress: copy one file two ways

A plain Node program and an **unmodified filesystem MCP server** each copy the same synthetic 200,000-byte UTF-8 file. Both use [one progress reporter](./copy.mjs). Work happens without Buddy; Buddy only reports what the program can measure.

| Producer | What the operator sees | When it reports success |
| --- | --- | --- |
| [Plain program](./copy.mjs) | `0 → 65,536 → 131,072 → 196,608 → 200,000` **bytes** written to `plain-copy.txt` | Destination closed, size and SHA-256 match the source |
| [MCP client](./mcp-copy.mjs) | `0 → 1 → 2 → 3` successful **calls** to `read_text_file`, `write_file`, `get_file_info` | `mcp-copy.txt` independently matches the source; server-reported size matches too |

The MCP client negotiates the protocol and discovers tools over **stdio**, then actually calls the published [reference server](https://github.com/modelcontextprotocol/servers/tree/main/src/filesystem). Its write tool replaces a whole text file; the client cannot see internal byte progress. Instrumentation lives **in the caller**, after each successful tool response—not in a DCC host, the server, a patched transport or an IDE hook. Running at the total count is not the same as verified success.

The separate observation path is **Buddy SDK → JSONL/TCP → Rust daemon → HTTP/SSE**. The SDK emits without waiting for a viewer. The [test harness](./observe.mjs) binds both daemon listeners to fresh loopback ports, subscribes before work begins and checks the stream. All inputs and destinations are inside a newly created directory, which is the server's only allowed root and is deleted after the run. Set `PORTABLE_PROGRESS_SCRATCH` to an existing scratch directory to control its parent. No file contents, absolute paths, arguments, timing or user identifiers are published as telemetry. The file contents do pass between the MCP client and server to perform the copy. No model is invoked; this does not measure token savings or test a particular agent product.

## Run from the repository root

Use Node **24+**, npm and (for live observation) Rust/Cargo. The two pinned npm packages are dependencies of this example only. Installing may use the package registry; subsequent runs are local and require neither credentials nor network services.

```sh
npm ci --prefix examples/portable-progress --ignore-scripts
node examples/portable-progress/demo.mjs   # no Buddy process or display needed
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

Without `AGENT_BUDDY_TEST_DAEMON`, only the real-daemon test skips. The no-op and failure cases still run. Live tests intentionally fail if `AGENT_BUDDY_DISABLE` is set to disable connections. A run with no `--daemon` uses the SDK's explicit no-op and does not look for unrelated local services.

## What was observed

[Sanitized live run](./observed.json) · [Executable assertions](./example.test.mjs)

- `server/discover` negotiated `2026-07-28` with `secure-filesystem-server`; `tools/list` returned 16 tools. The three `tools/call` results advanced progress in the order shown above.
- Both independently read copies were 200,000 bytes; SHA-256 `d04b6a6dbc9aa3feac5833f0cbabc5102bee61c1908e13a505ff0a60130f843a`.
- The subscriber received **14 bare events**: 11 progress snapshots and 3 MCP action labels. The same operations also succeeded with Buddy disabled by explicit no-op. The example's stdout is a test diagnostic, not an MCP response, agent prompt or model message.

For your own transfer, call `advance(actualBytesWritten)` after an acknowledged write. If you only get tool-level results, count those instead; if the total is unknown, omit it from `emitProgress`. Emit `succeeded` only after your own verification, and preserve the last completed count on failure.
