import buddy = require('agent-buddy');
const c: buddy.BuddyClient = buddy.BuddyClient.noop();
const status: buddy.BuddyStatus = buddy.BuddyStatus.BUSY;
c.emitStatus('s', status);
const result: Promise<buddy.DaemonSnapshot | null> = c.query();
// @ts-expect-error: v1 helper removed.
c.emitPhase('act');
