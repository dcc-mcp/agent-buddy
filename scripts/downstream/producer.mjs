import assert from 'node:assert/strict';
import { BuddyClient, BuddyRole, BuddyStatus } from 'agent-buddy';
import { WebBuddyClient } from 'agent-buddy/web';

const client = await BuddyClient.tryConnect();
try {
  assert.ok(client.sessionStart('node-worker', BuddyRole.RIG, 'Node worker'), 'session start');
  assert.ok(client.emitStatus('node-worker', BuddyStatus.SEARCH, { progress: 0.25 }), 'status');
  assert.ok(client.express('node-worker', 'cheer', { text: 'hi from node', ttlMs: 15000 }), 'express');
  // Allow the SDK to drain its writes. EOF means the independent observer saw our status.
  for await (const _chunk of process.stdin) { /* drain until EOF */ }
  const filtered = await client.query('node-worker', 1000);
  assert.deepEqual(filtered?.sessions.map(s => s.session), ['node-worker']);
  const snapshot = await new WebBuddyClient(process.argv[2]).snapshot();
  assert.equal(snapshot?.protocol_version, 2);
  assert.ok(snapshot.sessions.some(s => s.session === 'node-worker' && s.role === 'rig'));
} finally {
  client.close();
}
