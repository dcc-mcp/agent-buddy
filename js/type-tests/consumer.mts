import api, { BuddyClient, BuddyRole, BuddyStatus, OravPhase, type BuddyEvent } from 'agent-buddy';
import Viewer, { WebBuddyClient, type DaemonSnapshot } from 'agent-buddy/web';

async function consume(): Promise<void> {
  const client: BuddyClient = await BuddyClient.tryConnect();
  const role: BuddyRole = BuddyRole.CODE;
  client.sessionStart('s');
  client.sessionStart('s', role, 'Label');
  client.emitStatus('s', BuddyStatus.BUSY, { detail: 'step', progress: 0.2 });
  client.emitStatus('s', BuddyStatus.BUSY, { toolKind: 'mcp' });
  client.emitStatus('s', BuddyStatus.SEARCH, { toolKind: 'cua' });
  // @ts-expect-error A generic command uses an ordinary status, without tool attribution.
  client.emitStatus('s', BuddyStatus.BUSY, { toolKind: 'command' });
  client.emitOrav('s', OravPhase.ACT);
  const event: BuddyEvent = { type: 'focus', target: {}, session: 's' };
  client.emit(event);
  const snapshot: DaemonSnapshot | null = await client.query('s');
  if (snapshot) console.log(snapshot.sessions[0]?.status);
  const observer: WebBuddyClient = new Viewer();
  observer.subscribe(({ event }) => { if (event.type === 'status') console.log(event.status); });
  observer.subscribeSnapshots(s => console.log(s.aggregate_status));
  // @ts-expect-error: browsers can only observe.
  observer.emit(event);
  // @ts-expect-error: v1 phases are not v2 statuses.
  client.emitStatus('s', 'standby');
  client.sessionEnd('s');
  api.BuddyClient.noop().close();
}
