"""Optional local tokenizer illustration; no model request or provider billing lookup."""
import json
from pathlib import Path

import tiktoken

ROOT = Path(__file__).resolve().parents[2]
policy = (ROOT / "docs/integration/agent-context.md").read_text(encoding="utf-8")
result = json.loads((ROOT / "examples/context-agent-smoke/observed-run.json").read_text(encoding="utf-8"))["task"]
result_text = json.dumps(result, separators=(",", ":"))
encoding = tiktoken.get_encoding("o200k_base")
print(f"encoding: {encoding.name}")
print(f"policy: {len(encoding.encode(policy))} tokens (file text including final newline)")
print(f"task result: {len(encoding.encode(result_text))} tokens ({len(result_text.encode())} UTF-8 bytes; no newline)")
