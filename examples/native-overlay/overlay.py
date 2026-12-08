"""Opt-in external Qt overlay. No client SDK, screen capture, window lookup or input APIs."""
from __future__ import annotations

import argparse
import os
import signal
import sys
import time

from model import Model, surface, valid_id


def arguments(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--agent", required=True, help="accept only this agent_id from the local daemon")
    p.add_argument("--surface", required=True, nargs=4, type=int, metavar=("X", "Y", "WIDTH", "HEIGHT"),
                   help="owner-supplied controlled rectangle in global Qt logical pixels")
    p.add_argument("--port", type=int, default=9877, help="HTTP/SSE port on 127.0.0.1 (default: 9877)")
    p.add_argument("--show-labels", action="store_true", help="display producer-supplied labels, units and task IDs")
    p.add_argument("--reduced-motion", action="store_true", help="snap to reported positions without interpolation")
    p.add_argument("--allow-unverified-platform", action="store_true", help="opt into experimental macOS or X11 placement")
    args = p.parse_args(argv)
    if not (1 <= args.port <= 65535 and valid_id(args.agent)):
        p.error("provide a valid port and a nonblank agent ID of at most 128 UTF-8 bytes")
    try:
        args.surface = surface(*args.surface)
    except ValueError as exc:
        p.error(str(exc))
    return args


def main(argv=None):
    args = arguments(argv)
    if os.getenv("AGENT_BUDDY_DISABLE", "").strip().lower() in ("1", "true", "yes"):
        return 0
    platform = {"win32": "windows", "darwin": "cocoa", "linux": "xcb"}.get(sys.platform)
    if (not platform or os.getenv("QT_QPA_PLATFORM", platform) != platform
            or (platform == "xcb" and (not os.getenv("DISPLAY") or os.getenv("WAYLAND_DISPLAY")
                                       or os.getenv("XDG_SESSION_TYPE") == "wayland"))):
        sys.exit("No supported interactive Qt backend; overlay stays off.")
    if platform != "windows" and not args.allow_unverified_platform:
        sys.exit("macOS/X11 placement and input pass-through are unverified; overlay stays off. See README.")
    try:
        from PySide6.QtCore import QTimer
        from PySide6.QtWidgets import QApplication
        from widgets import Overlay
        from stream import Subscription
    except ImportError as exc:
        sys.exit(f"Qt unavailable; install this example's requirements in its own environment ({exc}).")
    app = QApplication(["agent-buddy-native-overlay"])
    if app.platformName() != platform or app.primaryScreen() is None:
        sys.exit("Unexpected window system or no Qt display; overlay stays off.")
    app.setQuitOnLastWindowClosed(False)
    model = Model(args.agent, args.show_labels, args.reduced_motion)
    view = Overlay(model, args.surface)
    subscription = Subscription(args.port, model, app.exit)
    timer = QTimer()
    timer.setInterval(16)

    def tick():
        now = time.monotonic()
        subscription.consume(now)
        view.draw(now)

    timer.timeout.connect(tick)
    timer.start()
    signal.signal(signal.SIGINT, lambda *_: app.quit())
    signal.signal(signal.SIGTERM, lambda *_: app.quit())
    print("Reading local action/progress events. Ctrl+C here to stop. No window tracking.", flush=True)
    try:
        return app.exec()
    finally:
        timer.stop()
        view.hide()
        subscription.close()


if __name__ == "__main__":
    raise SystemExit(main())
