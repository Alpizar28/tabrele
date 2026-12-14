#!/usr/bin/env bash
# Safe uninstaller for TabRele. Never touches user Chrome profiles or personal tabs.
set -euo pipefail

BIN_DIR="${TABRELE_BIN_DIR:-${XDG_BIN_HOME:-$HOME/.local/bin}}"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/tabrele"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/tabrele"
STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/tabrele"
UNIT_PATH="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/tabreled.service"
PURGE_DATA=false

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin-dir) BIN_DIR="$2"; shift 2 ;;
    --purge-data) PURGE_DATA=true; shift ;;
    -h|--help)
      echo "Usage: uninstall.sh [--bin-dir <dir>] [--purge-data]"
      exit 0
      ;;
    *) echo "Unknown argument: $1" >&2; exit 1 ;;
  esac
done

if [[ "${TABRELE_SKIP_SYSTEMCTL:-0}" != "1" ]] && command -v systemctl >/dev/null 2>&1 && systemctl --user is-active tabreled.service >/dev/null 2>&1; then
  systemctl --user stop tabreled.service || true
  systemctl --user disable tabreled.service || true
fi

rm -f "$UNIT_PATH"
for bin in tabrele tabreled tabrele-mcp; do
  rm -f "$BIN_DIR/$bin"
done

if [[ "$PURGE_DATA" = "true" ]]; then
  rm -rf "$CONFIG_DIR" "$DATA_DIR" "$STATE_DIR"
  echo "Removed TabRele binaries, unit file, and TabRele XDG directories."
else
  echo "Removed TabRele binaries and unit file (config/state preserved at $CONFIG_DIR)."
fi
