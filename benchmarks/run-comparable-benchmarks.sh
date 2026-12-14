#!/usr/bin/env bash
# Reproducible comparable benchmark suite separating:
#   A) Live Process & Protocol Benchmarks:
#      1. Playwright MCP (if installed/found locally, running isolated over stdio)
#      2. anomalyco/browse v0.4.0 direct HTTP relay
#      3. TabRele (tabreled + tabrele-mcp) over live BrowseAdapter + browse serve
#   B) Simulated Orchestration Benchmarks (tabreled + MockAdapter for tab reuse & quotas)
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d /tmp/tabrele-comp-bench-XXXXXX)"
BROWSE_PID=""
DAEMON_PID=""
HTTP_PID=""

cleanup() {
  for p in "$DAEMON_PID" "$BROWSE_PID" "$HTTP_PID"; do
    if [[ -n "$p" ]] && kill -0 "$p" 2>/dev/null; then
      kill "$p" 2>/dev/null || true
      wait "$p" 2>/dev/null || true
    fi
  done
  rm -rf "$TMP"
}
trap cleanup EXIT

echo "=== System Info ==="
uname -srm
lscpu | grep -E 'Model name|CPU\(s\)' || true
free -m | head -n 2

cargo build --release --manifest-path "$REPO_ROOT/Cargo.toml" -p tabrele-cli -p tabrele-daemon -p tabrele-mcp >/dev/null
TABRELED="$REPO_ROOT/target/release/tabreled"
TABRELE_MCP="$REPO_ROOT/target/release/tabrele-mcp"

# Fetch pinned anomalyco/browse v0.4.0 cleanly
META="$(curl -fsSL "https://registry.npmjs.org/@opencode%2fbrowse-linux-x64/0.4.0")"
TAR_URL="$(python3 -c 'import sys, json; print(json.load(sys.stdin)["dist"]["tarball"])' <<< "$META")"
curl -fsSL "$TAR_URL" -o "$TMP/browse.tgz"
mkdir -p "$TMP/browse-pkg"
tar -xzf "$TMP/browse.tgz" -C "$TMP/browse-pkg"
BROWSE_BIN="$(find "$TMP/browse-pkg" -type f -name browse -perm -u+x | head -n 1)"

export XDG_CONFIG_HOME="$TMP/xdg/config"
export XDG_DATA_HOME="$TMP/xdg/data"
export XDG_STATE_HOME="$TMP/xdg/state"
export XDG_CACHE_HOME="$TMP/xdg/cache"
export XDG_RUNTIME_DIR="$TMP/xdg/run"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME" "$XDG_CACHE_HOME" "$XDG_RUNTIME_DIR"

# Start tiny local static HTTP server for deterministic Playwright navigation test
python3 - "$TMP" <<'PY' &
import http.server, socketserver, os, sys
os.chdir(sys.argv[1])
with open("index.html", "w") as f:
    f.write("<!doctype html><html><head><title>TabRele Bench</title></head><body><h1>Bench</h1><button>Go</button></body></html>")
class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args): pass
with socketserver.TCPServer(("127.0.0.1", 19977), Quiet) as httpd:
    httpd.serve_forever()
PY
HTTP_PID=$!

# 1. Playwright MCP (isolated stdio)
PW_CLI="${PLAYWRIGHT_MCP_BIN:-}"
if [[ -z "$PW_CLI" ]]; then
  PW_CLI="$(find "${XDG_DATA_HOME:-$HOME/.local/share}" -maxdepth 4 -path '*/@playwright/mcp/cli.js' 2>/dev/null | head -n 1 || true)"
fi
# Fallback lookup in ~/.local/share explicitly when XDG_DATA_HOME is sandboxed
if [[ -z "$PW_CLI" ]]; then
  PW_CLI="$(find "$HOME/.local/share" -maxdepth 6 -path '*/@playwright/mcp/cli.js' 2>/dev/null | head -n 1 || true)"
fi

if [[ -n "$PW_CLI" && -f "$PW_CLI" ]]; then
  echo "=== 1. Playwright MCP (isolated stdio) ==="
  python3 - "$PW_CLI" <<'PY' || true
