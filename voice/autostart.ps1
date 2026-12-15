# Runs at Windows logon (shortcut in the Startup folder, see install-autostart.ps1).
# Starts the voice tutor (core\target\release\daimo-core.exe) with the microphone closed: nothing listens until you
# press F9. The log goes to core.log. The server is only for the claude.ai connector; start it with ..\start.ps1.
# -DebugBuild starts the build with the debugging tools (cargo build --release --features debug --target-dir target\debug-tools).
# -Build (the Start menu shortcut "Tutor"): stops the running tutor, builds the newest code with cargo, starts it.
param([switch]$NoDelay, [switch]$DebugBuild, [switch]$Build)

$here = Split-Path -Parent $MyInvocation.MyCommand.Path

if (-not $NoDelay) { Start-Sleep -Seconds 20 }  # let the network and the audio devices come up

if ($Build) {
    Get-Process -Name daimo-core,tutor-core -ErrorAction SilentlyContinue | Stop-Process -Force
    Wait-Process -Name daimo-core,tutor-core -Timeout 10 -ErrorAction SilentlyContinue
    $cargoArgs = if ($DebugBuild) { @("build", "--release", "--features", "debug", "--target-dir", "target\debug-tools") } else { @("build", "--release") }
    Push-Location (Join-Path $here "..\core")
    & cargo @cargoArgs
    $built = $LASTEXITCODE
    Pop-Location
    if ($built -ne 0) { "cargo failed: the previous build starts"; }
}
if (Get-Process -Name daimo-core,tutor-core -ErrorAction SilentlyContinue) { return }
$staged = Join-Path $here "..\core\target-queue-build\release\daimo-core.exe"
if ($Build -and (Test-Path $staged)) { Remove-Item -LiteralPath $staged -Force }  # older than what was just built
if (-not $DebugBuild -and (Test-Path $staged)) { Copy-Item -LiteralPath $staged -Destination (Join-Path $here "..\core\target\release\daimo-core.exe") -Force -ErrorAction Stop; Remove-Item -LiteralPath $staged -Force }
$exe = if ($DebugBuild) { Join-Path $here "..\core\target\debug-tools\release\daimo-core.exe" } else { Join-Path $here "..\core\target\release\daimo-core.exe" }
# a build made before the program was renamed (up to 0.1.45) starts until the next build replaces it
if (-not (Test-Path $exe)) { $before = $exe -replace 'daimo-core\.exe$', 'tutor-core.exe'; if (Test-Path $before) { $exe = $before } }
if (-not (Test-Path $exe)) { "The tutor is not built: $exe"; exit 1 }
# the log of the run before stays beside, so that a restart does not take away what happened in it
if (Test-Path "$here\core.log") { Move-Item -LiteralPath "$here\core.log" -Destination "$here\core.prev.log" -Force -ErrorAction SilentlyContinue }
Start-Process -WindowStyle Hidden -FilePath $exe -WorkingDirectory $here `
    -RedirectStandardOutput "$here\core.log" -RedirectStandardError "$here\core-error.log"
