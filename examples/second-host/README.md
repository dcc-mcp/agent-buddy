# Same executor, a second agent framework

Can a different host inject the same instructions, run the ordinary tool, and leave progress out of the conversation? This optional [check](check.py) uses **Pydantic AI** with its documented offline [TestModel](https://ai.pydantic.dev/testing/#unit-testing-with-testmodel). The tool selection is deterministic, not an LLM decision. Tool registration, dispatch, subprocess execution and the daemon witness are real.

From the repository root, with Rust, uv and Python 3.12 available:

```sh
cargo build -p agent-buddy-daemon --target-dir target
uv run --python 3.12 examples/second-host/check.py
```

The script pins `pydantic-ai-slim` in inline metadata; uv installs it in an isolated environment (package access needed on first use). After the first run, `uv run --offline --python 3.12 examples/second-host/check.py` also works from the local cache. No provider SDK, API key or live model is needed. Use `--daemon PATH` for a custom build directory. Unset `AGENT_BUDDY_DISABLE` for this check: an enabled run without a witnessed daemon deliberately fails the **test**, not the inventory task.

### What is checked

- **Instructions:** the runner passes the contents of [the shared policy](../../docs/integration/agent-context.md) to `Agent(instructions=...)`. Both model requests carry that text after Pydantic AI trims surrounding whitespace. The check also inspects the instruction part captured by `TestModel`.
- **Executor:** the only tool is `inventory`, a fixed, no-argument wrapper around the existing [inventory CLI](../context-agent-smoke/inventory.py). It does not accept arbitrary shell commands. The CLI aggregates validated rows, uses an independent hand tally, and returns only the business result on stdout. Its private witness checks events decoded by its own child daemon via SSE and checks the snapshot count. The enabled test requires that evidence, not merely a successful command exit.
- **Model traffic:** the [captured run](observed-run.json) shows **2 local model requests, 4 messages, and 1 tool call** in each mode. The message parts are user prompt → tool call → tool return → final text. With telemetry enabled, the witness saw one CLI action plus progress at **3, 6 and 8 rows**; only the verified last checkpoint has a total. Disabled, no witness ran. Both tool returns were the same four business fields: 8 rows, 3 SKUs, 31 units, independent tally matched. Exact return equality and the complete message sequence exclude extra ticks from this tool conversation.

This is a portability check for **host wiring with a pre-instrumented executor**, not evidence that an unaided model reads a policy and invents instrumentation, that every host supports the policy, or that provider usage or billing is unchanged. The file is injected once into the agent configuration, not necessarily once into model traffic.