import sys, subprocess, json, time

pw_cli = sys.argv[1]
t0 = time.perf_counter()
proc = subprocess.Popen(
    ["node", pw_cli, "--headless", "--isolated", "--browser", "chrome"],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
)
def rpc(obj, timeout=15):
    proc.stdin.write(json.dumps(obj) + "\n")
    proc.stdin.flush()
    line = proc.stdout.readline()
    return len(line.encode()), json.loads(line)

init_bytes, init_obj = rpc({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "bench", "version": "1.0"}}})
proc.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
proc.stdin.flush()
tools_bytes, tools_obj = rpc({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
init_ms = (time.perf_counter() - t0) * 1000.0

t_nav0 = time.perf_counter()
nav_bytes, nav_obj = rpc({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "browser_navigate", "arguments": {"url": "http://127.0.0.1:19977/index.html"}}})
nav_ms = (time.perf_counter() - t_nav0) * 1000.0

t_snap0 = time.perf_counter()
snap_bytes, snap_obj = rpc({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "browser_snapshot", "arguments": {}}})
snap_ms = (time.perf_counter() - t_snap0) * 1000.0

rss_kb = 0
try:
    with open(f"/proc/{proc.pid}/status") as f:
        for line in f:
            if line.startswith("VmRSS:"):
                rss_kb = int(line.split()[1])
except Exception:
    pass
proc.terminate()
proc.wait(timeout=5)
print(f"PLAYWRIGHT_MCP: init_ms={init_ms:.2f} rss_kb={rss_kb} tools_count={len(tools_obj['result']['tools'])} tools_list_bytes={tools_bytes} nav_ms={nav_ms:.2f} nav_resp_bytes={nav_bytes} snap_ms={snap_ms:.2f} snap_resp_bytes={snap_bytes}")
PY
else
  echo "PLAYWRIGHT_MCP: not found locally"
fi

# 2. Browse v0.4.0 direct
echo "=== 2. Browse v0.4.0 Direct ==="
export OPENCODE_BROWSER_PORT=19996
export OPENCODE_BROWSER_AUTO_UPDATE=off
T0=$(date +%s%N)
"$BROWSE_BIN" serve >"$TMP/browse.log" 2>&1 &
BROWSE_PID=$!
for _ in $(seq 1 50); do
  if curl -fsS "http://127.0.0.1:19996/version" >/dev/null 2>&1; then
    break
  fi
  sleep 0.02
done
T1=$(date +%s%N)
BROWSE_START_MS=$(( (T1 - T0) / 1000000 ))
BROWSE_RSS_KB=$(ps -o rss= -p "$BROWSE_PID" | tr -d ' ')
BROWSE_TOKEN=$(cat "$XDG_DATA_HOME/browse/relay-token")

python3 - "$BROWSE_TOKEN" "$BROWSE_START_MS" "$BROWSE_RSS_KB" <<'PY'
import sys, time, json, urllib.request, concurrent.futures

token, start_ms, rss_kb = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
def call_browse(tool, args):
    t0 = time.perf_counter()
    req = urllib.request.Request(
        "http://127.0.0.1:19996/tools/call",
        data=json.dumps({"name": tool, "arguments": args}).encode(),
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=5) as r:
        body = r.read()
        return (time.perf_counter() - t0) * 1000.0, len(body)

req_tools = urllib.request.Request(
    "http://127.0.0.1:19996/tools",
    headers={"Authorization": f"Bearer {token}", "OpenCode-Browser-Client": "opencode"},
)
with urllib.request.urlopen(req_tools, timeout=5) as r:
    tools_raw = r.read()
tools_list = json.loads(tools_raw)

lat = []
sizes = []
for _ in range(20):
    dt, sz = call_browse("status", {})
    lat.append(dt)
    sizes.append(sz)

with concurrent.futures.ThreadPoolExecutor(max_workers=10) as ex:
    t_c = time.perf_counter()
    _ = list(ex.map(lambda _: call_browse("status", {}), range(20)))
    conc_wall_ms = (time.perf_counter() - t_c) * 1000.0

