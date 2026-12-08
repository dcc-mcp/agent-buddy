# /// script
# requires-python = ">=3.12"
# dependencies = ["pydantic-ai-slim==1.107.11"]
# ///
"""Verify one authorized inventory tool on a second, offline agent framework."""
import argparse
from importlib.metadata import version
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from pydantic_ai import Agent, models
from pydantic_ai.messages import ModelRequest, ToolReturnPart
from pydantic_ai.models.test import TestModel

ROOT = Path(__file__).resolve().parents[2]
EXECUTOR = ROOT / "examples/context-agent-smoke/inventory.py"
POLICY = (ROOT / "docs/integration/agent-context.md").read_text(encoding="utf-8")
EXPECTED = {"rows": 8, "distinct_skus": 3, "quantity_sum": 31, "matches_independent_tally": True}


def check_mode(enabled, report_path, daemon):
    model = TestModel(call_tools=["inventory"])
    agent = Agent(model, instructions=POLICY)

    @agent.tool_plain
    def inventory() -> dict:
        """Aggregate and independently verify the synthetic inventory fixture."""
        command = [sys.executable, str(EXECUTOR), "--evidence", str(report_path)]
        if not enabled:
            command.append("--disabled")
        elif daemon is not None:
            command.extend(["--daemon", str(daemon)])
        # The sidecar report is private to the test; only CLI stdout is a tool return.
        result = subprocess.run(command, capture_output=True, text=True, check=True, timeout=30)
        return json.loads(result.stdout)

    run = agent.run_sync("Aggregate the synthetic inventory fixture and verify the tally.")
    messages = run.all_messages()
    requests = [m for m in messages if isinstance(m, ModelRequest)]
    assert POLICY and len(requests) == run.usage.requests == 2
    # Pydantic AI strips surrounding whitespace when combining instructions.
    assert all(m.instructions == POLICY.strip() for m in requests)
    assert [p.content for p in model.last_model_request_parameters.instruction_parts] == [POLICY.strip()]
    assert [p.part_kind for m in messages for p in m.parts] == [
        "user-prompt", "tool-call", "tool-return", "text",
    ]
    returns = [p for m in requests for p in m.parts if isinstance(p, ToolReturnPart)]
    assert len(returns) == run.usage.tool_calls == 1 and returns[0].tool_name == "inventory"
    assert returns[0].content == EXPECTED  # Exact equality rules out extra trace/tick fields.
    assert json.loads(run.output) == {"inventory": EXPECTED}

    report = json.loads(report_path.read_text(encoding="utf-8"))
    assert report["task"] == returns[0].content
    telemetry = report["telemetry"]
    if enabled:
        # The executor verifies the v2 query token, ordered event history and reduced session.
        assert telemetry["status"] == "observed", f"daemon witness: {telemetry['status']}"
    else:
        assert telemetry == {"status": "disabled"}
    return {"model_messages": len(messages), "model_requests": run.usage.requests,
            "requests_with_policy": len(requests), "tool_calls": run.usage.tool_calls,
            "tool_return": returns[0].content, "telemetry": telemetry}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--daemon", type=Path, help="built agent-buddy-daemon executable")
    args = parser.parse_args()
    models.ALLOW_MODEL_REQUESTS = False  # TestModel is local; forbid accidental live providers.
    with TemporaryDirectory() as tmp:
        runs = {mode: check_mode(mode == "enabled", Path(tmp) / f"{mode}.json", args.daemon)
                for mode in ("enabled", "disabled")}
    assert runs["enabled"]["tool_return"] == runs["disabled"]["tool_return"]
    print(json.dumps({"pydantic-ai-slim": version("pydantic-ai-slim"), **runs}, indent=2))


if __name__ == "__main__":
    main()
