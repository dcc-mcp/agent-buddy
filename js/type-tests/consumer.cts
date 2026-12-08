import body = require('agent-body');
const c: body.BuddyClient = body.BodyClient.noop();
const status: body.BodyStatus = body.BodyStatus.BUSY;
c.emitStatus('s', status);
const result: Promise<body.DaemonSnapshot | null> = c.query();
// @ts-expect-error: v1 helper removed.
c.emitPhase('act');
