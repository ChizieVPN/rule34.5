#!/usr/bin/env bash
# Быстрый запуск: установленным бинарником, если есть; иначе сборка + запуск.
set -euo pipefail
cd "$(dirname "$0")"

if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  . "$HOME/.cargo/env"
fi

BIN="target/release/rule34-5"
INSTALLED="${XDG_BIN_HOME:-$HOME/.local/bin}/rule34-5"

if [ -x "$BIN" ]; then
  exec "$BIN" "$@"
fi
if [ -x "$INSTALLED" ]; then
  exec "$INSTALLED" "$@"
fi
exec ./setup.sh --run "$@"
