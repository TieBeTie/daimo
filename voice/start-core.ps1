# Restarts the voice tutor (tutor-core.exe) with the microphone closed, after a change of the code or config.json.
#     .\start-core.ps1
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
Get-Process -Name tutor-core -ErrorAction SilentlyContinue | Stop-Process -Force
& (Join-Path $here "autostart.ps1") -NoDelay