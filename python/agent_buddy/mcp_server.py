"""Minimal stdio MCP server exposing the companion to hosts without a shell.

Run: ``python -m agent_buddy.mcp_server``. Pure stdlib (JSON-RPC 2.0, newline-delimited).
Every tool is presentation-only and degrades to a no-op without a daemon.
"""
import json
import sys
from typing import Any, Dict, Optional

from .client import (
    SEMANTIC_ACTIONS,
    BuddyClient,
    BuddyRole,
    BuddyStatus,
    gesture_for_action,
)

PROTOCOL = "2024-11-05"
_SESSION = {"type": "string", "description": "Stable session id for the whole task."}
TOOLS = [
    {
        "name": "buddy_act",
        "description": (
            "Show body language for what you are doing (search, read, click, code, run, "
            "delete, clean, tweak, keyframe, build, error, success, rest...). Call once per "
            "meaningful step. Presentation only."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "session": _SESSION,
                "verb": {"type": "string", "enum": sorted(SEMANTIC_ACTIONS)},
                "text": {"type": "string", "maxLength": 96},
            },
            "required": ["session", "verb"],
        },
    },
    {
        "name": "buddy_status",
        "description": "Truth channel: set the session status (busy/search/waiting/done/failed/idle). Use waiting while a human controls the pointer or keyboard.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "session": _SESSION,
                "status": {"type": "string", "enum": [s.value for s in BuddyStatus]},
                "detail": {"type": "string"},
                "label": {"type": "string"},
                "role": {"type": "string", "enum": [r.value for r in BuddyRole]},
            },
            "required": ["session", "status"],
        },
    },
    {
        "name": "buddy_say",
        "description": "Show a short speech bubble (<= 96 chars, no secrets).",
        "inputSchema": {
            "type": "object",
            "properties": {"session": _SESSION, "text": {"type": "string", "maxLength": 96}},
            "required": ["session", "text"],
        },
    },
    {
        "name": "buddy_actions",
        "description": "List supported verbs and the gesture each maps to.",
        "inputSchema": {"type": "object", "properties": {}},
    },
]

_client: Optional[BuddyClient] = None
_started = set()


def _get() -> BuddyClient:
    global _client
    if _client is None:
        _client = BuddyClient.try_connect()
    return _client


def call_tool(name: str, args: Dict[str, Any]) -> str:
    c = _get()
    session = str(args.get("session", ""))
    if name == "buddy_actions":
        return json.dumps(SEMANTIC_ACTIONS, sort_keys=True)
    if not session:
        raise ValueError("session is required")
    if session not in _started:
        c.session_start(session, role=BuddyRole.CODE, label=session)
        _started.add(session)
    if name == "buddy_act":
        if gesture_for_action(str(args.get("verb", ""))) is None:
            raise ValueError("unknown verb; call buddy_actions")
        ok = c.act(session, args["verb"], text=args.get("text"))
    elif name == "buddy_say":
        ok = c.say(session, str(args.get("text", "")))
    elif name == "buddy_status":
        role = BuddyRole(args["role"]) if args.get("role") else None
        if role is not None:
            c.session_start(session, role=role, label=args.get("label") or session)
        ok = c.emit_status(session, BuddyStatus(args["status"]), detail=args.get("detail"))
    else:
        raise ValueError(f"unknown tool {name}")
    return "queued" if ok else "no daemon (ignored)"


def handle(msg: Dict[str, Any]) -> Optional[Dict[str, Any]]:
    method, mid = msg.get("method"), msg.get("id")
    if mid is None:  # notification
        return None
    try:
        if method == "initialize":
            result: Dict[str, Any] = {
                "protocolVersion": PROTOCOL,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "agent-buddy", "version": "0.3.0"},
            }
        elif method == "tools/list":
            result = {"tools": TOOLS}
        elif method == "tools/call":
            p = msg.get("params") or {}
            try:
                text = call_tool(p.get("name", ""), p.get("arguments") or {})
                result = {"content": [{"type": "text", "text": text}]}
            except (ValueError, KeyError) as err:
                result = {"content": [{"type": "text", "text": f"error: {err}"}], "isError": True}
        elif method == "ping":
            result = {}
        else:
            return {"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "method not found"}}
    except Exception as err:  # never crash the host
        return {"jsonrpc": "2.0", "id": mid, "error": {"code": -32603, "message": str(err)}}
    return {"jsonrpc": "2.0", "id": mid, "result": result}


def main() -> int:
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            reply = handle(json.loads(line))
        except json.JSONDecodeError:
            reply = {"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": "parse error"}}
        if reply is not None:
            sys.stdout.write(json.dumps(reply) + "\n")
            sys.stdout.flush()
    if _client is not None:
        _client.flush()
        _client.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
