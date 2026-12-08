// Integration harness only. Private stdio session: no HTTP, ports, renderer, or discovery.
import { execFile } from 'node:child_process';

export async function observeDaemon(exe, work) {
  let child;
  const exited = new Promise(resolve => {
    child = execFile(exe, ['--stdio', '--headless'], {
      windowsHide: true, timeout: 45_000, maxBuffer: 256 * 1024,
    }, (error, stdout) => resolve({ error, stdout }));
  });
  // A dead pipe must not interrupt either copy. Failure to witness the run is
  // reported separately and is an assertion failure only in the live test.
  child.stdin.on('error', () => {});
  const write = frame => {
    if (!child.stdin.destroyed && child.stdin.writable) child.stdin.write(`${JSON.stringify(frame)}\n`);
  };
  try {
    let expectedCount = 0;
    const result = await work(event => {
      ++expectedCount;
      write({ cmd: 'emit', protocol_version: 2, event });
    });
    // All emits and the query share one ordered pipe. EOF shuts down our child.
    write({ cmd: 'query', protocol_version: 2, token: 1 });
    child.stdin.end();
    const { error, stdout } = await exited;
    if (error) return { ...result, mode: 'unwitnessed' };
    try {
      const { token, snapshot } = JSON.parse(stdout);
      if (token === 1 && snapshot.protocol_version === 2 && Array.isArray(snapshot.recent_events)
          && snapshot.recent_events.length === expectedCount) {
        return { ...result, mode: 'live', protocol_version: 2,
          observed: snapshot.recent_events.map(entry => entry.event) };
      }
    } catch { /* no evidence, not a copy failure */ }
    return { ...result, mode: 'unwitnessed' };
  } finally {
    child.stdin.destroy();
    if (child.exitCode === null) child.kill();
    await exited;
  }
}
