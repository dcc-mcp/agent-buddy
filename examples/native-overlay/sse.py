"""Incremental parser for the daemon's SSE data frames; no Qt/network dependency."""
import json


class Frames:
    LIMIT = 16 * 1024

    def __init__(self):
        self.pending = bytearray()
        self.data = bytearray()

    def feed(self, chunk):
        self.pending.extend(chunk)
        while True:
            end = self.pending.find(b"\n")
            if end < 0:
                if len(self.pending) > self.LIMIT:
                    raise ValueError("oversized SSE line")
                break
            if end > self.LIMIT:
                raise ValueError("oversized SSE line")
            line = self.pending[:end].rstrip(b"\r")
            del self.pending[:end + 1]
            if not line:
                if self.data:
                    try:
                        yield json.loads(self.data.decode("utf-8"))
                    except (ValueError, RecursionError):
                        pass
                    self.data.clear()
            elif line.startswith(b"data:"):
                self.data.extend(line[5:].removeprefix(b" ") + b"\n")
                if len(self.data) > self.LIMIT:
                    raise ValueError("oversized SSE event")
