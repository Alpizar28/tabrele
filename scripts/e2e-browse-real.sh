#!/usr/bin/env bash
# End-to-end validation of TabRele (`tabreled --adapter browse` + `tabrele` CLI + `tabrele-mcp`)
# against the real pinned `anomalyco/browse v0.4.0` binary inside an isolated sandbox.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d /tmp/tabrele-real-e2e-XXXXXX)"
DAEMON_PID=""

cleanup() {
  if [[ -n "$DAEMON_PID" ]] && kill -0 "$DAEMON_PID" 2>/dev/null; then
    kill -TERM "$DAEMON_PID" 2>/dev/null || true
    wait "$DAEMON_PID" 2>/dev/null || true
  fi
  rm -rf "$TMP"
}
trap cleanup EXIT

META="$(curl -fsSL "https://registry.npmjs.org/@opencode%2fbrowse-linux-x64/0.4.0")"
TAR_URL="$(python3 -c 'import sys, json; print(json.load(sys.stdin)["dist"]["tarball"])' <<< "$META")"
INTEGRITY="$(python3 -c 'import sys, json; print(json.load(sys.stdin)["dist"]["integrity"])' <<< "$META")"
curl -fsSL "$TAR_URL" -o "$TMP/browse.tgz"
python3 - "$TMP/browse.tgz" "$INTEGRITY" <<'PY'
import sys, hashlib, base64
path, integrity = sys.argv[1], sys.argv[2]
algo, b64 = integrity.split('-', 1)
expected = base64.b64decode(b64).hex()
actual = hashlib.sha512(open(path, 'rb').read()).hexdigest()
assert actual == expected, "SHA-512 mismatch"
PY
mkdir -p "$TMP/browse-pkg"
tar -xzf "$TMP/browse.tgz" -C "$TMP/browse-pkg"
BROWSE_BIN="$(find "$TMP/browse-pkg" -type f -name browse -perm -u+x | head -n 1)"

export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$TMP/home"
export XDG_CONFIG_HOME="$TMP/xdg/config"
export XDG_DATA_HOME="$TMP/xdg/data"
export XDG_STATE_HOME="$TMP/xdg/state"
export XDG_RUNTIME_DIR="$TMP/xdg/run"
mkdir -p "$HOME" "$XDG_CONFIG_HOME/tabrele" "$XDG_DATA_HOME" "$XDG_STATE_HOME" "$XDG_RUNTIME_DIR"

cat >"$XDG_CONFIG_HOME/tabrele/tabrele.toml" <<'TOML'
[daemon]
bind_host = "127.0.0.1"
port = 19880

[upstream]
adapter = "browse"
browse_relay_port = 19995
auto_start_relay = true

[[profiles]]
alias = "work"
display_name = "Work Chrome"
tags = ["work", "email"]
policy = "allow"
preferred = true
TOML

cargo build --release --manifest-path "$REPO_ROOT/Cargo.toml" -p tabrele-cli -p tabrele-daemon -p tabrele-mcp >/dev/null
TABRELE="$REPO_ROOT/target/release/tabrele"
TABRELED="$REPO_ROOT/target/release/tabreled"
TABRELE_MCP="$REPO_ROOT/target/release/tabrele-mcp"

SOCK="$XDG_RUNTIME_DIR/tabrele/tabreled.sock"
TOK="$XDG_DATA_HOME/tabrele/daemon-token"
DB="$XDG_STATE_HOME/tabrele/state.db"

"$TABRELED" --config "$XDG_CONFIG_HOME/tabrele/tabrele.toml" --db "$DB" --socket "$SOCK" --token-file "$TOK" --adapter browse --browse-bin "$BROWSE_BIN" >"$TMP/tabreled.log" 2>&1 &
DAEMON_PID=$!

for _ in $(seq 1 50); do
  if [[ -S "$SOCK" ]] && [[ -f "$TOK" ]]; then
    break
  fi
  sleep 0.05
done

# 1. Verify CLI `connections` / `status` auto-starts isolated supervised `browse serve` on port 19995
STATUS_JSON="$("$TABRELE" --config "$XDG_CONFIG_HOME/tabrele/tabrele.toml" --socket "$SOCK" --json status)"
echo "CLI status over live BrowseAdapter: $STATUS_JSON"
echo "$STATUS_JSON" | grep -q '"adapter_name":"browse"'

# Wait briefly after first probe if needed and query again so supervised relay is confirmed reachable
STATUS_JSON2="$("$TABRELE" --config "$XDG_CONFIG_HOME/tabrele/tabrele.toml" --socket "$SOCK" --json status)"
echo "$STATUS_JSON2" | grep -q '"version":'

# 2. Verify tabrele-mcp over stdio reaches live tabreled -> BrowseAdapter
python3 - "$TABRELE_MCP" "$SOCK" "$TOK" <<'PY'
import sys, subprocess, json
mcp_bin, sock, tok = sys.argv[1], sys.argv[2], sys.argv[3]
p = subprocess.Popen(
    [mcp_bin, "--socket", sock, "--token-file", tok, "--agent-id", "live-e2e"],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
)
def rpc(obj):
    p.stdin.write(json.dumps(obj) + "\n")
    p.stdin.flush()
    return json.loads(p.stdout.readline())

rpc({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "live-e2e", "version": "1.0"}}})
p.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
p.stdin.flush()
conns = rpc({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "tabrele_connections", "arguments": {}}})
payload = json.loads(conns["result"]["content"][0]["text"])
print("MCP tabrele_connections:", json.dumps(payload))
assert payload["ok"] is True
assert payload["data"]["adapter_reachable"] is True
p.terminate()
p.wait(timeout=5)
PY

# 3. Clean SIGTERM shutdown removes socket and stops supervised browse relay
kill -TERM "$DAEMON_PID"
wait "$DAEMON_PID" || true
DAEMON_PID=""
test ! -e "$SOCK"
if curl -fsS "http://127.0.0.1:19995/version" >/dev/null 2>&1; then
  echo "Error: supervised browse relay remained running after tabreled shutdown" >&2
  exit 1
fi

echo "LIVE_BROWSE_E2E_PASSED"
