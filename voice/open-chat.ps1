# Opens the tutor's current Codex conversation in the Codex terminal interface, to read it or go on by typing.
# Keep the microphone closed (F9) while you type here: two writers in one conversation would mix it up.
$session = Join-Path $HOME ".tutor-mcp\voice-session-codex.json"
if (-not (Test-Path $session)) { Write-Host "No Codex conversation yet: talk to the tutor first."; exit 1 }
$id = (Get-Content $session -Raw | ConvertFrom-Json).id
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$cfg = Get-Content (Join-Path $here "config.json") -Raw -Encoding utf8 | ConvertFrom-Json
# the app keeps several codex.exe; the newest one knows the current models
$codex = (Get-ChildItem "$env:LOCALAPPDATA\OpenAI\Codex\bin" -Recurse -Filter codex.exe | Sort-Object LastWriteTime | Select-Object -Last 1).FullName
$model = @(); if ($cfg.codex.model) { $model = @("-m", $cfg.codex.model) }
Set-Location (Join-Path $HOME ".tutor-mcp\codex-cwd")  # the folder the tutor talks in; its AGENTS.md is the tutor's prompt
& $codex resume $id @model
