#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
export OMNIRATTLE_BIND="${OMNIRATTLE_BIND:-0.0.0.0:8787}"

if [ -x "./target/release/omnirattle-studio" ]; then
  exec ./target/release/omnirattle-studio "$@"
elif [ -x "./omnirattle-studio" ]; then
  exec ./omnirattle-studio "$@"
else
  exec cargo run --release --ignore-rust-version --bin omnirattle-studio -- "$@"
fi
