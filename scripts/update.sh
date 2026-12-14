#!/usr/bin/env bash
# Safe idempotent updater for TabRele.
# Preserves user config, SQLite state, and Chrome sessions while restarting tabreled.service if active.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${TABRELE_BIN_DIR:-${XDG_BIN_HOME:-$HOME/.local/bin}}"
ARGS=("$@")

if [[ ${#ARGS[@]} -eq 0 ]]; then
  ARGS=(--from-source --install-skills)
fi

"$REPO_ROOT/scripts/install.sh" "${ARGS[@]}"

if [[ "${TABRELE_SKIP_SYSTEMCTL:-0}" != "1" ]] && command -v systemctl >/dev/null 2>&1; then
  if systemctl --user is-active --quiet tabreled.service 2>/dev/null; then
    echo "Restarting active tabreled.service..."
    systemctl --user restart tabreled.service
  fi
fi

"$BIN_DIR/tabrele" doctor
