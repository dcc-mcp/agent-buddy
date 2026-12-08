# Skill integration: pick the smallest adapter your host already has

[中文接入说明](agent-guide.zh-CN.md) · [Copyable skill](../../examples/skills/report-agent-work/SKILL.md) · [Runnable SDK-free examples](../../examples/no-sdk/README.md)

**A skill describes the reporting convention; the executor sends the event.** For Node-based skills the portable directory includes a [drop-in `connectReporter()` function](../../examples/skills/report-agent-work/reporter.mjs) using built-in `fetch`; it works without npm install or a Buddy SDK. You do not need to convert your tool into an MCP server, install a global hook, embed a WebView, or build in Python. Use the *same* authorized export, download, browser driver or MCP client you already have. Place `report(...)` beside the code that actually knows the operation started, the byte count changed, or verification finished.

## 1. Add it to your skill

- **Existing skill:** append the following paragraph beside its execution steps. Bind `report` once to your existing tool-runner callback; alternatively the skill can use the HTTP recipe below if the host already permits local requests. Instructions do not install a reporter or grant permission.
- **New reusable skill:** copy the whole [report-agent-work directory](../../examples/skills/report-agent-work/) to the skill location used by your host. For example, an Antigravity workspace can use `.agents/skills/report-agent-work/SKILL.md`. This repository keeps the example inert until you choose it; it does not modify any global agent configuration.
- **Framework with no skills format:** use the [short instructions](agent-context.md) as task/system instructions and register an ordinary instrumented tool. The [Pydantic AI example](../../examples/second-host/) loads that exact file and checks the messages sent by the runner.

> If the host has enabled a Buddy reporter, report the real operation source and a short, sanitized label. In the tool's progress callback, report absolute work completed under a stable task ID. Omit unknown totals. Verify the business result before reporting success. If the reporter is absent or fails, continue normally; return the result, not the progress feed.

## 2. Is the daemon present?

The app operator supplies an endpoint. For a local demonstration, start a **known instance** in its own terminal:

```sh
cargo run -p agent-buddy-daemon -- --endpoint tcp://127.0.0.1:9876 --http 127.0.0.1:9877
```

| How you connect | Readiness check | If unavailable |
|---|---|---|
| Native SDK (TCP/IPC) | Connect to the configured endpoint once; check `client.is_connected` (Python), `client.isConnected` (Node), `client.is_connected()` (Rust/C++). `ping` is an optional protocol round trip in Rust, Python and Node; don't probe on every update. | Use the disconnected/no-op client. A connected socket is **not** proof a particular action is supported or a viewer is on screen. |
| HTTP | `GET /v1/health` on the **configured loopback address** with a short timeout. Check HTTP success, `ok`, `service == "agent-buddy"`, `protocol_version == 1` and that `event_types` contains the events you need. | On no URL, disable flag, timeout, different service, missing capability or error, disable telemetry for this task. No process/port enumeration, automatic installation or retries of the business operation. |
| Owned `--stdio` child | On a separate pipe, send `{"cmd":"ping","token":42}` followed by a newline. Expect `{"pong":42,"version":"…"}`. | Treat startup failure, EOF or timeout as absent. Do not write Buddy messages to an MCP server's own JSON-RPC stdio or to your task's machine-readable stdout. |

`AGENT_BUDDY_ENDPOINT` configures native IPC/JSONL (e.g. `tcp://127.0.0.1:9876`), **not HTTP**. For the shell examples `AGENT_BUDDY_HTTP_URL` is an explicit **example/host convention** (`http://127.0.0.1:9877`), not a daemon discovery mechanism. `AGENT_BUDDY_DISABLE=1` disables the native client paths; a raw HTTP producer must honor opt-out **itself**, before making requests. The service's presence, visibility of a renderer, and successful execution of a tool are three separate facts.

## 3A. No Buddy SDK: the complete HTTP exchange

From a terminal attached to your own demo daemon, use curl. On Windows use `curl.exe` or the PowerShell variant below. This is a transport check with illustrative counters, not proof of an actual transfer:

```sh
curl --fail --silent --show-error --max-time 1 http://127.0.0.1:9877/v1/health
# After checking service + version + event_types, optionally watch in a separate terminal:
curl -N http://127.0.0.1:9877/v1/events
```

```sh
# From the producer terminal. Use measured counters from your operation in production.
curl --fail --silent --show-error --max-time 1 -H 'Content-Type: application/json' \
  --data-binary '{"type":"progress","agent_id":"exporter","task_id":"batch-1","completed":2,"total":5,"unit":"files","status":"running"}' \
  http://127.0.0.1:9877/v1/emit
```

