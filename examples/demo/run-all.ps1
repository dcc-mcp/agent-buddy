<#
 One-shot: start the companion overlay, record the whole tool demo with StageCut, stop the overlay.
 Double-click examples\demo\run-demo.cmd (or: pwsh examples/demo/run-all.ps1 [-Out file.webm] [-NoApp] [-Screen 0]).
 Must run from a normal interactive desktop terminal (not an IDE/agent sandbox terminal).
#>
param([string]$Out = "tools-demo.webm", [switch]$NoApp, [string]$Screen = "0", [string]$Bin = "")
$ErrorActionPreference = "Stop"
$here = $PSScriptRoot
$root = Split-Path -Parent (Split-Path -Parent $here)
if (-not $Bin) {
  $cands = @()
  if ($env:AGENT_BUDDY_BIN) { $cands += $env:AGENT_BUDDY_BIN }
  if ($env:CARGO_TARGET_DIR) { $cands += "$env:CARGO_TARGET_DIR\release\agent-buddy-daemon.exe", "$env:CARGO_TARGET_DIR\debug\agent-buddy-daemon.exe" }
  $cands += "$root\target\release\agent-buddy-daemon.exe", "$root\target\debug\agent-buddy-daemon.exe"
  $cands += (@("agent-buddy-daemon") | ForEach-Object { Get-Command $_ -ErrorAction SilentlyContinue } | ForEach-Object Source)
  # Newest build wins: an old binary does not know the newer --action verbs.
  $Bin = $cands | Where-Object { $_ -and (Test-Path $_) } | Sort-Object { (Get-Item $_).LastWriteTime } -Descending | Select-Object -First 1
  if (-not $Bin) { throw "agent-buddy-daemon not found. Run: cargo build --release -p agent-buddy-daemon" }
}
Write-Host "using $Bin"
& $Bin emit --session probe --action dash --ttl-ms 50 *> $null
if ($LASTEXITCODE -eq 2) { throw "this build is too old (no --action support); rebuild with cargo build --release -p agent-buddy-daemon" }

# 1. overlay (own process, stopped at the end)
# --capture-visible keeps the companion out of WDA_EXCLUDEFROMCAPTURE, so it appears in the recording.
$daemon = Start-Process $Bin -ArgumentList @('daemon', '--no-guardian', '--capture-visible') -PassThru -WindowStyle Minimized
try {
  # A lock failure or an existing desktop companion makes the new daemon exit; verify readiness
  # before recording instead of blindly printing "overlay started".
  $ready = $false
  for ($i = 0; $i -lt 30; $i++) {
    if ($daemon.HasExited) { throw "daemon exited before becoming ready (code $($daemon.ExitCode)); another companion may already own the desktop." }
    & $Bin status *> $null
    if ($LASTEXITCODE -eq 0) { $ready = $true; break }
    Start-Sleep -Milliseconds 500
  }
  if (-not $ready) { throw "daemon did not become ready in time; aborting before recording." }
  & $Bin emit --session probe --action cheer --say "ready" | Out-Null
  Write-Host "overlay started (pid $($daemon.Id)); you should see the companion say 'ready'"
  Start-Sleep 2
  # 2. record + demo (named parameters splatted as a hashtable).
  $params2 = @{ Out = $Out; Bin = $Bin; Screen = $Screen; NoApp = [bool]$NoApp }
  & "$here\record.ps1" @params2
} finally {
  if ($daemon -and -not $daemon.HasExited) { Stop-Process -Id $daemon.Id -Force -ErrorAction SilentlyContinue }
}
if (Test-Path $Out) { Start-Process explorer.exe "/select,`"$((Resolve-Path $Out).Path)`"" }
