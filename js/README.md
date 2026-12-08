# Agent Buddy · Node.js and Web clients

Report an operation without embedding a WebView, patching tools or changing the target application. From the repository root use `npm install ./js`. Both entry points have zero runtime npm dependencies.

```js
import { BuddyClient } from 'agent-buddy';

const buddy = await BuddyClient.tryConnect('tcp://127.0.0.1:9876');
// Call from your existing tool runner; these messages do not execute the tool.
buddy.emitAction('worker', 'mcp', 'tool_call', { label: 'get_file_info' });
// After verifying the result, count the completed call (not bytes inside the tool).
buddy.emitProgress('worker', 'inspect-1', 1, 'succeeded', { total: 1, unit: 'calls' });
```

The Node client also accepts `AGENT_BUDDY_ENDPOINT`. `AGENT_BUDDY_DISABLE=1` selects a no-op at connect time. Reuse the client for the task, then `close()` when finished; telemetry is best-effort.

```js
import { WebBuddyClient } from 'agent-buddy/web';

const viewer = new WebBuddyClient('http://127.0.0.1:9877');
const unsubscribe = viewer.subscribe(event => console.log(event.type));
// Call unsubscribe() when the viewer closes.
```

The browser entry point uses `fetch` and SSE, not Node sockets. For a separate trusted frontend origin start the daemon with `--http 127.0.0.1:9877 --allow-origin http://localhost:5173` alongside its IPC endpoint. Only publish sanitized display metadata; do not mirror this feed into the model conversation. The core's yield/restore state is not a compositor hide/flush guarantee.
