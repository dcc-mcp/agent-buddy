// Optional host-side helper for this skill. Node 18+ / built-in fetch; no npm install.
// Returns an async event writer (or a no-op) without starting/discovering a service.
export async function connectReporter(env = process.env) {
  const noop = async () => false;
  if (['1', 'true', 'yes'].includes((env.AGENT_BUDDY_DISABLE ?? '').trim().toLowerCase())) return noop;
  // Only trust an operator-supplied local origin. No paths, userinfo, query, redirects or host lookup.
  const raw = env.AGENT_BUDDY_HTTP_URL ?? '';
  if (!/^http:\/\/(?:127\.0\.0\.1|\[::1\]):[1-9]\d{0,4}$/.test(raw)) return noop;
  let enabled = true;
  try {
    const { origin } = new URL(raw); // also validates port range
    const request = (path, opts) => fetch(origin + path, {
      ...opts, redirect: 'error', signal: AbortSignal.timeout(750),
    });
    const health = await request('/v1/health');
    if (!health.ok) { await health.body?.cancel(); return noop; }
    const h = await health.json();
    if (h.ok !== true || h.service !== 'agent-buddy' || h.protocol_version !== 1 || !Array.isArray(h.event_types)) return noop;
    const supports = new Set(h.event_types);
    return async event => {
      if (!enabled || !['action', 'progress'].includes(event?.type) || !supports.has(event.type)) return false;
      try {
        const response = await request('/v1/emit', {
          method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(event),
        });
        await response.body?.cancel();
        if (response.ok) return true;
      } catch { /* Reporting failure is not a business failure. */ }
      enabled = false;
      return false;
    };
  } catch { return noop; }
}
