---
name: report-agent-work
description: Reports observed work to an optional Agent Buddy viewer through a host-provided writer. Use alongside an authorized CLI, computer-use, or MCP task when the user wants progress visualization.
---

# Report agent work

Keep using the original executor, permissions and verification. The reporter observes operations; it cannot perform them. Use one opaque `session` per attempt, not a username, path or project name.

1. Only report if the host supplies a trusted, dedicated writer and reporting is enabled. If absent, closed, timed out or disabled (`AGENT_BUDDY_DISABLE=1`), continue the original task silently. Do not discover processes, start services, install software, post to HTTP or send JSONL over the MCP server's JSON-RPC stdio.
2. Put the callback where the executor knows work actually happened. Emit `status: busy`; when both completed and total units are measured, set `progress` to the completed fraction (0…1). Otherwise omit it. Coalesce frequent updates; one report per record or one model call per update is unnecessary.
3. After verification, emit `orav` with `phase: verify` and the actual Boolean `ok`, then `status: done` on success or `failed` on failure. Keep status changes distinct from task success: a lost report never retries or cancels the operation. Return the real result or error.
4. Never emit secrets, raw command lines or tool inputs, file contents, paths, screenshots or private reasoning. No target, cursor position or application identity is needed for headless work.

## Optional Node helper

In an existing executor, use [reporter.mjs](reporter.mjs) with an operator-configured session and private JSONL sink. The writer accepts one string including its newline, and throws or rejects on failure. Reuse one reporter; await updates in order.

```js
import { connectReporter } from './reporter.mjs';
const report = connectReporter({ session: 'job-01', writeLine: host.writeBuddyLine });
// After the executor actually acknowledges a batch:
await report({ type: 'status', status: 'busy', ...(total > 0 && { progress: acknowledged / total }) });
// After the business verifier returns its Boolean result:
await report({ type: 'orav', phase: 'verify', ok: verified });
await report({ type: 'status', status: verified ? 'done' : 'failed' });
```

`true` means the writer accepted the line locally, not that a viewer drew it. The helper allows only status/phase names, a progress fraction, a Boolean verification result and the configured session ID. It never forwards extra input fields. Example v2 line:

```json
{"cmd":"emit","protocol_version":2,"event":{"type":"status","session":"job-01","status":"busy","progress":0.5}}
```

To test, [replay captured lines into a private headless daemon and query the reduced state](../../no-sdk/README.md#verify-with-a-private-daemon-optional). Compare the original task output and exit status with reporting off. No GUI or SDK is required.
