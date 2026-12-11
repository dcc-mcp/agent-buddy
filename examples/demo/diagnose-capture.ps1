<#
 Diagnose why screen capture fails (StageCut uses GDI BitBlt/GetDIBits).
 Run in the SAME terminal where record.ps1 failed:  pwsh examples/demo/diagnose-capture.ps1
 Prints one line per test; paste the whole output back.
#>
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class G {
  [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr h, IntPtr dc);
  [DllImport("user32.dll")] public static extern IntPtr GetDesktopWindow();
  [DllImport("user32.dll")] public static extern IntPtr GetThreadDesktop(uint tid);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("kernel32.dll")] public static extern uint WTSGetActiveConsoleSessionId();
  [DllImport("user32.dll")] public static extern IntPtr GetProcessWindowStation();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool GetUserObjectInformation(IntPtr h, int idx, System.Text.StringBuilder sb, int len, out int need);
  [DllImport("gdi32.dll")] public static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32.dll")] public static extern IntPtr CreateCompatibleBitmap(IntPtr dc, int w, int h);
  [DllImport("gdi32.dll")] public static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
  [DllImport("gdi32.dll")] public static extern bool BitBlt(IntPtr d, int x, int y, int w, int h, IntPtr s, int sx, int sy, int rop);
  [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr o);
  [DllImport("gdi32.dll")] public static extern bool DeleteDC(IntPtr dc);
  [DllImport("gdi32.dll")] public static extern int GetDeviceCaps(IntPtr dc, int i);
}
"@
$sb = New-Object Text.StringBuilder 256; $n = 0
[void][G]::GetUserObjectInformation([G]::GetProcessWindowStation(), 2, $sb, 256, [ref]$n); "window station    : $($sb.ToString())"
$sb = New-Object Text.StringBuilder 256
[void][G]::GetUserObjectInformation([G]::GetThreadDesktop([G]::GetCurrentThreadId()), 2, $sb, 256, [ref]$n)
"thread desktop    : $($sb.ToString())   <-- must be Default; anything else (e.g. exebox-*) is a sandbox desktop that cannot see or capture your screen"
$proc = Get-Process -Id $PID
"session id        : $($proc.SessionId) (active console: $([G]::WTSGetActiveConsoleSessionId()))"
"elevated          : $(([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator))"
"SESSIONNAME       : $env:SESSIONNAME"
[void][G]::SetProcessDPIAware()
$vs = [System.Windows.Forms.SystemInformation]::VirtualScreen
"virtual screen    : $($vs.X),$($vs.Y) $($vs.Width)x$($vs.Height)"
[System.Windows.Forms.Screen]::AllScreens | ForEach-Object { "monitor           : $($_.DeviceName) primary=$($_.Primary) $($_.Bounds)" }
$dc = [G]::GetDC([IntPtr]::Zero)
"GetDC(NULL)       : $dc  (0 = no access to the desktop)"
if ($dc -ne [IntPtr]::Zero) {
  "dc BITSPIXEL/PLANES: $([G]::GetDeviceCaps($dc,12)) / $([G]::GetDeviceCaps($dc,14))"
  function Try-Blt($label, $x, $y, $w, $h) {
    $mem = [G]::CreateCompatibleDC($dc); $bmp = [G]::CreateCompatibleBitmap($dc, $w, $h)
    if ($bmp -eq [IntPtr]::Zero) { "{0,-22}: CreateCompatibleBitmap FAILED ({1}x{2}) - too big or no GDI memory" -f $label,$w,$h; [void][G]::DeleteDC($mem); return }
    [void][G]::SelectObject($mem, $bmp)
    $ok = [G]::BitBlt($mem, 0, 0, $w, $h, $dc, $x, $y, 0x00CC0020)
    $err = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
    "{0,-22}: BitBlt={1} lastError={2} ({3}x{4} @ {5},{6})" -f $label,$ok,$err,$w,$h,$x,$y
    [void][G]::DeleteObject($bmp); [void][G]::DeleteDC($mem)
  }
  Try-Blt "tiny 64x64 @0,0" 0 0 64 64
  Try-Blt "1080p @0,0" 0 0 1920 1080
  $i = 0
  foreach ($s in [System.Windows.Forms.Screen]::AllScreens) { Try-Blt "monitor $i" $s.Bounds.X $s.Bounds.Y $s.Bounds.Width $s.Bounds.Height; $i++ }
  Try-Blt "whole virtual screen" $vs.X $vs.Y $vs.Width $vs.Height
  [void][G]::ReleaseDC([IntPtr]::Zero, $dc)
}
$sc = $env:STAGECUT_BIN
if (-not $sc) { $sc = (@("stagecut.exe","stagecut.cmd") | ForEach-Object { Get-Command $_ -ErrorAction SilentlyContinue } | Select-Object -First 1).Source }
if (-not $sc) { $sc = @("$env:USERPROFILE\.local\bin\stagecut.exe","$env:USERPROFILE\.local\bin\stagecut.cmd") | Where-Object { Test-Path $_ } | Select-Object -First 1 }
"stagecut          : $sc"
if ($sc) {
  $list = & $sc record --list --json | ConvertFrom-Json
  foreach ($src in $list.sources) {
    if ($src.kind -ne 'screen') { continue }
    $out = Join-Path $env:TEMP "diag-screen-$($src.id).png"
    $res = & $sc screenshot --screen $src.id -o $out --json 2>&1 | Out-String
    "stagecut screen {0} ({1}x{2} @ {3},{4}): {5}" -f $src.id,$src.width,$src.height,$src.x,$src.y,($res.Trim())
  }
  $win = $list.sources | Where-Object kind -eq 'window' | Select-Object -First 1
  if ($win) { $out = Join-Path $env:TEMP "diag-window.png"; "stagecut window $($win.id): " + ((& $sc screenshot --window $win.id -o $out --json 2>&1 | Out-String).Trim()) } else { "stagecut windows   : none listed" }
}
