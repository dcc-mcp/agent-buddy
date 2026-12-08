# Report progress from a shell script

These two standalone scripts check EAN-13 barcodes, one per line. Neither installs a runtime, starts Buddy, nor changes the task result if there is no observer. PowerShell 7+ uses its built-in .NET HTTP client. The POSIX script uses `sh` and standard utilities; only the optional telemetry needs `curl` (no `jq`).

From the repo root, pick **one**. With `AGENT_BUDDY_HTTP_URL` unset neither makes a network request:

```powershell
pwsh -NoProfile -File examples/no-sdk/checksums.ps1
```

```sh
sh examples/no-sdk/checksums.sh
```

Both print `checked=4 valid=3 invalid=1`: the last line of [the fixture](sample.ean13) intentionally has a bad check digit. A completed audit is successful even if a barcode is invalid. To check another file, pass its path as the first argument (ASCII digits, one record per line, LF). An unreadable input is a task error, not a reason to repeat the task.

### Opt in to progress

Use the **HTTP** base URL provided by the owner of a trusted local Buddy daemon. If testing from source, you can deliberately run your own in a separate terminal and leave its stdin open:

```sh
cargo run -p agent-buddy-daemon -- --stdio --http 127.0.0.1:0
```

Copy the printed `http://127.0.0.1:<port>` from its `HTTP/SSE bridge listening on …` message. Replace `PORT` below; there is **no default port**. In another terminal:

```powershell
$env:AGENT_BUDDY_HTTP_URL = 'http://127.0.0.1:PORT'
pwsh -NoProfile -File examples/no-sdk/checksums.ps1
$env:AGENT_BUDDY_DISABLE = '1'    # same task, no probe or events
pwsh -NoProfile -File examples/no-sdk/checksums.ps1
Remove-Item Env:AGENT_BUDDY_DISABLE, Env:AGENT_BUDDY_HTTP_URL
```

```sh
export AGENT_BUDDY_HTTP_URL='http://127.0.0.1:PORT'
sh examples/no-sdk/checksums.sh
AGENT_BUDDY_DISABLE=1 sh examples/no-sdk/checksums.sh
unset AGENT_BUDDY_HTTP_URL
```

Only `http://127.0.0.1:PORT` and `http://[::1]:PORT` are accepted (port 1–65535, optional trailing slash). `AGENT_BUDDY_HTTP_URL` is an example convention, not the native SDK's `AGENT_BUDDY_ENDPOINT`. `AGENT_BUDDY_DISABLE=1` wins even with a valid URL. No discovery, redirects, install, daemon startup or task retries.

### What to watch

1. To witness an enabled run, first open `curl -N http://127.0.0.1:PORT/v1/events` (`curl.exe` on Windows) in a third terminal. Wait for `: connected`.
2. Run either script. A one-second `GET /v1/health` checks `ok: true`, `service: "agent-buddy"`, `protocol_version: 1` and `progress` in `event_types`. The [sh example](checksums.sh) recognizes the daemon's compact health and ack format, **not arbitrary JSON formatting**; the [PowerShell example](checksums.ps1) parses JSON. An absent or unrecognized bridge is a no-op.
3. On the fixture, SSE should show `2 running` (total not yet known), then `4/4 succeeded`. `GET /v1/snapshot` should show `events_processed` increased by 2 on an otherwise idle test daemon. Each `POST /v1/emit` sends a raw `progress` event with script-specific `agent_id`, `task_id: "ean13"` and `unit: "records"`; no path or barcode leaves the task. Sends have a one-second deadline and stop after a failed acknowledgement. An ACK proves daemon acceptance, not drawing on screen.
4. Run again with `AGENT_BUDDY_DISABLE=1`: same stdout and exit code, no SSE and no counter increase. Stop your private daemon and subscriber with Ctrl+C.

**Witnessed on Windows (PowerShell 7 and Git for Windows `sh`/`curl`):** on a fresh private daemon the snapshot count went 0 → 2 (PowerShell), stayed 2 with reporting disabled/unset, then went 2 → 4 (`sh`) and stayed 4 with reporting disabled/unset. SSE reported the two checkpoints above for each emitter. Both scripts also returned the same audit result after daemon shutdown and against an older v1 daemon lacking the capability fields (zero events). This checks the HTTP path, not a visual overlay.

Keep the probe and emit helpers separate from the checksum loop when adapting them. Replace the fixed example IDs if independent jobs may overlap. Emit measured checkpoints, not work requests, file contents, or per-record traces.