lat.sort()
print(f"BROWSE_DIRECT: start_ms={start_ms} rss_kb={rss_kb} tools_count={len(tools_list)} tools_list_bytes={len(tools_raw)} status_resp_bytes={sizes[0]} p50_ms={lat[10]:.2f} p95_ms={lat[19]:.2f} conc20_wall_ms={conc_wall_ms:.2f}")
PY

curl -fsS -X POST -H "Authorization: Bearer $BROWSE_TOKEN" "http://127.0.0.1:19996/shutdown" >/dev/null
wait "$BROWSE_PID" || true
BROWSE_PID=""

# 3. TabRele over Real BrowseAdapter
echo "=== 3. TabRele over Real BrowseAdapter (v0.4.0) ==="
cat >"$TMP/tabrele.toml" <<'TOML'
[daemon]
bind_host = "127.0.0.1"
port = 19880

[quotas]
max_tabs_per_agent = 3
max_tabs_global = 10
idle_ttl_secs = 900

[upstream]
adapter = "browse"
browse_relay_port = 19995
auto_start_relay = true

[[profiles]]
alias = "work"
display_name = "Work Chrome"
tags = ["work", "email"]
adapter_browser_id = "chrome-work"
policy = "allow"
preferred = true
TOML

SOCK="$XDG_RUNTIME_DIR/tabrele/tabreled.sock"
TOK="$XDG_DATA_HOME/tabrele/daemon-token"
DB="$XDG_STATE_HOME/tabrele/state.db"

D0=$(date +%s%N)
"$TABRELED" --config "$TMP/tabrele.toml" --db "$DB" --socket "$SOCK" --token-file "$TOK" --adapter browse --browse-bin "$BROWSE_BIN" >"$TMP/daemon-browse.log" 2>&1 &
DAEMON_PID=$!
for _ in $(seq 1 50); do
  if [[ -S "$SOCK" ]] && [[ -f "$TOK" ]]; then
    break
  fi
  sleep 0.02
done
D1=$(date +%s%N)
DAEMON_START_MS=$(( (D1 - D0) / 1000000 ))
DAEMON_RSS_KB=$(ps -o rss= -p "$DAEMON_PID" | tr -d ' ')
RELAY_PID=$(pgrep -f "$BROWSE_BIN serve" | tail -n 1 || true)
RELAY_RSS_KB=0
if [[ -n "$RELAY_PID" ]]; then
  RELAY_RSS_KB=$(ps -o rss= -p "$RELAY_PID" | tr -d ' ')
fi

python3 - "$SOCK" "$TOK" "$TABRELE_MCP" "$DAEMON_START_MS" "$DAEMON_RSS_KB" "$RELAY_RSS_KB" <<'PY'
import sys, socket, json, time, subprocess, concurrent.futures

sock_path, tok_path, mcp_bin, start_ms, daemon_rss, relay_rss = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4]), int(sys.argv[5]), int(sys.argv[6])
token = open(tok_path).read().strip()

def ipc_call(agent, sess, method, params):
    t0 = time.perf_counter()
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.connect(sock_path)
    req = json.dumps({"id": "b", "token": token, "agent_id": agent, "session_id": sess, "method": method, "params": params}) + "\n"
    s.sendall(req.encode())
    buf = b""
    while not buf.endswith(b"\n"):
        chunk = s.recv(4096)
        if not chunk:
            break
        buf += chunk
    s.close()
    return (time.perf_counter() - t0) * 1000.0, len(buf), json.loads(buf.decode())

lat = []
sizes = []
for _ in range(20):
    dt, sz, r = ipc_call("bench", "s1", "status", {})
    assert r["ok"]
    lat.append(dt)
    sizes.append(sz)

with concurrent.futures.ThreadPoolExecutor(max_workers=10) as ex:
    t_c = time.perf_counter()
    _ = list(ex.map(lambda i: ipc_call(f"conc-{i%3}", f"s-{i%3}", "status", {}), range(20)))
    conc_wall_ms = (time.perf_counter() - t_c) * 1000.0

