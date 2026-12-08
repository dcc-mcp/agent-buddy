# Same executor, a second agent framework

This [check](check.py) runs the [inventory CLI](../context-agent-smoke/inventory.py) as a tool in **Pydantic AI** using its offline [TestModel](https://ai.pydantic.dev/testing/#unit-testing-with-testmodel). The tool choice is deterministic, not an LLM decision. Tool registration, dispatch, subprocess execution and the daemon witness are real.

From the repository root, with Rust, uv and Python 3.12 available:

```sh
cargo build -p agent-buddy-daemon --target-dir target
uv run --python 3.12 examples/second-host/check.py
```

The runner pins `pydantic-ai-slim` in inline script metadata. After dependencies are cached, use `uv run --offline --python 3.12 examples/second-host/check.py`. No API key or live provider is needed. For a custom target directory pass `--daemon PATH`; unset `AGENT_BUDDY_DISABLE` for the enabled arm. Missing delivery deliberately fails the **check**, not the inventory task.

## What it checks

- **Policy:** both model requests carry [the same instructions](../../docs/integration/agent-context.md), ignoring only outer whitespace. `TestModel` also captures the instruction part.
- **Execution:** a fixed, no-argument `inventory` tool runs the CLI. In the enabled arm, the executor validates the v2 query reply from its own stdio child: one session start, two `busy` checkpoints at 3 and 6 rows, and verified `done` at 8/8. In the disabled arm no witness runs. The sidecar report is private to this test.
- **Model traffic:** each arm must contain two local requests, one tool call and four message parts: user prompt → tool call → tool return → final text. Both tool returns must equal the same four business fields: 8 rows, 3 SKUs, 31 units, independent tally matched. No checkpoint, snapshot or path is returned to the model.

The [captured offline run](observed-run.json) matched those assertions with `pydantic-ai-slim` 1.107.11 and a real v2 daemon in the enabled arm.

This tests portability of **host wiring with a pre-instrumented executor**, not an unaided model inventing instrumentation or any change in provider usage or billing.
