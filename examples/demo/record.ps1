<#
 Record the tool-operations demo with StageCut (run from an interactive desktop terminal).
 Usage: pwsh examples/demo/record.ps1 [-Out demo.webm] [-Screen 0] [-Bin <agent-buddy-daemon.exe>] [-ListScreens]
 Needs: stagecut (STAGECUT_BIN, PATH or %USERPROFILE%\.local\bin) and a running daemon (agent-buddy daemon).
 Tip: with several monitors, the companion appears on the display that holds the target window;
      use -ListScreens, then pass the matching -Screen id.
#>
param(
  [string]$Out = "agent-buddy-tools-demo.webm",
  [string]$Bin = "",
  [string]$Screen = "0",
  [int]$DurationMs = 62000,
  [switch]$ListScreens,
  [switch]$NoApp
)
$ErrorActionPreference = "Stop"

$sc = $env:STAGECUT_BIN
if (-not $sc) { $sc = (@("stagecut.exe", "stagecut.cmd") | ForEach-Object { Get-Command $_ -ErrorAction SilentlyContinue } | Select-Object -First 1).Source }
if (-not $sc) { $sc = @("$env:USERPROFILE\.local\bin\stagecut.exe", "$env:USERPROFILE\.local\bin\stagecut.cmd") | Where-Object { Test-Path $_ } | Select-Object -First 1 }
if (-not $sc) { throw "stagecut not found; install it or set STAGECUT_BIN" }

if (-not $Bin) {
  $root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
  $cands = @()
  $cands += (@("agent-buddy-daemon", "agent-buddy") | ForEach-Object { Get-Command $_ -ErrorAction SilentlyContinue } | ForEach-Object Source)
  if ($env:AGENT_BUDDY_BIN) { $cands += $env:AGENT_BUDDY_BIN }
  if ($env:CARGO_TARGET_DIR) { $cands += "$env:CARGO_TARGET_DIR\debug\agent-buddy-daemon.exe", "$env:CARGO_TARGET_DIR\release\agent-buddy-daemon.exe" }
  $cands += "$root\target\debug\agent-buddy-daemon.exe", "$root\target\release\agent-buddy-daemon.exe"
  $Bin = $cands | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
  if (-not $Bin) { throw "agent-buddy-daemon not found. Build it (cargo build -p agent-buddy-daemon) or pass -Bin <path>." }
}
Write-Host "stagecut: $sc`nbuddy   : $Bin"

if ($ListScreens) { & $sc record --list; return }

# Probe: one still frame proves capture works in THIS session before we start the demo.
$probe = Join-Path $env:TEMP "agent-buddy-probe.png"
& $sc screenshot --screen $Screen -o $probe
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $probe)) {
  throw "StageCut cannot capture screen $Screen (try -ListScreens and another -Screen id; run from the interactive desktop, not a disconnected/locked remote session)."
}

# Record to a fresh temporary file so an older output can never satisfy this run's check.
$tmpOut = Join-Path ([System.IO.Path]::GetTempPath()) ("agent-buddy-demo-{0}.webm" -f [guid]::NewGuid().ToString('N'))
# Quote the output path so Start-Process keeps a path with spaces as a single argument.
$argList = @('record', '--screen', $Screen, '--fps', '30', '--duration-ms', "$DurationMs", '--cursor', 'hidden', '-o', "`"$tmpOut`"")
$rec = Start-Process $sc -ArgumentList $argList -PassThru -NoNewWindow
Start-Sleep 2
if ($rec.HasExited -and $rec.ExitCode -ne 0) { throw "recorder exited early (code $($rec.ExitCode)); nothing was recorded." }
& "$PSScriptRoot\tool-operations.ps1" -Bin $Bin -NoApp:$NoApp
$rec.WaitForExit()
if ($rec.ExitCode -ne 0) { throw "recorder failed (code $($rec.ExitCode)); no video published." }
if (-not (Test-Path $tmpOut)) { throw "no video produced" }
Move-Item -Force $tmpOut $Out
Write-Host "saved $((Resolve-Path $Out).Path)"
