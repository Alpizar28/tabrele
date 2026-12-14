#!/usr/bin/env bash
# Reproducible synthetic multi-agent demo using MockAdapter inside an isolated temp sandbox.
# Never reads real Chrome profiles or personal files.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SANDBOX="$(mktemp -d /tmp/tabrele-demo-XXXXXX)"
DAEMON_PID=""

cleanup() {
  if [[ -n "$DAEMON_PID" ]] && kill -0 "$DAEMON_PID" 2>/dev/null; then
    kill -TERM "$DAEMON_PID" 2>/dev/null || true
    wait "$DAEMON_PID" 2>/dev/null || true
  fi
  rm -rf "$SANDBOX"
}
trap cleanup EXIT

export XDG_CONFIG_HOME="$SANDBOX/config"
export XDG_DATA_HOME="$SANDBOX/data"
export XDG_STATE_HOME="$SANDBOX/state"
export XDG_RUNTIME_DIR="$SANDBOX/runtime"
mkdir -p "$XDG_CONFIG_HOME/tabrele" "$XDG_DATA_HOME/tabrele" "$XDG_STATE_HOME/tabrele" "$XDG_RUNTIME_DIR/tabrele"
chmod 700 "$XDG_RUNTIME_DIR/tabrele"

BIN_DIR=""
for cand in "$REPO_ROOT/target/release" "$REPO_ROOT/target/debug"; do
  if [[ -x "$cand/tabreled" && -x "$cand/tabrele" && -x "$cand/tabrele-mcp" ]]; then
    BIN_DIR="$cand"
    break
  fi
done
if [[ -z "$BIN_DIR" ]]; then
  cargo build --manifest-path "$REPO_ROOT/Cargo.toml" -p tabrele-daemon -p tabrele-cli -p tabrele-mcp
  BIN_DIR="$REPO_ROOT/target/debug"
fi

CFG="$XDG_CONFIG_HOME/tabrele/tabrele.toml"
SOCK="$XDG_RUNTIME_DIR/tabrele/tabreled.sock"
TOK="$XDG_DATA_HOME/tabrele/daemon-token"
DB="$XDG_STATE_HOME/tabrele/state.db"

cp "$REPO_ROOT/examples/tabrele.example.toml" "$CFG"

echo "[1/6] Starting isolated synthetic tabreled (--adapter mock)..."
"$BIN_DIR/tabreled" --adapter mock --config "$CFG" --db "$DB" --socket "$SOCK" --token-file "$TOK" \
  >"$SANDBOX/tabreled.log" 2>&1 &
DAEMON_PID=$!

for _ in $(seq 1 50); do
  [[ -S "$SOCK" && -f "$TOK" ]] && break
  sleep 0.05
done
test -S "$SOCK"

echo "[2/6] Checking status and synthetic profile discovery..."
"$BIN_DIR/tabrele" --config "$CFG" --socket "$SOCK" status --json | python3 -c '
import json, sys
s = json.load(sys.stdin)
assert s["profiles_total"] == 4, s
assert s["profiles_connected"] == 4, s
print("  Connected profiles: " + str(s["profiles_connected"]) + "/" + str(s["profiles_total"]) + " | preferred=" + str(s["preferred_default"]) + " | duplicate_tabs=" + str(s["duplicate_tabs"]))
'

echo "[3/6] Verifying NL routing, tab reuse, quota cap (3/agent), personal deny & multi-session isolation via real tabrele-mcp stdio..."
python3 - <<PY
import json, subprocess, sys

mcp_bin = "$BIN_DIR/tabrele-mcp"
sock = "$SOCK"
tok = "$TOK"

def spawn_session(agent_id, sid):
    proc = subprocess.Popen(
        [mcp_bin, "--socket", sock, "--token-file", tok, "--agent-id", agent_id, "--session-id", sid],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
    )
    def rpc(method, params, req_id):
        proc.stdin.write(json.dumps({"jsonrpc": "2.0", "id": req_id, "method": method, "params": params}) + "\n")
        proc.stdin.flush()
        return json.loads(proc.stdout.readline())
    init = rpc("initialize", {
        "protocolVersion": "2024-11-05",
        "capabilities": {},
        "clientInfo": {"name": "demo", "version": "0.1"}
    }, 1)
    assert "result" in init, init
    proc.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
    proc.stdin.flush()
    def call(name, args, req_id):
        r = rpc("tools/call", {"name": name, "arguments": args}, req_id)
        return json.loads(r["result"]["content"][0]["text"])
    return proc, call

