@echo off
rem Started by start-runner.ps1: portable pwsh, and Git Bash ahead of WSL's bash.exe; then the runner.
set "PATH=%~dp0pwsh;%~dp0bin;C:\Program Files\Git\bin;C:\Program Files\Git\usr\bin;%~dp0_work\_cache\cargo\bin;%PATH%"
call "%~dp0run.cmd" > "%~dp0_diag\run-console.log" 2>&1
