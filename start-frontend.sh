#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/frontend"
echo "Starting Standalone OmniRattle Web App on http://0.0.0.0:5173 ..."
exec pnpm run dev -- --host 0.0.0.0 --port 5173
