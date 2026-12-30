# Windows companion lifecycle

This contract covers the installed DCC Buddy companion on Windows.

## Hide

`agent-buddy hide` hides the overlay for seven days and writes a small local
marker containing the daemon-issued lease token. Background sessions continue.
`agent-buddy unhide` restores the lease and removes the marker. A daemon restart
clears an old hide lease safely, so an invisible companion cannot survive a
fresh process forever.

## Quit

`agent-buddy quit` asks the local Sidecar control plane for an administrative
graceful stop. Before sending that request, the CLI queries the daemon and
refuses while a session is actively capturing, searching, working, waiting for
human control, connecting, or holding an interaction. No force-kill fallback is
used. The command returns only after the daemon no longer answers its local
control endpoint.

## Update

`agent-buddy update apply` downloads and verifies the official archive first.
Before replacing binaries, it gracefully stops an idle daemon. Active work
blocks the update with a retryable error. Binary replacement keeps the existing
transactional rollback path, and the JSON report records whether the daemon was
stopped before replacement.

## Acceptance evidence

The Windows acceptance pass must record the installed binary path, PID, reported
version, overlay visibility, and process state separately for Hide, Quit and
Update. An active-work case must remain running. An idle case must stop without
Task Manager. A clean `ensure` after Update must report the selected version.
