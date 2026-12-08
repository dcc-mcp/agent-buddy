"""Opt-in native Windows metadata check. Never shows windows or sends input."""
import ctypes
from ctypes import wintypes
import sys


def main():
    if sys.platform != "win32":
        sys.exit("Windows-only; on other systems use the offscreen tests.")
    from PySide6.QtWidgets import QApplication
    from model import Model, surface
    from widgets import Overlay

    app = QApplication(["hidden-style-check", "-platform", "windows"])
    if app.platformName() != "windows":
        sys.exit("Windows Qt backend unavailable.")
    user32 = ctypes.WinDLL("user32", use_last_error=True)
    exstyle = user32.GetWindowLongW
    exstyle.argtypes, exstyle.restype = [wintypes.HWND, ctypes.c_int], wintypes.LONG
    visible = user32.IsWindowVisible
    visible.argtypes, visible.restype = [wintypes.HWND], wintypes.BOOL
    # The only handles passed to Win32 come directly from widgets constructed right here.
    overlay = Overlay(Model("self-check"), surface(0, 0, 256, 160))
    required = 0x00080000 | 0x00000020 | 0x08000000  # WS_EX_LAYERED | TRANSPARENT | NOACTIVATE
    for w in (overlay.marker, overlay.badge, overlay.progress):
        if w.isVisible():
            sys.exit("Unexpected visible widget.")
        hwnd = int(w.winId())  # realize only this hidden QWidget's own HWND
        if not hwnd or visible(hwnd):
            sys.exit("Expected a hidden native window.")
        bits = exstyle(hwnd, -20)  # GWL_EXSTYLE (32 bits even on 64-bit Windows)
        if bits & required != required or visible(hwnd):
            sys.exit(f"Expected styles missing or not hidden: {bits:#010x}")
    print("PASS: 3 hidden, process-owned HWNDs had WS_EX_LAYERED, WS_EX_TRANSPARENT and WS_EX_NOACTIVATE.")


if __name__ == "__main__":
    main()
