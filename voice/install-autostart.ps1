# Adds or removes the Startup-folder shortcut that runs autostart.ps1 at logon.
#   .\install-autostart.ps1          add
#   .\install-autostart.ps1 -Remove  remove (it can also be switched off in Task Manager, Startup apps)
param([switch]$Remove)

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$link = Join-Path ([Environment]::GetFolderPath("Startup")) "Tutor voice.lnk"

if ($Remove) {
    Remove-Item $link -ErrorAction SilentlyContinue
    Write-Host "Removed $link"
    exit
}
$shell = New-Object -ComObject WScript.Shell
$sc = $shell.CreateShortcut($link)
$sc.TargetPath = "powershell.exe"
$sc.Arguments = "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$here\autostart.ps1`""
$sc.WorkingDirectory = $here
$sc.WindowStyle = 7
$sc.Description = "Voice tutor: starts muted, F9 turns the microphone on"
$sc.Save()
Write-Host "Added $link"
