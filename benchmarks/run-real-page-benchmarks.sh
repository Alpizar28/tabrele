#!/usr/bin/env bash
# Compare one owned tab navigating and inspecting the same three loopback pages.
set -euo pipefail
if [[ $# != 1 ]]; then
  echo "Usage: $0 PAIRED_TEST_PROFILE_ALIAS" >&2
  exit 2
fi

python3 - "$1" <<'PY'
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


class Fixture(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        page = self.path.lstrip("/")
        if page not in {"first", "second", "third"}:
            self.send_error(404)
            return
        body = f"<!doctype html><title>Fixture {page}</title><h1>Fixture {page}</h1>".encode()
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
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.request_id = 0
        self.payload_bytes = 0
        self.pending = b""
        try:
            self.rpc("initialize", {
                "protocolVersion": "2024-11-05", "capabilities": {},
                "clientInfo": {"name": "tabrele-fixture-benchmark", "version": "1"},
            })
            self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
            self.payload_bytes = 0
        except BaseException:
            self.close()
            raise

    def send(self, message):
        wire = (json.dumps(message) + "\n").encode()
        self.process.stdin.write(wire)
        self.process.stdin.flush()
        self.payload_bytes += len(wire)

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

    def close(self):
        self.process.stdin.close()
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
        result = json.loads(wire)
        if result.get("isError"):
            raise RuntimeError(f"Browse {tool} returned an error")
        text = result["content"][0]["text"]
        try:
            return json.loads(text)
        except json.JSONDecodeError:
            return text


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


def measure(name, client, roots, live_chrome, step):
    stop = threading.Event()
    samples = [process_sample(roots, live_chrome)]

    def sample():
        while not stop.wait(0.05):
            samples.append(process_sample(roots, live_chrome))

    observer = threading.Thread(target=sample)
    observer.start()
    timings = []
    try:
        for index, page in enumerate(("first", "second", "third")):
            start = time.perf_counter()
            outline = step(index, f"{base}/{page}")
            if f"Fixture {page}" not in outline:
                raise RuntimeError(f"{name} failed to inspect {page}")
            timings.append(round((time.perf_counter() - start) * 1000, 2))
    finally:
        stop.set()
        observer.join()
        samples.append(process_sample(roots, live_chrome))
        beginning = samples[0][1]
        peaks = dict(beginning)
        for _, cpus, _ in samples:
            for pid, cpu in cpus.items():
                peaks[pid] = max(peaks.get(pid, 0), cpu)
        print(json.dumps({
            "implementation": name, "steps_ok": len(timings), "steps_attempted": 3,
            "step_ms": timings, "median_ms": statistics.median(timings) if timings else None,
            "baseline_rss_kib": samples[0][0], "peak_rss_kib": max(s[0] for s in samples),
            "chrome_processes_peak": max(s[2] for s in samples),
            "sampled_cpu_seconds": round(sum(cpu - beginning.get(pid, 0) for pid, cpu in peaks.items())
                                         / os.sysconf("SC_CLK_TCK"), 3),
            "payload_bytes": client.payload_bytes,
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

        measure("Playwright MCP (6 MCP calls; 1 tab, 2 reuses)", playwright,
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

        measure("Browse direct (6 HTTP tool calls; 1 tab, 2 reuses)", browse, relay_pids, True, browse_step)
    finally:
        if direct_tab is not None:
            browse.call("tabs", action="close", tab=direct_tab)

    tabrele = Stdio([binary("tabrele-mcp"), "--agent-id", "fixture-benchmark",
                    "--session-id", uuid.uuid4().hex])
    try:
        def tabrele_step(index, url):
            opened = tabrele_call(tabrele, "tabrele_open", url=url, profile=alias)
            if opened["reused"] != (index != 0):
                raise RuntimeError("TabRele did not follow the expected tab reuse pattern")
            return tabrele_call(tabrele, "tabrele_inspect", tab_id=opened["tab_id"], max_items=40)["outline"]

        measure("TabRele MCP (6 MCP calls; 1 tab, 2 reuses)", tabrele,
                [daemon_pid, tabrele.process.pid], True, tabrele_step)
    finally:
        try:
            tabrele_call(tabrele, "tabrele_session_end")
        finally:
            tabrele.close()
finally:
    fixture.shutdown()
    fixture.server_close()
PY
