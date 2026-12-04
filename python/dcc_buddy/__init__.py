"""Zero-dependency thin IPC client SDK for dcc-buddy.

Designed for DCC Python runtimes (Maya, Blender, Houdini, 3ds Max, Unreal) and
agent hosts where blocking the main thread or holding the GIL on IPC is
unacceptable. When ``dcc-buddy-daemon`` is absent or ``DCC_BUDDY_DISABLE=1`` is
set, all methods degrade immediately to an in-memory no-op.
"""

from __future__ import annotations

import dataclasses
import enum
import json
import os
import queue
import socket
import sys
import threading
import time
from typing import Any, Callable, Optional

PROTOCOL_VERSION = 1
ENV_ENDPOINT = "DCC_BUDDY_ENDPOINT"
ENV_DISABLE = "DCC_BUDDY_DISABLE"
DEFAULT_YIELD_TIMEOUT_MS = 15
DEFAULT_YIELD_TTL_MS = 500
DEFAULT_ENDPOINT = (
    r"\\.\pipe\dcc-buddy-v1" if sys.platform == "win32" else "~/.dcc-mcp/buddy.sock"
)


class BuddyPhase(str, enum.Enum):
    """Closed-loop ORAV (Observe -> Reflect -> Act -> Verify) lifecycle phase."""

    STANDBY = "standby"
    OBSERVE = "observe"
    REFLECT = "reflect"
    ACT = "act"
    VERIFY = "verify"


class BuddyMood(str, enum.Enum):
    """Companion mood / visual status tint."""

    IDLE = "idle"
    CURIOUS = "curious"
    FOCUSED = "focused"
    SUCCESS = "success"
    WARNING = "warning"
    ERROR = "error"


@dataclasses.dataclass(frozen=True)
class YieldOverlayAck:
    """Synchronous acknowledgment returned by ``yield_overlay``."""

    token: int
    yielded: bool
    elapsed_ms: int = 0


def resolve_endpoint() -> str:
    """Resolve the active IPC endpoint, honoring ``DCC_BUDDY_ENDPOINT``."""
    raw = os.environ.get(ENV_ENDPOINT, "").strip()
    target = raw if raw else DEFAULT_ENDPOINT
    if target.startswith("~/"):
        return os.path.expanduser(target)
    return target


def _is_disabled_by_env() -> bool:
    val = os.environ.get(ENV_DISABLE, "").strip().lower()
    return val in {"1", "true", "yes"}


class _BaseTransport:
    def write_frame(self, jsonl: str) -> None:
        raise NotImplementedError

    def read_line_timeout(self, timeout_s: float) -> Optional[str]:
        raise NotImplementedError

    def close(self) -> None:
        pass


class _OsTransport(_BaseTransport):
    def __init__(self, endpoint: str) -> None:
        self._is_win = sys.platform == "win32"
        self._file: Any = None
        self._sock: Optional[socket.socket] = None
        if self._is_win:
            self._file = open(endpoint, "r+b", buffering=0)  # noqa: SIM115
        else:
            sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            sock.connect(endpoint)
            self._sock = sock

    def write_frame(self, jsonl: str) -> None:
        data = jsonl.encode("utf-8")
        if self._file is not None:
            self._file.write(data)
        elif self._sock is not None:
            self._sock.sendall(data)

    def read_line_timeout(self, timeout_s: float) -> Optional[str]:
        if self._sock is not None:
            self._sock.settimeout(timeout_s)
            chunks: list[bytes] = []
            try:
                while True:
                    byte = self._sock.recv(1)
                    if not byte:
                        break
                    chunks.append(byte)
                    if byte == b"\n":
                        break
            except (socket.timeout, TimeoutError):
                return None
            return b"".join(chunks).decode("utf-8") if chunks else None
        if self._file is not None:
            line = self._file.readline()
            return line.decode("utf-8") if line else None
        return None

    def close(self) -> None:
        try:
            if self._file is not None:
                self._file.close()
            if self._sock is not None:
                self._sock.close()
        except OSError:
            pass