p1, c1 = spawn_session("opencode", "demo-sess-1")
p2, c2 = spawn_session("opencode", "demo-sess-2")
p3, c3 = spawn_session("codex", "demo-sess-3")

# 3a. Open via natural language & verify tab reuse after releasing to pool
r_open1 = c1("tabrele_open", {"url": "https://portal.corp.example.com/a", "profile": "Work Chrome"}, 2)
assert r_open1["ok"], r_open1
tab1 = r_open1["data"]["tab_id"]
assert c1("tabrele_release", {"tab_id": tab1, "close": False}, 3)["ok"]
r_reuse = c1("tabrele_open", {"url": "https://portal.corp.example.com/b", "profile": "work"}, 4)
assert r_reuse["ok"] and r_reuse["data"]["reused"] is True and r_reuse["data"]["tab_id"] == tab1, r_reuse
print(f"  Tab reuse verified: reused={r_reuse['data']['reused']} tab_id={tab1}")

# 3b. Cross-session isolation (session 2 sharing agent_id='opencode' cannot close session 1's tab)
iso = c2("tabrele_release", {"tab_id": tab1, "close": True}, 2)
assert not iso["ok"] and iso["error"]["error_code"] == "TAB_NOT_OWNED_BY_AGENT", iso
print(f"  Session isolation verified: {iso['error']['error_code']}")

# 3c. Personal profile deny + personal tab invisibility
denied = c3("tabrele_open", {"url": "https://private.example.com", "profile": "personal"}, 2)
assert not denied["ok"] and denied["error"]["error_code"] == "PROFILE_DENIED", denied
listed = c3("tabrele_tabs", {}, 3)
assert "user-personal-1" not in json.dumps(listed), listed
print(f"  Personal policy & tab protection verified: {denied['error']['error_code']}")

# 3d. Enforce per-agent quota (max 3 open tabs per agent via reuse-or-recycle)
t2 = c1("tabrele_open", {"url": "https://one.corp.example.com", "profile": "work"}, 5)["data"]["tab_id"]
t3 = c1("tabrele_open", {"url": "https://two.corp.example.com", "profile": "work"}, 6)["data"]["tab_id"]
q_hit = c1("tabrele_open", {"url": "https://three.corp.example.com", "profile": "work"}, 7)
assert q_hit["ok"] and q_hit["data"]["evicted_tabs"] == [tab1], q_hit
tabs_now = c1("tabrele_tabs", {}, 8)["data"]["total"]
assert tabs_now == 3, tabs_now
print(f"  Quota enforcement verified: capped at {tabs_now}/agent (recycled {q_hit['data']['evicted_tabs'][0]})")

# 3e. Clean session termination & compact response size
end1 = c1("tabrele_session_end", {}, 9)
assert end1["ok"] and len(end1["data"]["closed_tabs"]) == 3, end1
for p in (p1, p2, p3):
    p.terminate()
    p.wait(timeout=3)
PY

echo "[4/6] Verifying clean idle tab list after session stop..."
"$BIN_DIR/tabrele" --config "$CFG" --socket "$SOCK" tabs list --json | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert d["total"] == 0, d
print("  Active agent tabs remaining: 0 (user-personal-1 kept isolated)")
'

echo "[5/6] Printing daemon metrics after workload..."
"$BIN_DIR/tabrele" --config "$CFG" --socket "$SOCK" status --json | python3 -c '
import json, sys
s = json.load(sys.stdin)
print("  daemon_rss_kb=" + str(s.get("daemon_rss_kb")), "| agent_tabs_open=" + str(s["agent_tabs_open"]), "| duplicate_tabs=" + str(s["duplicate_tabs"]))
'

echo "[6/6] SYNTHETIC_DEMO_PASSED"
