#!/usr/bin/env bash
# Idempotent local installer for TabRele (Linux).
# Supports installing from a local cargo build (--from-source) or a verified release tarball (--tarball + --sha256).
set -euo pipefail

BIN_DIR="${TABRELE_BIN_DIR:-${XDG_BIN_HOME:-$HOME/.local/bin}}"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/tabrele"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/tabrele"
STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/tabrele"
MODE="auto"
TARBALL=""
EXPECTED_SHA256=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --from-source) MODE="source"; shift ;;
    --tarball) TARBALL="$2"; MODE="tarball"; shift 2 ;;
    --sha256) EXPECTED_SHA256="$2"; shift 2 ;;
    --bin-dir) BIN_DIR="$2"; shift 2 ;;
    -h|--help)
      echo "Usage: install.sh [--from-source | --tarball <path> --sha256 <hex>] [--bin-dir <dir>]"
      exit 0
      ;;
    *) echo "Unknown argument: $1" >&2; exit 1 ;;
  esac
done

mkdir -p "$BIN_DIR" "$CONFIG_DIR" "$DATA_DIR" "$STATE_DIR/logs"
chmod 700 "$DATA_DIR" "$STATE_DIR"

if [[ "$MODE" = "tarball" ]]; then
  if [[ -z "$TARBALL" || -z "$EXPECTED_SHA256" ]]; then
    echo "Error: --tarball requires --sha256 for verifiable installation" >&2
    exit 1
  fi
  ACTUAL_SHA256="$(sha256sum "$TARBALL" | awk '{print $1}')"
  if [[ "$ACTUAL_SHA256" != "$EXPECTED_SHA256" ]]; then
    echo "Error: SHA-256 mismatch ($ACTUAL_SHA256 != $EXPECTED_SHA256)" >&2
    exit 1
  fi
  TMP_EXT="$(mktemp -d)"
  trap 'rm -rf "$TMP_EXT"' EXIT
  tar -xzf "$TARBALL" -C "$TMP_EXT"
  for bin in tabrele tabreled tabrele-mcp; do
    FOUND="$(find "$TMP_EXT" -type f -name "$bin" | head -n 1)"
    install -m 755 "$FOUND" "$BIN_DIR/$bin"
  done
else
  REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
  if [[ -f "$REPO_ROOT/Cargo.toml" ]]; then
    cargo build --release --manifest-path "$REPO_ROOT/Cargo.toml" -p tabrele-cli -p tabrele-daemon -p tabrele-mcp
    for bin in tabrele tabreled tabrele-mcp; do
      install -m 755 "$REPO_ROOT/target/release/$bin" "$BIN_DIR/$bin"
    done
  else
    echo "Error: Cargo.toml not found and no --tarball specified" >&2
    exit 1
  fi
fi

if [[ ! -f "$CONFIG_DIR/tabrele.toml" ]]; then
  "$BIN_DIR/tabrele" --config "$CONFIG_DIR/tabrele.toml" init >/dev/null
fi

echo "Installed tabrele, tabreled, and tabrele-mcp to $BIN_DIR"
echo "Config path: $CONFIG_DIR/tabrele.toml (existing config preserved)"
echo "Run '$BIN_DIR/tabrele doctor' to inspect readiness."
