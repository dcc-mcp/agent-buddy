# Count the model traffic, not the animation frames

An IPC message is bytes crossing a local boundary. A model token is a unit of content in a **model request or response**. An MCP `progressToken`, an overlay correlation `token`, and authentication tokens are different concepts; none of these IDs measures model usage.

| Design | Additional model input | Additional model output |
|---|---|---|
| An existing tool privately emits Buddy events; no new prompt, schema or output | None from the instrumentation itself | None from the instrumentation itself |
| Initial instructions + preinstalled reporter; executor emits 100 private ticks | Instruction tokens each time included in model context; any model-visible schema changes | Any extra code/calls the model produces to use the reporter; **not** 100 messages from the loop |
| The model calls a dedicated reporting tool for every tick | Tool schema and prior turns when resent, tool responses, optional screenshots | Each generated tool name and its arguments; potentially additional inference turns |
| Trace copied into chat, or an overlay included in images sent to the model | The trace text or provider-specific image units; retention/replay can charge again | Any resulting additional replies |

An overlay can cost CPU, memory, draw time and transport bandwidth even when its incremental *model* cost is zero. If a screenshot would already have been sent, its token cost depends on the provider, image resolution/detail and accounting, not simply the number of marks drawn.

## A reproducible text-only measurement

```sh
uv run --with tiktoken python docs/integration/count_context.py
```

Using `o200k_base`, the [English policy](agent-context.md) is **86 tokens** including the trailing newline. The compact business result from the [observed CSV check](../../examples/context-agent-smoke/observed-run.json) is **24 tokens** (79 UTF-8 bytes without its newline). That identical business result was produced with Buddy on, off and absent. The three progress snapshots plus one action went to the local observer, not to the model's tool result. This counts exact text, *not* chat-message wrappers, tool schemas, hidden/provider-side usage or the subagent session bill. The example tokenizer is an optional developer dependency and may download its vocabulary the first time.

As an illustration, adding this same 86-token block to ten requests is roughly 860 raw input tokens before message framing, tokenizer-boundary and cache effects; adding 100 private IPC updates inside one of those requests adds **no model text**. Different tokenizers, prompt caching, tool serialization and generated code produce different totals. No claim about GPT, Claude or Gemini pricing follows from this example.

In the [second-host A/B check](../../examples/second-host/observed-run.json), Pydantic AI generated **two local test-model requests, one tool call and the same result** in both modes. Both requests carried the policy (the framework trims surrounding whitespace); enabling telemetry produced four local events without creating a new conversation turn. TestModel is not a paid model, so this verifies message shape rather than a provider bill.

## Measure your own integration

1. Run the same deterministic business task on the same model/version, fixture, toolset and settings. Compare three modes: **A** without instrumentation/context; **B** executor instrumentation only, same tool response; **C** instrumentation + injected policy. Hold model-visible screenshots and tool return verbosity constant; count retries/additional turns and record any cache hits.
2. Record each provider response's **input, cached input, output, and any separately billable categories**. Compare `sum(B) − sum(A)` and `sum(C) − sum(B)` per category, plus task result and elapsed time. If no provider usage data is available, report a tokenizer estimate or `unmeasured`, not a billing figure. Exclude runtime bytes not sent to the model; do include model-generated code and tool calls.
3. To estimate price, use the provider's rates for that model and date. For a provider whose input includes a cached subset, apply the normal input rate to `input − cached`, the cached rate to `cached`, and the output rate to `output`. Add separate categories only if not already included (e.g. cache writes, reasoning or images). Don't double count total and cached tokens. This project did not run a paid cross-provider billing benchmark.
