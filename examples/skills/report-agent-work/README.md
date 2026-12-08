# Add reporting to a skill

[SKILL.md](SKILL.md) is portable agent instruction text. Copy the directory into your host's documented skill path, or merge the reporting steps into an existing export/inspection skill. Nothing is installed or enabled globally. A host without skills can use the short context block described in the [integration cookbook](../../../docs/integration/skill-and-transports.md).

The optional [reporter.mjs](reporter.mjs) uses built-in Node 18+ `fetch` and no npm packages. `connectReporter()` returns a reusable async writer. It makes one bounded health check **only** for an explicit numeric loopback `AGENT_BUDDY_HTTP_URL`, checks the daemon's service/version/event list, disables the writer after a failed emit, and otherwise leaves the task alone. Give it only your sanitized action/progress objects. To work without Node, use the [shell/PowerShell examples](../../no-sdk/README.md).

Run `node --test examples/skills/report-agent-work/reporter.test.mjs` from the repository root. Set `AGENT_BUDDY_TEST_DAEMON` to an absolute path to a built daemon to include the real transport test; it launches only its own child and observes two accepted events. No tests touch a desktop application.
