#!/usr/bin/env bash
# Reproducible live benchmark suite comparing:
#   1) anomalyco/browse v0.4.0 direct HTTP relay
#   2) TabRele (tabreled + tabrele-mcp) over BrowseAdapter / MockAdapter
#   3) Playwright MCP (checked for availability; skipped transparently if absent)
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d /tmp/tabrele-bench-XXXXXX)"
BROWSE_PID=""
DAEMON_PID=""

cleanup() {
  for p in "$DAEMON_PID" "$BROWSE_PID"; do
    if [[ -n "$p" ]] && kill -0 "$p" 2>/dev/null; then
      kill "$p" 2>/dev/null || true
      wait "$p" 2>/dev/null || true
    fi
  done
  rm -rf "$TMP"
}
trap cleanup EXIT

echo "=== Environment ==="
uname -srm
lscpu | grep -E 'Model name|CPU\(s\)' || true
free -m | head -n 2

# 1. Build release binaries
cargo build --release --manifest-path "$REPO_ROOT/Cargo.toml" -p tabrele-cli -p tabrele-daemon -p tabrele-mcp >/dev/null
TABRELED="$REPO_ROOT/target/release/tabreled"
TABRELE_MCP="$REPO_ROOT/target/release/tabrele-mcp"

# 2. Fetch pinned anomalyco/browse v0.4.0 in sandbox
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
export OPENCODE_BROWSER_PORT=19996
export OPENCODE_BROWSER_AUTO_UPDATE=off
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME" "$XDG_CACHE_HOME"

# 3. Benchmark Browse v0.4.0 direct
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

# Measure /tools payload size for OpenCode vs Cursor
req_tools = urllib.request.Request(
    "http://127.0.0.1:19996/tools",
    headers={"Authorization": f"Bearer {token}", "OpenCode-Browser-Client": "opencode"},
)
with urllib.request.urlopen(req_tools, timeout=5) as r:
    tools_bytes = len(r.read())

latencies = []
resp_sizes = []
for _ in range(20):
    dt, sz = call_browse("status", {})
    latencies.append(dt)
    resp_sizes.append(sz)

with concurrent.futures.ThreadPoolExecutor(max_workers=10) as ex:
    t_conc = time.perf_counter()
    conc_res = list(ex.map(lambda _: call_browse("status", {}), range(20)))
    conc_wall_ms = (time.perf_counter() - t_conc) * 1000.0

latencies.sort()
p50 = latencies[len(latencies)//2]
p95 = latencies[int(len(latencies)*0.95)]
print(f"BROWSE_DIRECT: start_ms={start_ms} rss_kb={rss_kb} tools_list_bytes={tools_bytes} status_resp_bytes={resp_sizes[0]} p50_ms={p50:.2f} p95_ms={p95:.2f} conc20_wall_ms={conc_wall_ms:.2f}")
PY

curl -fsS -X POST -H "Authorization: Bearer $BROWSE_TOKEN" "http://127.0.0.1:19996/shutdown" >/dev/null
wait "$BROWSE_PID" || true
BROWSE_PID=""

# 4. Benchmark TabRele (tabreled + tabrele-mcp)
cat >"$TMP/tabrele.toml" <<'TOML'
[daemon]
bind_host = "127.0.0.1"
port = 19880

[quotas]
max_tabs_per_agent = 3
max_tabs_global = 10
idle_ttl_secs = 900

[[profiles]]
alias = "work"
display_name = "Work Chrome"
tags = ["work", "email"]
adapter_browser_id = "chrome-work"
policy = "allow"
preferred = true

[[routing]]
pattern = "*.corp.example.com"
profile = "work"
TOML

SOCK="$TMP/tabreled.sock"
TOK="$TMP/daemon-token"
DB="$TMP/state.db"

D0=$(date +%s%N)
"$TABRELED" --config "$TMP/tabrele.toml" --db "$DB" --socket "$SOCK" --token-file "$TOK" --adapter mock >"$TMP/daemon.log" 2>&1 &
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

python3 - "$SOCK" "$TOK" "$TABRELE_MCP" "$DAEMON_START_MS" "$DAEMON_RSS_KB" <<'PY'
import sys, socket, json, time, subprocess, concurrent.futures

sock_path, tok_path, mcp_bin, start_ms, rss_kb = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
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
    dt = (time.perf_counter() - t0) * 1000.0
    return dt, len(buf), json.loads(buf.decode())

# Repetitive task benchmark: 10 opens across 2 origins -> measures tab reuse % and calls saved
reused = 0
lat = []
for i in range(10):
    url = f"https://app{i % 2}.corp.example.com/step{i}"
    dt, _, r = ipc_call("bench-agent", "bench-s1", "tabs.open", {"url": url})
    lat.append(dt)
    if r["result"].get("reused"):
        reused += 1

_, tabs_bytes, tabs_resp = ipc_call("bench-agent", "bench-s1", "tabs.list", {})
open_tabs = tabs_resp["result"]["total"]

with concurrent.futures.ThreadPoolExecutor(max_workers=10) as ex:
    t_conc = time.perf_counter()
    _ = list(ex.map(lambda i: ipc_call(f"conc-{i%3}", f"s-{i%3}", "status", {}), range(20)))
    conc_wall_ms = (time.perf_counter() - t_conc) * 1000.0

# MCP tools/list + single composite tabrele_open payload size
proc = subprocess.Popen(
    [mcp_bin, "--socket", sock_path, "--token-file", tok_path, "--agent-id", "mcp-bench", "--session-id", "s-mcp"],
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
open_bytes, _ = mcp_rpc({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "tabrele_open", "arguments": {"url": "https://portal.corp.example.com"}}})
mcp_rss_kb = 0
try:
    with open(f"/proc/{proc.pid}/status") as f:
        for line in f:
            if line.startswith("VmRSS:"):
                mcp_rss_kb = int(line.split()[1])
except Exception:
    pass
proc.terminate()
proc.wait(timeout=5)

lat.sort()
p50 = lat[len(lat)//2]
p95 = lat[int(len(lat)*0.95)]
reuse_pct = (reused / 10.0) * 100.0
print(f"TABRELE_OVER_MOCK: start_ms={start_ms} daemon_rss_kb={rss_kb} mcp_rss_kb={mcp_rss_kb} mcp_tools_count={len(tools_obj['result']['tools'])} mcp_tools_bytes={tools_bytes} open_resp_bytes={open_bytes} open_tabs={open_tabs} reuse_pct={reuse_pct:.1f}% p50_ms={p50:.2f} p95_ms={p95:.2f} conc20_wall_ms={conc_wall_ms:.2f}")
PY

echo "=== Playwright MCP availability ==="
if command -v playwright-mcp >/dev/null 2>&1; then
  echo "playwright-mcp: available"
else
  echo "playwright-mcp: not installed locally (skipped without fabricating data)"
fi
