// Integration harness only. The worker never waits for a viewer or knows its URL.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import http from 'node:http';
import { createInterface } from 'node:readline';
import { BuddyClient } from '../../js/index.mjs';

// Listen only to this child's announcements: kernel-assigned ports, no probing.
function ready(child, signal) {
  return new Promise((accept, reject) => {
    const lines = createInterface({ input: child.stderr });
    let endpoint, httpUrl;
    lines.on('line', line => {
      const ipc = line.match(/listening on (tcp:\/\/127\.0\.0\.1:\d+)$/);
      const web = line.match(/listening on (http:\/\/127\.0\.0\.1:\d+)$/);
      if (ipc) endpoint = ipc[1];
      if (web) httpUrl = web[1];
      if (endpoint && httpUrl) accept({ endpoint, httpUrl });
    });
    child.once('error', reject);
    child.once('exit', code => reject(new Error(`daemon exited (${code}) before readiness`)));
    signal.addEventListener('abort', () => reject(signal.reason), { once: true });
  });
}

export async function observeDaemon(exe, work) {
  const child = spawn(exe, ['--endpoint', 'tcp://127.0.0.1:0', '--http', '127.0.0.1:0'], {
    stdio: ['ignore', 'ignore', 'pipe'], windowsHide: true,
  });
  const closed = new Promise(resolve => child.once('close', resolve));
  const signal = AbortSignal.timeout(30_000);
  let buddy, stream;
  try {
    const { endpoint, httpUrl } = await ready(child, signal);
    buddy = await BuddyClient.tryConnect(endpoint);
    assert.ok(buddy.isConnected, 'live verification requires a connected Buddy (check AGENT_BUDDY_DISABLE)');
    const request = http.get(`${httpUrl}/v1/events`, { signal });
    [stream] = await once(request, 'response'); // daemon has already registered the subscriber
    assert.equal(stream.statusCode, 200);
    assert.equal(stream.headers['content-type'], 'text/event-stream');
    // The bounded demo produces only a few small frames. Node buffers them while
    // the copy runs. Read until terminal success, not until a fabricated timer.
    const result = await work(buddy);
    const observed = [];
    for await (const line of createInterface({ input: stream })) {
      if (!line.startsWith('data: ')) continue;
      const event = JSON.parse(line.slice(6));
      observed.push(event);
      if (event.type === 'progress' && event.task_id === 'mcp-copy' && event.status === 'succeeded') break;
    }
    assert.equal(observed.at(-1)?.status, 'succeeded', 'SSE stream ended without a terminal event');
    return { ...result, observed };
  } finally {
    stream?.destroy();
    buddy?.close();
    child.kill();
    await closed;
  }
}
