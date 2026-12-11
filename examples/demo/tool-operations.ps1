<#
 Full tool-operation walkthrough for the agent-buddy companion (Windows).
 Usage:  pwsh examples/demo/tool-operations.ps1 [-Bin agent-buddy-daemon.exe] [-Speed 1.0] [-Hwnd <window>] [-KeepNotepad]
 Needs a running daemon (agent-buddy daemon) on the default endpoint, or set AGENT_BUDDY_ENDPOINT.
 Every line is a plain CLI call; copy any of them into your own agent.
#>
param(
  [string]$Bin = "agent-buddy-daemon",
  [double]$Speed = 1.0,
  [UInt64]$Hwnd = 0,
  [switch]$KeepNotepad,
  [switch]$NoApp   # do not open Notepad; aim cues at a rectangle in the middle of the primary screen
)
$ErrorActionPreference = "Stop"
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W { [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  public struct R { public int L, T, Rr, B; } }
"@
$np = $null
$launched = $null
try {
if ($Hwnd -eq 0 -and -not $NoApp) {
  # Track the exact process we launch (by PID), never an unrelated Notepad that appears later.
  $launched = Start-Process notepad -PassThru
  $launchId = [int]$launched.Id
  for ($i = 0; $i -lt 40 -and $Hwnd -eq 0; $i++) {
    Start-Sleep -Milliseconds 300
    $win = Get-Process -Id $launchId -ErrorAction SilentlyContinue
    if ($win -and $win.MainWindowHandle -ne 0) {
      $Hwnd = [UInt64]$win.MainWindowHandle.ToInt64(); $np = $win
    }
  }
  if ($Hwnd -eq 0) { throw "could not find the new Notepad window; pass -Hwnd <handle>" }
}
$r = New-Object W+R
if ($NoApp -and $Hwnd -eq 0) {
  Add-Type -AssemblyName System.Windows.Forms
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $r.L = $b.X + [int]($b.Width * 0.25); $r.T = $b.Y + [int]($b.Height * 0.2)
  $r.Rr = $r.L + [int]($b.Width * 0.5); $r.B = $r.T + [int]($b.Height * 0.6)
} else { [void][W]::GetWindowRect([IntPtr]$Hwnd, [ref]$r) }
$w = $r.Rr - $r.L; $h = $r.B - $r.T
function Pt($fx, $fy) { "{0},{1}" -f ($r.L + [int]($w * $fx)), ($r.T + [int]($h * $fy)) }
$s = "demo"
function Step {
  param([Parameter(Position = 0)][int]$wait, [Parameter(ValueFromRemainingArguments = $true)][string[]]$a)
  & $Bin emit --session $s @a | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "cue command failed (code $LASTEXITCODE): emit --session $s $($a -join ' ')" }
  Start-Sleep -Milliseconds ([int]($wait / $Speed)) }

Write-Host "target window $Hwnd  rect=($($r.L),$($r.T))-($($r.Rr),$($r.B))"
Step 1800 --status busy --role code --label "Tool demo" --detail "starting"
if ($Hwnd -ne 0) { Step 1900 --action greet --hwnd $Hwnd --say "Hi! Tool walkthrough" } else { Step 1900 --action greet --at (Pt 0.5 0.5) --say "Hi! Tool walkthrough" }
Step 2100 --action think --say "Plan: search, read, edit, run, clean"
Step 2000 --action search --at (Pt 0.25 0.35) --say "Searching the project" --ttl-ms 1800
Step 2000 --action read --at (Pt 0.5 0.5) --say "Reading the file" --ttl-ms 1800
Step 1900 --action click --at (Pt 0.8 0.2) --say "Click: Run" --ttl-ms 1600
Step 2100 --action code --at (Pt 0.3 0.6) --say "Editing code" --ttl-ms 1800
Step 2000 --action run --say "Running script" --ttl-ms 1700
Step 1900 --action dash --at (Pt 0.9 0.8) --say "Uploading result" --ttl-ms 1700
Step 1800 --action brake --say "Waiting for server" --ttl-ms 1600
Step 2000 --action tweak --at (Pt 0.7 0.45) --say "Tune: roughness 0.4" --ttl-ms 1800
Step 2000 --action keyframe --at (Pt 0.6 0.7) --say "Key @ frame 24" --ttl-ms 1700
Step 2000 --action build --at (Pt 0.4 0.8) --say "Baking..." --ttl-ms 1800
Step 1900 --action oops --say "Oops: retrying" --ttl-ms 1600
Step 2000 --action delete --at (Pt 0.2 0.75) --say "Removing temp files" --ttl-ms 1700
Step 2000 --action clean --at (Pt 0.2 0.5) --say "Tidy up" --ttl-ms 1700
Step 1800 --status done --detail "all steps passed"
Step 2200 --action success --say "Done!" --ttl-ms 1800
Step 2000 --action bow --say "Thank you" --ttl-ms 1600
Step 2000 --action yawn
Step 1500 --action sleep
& $Bin emit --json '{"type":"session_end","session":"demo"}' | Out-Null
if ($LASTEXITCODE -ne 0) { throw "session_end failed (code $LASTEXITCODE)" }
Write-Host "demo finished"
} finally {
  # Only stop a process this script actually launched; never an existing/unrelated Notepad.
  if ($launched -and -not $KeepNotepad -and -not $launched.HasExited) {
    Stop-Process -Id $launched.Id -ErrorAction SilentlyContinue
  }
}
