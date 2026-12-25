# Start OmniRattle Headless Rust Agent API Server (Default: 0.0.0.0:8787 for LAN + Local)
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
if (-not $env:OMNIRATTLE_BIND) { $env:OMNIRATTLE_BIND = "0.0.0.0:8787" }
if (-not $env:OMNIRATTLE_CORS_ORIGIN) { $env:OMNIRATTLE_CORS_ORIGIN = "*" }

Write-Host "Starting OmniRattle Headless Agent API on http://$($env:OMNIRATTLE_BIND) ..." -ForegroundColor Cyan

if (Test-Path ".\target\release\omnirattle-web-gateway.exe") {
    .\target\release\omnirattle-web-gateway.exe
} elseif (Test-Path ".\omnirattle-web-gateway.exe") {
    .\omnirattle-web-gateway.exe
} elseif (Test-Path ".\target\debug\omnirattle-web-gateway.exe") {
    .\target\debug\omnirattle-web-gateway.exe
} else {
    cargo run --release --ignore-rust-version -p omnirattle-web-gateway
}