proc = subprocess.Popen(
    [mcp_bin, "--socket", sock_path, "--token-file", tok_path, "--agent-id", "opencode", "--session-id", "s-mcp"],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
)
def mcp_rpc(obj):
    proc.stdin.write(json.dumps(obj) + "\n")
    proc.stdin.flush()
    line = proc.stdout.readline()
    return len(line.encode()), json.loads(line)

mcp_rpc({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "bench", "version": "1.0"}}})
proc.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
proc.stdin.flush()
tools_bytes, tools_obj = mcp_rpc({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
t_res0 = time.perf_counter()
res_bytes, _ = mcp_rpc({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "tabrele_resolve", "arguments": {"query": "work"}}})
res_ms = (time.perf_counter() - t_res0) * 1000.0
t_conn0 = time.perf_counter()
conn_bytes, _ = mcp_rpc({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "tabrele_connections", "arguments": {}}})
conn_ms = (time.perf_counter() - t_conn0) * 1000.0

mcp_rss = 0
with open(f"/proc/{proc.pid}/status") as f:
    for line in f:
        if line.startswith("VmRSS:"):
            mcp_rss = int(line.split()[1])
proc.terminate()
proc.wait(timeout=5)
lat.sort()
print(f"TABRELE_OVER_REAL_BROWSE: start_ms={start_ms} daemon_rss_kb={daemon_rss} relay_rss_kb={relay_rss} mcp_rss_kb={mcp_rss} total_rss_kb={daemon_rss+relay_rss+mcp_rss} tools_count={len(tools_obj['result']['tools'])} tools_list_bytes={tools_bytes} status_resp_bytes={sizes[0]} p50_ms={lat[10]:.2f} p95_ms={lat[19]:.2f} resolve_ms={res_ms:.2f} resolve_bytes={res_bytes} connections_ms={conn_ms:.2f} connections_bytes={conn_bytes} conc20_wall_ms={conc_wall_ms:.2f}")
PY

kill -TERM "$DAEMON_PID"
wait "$DAEMON_PID" || true
DAEMON_PID=""

# 4. Simulated MockAdapter orchestration (reuse & quotas)
echo "=== 4. Simulated TabRele Orchestration (MockAdapter) ==="
SOCK_M="$XDG_RUNTIME_DIR/tabrele/mock.sock"
TOK_M="$XDG_DATA_HOME/tabrele/mock-token"
DB_M="$XDG_STATE_HOME/tabrele/mock.db"
"$TABRELED" --config "$TMP/tabrele.toml" --db "$DB_M" --socket "$SOCK_M" --token-file "$TOK_M" --adapter mock >"$TMP/daemon-mock.log" 2>&1 &
DAEMON_PID=$!
for _ in $(seq 1 50); do
  if [[ -S "$SOCK_M" ]] && [[ -f "$TOK_M" ]]; then
    break
  fi
  sleep 0.02
done
python3 - "$SOCK_M" "$TOK_M" <<'PY'
import sys, socket, json, time
sock_path, tok_path = sys.argv[1], sys.argv[2]
token = open(tok_path).read().strip()
def ipc_call(method, params):
    t0 = time.perf_counter()
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.connect(sock_path)
    s.sendall((json.dumps({"id": "m", "token": token, "agent_id": "bench", "session_id": "s1", "method": method, "params": params}) + "\n").encode())
    buf = b""
    while not buf.endswith(b"\n"):
        buf += s.recv(4096)
    s.close()
    return (time.perf_counter() - t0) * 1000.0, json.loads(buf.decode())

reused = 0
lat = []
for i in range(10):
    dt, r = ipc_call("tabs.open", {"url": f"https://svc{i%2}.example.com/step{i}", "profile": "work"})
    assert r["ok"], r
    lat.append(dt)
    if r["result"].get("reused"):
        reused += 1
_, tabs_r = ipc_call("tabs.list", {})
lat.sort()
print(f"TABRELE_SIMULATED_REUSE: requests=10 origins=2 open_tabs={tabs_r['result']['total']} reuse_pct={reused*10.0:.1f}% p50_ms={lat[5]:.2f} p95_ms={lat[9]:.2f}")
PY
kill -TERM "$DAEMON_PID"
wait "$DAEMON_PID" || true
DAEMON_PID=""
