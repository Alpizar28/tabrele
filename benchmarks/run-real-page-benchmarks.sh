#!/usr/bin/env bash
# Compare identical 3-page navigation + inspection workflows across Playwright MCP,
# direct Browse v0.4.0, TabRele standard (open+inspect), and TabRele compound (open inspect=true).
set -euo pipefail
if [[ $# != 1 ]]; then
  echo "Usage: $0 PAIRED_TEST_PROFILE_ALIAS" >&2
  exit 2
fi

PY_RUNNER=(python3)
if command -v uv >/dev/null 2>&1; then
  PY_RUNNER=(uv run --quiet --with tiktoken python3)
fi

"${PY_RUNNER[@]}" - "$1" <<'PY'
import http.server
import json
import os
import pathlib
import select
import statistics
import subprocess
import sys
import threading
import time
import urllib.parse
import urllib.request
import uuid

try:
    import tiktoken
    _O200K = tiktoken.get_encoding("o200k_base")
    _CL100K = tiktoken.get_encoding("cl100k_base")
    TOKEN_MODE = "tiktoken_exact"
except Exception:
    _O200K = None
    _CL100K = None
    TOKEN_MODE = "heuristic_bytes_div_4"


def count_tokens(text):
    if _O200K is not None and _CL100K is not None:
        return {
            "o200k_base": len(_O200K.encode(text)),
            "cl100k_base": len(_CL100K.encode(text)),
        }
    est = max(1, (len(text.encode("utf-8")) + 3) // 4) if text else 0
    return {"o200k_base": est, "cl100k_base": est}


class Fixture(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        page = self.path.lstrip("/")
        if page not in {"first", "second", "third"}:
            self.send_error(404)
            return
        body = (
            f"<!doctype html><html><head><title>Fixture {page}</title></head>"
            f"<body><h1>Fixture {page}</h1><p>Benchmark page {page}.</p>"
            f"<a href='/next-{page}'>Continue</a></body></html>"
        ).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def binary(name):
    bin_dir = os.environ.get("TABRELE_BIN_DIR")
    return os.path.join(bin_dir, name) if bin_dir else name


class Stdio:
    def __init__(self, command):
        self.process = subprocess.Popen(
            command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL
        )
        self.request_id = 0
        self.payload_bytes = 0
        self.wire_chunks = []
        self.pending = b""
        try:
            self.rpc("initialize", {
                "protocolVersion": "2024-11-05", "capabilities": {},
                "clientInfo": {"name": "tabrele-fixture-benchmark", "version": "1"},
            })
            self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
            tools_res = self.rpc("tools/list", {})
            self.tool_count = len(tools_res.get("tools", []))
            schema_json = json.dumps(tools_res)
            self.schema_bytes = len(schema_json.encode("utf-8"))
            self.schema_tokens = count_tokens(schema_json)
            self.reset_task_counters()
        except BaseException:
            self.close()
            raise

    def reset_task_counters(self):
        self.payload_bytes = 0
        self.wire_chunks = []

    def send(self, message):
        wire = (json.dumps(message) + "\n").encode()
        self.process.stdin.write(wire)
        self.process.stdin.flush()
        self.payload_bytes += len(wire)
        self.wire_chunks.append(wire.decode("utf-8"))

    def rpc(self, method, params):
        self.request_id += 1
        self.send({"jsonrpc": "2.0", "id": self.request_id, "method": method, "params": params})
        deadline = time.monotonic() + 30
        while True:
            while b"\n" not in self.pending:
                remaining = deadline - time.monotonic()
                if remaining <= 0 or not select.select([self.process.stdout], [], [], remaining)[0]:
                    raise RuntimeError(f"MCP timed out during {method}")
                chunk = os.read(self.process.stdout.fileno(), 65536)
                if not chunk:
                    raise RuntimeError(f"MCP exited during {method}")
                self.pending += chunk
            line, self.pending = self.pending.split(b"\n", 1)
            self.payload_bytes += len(line) + 1
            text = (line + b"\n").decode("utf-8")
            self.wire_chunks.append(text)
            response = json.loads(line)
            if response.get("id") == self.request_id:
                if "result" not in response:
                    raise RuntimeError(f"MCP {method} failed: {response.get('error', {}).get('code')}")
                return response["result"]

    def call(self, tool, **args):
        result = self.rpc("tools/call", {"name": tool, "arguments": args})
        if result.get("isError"):
            raise RuntimeError(f"{tool} returned an MCP tool error")
        return result

    def task_tokens(self):
        return count_tokens("".join(self.wire_chunks))

    def close(self):
        try:
            self.process.stdin.close()
        except Exception:
            pass
        try:
            self.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()


def tabrele_call(client, tool, **args):
    result = json.loads(client.call(tool, **args)["content"][0]["text"])
    if not result.get("ok"):
        raise RuntimeError(f"{tool}: {result.get('error', {}).get('error_code', 'unknown error')}")
    return result["data"]


class Browse:
    def __init__(self, relay_url, token_file):
        url = urllib.parse.urlsplit(relay_url)
        if url.scheme != "http" or url.hostname != "127.0.0.1" or not url.port or url.netloc != f"127.0.0.1:{url.port}":
            raise ValueError("The Browse relay must be a loopback HTTP endpoint")
        self.url = f"{url.scheme}://{url.netloc}/tools/call"
        self.token = token_file.read_text().strip()
        self.payload_bytes = 0
        self.wire_chunks = []
        self.tool_count = None
        self.schema_bytes = None
        self.schema_tokens = None

    def call(self, tool, **args):
        body = json.dumps({"name": tool, "arguments": args}).encode()
        request = urllib.request.Request(self.url, data=body, headers={
            "Authorization": f"Bearer {self.token}",
            "Content-Type": "application/json",
            "OpenCode-Browser-Client": "opencode",
        })
        with urllib.request.urlopen(request, timeout=20) as response:
            wire = response.read()
        self.payload_bytes += len(body) + len(wire)
        self.wire_chunks.append(body.decode("utf-8"))
        self.wire_chunks.append(wire.decode("utf-8"))
        result = json.loads(wire)
        if result.get("isError"):
            raise RuntimeError(f"Browse {tool} returned an error")
        text = result["content"][0]["text"]
        try:
            return json.loads(text)
        except json.JSONDecodeError:
            return text

    def task_tokens(self):
        return count_tokens("".join(self.wire_chunks))


def process_sample(roots, live_chrome):
    rows = subprocess.check_output(
        ["ps", "-u", str(os.getuid()), "-o", "pid=,ppid=,rss=,comm="], text=True
    ).splitlines()
    processes = [row.split(maxsplit=3) for row in rows]
    ids = {str(pid) for pid in roots}
    if live_chrome:
        ids.update(pid for pid, _, _, command in processes if command == "chrome")
    while True:
        descendants = {pid for pid, parent, _, _ in processes if parent in ids}
        if descendants <= ids:
            break
        ids.update(descendants)
    included = [row for row in processes if row[0] in ids]
    cpu_ticks = {}
    for pid, _, _, _ in included:
        try:
            fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
            cpu_ticks[pid] = int(fields[11]) + int(fields[12])
        except FileNotFoundError:
            continue
    return (
        sum(int(rss) for _, _, rss, _ in included),
        cpu_ticks,
        sum(command == "chrome" for _, _, _, command in included),
    )


def measure(name, calls_count, client, roots, live_chrome, step):
    stop = threading.Event()
    samples = [process_sample(roots, live_chrome)]

    def sample():
        while not stop.wait(0.05):
            samples.append(process_sample(roots, live_chrome))

    observer = threading.Thread(target=sample)
    observer.start()
    timings = []
    t_all = time.perf_counter()
    try:
        for index, page in enumerate(("first", "second", "third")):
            start = time.perf_counter()
            outline = step(index, f"{base}/{page}")
            if f"Fixture {page}" not in outline:
                raise RuntimeError(f"{name} failed to inspect {page}")
            timings.append(round((time.perf_counter() - start) * 1000, 2))
    finally:
        total_ms = round((time.perf_counter() - t_all) * 1000, 2)
        stop.set()
        observer.join()
        samples.append(process_sample(roots, live_chrome))
        beginning = samples[0][1]
        peaks = dict(beginning)
        for _, cpus, _ in samples:
            for pid, cpu in cpus.items():
                peaks[pid] = max(peaks.get(pid, 0), cpu)
        task_tok = client.task_tokens()
        schema_tok = client.schema_tokens
        total_tok = (
            {
                "o200k_base": schema_tok["o200k_base"] + task_tok["o200k_base"],
                "cl100k_base": schema_tok["cl100k_base"] + task_tok["cl100k_base"],
            }
            if schema_tok is not None
            else None
        )
        print(json.dumps({
            "implementation": name,
            "calls": calls_count,
            "steps_ok": len(timings),
            "steps_attempted": 3,
            "wall_ms": total_ms,
            "step_ms": timings,
            "median_ms": statistics.median(timings) if timings else None,
            "baseline_rss_kib": samples[0][0],
            "peak_rss_kib": max(s[0] for s in samples),
            "chrome_processes_peak": max(s[2] for s in samples),
            "sampled_cpu_seconds": round(
                sum(cpu - beginning.get(pid, 0) for pid, cpu in peaks.items())
                / os.sysconf("SC_CLK_TCK"),
                3,
            ),
            "token_measurement": TOKEN_MODE,
            "tools_count": client.tool_count,
            "schema_bytes": client.schema_bytes,
            "schema_tokens": schema_tok,
            "task_bytes": client.payload_bytes,
            "task_tokens": task_tok,
            "total_session_bytes": (client.schema_bytes + client.payload_bytes)
            if client.schema_bytes is not None
            else client.payload_bytes,
            "total_session_tokens": total_tok,
        }), flush=True)


alias = sys.argv[1]
profiles = json.loads(subprocess.check_output([binary("tabrele"), "profiles", "list", "--json"]))["profiles"]
profile = next((profile for profile in profiles if profile["spec"]["alias"] == alias), None)
if not profile or profile["connection"] != "connected" or profile["revoked"] or profile["spec"]["policy"] != "allow":
    raise SystemExit("Select a connected test profile with allow policy.")

fixture = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
threading.Thread(target=fixture.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{fixture.server_port}"

try:
    playwright = Stdio(["npx", "-y", "@playwright/mcp@0.0.87", "--headless", "--isolated"])
    try:
        def playwright_step(index, url):
            playwright.call("browser_navigate", url=url)
            return json.dumps(playwright.call("browser_snapshot"))

        measure("Playwright MCP (6 MCP calls; 1 tab, 2 reuses)", 6, playwright,
                [playwright.process.pid], False, playwright_step)
    finally:
        playwright.close()

    daemon_pid = int(subprocess.check_output(
        ["systemctl", "--user", "show", "--property=MainPID", "--value", "tabreled.service"]
    ))
    if daemon_pid <= 0:
        raise RuntimeError("The benchmark expects the local TabRele user service to be running.")
    children = pathlib.Path(f"/proc/{daemon_pid}/task")
    relay_pids = {int(pid) for task in children.iterdir()
                  for pid in (task / "children").read_text().split()}
    data = pathlib.Path(os.environ.get("XDG_DATA_HOME") or pathlib.Path.home() / ".local/share")
    browse = Browse(
        os.environ.get("TABRELE_BENCH_RELAY_URL", "http://127.0.0.1:19989"),
        data / "tabrele/browse-relay/data/browse/relay-token",
    )
    direct_tab = None
    try:
        def browse_step(index, url):
            global direct_tab
            if index == 0:
                opened = browse.call("tabs", action="new", browser=profile["spec"]["adapter_browser_id"], url=url)
                direct_tab = opened["tab"]
            else:
                browse.call("navigate", tab=direct_tab, url=url)
            return json.dumps(browse.call("snapshot", tab=direct_tab, maxItems=40))

        measure("Browse direct (6 HTTP tool calls; 1 tab, 2 reuses)", 6, browse, relay_pids, True, browse_step)
    finally:
        if direct_tab is not None:
            browse.call("tabs", action="close", tab=direct_tab)

    tabrele_std = Stdio([binary("tabrele-mcp"), "--agent-id", "fixture-benchmark-std",
                         "--session-id", uuid.uuid4().hex])
    try:
        def tabrele_std_step(index, url):
            opened = tabrele_call(tabrele_std, "tabrele_open", url=url, profile=alias)
            if opened["reused"] != (index != 0):
                raise RuntimeError("TabRele did not follow the expected tab reuse pattern")
            return tabrele_call(tabrele_std, "tabrele_inspect", tab_id=opened["tab_id"], max_items=40)["outline"]

        measure("TabRele MCP standard (6 MCP calls: open + inspect x3; 1 tab, 2 reuses)", 6,
                tabrele_std, [daemon_pid, tabrele_std.process.pid], True, tabrele_std_step)
    finally:
        try:
            tabrele_call(tabrele_std, "tabrele_session_end")
        finally:
            tabrele_std.close()

    tabrele_cmp = Stdio([binary("tabrele-mcp"), "--agent-id", "fixture-benchmark-compound",
                         "--session-id", uuid.uuid4().hex])
    try:
        def tabrele_cmp_step(index, url):
            opened = tabrele_call(
                tabrele_cmp, "tabrele_open", url=url, profile=alias, inspect=True, max_items=40
            )
            if opened["reused"] != (index != 0):
                raise RuntimeError("TabRele compound mode did not follow the expected tab reuse pattern")
            return opened["outline"]

        measure("TabRele MCP compound (3 MCP calls: open(inspect=true) x3; 1 tab, 2 reuses)", 3,
                tabrele_cmp, [daemon_pid, tabrele_cmp.process.pid], True, tabrele_cmp_step)
    finally:
        try:
            tabrele_call(tabrele_cmp, "tabrele_session_end")
        finally:
            tabrele_cmp.close()
finally:
    fixture.shutdown()
    fixture.server_close()
PY
