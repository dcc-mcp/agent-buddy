import api, { BodyClient, BuddyClient, BodyRole, BodyStatus, OravPhase, type BodyEvent } from 'agent-body';
import Viewer, { WebBodyClient, type DaemonSnapshot } from 'agent-body/web';

async function consume(): Promise<void> {
  const client: BuddyClient = await BodyClient.tryConnect();
  const role: BodyRole = BodyRole.CODE;
  client.sessionStart('s');
  client.sessionStart('s', role, 'Label');
  client.emitStatus('s', BodyStatus.BUSY, { detail: 'step', progress: 0.2 });
  client.emitOrav('s', OravPhase.ACT);
  const event: BodyEvent = { type: 'focus', target: {}, session: 's' };
  client.emit(event);
  const snapshot: DaemonSnapshot | null = await client.query('s');
  if (snapshot) console.log(snapshot.sessions[0]?.status);
  const observer: WebBodyClient = new Viewer();
  observer.subscribe(({ event }) => { if (event.type === 'status') console.log(event.status); });
  observer.subscribeSnapshots(s => console.log(s.aggregate_status));
  // @ts-expect-error: browsers can only observe.
  observer.emit(event);
  // @ts-expect-error: v1 phases are not v2 statuses.
  client.emitStatus('s', 'standby');
  client.sessionEnd('s');
  api.BodyClient.noop().close();
}
