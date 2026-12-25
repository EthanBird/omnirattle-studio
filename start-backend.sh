#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
export OMNIRATTLE_BIND="${OMNIRATTLE_BIND:-0.0.0.0:8787}"
export OMNIRATTLE_CORS_ORIGIN="${OMNIRATTLE_CORS_ORIGIN:-*}"

echo "Starting OmniRattle Headless Agent API on http://${OMNIRATTLE_BIND} ..."
if [ -x "./target/release/omnirattle-web-gateway" ]; then
  exec ./target/release/omnirattle-web-gateway
elif [ -x "./omnirattle-web-gateway" ]; then
  exec ./omnirattle-web-gateway
else
  exec cargo run --release --ignore-rust-version -p omnirattle-web-gateway
fi
