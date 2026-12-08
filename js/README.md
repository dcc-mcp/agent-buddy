# Agent Body · JavaScript SDK

Use `agent-body` to report what a local agent is doing to an Agent Body daemon (JSONL protocol v2). The Node client and the browser observer have no runtime dependencies. From a consuming project, install the SDK from a local checkout (`npm install /path/to/agent-buddy/js`) or a downloaded release tarball (`npm install ./agent-body-0.3.0.tgz`). Both install under the name `agent-body`.

## Node.js: report a session

```js
import { BodyClient, BodyRole, BodyStatus, OravPhase } from 'agent-body';
// CommonJS: const { BodyClient, BodyRole, BodyStatus, OravPhase } = require('agent-body');

const body = await BodyClient.tryConnect();
const session = 'review-1';
try {
  body.sessionStart(session, BodyRole.CODE, 'Review helper');
  body.emitStatus(session, BodyStatus.BUSY, { detail: 'Checking imports', progress: 0.5 });
  body.emitOrav(session, OravPhase.ACT);
  console.log((await body.query(session))?.aggregate_status);
  body.sessionEnd(session);
} finally {
  body.close();
}
```

`tryConnect(endpoint?)` uses only native IPC: `\\.\pipe\agent-buddy-v1` on Windows and `~/.dcc-mcp/buddy.sock` on Unix. The old names in these **wire endpoints** are intentional. Endpoint priority is explicit argument → `AGENT_BODY_ENDPOINT` → `AGENT_BUDDY_ENDPOINT` → `DCC_BUDDY_ENDPOINT` → platform default. `AGENT_BODY_DISABLE` (legacy fallbacks `AGENT_BUDDY_DISABLE`, then `DCC_BUDDY_DISABLE`) accepts `1`, `true`, `yes`, or `on`; a nonempty canonical setting wins, including `0`. Empty settings fall through. A missing or disabled daemon yields a no-op client; connecting does not start the daemon.

`sessionStart(session)` defaults to the lead role and uses the session ID as its label. The boolean returned by `sessionStart`, `emitStatus`, `emitOrav`, `sessionEnd`, `emit` and `restoreOverlay` means **queued locally**, not acknowledged or rendered. The raw `emit(event)` accepts protocol-v2 events (e.g. `{ type: 'focus', session, target: { app: 'editor' } }`). Use `ping()` for a bounded v2 liveness check, `query(session?)` to read reduced state, and `yieldOverlay({ hwnd, timeoutMs, ttlMs })` / `restoreOverlay(token)` for capture handoff. A connected yield timeout returns `yielded: false`; on a no-op client it returns `true` because there is no connected overlay to hide. `BuddyClient` is an alias for `BodyClient`, not an implementation of protocol v1.

## Browser: observe, never publish

```js
import { WebBodyClient } from 'agent-body/web';

const viewer = new WebBodyClient(); // http://127.0.0.1:9770
const health = await viewer.health();      // GET /health
const snapshot = await viewer.snapshot();  // GET /v1/snapshot
const stopEvents = viewer.subscribe(({ seq, event }) => console.log(seq, event.type));
const stopSnapshots = viewer.subscribeSnapshots(state => console.log(state.sessions));
// On teardown:
stopEvents();
stopSnapshots();
```

The browser entry point uses native `fetch` and `EventSource`, without Node sockets. Both subscriptions use `GET /v1/events`: `subscribe` receives sequenced `buddy_event` records; `subscribeSnapshots` receives named `snapshot` frames, including the initial state. Each subscription opens its own stream; call its returned function to close it. `health()` and `snapshot()` return `null` on an HTTP or network failure. Serve browser consumers from a permitted origin (for example, route the observer endpoints through your own trusted same-origin proxy). There are no HTTP mutation endpoints. Do not publish sensitive tool inputs in telemetry.
