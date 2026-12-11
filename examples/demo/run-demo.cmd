@echo off
setlocal
cd /d "%~dp0..\.."
pwsh -NoProfile -ExecutionPolicy Bypass -File examples\demo\run-all.ps1 %*
if errorlevel 1 pause
