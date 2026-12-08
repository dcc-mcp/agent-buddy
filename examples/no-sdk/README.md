# Check barcodes with optional Agent Buddy reporting

The [POSIX sh](checksums.sh) and [PowerShell 7+](checksums.ps1) scripts check EAN-13 check digits. No SDK, daemon, network client or desktop application is required. Neither script searches for or starts a service.

From the repository root:

```sh
sh examples/no-sdk/checksums.sh
```

```powershell
pwsh -NoProfile -File examples/no-sdk/checksums.ps1
```

Both print `checked=4 valid=3 invalid=1` and exit successfully: all four rows of [the fixture](sample.ean13) were audited, including the deliberately invalid final barcode. To check another file, pass its path (one record per line, ASCII digits, LF). An unreadable input remains a task error even when reporting fails.

## Capture two measured checkpoints

The caller can supply a separate output for v2 JSONL frames. After two checks the script emits `status: busy` with `detail: "2 records checked"`. The total is unknown then, so there is no `progress`. After finishing all checks it emits `status: done`, `progress: 1` and the actual count. No input paths, barcodes or raw commands appear in either frame.

**sh** — opt in with `--report-fd3`; FD 3 belongs to the caller. Use a private scratch file to keep reporting out of stdout and avoid waiting on a consumer:

```sh
frames=$(mktemp) || exit 1
trap 'rm -f "$frames"' EXIT
sh examples/no-sdk/checksums.sh --report-fd3 3>"$frames"
cat "$frames"
AGENT_BUDDY_DISABLE=1 sh examples/no-sdk/checksums.sh --report-fd3 3>>"$frames"
# Still two frames; both runs printed the same checksum result.
```

**PowerShell** — `-WriteFrame` accepts a trusted host callback. It gets a compact line *without* a newline. Use a local, non-blocking sink; returning output from the callback does not replace task stdout.

```powershell
$frames = [Collections.Generic.List[string]]::new()
$sink = { param($line) $frames.Add($line) }
& ./examples/no-sdk/checksums.ps1 -WriteFrame $sink
$frames
$env:AGENT_BUDDY_DISABLE = '1'
& ./examples/no-sdk/checksums.ps1 -WriteFrame $sink
Remove-Item Env:AGENT_BUDDY_DISABLE
# $frames.Count is still 2.
```

A closed FD or a throwing callback disables subsequent sends. With no writer or `AGENT_BUDDY_DISABLE=1`, the task runs normally. The first nonblank value of `AGENT_BUDDY_DISABLE`, then `DCC_BUDDY_DISABLE`, wins after trimming: `1`, `true`, `yes` or `on` disables reporting (case-insensitive). An explicit `0` overrides an older `1`; a writer is still required. The `ean13` session is a fixture ID; choose distinct opaque IDs in concurrent jobs.

## Verify with a private daemon (optional)

If you already have an `agent-buddy-daemon` executable, explicitly feed it the captured lines followed by a query. This starts only a private headless stdio process; it exits at EOF. Its HTTP interface is not a write transport. If no executable is available, skip this section: the checksum task is already complete.

```sh
{ cat "$frames"; printf '%s\n' '{"cmd":"query","protocol_version":2,"token":7,"session":"ean13"}'; } |
  agent-buddy-daemon --stdio --headless
```

```powershell
$query = '{"cmd":"query","protocol_version":2,"token":7,"session":"ean13"}'
@($frames.ToArray(); $query) | agent-buddy-daemon --stdio --headless
```

Only the query produces a reply. Check `token: 7`, `snapshot.protocol_version: 2`, `snapshot.recent_events` containing the two status events and a `done` session with progress `1`. This proves the reducer received the frames, not that a GUI drew them. Do not send frames on an MCP server's stdout (that belongs to JSON-RPC).

Run `node --test examples/no-sdk/checksums.test.mjs` to compare task results with missing, enabled, disabled and broken writers. The harness tests shells available on `PATH`; set `AGENT_BUDDY_TEST_SH` to use a specific POSIX sh and `AGENT_BUDDY_TEST_DAEMON` to the absolute path of a built binary to also verify the private stdio replies.
