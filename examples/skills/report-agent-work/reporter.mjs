// Optional emitter for Node hosts. No dependency, discovery, network, or child process.
const statuses = new Set(['idle', 'done', 'search', 'busy', 'capture', 'connecting', 'failed']);
const phases = new Set(['observe', 'reflect', 'act', 'verify']);

// The trusted host owns the non-blocking writeLine callback and the session ID.
// Reuse one reporter per attempt; await reports serially. No reply is expected for emit.
export function connectReporter({ writeLine, session, env = process.env } = {}) {
  const disable = env.AGENT_BUDDY_DISABLE?.trim() || env.DCC_BUDDY_DISABLE?.trim();
  if (/^(1|true|yes|on)$/i.test(disable ?? '') ||
      typeof writeLine !== 'function' || typeof session !== 'string' ||
      !/^[a-zA-Z0-9_-]{1,64}$/.test(session)) return async () => false;

  let enabled = true;
  return async update => {
    if (!enabled || !update) return false;
    // Construct the wire event; never spread arbitrary command arguments, labels or results.
    let event;
    if (update.type === 'status' && statuses.has(update.status)) {
      event = { type: 'status', session, status: update.status };
      if (update.progress !== undefined) {
        if (!Number.isFinite(update.progress) || update.progress < 0 || update.progress > 1) return false;
        event.progress = update.progress;
      }
    } else if (update.type === 'orav' && phases.has(update.phase)) {
      event = { type: 'orav', session, phase: update.phase };
      if (update.ok !== undefined) {
        if (typeof update.ok !== 'boolean') return false;
        event.ok = update.ok;
      }
    } else return false;

    let timer;
    try {
      const line = JSON.stringify({ cmd: 'emit', protocol_version: 2, event }) + '\n';
      await Promise.race([
        writeLine(line),
        new Promise((_, reject) => { timer = setTimeout(() => reject(Error('write timed out')), 250); }),
      ]);
      return true; // Local handoff, not daemon acceptance or proof of rendering.
    } catch {
      enabled = false; // Never retry an ambiguous write or repeat the real operation.
      return false;
    } finally { clearTimeout(timer); }
  };
}
