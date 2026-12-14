#!/usr/bin/env bash
# Reproducible isolated validation script for pinned upstream anomalyco/browse v0.4.0.
# Runs strictly inside a temporary XDG sandbox on a dedicated test port (19997)
# and never modifies existing user Chrome profiles or personal MCP configurations.
set -euo pipefail

PINNED_VERSION="0.4.0"
PORT="${TABRELE_VALIDATE_PORT:-19997}"
BROWSE_BIN="${1:-${TABRELE_BROWSE_BIN:-}}"

TMP_DIR="$(mktemp -d /tmp/tabrele-browse-validate-XXXXXX)"
RELAY_PID=""

cleanup() {
  if [[ -n "$RELAY_PID" ]] && kill -0 "$RELAY_PID" 2>/dev/null; then
    kill "$RELAY_PID" 2>/dev/null || true
    wait "$RELAY_PID" 2>/dev/null || true
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

if [[ -z "$BROWSE_BIN" ]]; then
  echo "Downloading @opencode/browse-linux-x64@${PINNED_VERSION} into $TMP_DIR ..."
  META="$(curl -fsSL "https://registry.npmjs.org/@opencode%2fbrowse-linux-x64/${PINNED_VERSION}")"
  TAR_URL="$(python3 -c 'import sys, json; print(json.load(sys.stdin)["dist"]["tarball"])' <<< "$META")"
  INTEGRITY="$(python3 -c 'import sys, json; print(json.load(sys.stdin)["dist"]["integrity"])' <<< "$META")"
  curl -fsSL "$TAR_URL" -o "$TMP_DIR/browse.tgz"
  python3 - "$TMP_DIR/browse.tgz" "$INTEGRITY" <<'PY'
import sys, hashlib, base64
path, integrity = sys.argv[1], sys.argv[2]
algo, b64 = integrity.split('-', 1)
assert algo == 'sha512'
expected = base64.b64decode(b64).hex()
with open(path, 'rb') as f:
    actual = hashlib.sha512(f.read()).hexdigest()
assert actual == expected, f"SHA-512 mismatch: {actual} != {expected}"
print("SHA-512 verified")
PY
  tar -xzf "$TMP_DIR/browse.tgz" -C "$TMP_DIR"
  BROWSE_BIN="$(find "$TMP_DIR/package" -type f -name browse -perm -u+x | head -n 1)"
fi

if [[ ! -x "$BROWSE_BIN" ]]; then
  echo "Error: executable browse binary not found" >&2
  exit 1
fi

export XDG_CONFIG_HOME="$TMP_DIR/xdg/config"
export XDG_DATA_HOME="$TMP_DIR/xdg/data"
export XDG_STATE_HOME="$TMP_DIR/xdg/state"
export XDG_CACHE_HOME="$TMP_DIR/xdg/cache"
export OPENCODE_BROWSER_PORT="$PORT"
export OPENCODE_BROWSER_AUTO_UPDATE="off"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME" "$XDG_CACHE_HOME"

echo "Binary version: $("$BROWSE_BIN" --version)"

"$BROWSE_BIN" serve >"$TMP_DIR/relay.log" 2>&1 &
RELAY_PID=$!

for _ in $(seq 1 40); do
  if curl -fsS "http://127.0.0.1:${PORT}/version" >/dev/null 2>&1; then
    break
  fi
  sleep 0.1
done

VERSION_JSON="$(curl -fsS "http://127.0.0.1:${PORT}/version")"
echo "/version => $VERSION_JSON"

TOKEN="$(cat "$XDG_DATA_HOME/browse/relay-token")"
NO_AUTH_CODE="$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:${PORT}/tools")"
CROSS_SITE_CODE="$(curl -s -o /dev/null -w "%{http_code}" -H "Sec-Fetch-Site: cross-site" -H "Authorization: Bearer ${TOKEN}" "http://127.0.0.1:${PORT}/tools")"
AUTH_CODE="$(curl -s -o /dev/null -w "%{http_code}" -H "Authorization: Bearer ${TOKEN}" "http://127.0.0.1:${PORT}/tools")"

echo "Auth check: no-token=$NO_AUTH_CODE cross-site=$CROSS_SITE_CODE valid=$AUTH_CODE"
test "$NO_AUTH_CODE" = "401"
test "$CROSS_SITE_CODE" = "403"
test "$AUTH_CODE" = "200"

curl -fsS -X POST -H "Authorization: Bearer ${TOKEN}" "http://127.0.0.1:${PORT}/shutdown" >/dev/null
wait "$RELAY_PID" || true
RELAY_PID=""
echo "Isolated upstream browse v${PINNED_VERSION} validation passed."
