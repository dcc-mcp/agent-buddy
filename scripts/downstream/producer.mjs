import assert from 'node:assert/strict';
import { BodyClient, BodyRole, BodyStatus } from 'agent-body';
import { WebBodyClient } from 'agent-body/web';

const client = await BodyClient.tryConnect();
try {
  assert.ok(client.sessionStart('node-worker', BodyRole.RIG, 'Node worker'), 'session start');
  assert.ok(client.emitStatus('node-worker', BodyStatus.SEARCH, { progress: 0.25 }), 'status');
  // Allow the SDK to drain its writes. EOF means the independent observer saw our status.
  for await (const _chunk of process.stdin) { /* drain until EOF */ }
  const filtered = await client.query('node-worker', 1000);
  assert.deepEqual(filtered?.sessions.map(s => s.session), ['node-worker']);
  const snapshot = await new WebBodyClient(process.argv[2]).snapshot();
  assert.equal(snapshot?.protocol_version, 2);
  assert.ok(snapshot.sessions.some(s => s.session === 'node-worker' && s.role === 'rig'));
} finally {
  client.close();
}
