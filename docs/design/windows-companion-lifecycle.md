# Windows companion lifecycle

This contract covers the installed DCC Buddy companion on Windows.

## Hide

`agent-buddy hide` records a daemon-owned persistent user hide state for seven
days and writes a small local marker containing the token. Unlike temporary
CUA yield leases, it survives CLI disconnect. Background sessions continue.
`agent-buddy unhide` sends an acknowledged cross-process restore request and
removes the marker only after confirmation. A daemon restart clears old hide
state safely, so an invisible companion cannot survive a fresh process forever.

## Quit

`agent-buddy quit` queries the connected daemon and fails closed if the query
cannot be completed. It then sends an atomic `quit_if_idle` request directly to
that daemon, which rechecks both visible and queued pending sessions under the
reducer lock and refuses while any work or interaction is active. Once accepted,
new emits are rejected so in-flight work cannot race shutdown. No force-kill
fallback is used. The command returns only after the daemon PID and its
guardian lock (when present) have exited.

## Update

`agent-buddy update apply` downloads, verifies, and preflight-checks the staged
binaries and `AGENT_BUDDY_DAEMON_BIN` override first. Only after preflight
passes does it gracefully stop an idle daemon using the same atomic idle check
and process-exit wait as `quit`. Active work or a failed activity query blocks
the update with a retryable error while leaving the daemon running. Binary
replacement keeps the existing transactional rollback path, and the JSON report
records whether the daemon exited before replacement.

## Acceptance evidence

The Windows acceptance pass must record the installed binary path, PID, reported
version, overlay visibility, and process state separately for Hide, Quit and
Update. An active-work case must remain running. An idle case must stop without
Task Manager. A clean `ensure` after Update must report the selected version.
