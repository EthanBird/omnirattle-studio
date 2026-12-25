# Start a foreground shell for the only live assignment. No permanent binding.
param([switch]$Check)
$ErrorActionPreference = 'Stop'
$toolRoot = uv tool dir
if ($LASTEXITCODE -ne 0) { throw 'Cannot locate the uv tool directory.' }
$python = Join-Path $toolRoot 'google-colab-cli\Scripts\python.exe'
$binary = Join-Path $PSScriptRoot 'target\release\fastcolab.exe'
if (-not (Test-Path -LiteralPath $binary)) { $binary = Join-Path $PSScriptRoot 'fastcolab.exe' }
if (-not (Test-Path -LiteralPath $binary)) { $binary = (Get-Command fastcolab.exe -CommandType Application).Source }
$script = Join-Path $PSScriptRoot 'tools\active.py'
if ($Check) { & $python -I $script $binary --check } else { & $python -I $script $binary }
if ($LASTEXITCODE -ne 0) { throw "fastcolab returned $LASTEXITCODE" }