```powershell
# No Python, npm package, jq or Buddy client library required.
$base = 'http://127.0.0.1:9877'   # explicitly configured demo bridge
if ($env:AGENT_BUDDY_DISABLE -notin @('1','true','yes')) {
    try {
        $health = Invoke-RestMethod -Uri "$base/v1/health" -TimeoutSec 1 -MaximumRedirection 0 -ErrorAction Stop
        if ($health.ok -and $health.service -eq 'agent-buddy' -and $health.protocol_version -eq 1 -and 'action' -in $health.event_types) {
            $event = @{type='action'; agent_id='exporter'; source='cli'; kind='command'; label='Count export files'}
            $null = Invoke-RestMethod -Method Post -Uri "$base/v1/emit" -ContentType 'application/json' -Body ($event | ConvertTo-Json -Compress) -TimeoutSec 1 -MaximumRedirection 0 -ErrorAction Stop
        }
    } catch { Write-Verbose 'Buddy unavailable; continue the task.' }
}
```

Successful POST → `{"ok":true}`. The optional viewer receives `data: {…}` on SSE. It is **not** an RPC result and does not belong in the model context. [Run the complete shell or PowerShell task](../../examples/no-sdk/README.md) to see measured milestones, disable/absent behavior and real result verification. These routes require only the shell's normal tools and, for live reporting, a daemon reachable via HTTP; “no dependency” here means **no Buddy SDK or language-specific API**. Use a bounded/coalescing sender off the UI thread for high-rate production use; the curl examples are intentionally synchronous.

## 3B. With an SDK: reuse a client inside your existing tool

All examples below describe the same event: an exporter has **verified 2 files out of 5**. Supply your real counts, verify completion, and use a unique task ID per attempt. Examples show the reporting call, not an implementation of the export itself.

| Existing environment | Setup | Call at the completion boundary |
|---|---|---|
| Python worker, Blender Python, custom MCP server | `python -m pip install ./python`; `BuddyClient.try_connect(endpoint)` | `buddy.emit_progress("exporter", "batch-1", 2, "running", total=5, unit="files")` |
| Node/TS tool runner, Electron main process | `npm install ./js`; `await BuddyClient.tryConnect(endpoint)` | `buddy.emitProgress("exporter", "batch-1", 2, "running", {total: 5, unit: "files"})` |
| Browser, Electron renderer, dashboard | Import `WebBuddyClient` from `agent-buddy/web`; use the explicit HTTP base | `await web.emitProgress("exporter", "batch-1", 2, "running", {total: 5, unit: "files"})`; `web.subscribe(callback)` watches SSE. |
| C++17 native plugin | [CMake INTERFACE target or single header](../../cpp/README.md); link `ws2_32` on Windows | `client.emit_progress("exporter", "batch-1", 2, 5, agent_buddy::ProgressStatus::Running, "files");` Synchronous client: use a worker, not a render/UI thread. |
| Rust agent or gateway | [Rust client](../../crates/agent-buddy-client) + [protocol crate](../../crates/agent-buddy-protocol); `BuddyClient::try_connect_to(endpoint)` | Send `BuddyEvent::Progress` with `TaskProgress::new(2, Some(5), ProgressStatus::Running)?` and `unit: Some("files".into())`. No async runtime required. |
| Go, Java, C#, shell, other MCP callers | No SDK required | Standard HTTP client using 3A or a UTF-8 newline-delimited local stream using 3C. The MCP server does not have to know Buddy exists. |

The **native `endpoint`** above is `tcp://127.0.0.1:9876` in the example, not the HTTP base. Use a JSON serializer for any dynamic user data; an event label should describe the action without echoing paths, keys, commands or tool payloads. A browser page from a different origin must be explicitly trusted, e.g. add `--allow-origin http://localhost:5173` to the daemon. Browser origin checks are not authentication against other local programs. Do not forward these ports or add websites indiscriminately.

## 3C. No HTTP: private stdio / JSONL

```jsonl
{"cmd":"ping","token":42}
{"cmd":"emit","protocol_version":1,"event":{"type":"progress","agent_id":"exporter","task_id":"batch-1","completed":2,"total":5,"unit":"files","status":"running"}}
```

Send these lines to `agent-buddy-daemon --stdio`. Ping replies once; `emit` is one-way. The envelope is required on JSONL; HTTP `POST /v1/emit` takes the **bare event**. [An actual stdio producer with independent SSE readback](../../examples/context-agent-smoke/README.md) illustrates how to test receipt without adding telemetry to your business result.
