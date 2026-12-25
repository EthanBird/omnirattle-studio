# Start OmniRattle All-in-One Studio (Single Binary: Embedded Web UI + Agent API + Bob 3D Kernel)
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
if (-not $env:OMNIRATTLE_BIND) { $env:OMNIRATTLE_BIND = "0.0.0.0:8787" }

if (Test-Path ".\target\release\omnirattle-studio.exe") {
    .\target\release\omnirattle-studio.exe @args
} elseif (Test-Path ".\omnirattle-studio.exe") {
    .\omnirattle-studio.exe @args
} elseif (Test-Path ".\target\debug\omnirattle-studio.exe") {
    .\target\debug\omnirattle-studio.exe @args
} else {
    cargo run --release --ignore-rust-version --bin omnirattle-studio -- @args
}
