#!/usr/bin/env bash
# Build the same local Linux release archive used by CI.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TAG="${1:?Usage: bash scripts/package-release.sh vVERSION [output-directory]}"
OUT="${2:-$REPO_ROOT/dist}"
TARGET="x86_64-unknown-linux-gnu"

if [[ "$(uname -sm)" != "Linux x86_64" ]]; then
  echo "Release packaging requires Linux x86_64." >&2
  exit 1
fi

cd "$REPO_ROOT"
cargo build --release --locked --target "$TARGET" -p tabrele-cli -p tabrele-daemon -p tabrele-mcp
BUILD_DIR="${CARGO_TARGET_DIR:-target}/$TARGET/release"
VERSION="$("$BUILD_DIR/tabrele" --version)"
if [[ "$TAG" != "v${VERSION#tabrele }" ]]; then
  echo "Release tag $TAG does not match $VERSION." >&2
  exit 1
fi

PKG="tabrele-${TAG}-${TARGET}"
STAGING="$(mktemp -d)"
trap 'rm -rf "$STAGING"' EXIT
mkdir -p "$OUT" "$STAGING/$PKG/skills/tabrele"
cp "$BUILD_DIR"/{tabrele,tabreled,tabrele-mcp} LICENSE NOTICE "$STAGING/$PKG/"
cp skills/tabrele/SKILL.md "$STAGING/$PKG/skills/tabrele/SKILL.md"
strip "$STAGING/$PKG"/{tabrele,tabreled,tabrele-mcp}
tar -C "$STAGING" -czf "$OUT/$PKG.tar.gz" "$PKG"
(cd "$OUT" && sha256sum "$PKG.tar.gz" > SHA256SUMS)
