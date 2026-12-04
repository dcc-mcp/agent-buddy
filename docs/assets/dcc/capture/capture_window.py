"""Capture a single top-level window (no desktop pixels) via PrintWindow.

Usage: python capture_window.py <process-name-substring> <out.png> [title-substring]
"""
import ctypes
import ctypes.wintypes as wt
import sys

from PIL import Image

user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32
kernel32 = ctypes.windll.kernel32
psapi = ctypes.windll.psapi
user32.SetProcessDPIAware()

proc_sub, out = sys.argv[1].lower(), sys.argv[2]
title_sub = sys.argv[3].lower() if len(sys.argv) > 3 else ""


def proc_name(pid):
    h = kernel32.OpenProcess(0x1000, False, pid)
    if not h:
        return ""
    buf = ctypes.create_unicode_buffer(512)
    size = wt.DWORD(512)
    kernel32.QueryFullProcessImageNameW(h, 0, buf, ctypes.byref(size))
    kernel32.CloseHandle(h)
    return buf.value.lower()


found = []


@ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
def enum_cb(hwnd, _):
    if not user32.IsWindowVisible(hwnd):
        return True
    pid = wt.DWORD()
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    if proc_sub not in proc_name(pid.value):
        return True
    n = user32.GetWindowTextLengthW(hwnd)
    t = ctypes.create_unicode_buffer(n + 1)
    user32.GetWindowTextW(hwnd, t, n + 1)
    r = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(r))
    area = (r.right - r.left) * (r.bottom - r.top)
    if title_sub in t.value.lower() and area > 400 * 300:
        found.append((area, hwnd, t.value, r.right - r.left, r.bottom - r.top))
    return True


user32.EnumWindows(enum_cb, 0)
if not found:
    print("NO_WINDOW")
    sys.exit(2)
found.sort(reverse=True)
_, hwnd, title, w, h = found[0]
print("WINDOW", hwnd, repr(title), w, h)
hdc = user32.GetWindowDC(hwnd)
mdc = gdi32.CreateCompatibleDC(hdc)
bmp = gdi32.CreateCompatibleBitmap(hdc, w, h)
gdi32.SelectObject(mdc, bmp)
ok = user32.PrintWindow(hwnd, mdc, 2)


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG), ("biPlanes", wt.WORD),
                ("biBitCount", wt.WORD), ("biCompression", wt.DWORD), ("biSizeImage", wt.DWORD),
                ("biXPelsPerMeter", wt.LONG), ("biYPelsPerMeter", wt.LONG), ("biClrUsed", wt.DWORD),
                ("biClrImportant", wt.DWORD)]


bi = BITMAPINFOHEADER()
bi.biSize = ctypes.sizeof(bi)
bi.biWidth, bi.biHeight, bi.biPlanes, bi.biBitCount = w, -h, 1, 32
buf = ctypes.create_string_buffer(w * h * 4)
gdi32.GetDIBits(mdc, bmp, 0, h, buf, ctypes.byref(bi), 0)
img = Image.frombuffer("RGBA", (w, h), buf, "raw", "BGRA", 0, 1).convert("RGB")
img.save(out)
gdi32.DeleteObject(bmp)
gdi32.DeleteDC(mdc)
user32.ReleaseDC(hwnd, hdc)
print("SAVED", out, ok)
