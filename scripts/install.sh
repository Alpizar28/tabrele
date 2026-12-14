#!/usr/bin/env bash
# Idempotent local installer for TabRele (Linux x86_64).
# Supports installing from a local cargo build (--from-source), a verified local tarball (--tarball + --sha256),
# or an official GitHub Release tag (--release <TAG>, verified via SHA256SUMS).
set -euo pipefail

REPO_SLUG="Alpizar28/tabrele"
BIN_DIR="${TABRELE_BIN_DIR:-${XDG_BIN_HOME:-$HOME/.local/bin}}"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/tabrele"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/tabrele"
STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/tabrele"
MODE="auto"
TARBALL=""
EXPECTED_SHA256=""
RELEASE_TAG=""
INSTALL_SKILLS=0
TARBALL_SKILL_FILE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --from-source) MODE="source"; shift ;;
    --tarball) TARBALL="$2"; MODE="tarball"; shift 2 ;;
    --sha256) EXPECTED_SHA256="$2"; shift 2 ;;
    --release) RELEASE_TAG="$2"; MODE="release"; shift 2 ;;
    --bin-dir) BIN_DIR="$2"; shift 2 ;;
    --install-skills) INSTALL_SKILLS=1; shift ;;
    -h|--help)
      echo "Usage: install.sh [--from-source | --tarball <path> --sha256 <hex> | --release <tag>] [--bin-dir <dir>] [--install-skills]"
      exit 0
      ;;
    *) echo "Unknown argument: $1" >&2; exit 1 ;;
  esac
done

mkdir -p "$BIN_DIR" "$CONFIG_DIR" "$DATA_DIR" "$STATE_DIR/logs"
chmod 700 "$DATA_DIR" "$STATE_DIR"

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

_TMP_DIRS=()
cleanup_tmp_dirs() {
  for d in "${_TMP_DIRS[@]}"; do
    rm -rf "$d"
  done
}
trap cleanup_tmp_dirs EXIT

install_from_tarball() {
  local tb="$1"
  local expected="$2"
  local actual
  actual="$(sha256sum "$tb" | awk '{print $1}')"
  if [[ "$actual" != "$expected" ]]; then
    echo "Error: SHA-256 mismatch ($actual != $expected)" >&2
    exit 1
  fi
  local tmp_ext
  tmp_ext="$(mktemp -d)"
  _TMP_DIRS+=("$tmp_ext")
  tar -xzf "$tb" -C "$tmp_ext"
  for bin in tabrele tabreled tabrele-mcp; do
    local found
    found="$(find "$tmp_ext" -type f -name "$bin" | head -n 1)"
    if [[ -z "$found" ]]; then
      echo "Error: binary '$bin' missing from archive" >&2
      exit 1
    fi
    install -m 755 "$found" "$BIN_DIR/$bin"
  done
  local bundled_skill
  bundled_skill="$(find "$tmp_ext" -type f -name "SKILL.md" | head -n 1 || true)"
  if [[ -n "$bundled_skill" ]]; then
    TARBALL_SKILL_FILE="$bundled_skill"
  fi
}

if [[ "$MODE" = "tarball" ]]; then
  if [[ -z "$TARBALL" || -z "$EXPECTED_SHA256" ]]; then
    echo "Error: --tarball requires --sha256 for verifiable installation" >&2
    exit 1
  fi
  install_from_tarball "$TARBALL" "$EXPECTED_SHA256"
elif [[ "$MODE" = "release" ]]; then
  if [[ -z "$RELEASE_TAG" ]]; then
    echo "Error: --release requires a tag (e.g. v0.1.0-rc.1)" >&2
    exit 1
  fi
  ARCH="$(uname -m)"
  if [[ "$ARCH" != "x86_64" ]]; then
    echo "Error: prebuilt release tarballs target x86_64; pass --from-source on $ARCH" >&2
    exit 1
  fi
  PKG="tabrele-${RELEASE_TAG}-x86_64-unknown-linux-gnu.tar.gz"
  BASE_URL="https://github.com/${REPO_SLUG}/releases/download/${RELEASE_TAG}"
  TMP_DL="$(mktemp -d)"
  _TMP_DIRS+=("$TMP_DL")
  curl -fsSL "${BASE_URL}/${PKG}" -o "${TMP_DL}/${PKG}"
  curl -fsSL "${BASE_URL}/SHA256SUMS" -o "${TMP_DL}/SHA256SUMS"
  EXPECTED="$(awk -v pkg="$PKG" '$2 == pkg {print $1}' "${TMP_DL}/SHA256SUMS")"
  if [[ -z "$EXPECTED" ]]; then
    echo "Error: checksum for $PKG not found in SHA256SUMS" >&2
    exit 1
  fi
  install_from_tarball "${TMP_DL}/${PKG}" "$EXPECTED"
else
  if [[ -f "$REPO_ROOT/Cargo.toml" ]]; then
    cargo build --release --manifest-path "$REPO_ROOT/Cargo.toml" -p tabrele-cli -p tabrele-daemon -p tabrele-mcp
    for bin in tabrele tabreled tabrele-mcp; do
      install -m 755 "$REPO_ROOT/target/release/$bin" "$BIN_DIR/$bin"
    done
  else
    echo "Error: Cargo.toml not found and neither --tarball nor --release specified" >&2
    exit 1
  fi
fi

if [[ ! -f "$CONFIG_DIR/tabrele.toml" ]]; then
  "$BIN_DIR/tabrele" --config "$CONFIG_DIR/tabrele.toml" init >/dev/null
fi

SKILL_SRC=""
if [[ -n "$TARBALL_SKILL_FILE" && -f "$TARBALL_SKILL_FILE" ]]; then
  SKILL_SRC="$TARBALL_SKILL_FILE"
elif [[ -f "$REPO_ROOT/skills/tabrele/SKILL.md" ]]; then
  SKILL_SRC="$REPO_ROOT/skills/tabrele/SKILL.md"
fi

if [[ "$INSTALL_SKILLS" -eq 1 && -n "$SKILL_SRC" ]]; then
  for skill_dir in \
    "$HOME/.opencode/skills/tabrele" \
    "$HOME/.codex/skills/tabrele" \
    "$HOME/.claude/skills/tabrele" \
    "$HOME/.agents/skills/tabrele"
  do
    mkdir -p "$skill_dir"
    cp "$SKILL_SRC" "$skill_dir/SKILL.md"
  done
  echo "Installed TabRele Agent Skill to OpenCode, Codex, Claude Code, and Agents skill dirs."
fi

echo "Installed tabrele, tabreled, and tabrele-mcp to $BIN_DIR"
echo "Config path: $CONFIG_DIR/tabrele.toml (existing config preserved)"
case ":${PATH}:" in
  *":${BIN_DIR}:"*) ;;
  *) echo "Note: add ${BIN_DIR} to your PATH (e.g. export PATH=\"${BIN_DIR}:\$PATH\")." ;;
esac
echo "Next: run '$BIN_DIR/tabrele doctor' and '$BIN_DIR/tabrele setup'."
