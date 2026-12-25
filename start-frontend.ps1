# Start Standalone OmniRattle Web Frontend (Default: 0.0.0.0:5173 with Dynamic LAN Hostname API Routing)
$ErrorActionPreference = "Stop"
Set-Location "$PSScriptRoot\frontend"
Write-Host "Starting Standalone OmniRattle Web App on http://0.0.0.0:5173 (LAN & Local Ready) ..." -ForegroundColor Green
pnpm run dev -- --host 0.0.0.0 --port 5173
