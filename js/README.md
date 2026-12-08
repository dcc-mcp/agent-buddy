# Agent Buddy · JavaScript SDK

Use `agent-buddy` to report what a local agent is doing to an Agent Buddy daemon (JSONL protocol v2). The Node client and the browser observer have no runtime dependencies. From a consuming project, install the SDK from a local checkout (`npm install /path/to/agent-buddy/js`) or a downloaded release tarball (`npm install ./agent-buddy-0.3.0.tgz`). Both install under the name `agent-buddy`.

## Node.js: report a session

```js
import { BuddyClient, BuddyRole, BuddyStatus, OravPhase } from 'agent-buddy';
// CommonJS: const { BuddyClient, BuddyRole, BuddyStatus, OravPhase } = require('agent-buddy');

const buddy = await BuddyClient.tryConnect();
const session = 'review-1';
try {
  buddy.sessionStart(session, BuddyRole.CODE, 'Review helper');
  buddy.emitStatus(session, BuddyStatus.BUSY, { detail: 'Checking imports', progress: 0.5 });
  buddy.emitOrav(session, OravPhase.ACT);
  console.log((await buddy.query(session))?.aggregate_status);
  buddy.sessionEnd(session);
} finally {
  buddy.close();
}
```

`tryConnect(endpoint?)` uses only native IPC: `\\.\pipe\agent-buddy-v1` on Windows and `~/.dcc-mcp/buddy.sock` on Unix. Endpoint priority is explicit argument → `AGENT_BUDDY_ENDPOINT` → `DCC_BUDDY_ENDPOINT` → platform default. `AGENT_BUDDY_DISABLE` (legacy fallback `DCC_BUDDY_DISABLE`) accepts `1`, `true`, `yes`, or `on`; a nonempty canonical setting wins, including `0`. Empty settings fall through. A missing or disabled daemon yields a no-op client; connecting does not start the daemon.

`sessionStart(session)` defaults to the lead role and uses the session ID as its label. The boolean returned by `sessionStart`, `emitStatus`, `emitOrav`, `sessionEnd`, `emit` and `restoreOverlay` means **queued locally**, not acknowledged or rendered. The raw `emit(event)` accepts protocol-v2 events (e.g. `{ type: 'focus', session, target: { app: 'editor' } }`). Use `ping()` for a bounded v2 liveness check, `query(session?)` to read reduced state, and `yieldOverlay({ hwnd, timeoutMs, ttlMs })` / `restoreOverlay(token)` for capture handoff. A connected yield timeout returns `yielded: false`; on a no-op client it returns `true` because there is no connected overlay to hide.

## Browser: observe, never publish

```js
import { WebBuddyClient } from 'agent-buddy/web';

const viewer = new WebBuddyClient(); // http://127.0.0.1:9770
const health = await viewer.health();      // GET /health
const snapshot = await viewer.snapshot();  // GET /v1/snapshot
const stopEvents = viewer.subscribe(({ seq, event }) => console.log(seq, event.type));
const stopSnapshots = viewer.subscribeSnapshots(state => console.log(state.sessions));
// On teardown:
stopEvents();
stopSnapshots();
```

The browser entry point uses native `fetch` and `EventSource`, without Node sockets. Both subscriptions use `GET /v1/events`: `subscribe` receives sequenced `buddy_event` records; `subscribeSnapshots` receives named `snapshot` frames, including the initial state. Each subscription opens its own stream; call its returned function to close it. `health()` and `snapshot()` return `null` on an HTTP or network failure. Serve browser consumers from a permitted origin (for example, route the observer endpoints through your own trusted same-origin proxy). There are no HTTP mutation endpoints. Do not publish sensitive tool inputs in telemetry.