class BuddyClient:
    """Thin non-blocking visual companion client with automatic headless no-op."""

    _QUEUE_CAPACITY = 256

    def __init__(
        self,
        *,
        endpoint: Optional[str] = None,
        emit_transport: Optional[_BaseTransport] = None,
        sync_transport: Optional[_BaseTransport] = None,
    ) -> None:
        self._endpoint = endpoint
        self._connected = emit_transport is not None and sync_transport is not None
        self._sync_transport = sync_transport
        self._sync_lock = threading.Lock()
        self._token_lock = threading.Lock()
        self._next_token = 1
        self._queue: Optional[queue.Queue[str]] = None

        if self._connected and emit_transport is not None:
            self._queue = queue.Queue(maxsize=self._QUEUE_CAPACITY)
            worker = threading.Thread(
                target=self._emit_worker,
                args=(emit_transport, self._queue),
                name="dcc-buddy-emit",
                daemon=True,
            )
            worker.start()

    @classmethod
    def noop(cls) -> "BuddyClient":
        """Return a permanently disconnected headless no-op client."""
        return cls()

    @classmethod
    def try_connect(cls, endpoint: Optional[str] = None) -> "BuddyClient":
        """Attempt to connect to ``dcc-buddy-daemon``; fall back to no-op."""
        if _is_disabled_by_env():
            return cls.noop()
        target = endpoint if endpoint is not None else resolve_endpoint()
        try:
            emit_t = _OsTransport(target)
            sync_t = _OsTransport(target)
        except OSError:
            return cls.noop()
        return cls(endpoint=target, emit_transport=emit_t, sync_transport=sync_t)

    @property
    def is_connected(self) -> bool:
        return self._connected

    @property
    def endpoint(self) -> Optional[str]:
        return self._endpoint

    def _emit_worker(
        self, transport: _BaseTransport, q: "queue.Queue[str]"
    ) -> None:
        while self._connected:
            try:
                frame = q.get(timeout=0.5)
            except queue.Empty:
                continue
            try:
                transport.write_frame(frame)
            except OSError:
                self._connected = False
                transport.close()
                break

    def _allocate_token(self) -> int:
        with self._token_lock:
            token = self._next_token
            self._next_token += 1
            return token

    def emit(self, event: dict[str, Any]) -> bool:
        """Fire-and-forget event emit. Never blocks or raises."""
        if not self._connected or self._queue is None:
            return False
        payload = {
            "cmd": "emit",
            "protocol_version": PROTOCOL_VERSION,
            "event": event,
        }
        frame = json.dumps(payload, separators=(",", ":")) + "\n"
        try:
            self._queue.put_nowait(frame)
            return True
        except queue.Full:
            return False

    def emit_phase(
        self,
        phase: BuddyPhase,
        *,
        mood: Optional[BuddyMood] = None,
        agent_id: Optional[str] = None,
        dcc_type: Optional[str] = None,
        hwnd: Optional[int] = None,
        tool_name: Optional[str] = None,
        summary: Optional[str] = None,
    ) -> bool:
        """Emit an ORAV lifecycle phase event."""
        if not self._connected:
            return False
        event: dict[str, Any] = {"type": "phase", "phase": phase.value}
        if mood is not None:
            event["mood"] = mood.value
        if agent_id is not None:
            event["agent_id"] = agent_id
        if dcc_type is not None:
            event["dcc_type"] = dcc_type
        if hwnd is not None:
            event["hwnd"] = hwnd
        if tool_name is not None:
            event["tool_name"] = tool_name
        if summary is not None:
            event["summary"] = summary
        return self.emit(event)

    def emit_lidar_scan(
        self,
        *,
        hwnd: Optional[int] = None,
        agent_id: Optional[str] = None,
        label: Optional[str] = None,
    ) -> bool:
        """Trigger a window/desktop LiDAR laser scan event."""
        if not self._connected:
            return False
        event: dict[str, Any] = {"type": "lidar_scan"}
        if hwnd is not None:
            event["hwnd"] = hwnd
        if agent_id is not None:
            event["agent_id"] = agent_id
        if label is not None:
            event["label"] = label
        return self.emit(event)

    def yield_overlay(
        self,
        *,
        hwnd: Optional[int] = None,
        timeout_ms: int = DEFAULT_YIELD_TIMEOUT_MS,
        ttl_ms: int = DEFAULT_YIELD_TTL_MS,
    ) -> YieldOverlayAck:
        """Atomically request overlay hide before a ``pixels_only`` capture."""
        token = self._allocate_token()
        if not self._connected or self._sync_transport is None:
            return YieldOverlayAck(token=token, yielded=True, elapsed_ms=0)

        start = time.monotonic()
        cmd: dict[str, Any] = {
            "cmd": "yield_overlay",
            "protocol_version": PROTOCOL_VERSION,
            "token": token,
            "ttl_ms": ttl_ms,
        }
        if hwnd is not None:
            cmd["hwnd"] = hwnd
        frame = json.dumps(cmd, separators=(",", ":")) + "\n"

        with self._sync_lock:
            try:
                self._sync_transport.write_frame(frame)
                raw = self._sync_transport.read_line_timeout(timeout_ms / 1000.0)
            except OSError:
                self._connected = False
                elapsed = int((time.monotonic() - start) * 1000)
                return YieldOverlayAck(token=token, yielded=True, elapsed_ms=elapsed)

        elapsed = int((time.monotonic() - start) * 1000)
        if not raw:
            return YieldOverlayAck(token=token, yielded=False, elapsed_ms=elapsed)
        try:
            data = json.loads(raw.strip())
        except json.JSONDecodeError:
            return YieldOverlayAck(token=token, yielded=False, elapsed_ms=elapsed)
        if data.get("token") != token:
            return YieldOverlayAck(token=token, yielded=False, elapsed_ms=elapsed)
        return YieldOverlayAck(
            token=token,
            yielded=bool(data.get("yielded", False)),
            elapsed_ms=int(data.get("elapsed_ms", elapsed)),
        )

    def restore_overlay(self, token: int) -> bool:
        """Restore a previously yielded overlay early."""
        if not self._connected or self._queue is None:
            return False
        frame = (
            json.dumps(
                {
                    "cmd": "restore_overlay",
                    "protocol_version": PROTOCOL_VERSION,
                    "token": token,
                },
                separators=(",", ":"),
            )
            + "\n"
        )
        try:
            self._queue.put_nowait(frame)
            return True
        except queue.Full:
            return False


__all__ = [
    "BuddyClient",
    "BuddyMood",
    "BuddyPhase",
    "DEFAULT_ENDPOINT",
    "DEFAULT_YIELD_TIMEOUT_MS",
    "DEFAULT_YIELD_TTL_MS",
    "ENV_DISABLE",
    "ENV_ENDPOINT",
    "PROTOCOL_VERSION",
    "YieldOverlayAck",
    "resolve_endpoint",
]
