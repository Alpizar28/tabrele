#!/usr/bin/env python3
"""
Live real-Chrome multi-profile stress and regression runner for TabRele.
Uses only an ephemeral localhost HTTP server (never touches production sites or personal tabs).
"""
import argparse
import http.server
import json
import os
import statistics
import subprocess
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

class DemoHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, format, *args):
        pass

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/form":
            body = (
                "<!doctype html><html><head><title>TabRele Form Test</title></head>"
                "<body><h1>Form Page</h1><form>"
                "<label for='q'>Query</label><input id='q' name='q' type='text' value='' />"
                "<button type='button' onclick=\"history.pushState({}, '', '/client-route');"
                "document.querySelector('h1').textContent = 'Client route';\">"
                "Change client route</button></form></body></html>"
            )
        elif path == "/spa":
            body = (
                "<!doctype html><html><head><title>TabRele SPA Target</title></head>"
                "<body><h1>SPA Route</h1><p>Navigation cleared active form state.</p></body></html>"
            )
        else:
            label = path.strip("/") or "index"
            body = (
                f"<!doctype html><html><head><title>TabRele {label}</title></head>"
                f"<body><h1>Page {label}</h1><p>Local test fixture for TabRele.</p>"
                "<a href='/page-b'>Next</a></body></html>"
            )
        data = body.encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class McpSession:
    def __init__(self, mcp_bin, agent_id, session_id):
        self.proc = subprocess.Popen(
            [mcp_bin, "--agent-id", agent_id, "--session-id", session_id],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        self.rid = 1
        self._rpc(
            "initialize",
            {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "stress-runner", "version": "0.1"},
            },
        )
        self.proc.stdin.write(
            json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"
        )
        self.proc.stdin.flush()

    def _rpc(self, method, params):
        rid = self.rid
        self.rid += 1
        msg = json.dumps({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        self.proc.stdin.write(msg + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            raise RuntimeError("MCP server closed stdout unexpectedly")
        return json.loads(line)

    def call(self, name, args):
        r = self._rpc("tools/call", {"name": name, "arguments": args})
        return json.loads(r["result"]["content"][0]["text"])

    def close(self):
        try:
            self.call("tabrele_session_end", {"force": True})
        except Exception:
            pass
        self.proc.terminate()
        self.proc.wait(timeout=3)


def percentile(values, p):
    if not values:
        return 0.0
    s = sorted(values)
    idx = min(len(s) - 1, max(0, int(round((p / 100.0) * (len(s) - 1)))))
    return s[idx]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mcp-bin", default=os.path.expanduser("~/.local/bin/tabrele-mcp"))
    parser.add_argument("--cli-bin", default=os.path.expanduser("~/.local/bin/tabrele"))
    parser.add_argument("--ops", type=int, default=100, help="number of navigation attempts")
    parser.add_argument("--profiles", required=True, help="four comma-separated profile aliases")
    parser.add_argument("--restart-daemon", action="store_true", help="restart the systemd user service after the workload")
    args = parser.parse_args()

    target_profiles = [profile.strip() for profile in args.profiles.split(",")]
    if len(target_profiles) != 4 or len(set(target_profiles)) != 4 or not all(target_profiles):
        parser.error("--profiles requires four distinct aliases")
    if args.ops < len(target_profiles):
        parser.error("--ops must allow at least one navigation per profile")
    run_id = uuid.uuid4().hex[:12]

    # Discover live connected profiles
    probe = McpSession(args.mcp_bin, "stress-probe", f"{run_id}-probe")
    conns = probe.call("tabrele_connections", {})
    probe.close()
    assert conns.get("ok") and conns["data"]["adapter_reachable"], conns

    connected_profiles = {
        connection["alias"]
        for connection in conns["data"]["connections"]
        if connection["connection"] == "connected"
        and not connection["revoked"]
        and connection["policy"] == "allow"
    }
    missing = set(target_profiles) - connected_profiles
    if missing:
        parser.exit(1, f"Profiles must be connected with allow policy: {', '.join(sorted(missing))}\n")
    print(f"LIVE_STRESS_PROFILES: {target_profiles}")

    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), DemoHandler)
    port = httpd.server_address[1]
    srv_thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    srv_thread.start()
    base = f"http://127.0.0.1:{port}"

    try:
        # 1. Active form + SPA navigation reset + cross-session force-close denial
        s_form = McpSession(args.mcp_bin, "stress-form", f"{run_id}-form")
        s_other = McpSession(args.mcp_bin, "stress-form", f"{run_id}-foreign")
        try:
            o = s_form.call("tabrele_open", {"url": f"{base}/form", "profile": target_profiles[0]})
            assert o["ok"], o
            ftab = o["data"]["tab_id"]
            insp = s_form.call("tabrele_inspect", {"tab_id": ftab})
            assert insp["ok"], insp
            fill_r = s_form.call(
                "tabrele_act",
                {"tab_id": ftab, "kind": "fill", "target": "#q", "value": "live-test"},
            )
            assert fill_r["ok"], fill_r

            # Protected against default close:
            rel_err = s_form.call("tabrele_release", {"tab_id": ftab, "close": True})
            assert not rel_err["ok"] and rel_err["error"]["error_code"] == "TAB_DIRTY_PROTECTED", rel_err

            # Foreign agent force close MUST still fail:
            foreign_err = s_other.call(
                "tabrele_release", {"tab_id": ftab, "close": True, "force": True}
            )
            assert (
                not foreign_err["ok"]
                and foreign_err["error"]["error_code"] == "TAB_NOT_OWNED_BY_AGENT"
            ), foreign_err

            spa = s_form.call("tabrele_act", {"tab_id": ftab, "kind": "click", "target": "button"})
            assert spa["ok"], spa
            route = s_form.call("tabrele_inspect", {"tab_id": ftab})
            assert route["ok"] and "Client route" in route["data"]["outline"], route
            still_dirty = s_form.call("tabrele_release", {"tab_id": ftab, "close": True})
            assert still_dirty.get("error", {}).get("error_code") == "TAB_DIRTY_PROTECTED", still_dirty

            # An explicit document navigation clears the form state.
            nav_spa = s_form.call(
                "tabrele_act", {"tab_id": ftab, "kind": "navigate", "value": f"{base}/spa"}
            )
            assert nav_spa["ok"], nav_spa
            closed_ok = s_form.call("tabrele_release", {"tab_id": ftab, "close": True})
            assert closed_ok["ok"] and closed_ok["data"]["status"] == "closed", closed_ok

            force_tab = s_form.call("tabrele_open", {"url": f"{base}/form", "profile": target_profiles[0]})
            assert force_tab["ok"], force_tab
            force_id = force_tab["data"]["tab_id"]
            filled = s_form.call("tabrele_act", {"tab_id": force_id, "kind": "fill", "target": "#q", "value": "temporary"})
            assert filled["ok"], filled
            forced = s_form.call("tabrele_release", {"tab_id": force_id, "close": True, "force": True})
            assert forced["ok"] and forced["data"]["status"] == "closed", forced
            print("FORM_DIRTY_SPA_AND_OWNED_FORCE_CLOSE_PASSED")
        finally:
            s_form.close()
            s_other.close()

        # Each concurrent session alternates between two profiles and can reuse both tabs
        # within the default per-agent and global quotas.
        workers = len(target_profiles)

        def run_worker(worker_idx):
            sess = McpSession(
                args.mcp_bin, f"stress-worker-{worker_idx}", f"{run_id}-{worker_idx}"
            )
            latencies = []
            opens = 0
            reused = 0
            failures = 0
            total_ops = 0
            attempts = 0
            try:
                cycles, remainder = divmod(args.ops, workers)
                cycles_per_worker = cycles + (worker_idx < remainder)
                for step in range(cycles_per_worker):
                    prof = target_profiles[(worker_idx + step % 2) % workers]
                    page = f"/page-{worker_idx}-{step}"
                    attempts += 1
                    t0 = time.perf_counter()
                    r_open = sess.call("tabrele_open", {"url": f"{base}{page}", "profile": prof})
                    dt = (time.perf_counter() - t0) * 1000.0
                    latencies.append(dt)
                    total_ops += 1
                    if not r_open.get("ok"):
                        failures += 1
                        print(f"open failed: {prof} {r_open.get('error', {}).get('error_code')}")
                        continue
                    opens += 1
                    if r_open["data"].get("reused"):
                        reused += 1
                    tid = r_open["data"]["tab_id"]

                    t1 = time.perf_counter()
                    r_insp = sess.call("tabrele_inspect", {"tab_id": tid, "max_items": 30})
                    latencies.append((time.perf_counter() - t1) * 1000.0)
                    total_ops += 1
                    if (
                        not r_insp.get("ok")
                        or r_insp["data"]["url"] != f"{base}{page}"
                        or f"Page {page[1:]}" not in r_insp["data"]["outline"]
                    ):
                        failures += 1
                        print(f"inspection failed or did not match: {prof} {page}")

                    # Inspect returns a clean tab to idle; the next open can reuse it.
            finally:
                sess.close()
            return {
                "latencies": latencies,
                "opens": opens,
                "reused": reused,
                "failures": failures,
                "total_ops": total_ops,
                "attempts": attempts,
            }

        t_wall0 = time.perf_counter()
        with ThreadPoolExecutor(max_workers=workers) as pool:
            results = list(pool.map(run_worker, range(workers)))
        wall_ms = (time.perf_counter() - t_wall0) * 1000.0

        all_lat = [v for r in results for v in r["latencies"]]
        total_ops = sum(r["total_ops"] for r in results)
        total_opens = sum(r["opens"] for r in results)
        total_reused = sum(r["reused"] for r in results)
        total_fail = sum(r["failures"] for r in results)
        reuse_pct = (100.0 * total_reused / total_opens) if total_opens else 0.0
        success_pct = (100.0 * (total_ops - total_fail) / total_ops) if total_ops else 0.0
        print(
            f"LIVE_STRESS: navigations={total_opens}/{args.ops} mcp_calls={total_ops} wall_ms={wall_ms:.1f} "
            f"opens={total_opens} reused={total_reused} reuse_pct={reuse_pct:.1f}% "
            f"failures={total_fail} success_pct={success_pct:.1f}% "
            f"p50_ms={statistics.median(all_lat):.2f} p95_ms={percentile(all_lat, 95):.2f}"
        )
        assert sum(r["attempts"] for r in results) == args.ops
        assert total_opens == args.ops
        assert total_fail == 0, f"Expected 0 failures in live Chrome stress, got {total_fail}"

        if not args.restart_daemon:
            return

        # 3. Daemon restart recovery time while profiles stay paired
        t_rec0 = time.perf_counter()
        subprocess.run([args.cli_bin, "service", "restart"], check=True, stdout=subprocess.DEVNULL)
        recovered_ms = None
        for _ in range(100):
            try:
                out = subprocess.check_output([args.cli_bin, "profiles", "list", "--json"], text=True, timeout=3)
                parsed = json.loads(out)
                if not isinstance(parsed, dict) or "profiles" not in parsed:
                    time.sleep(0.25)
                    continue
                online = {
                    profile["spec"]["alias"]
                    for profile in parsed["profiles"]
                    if profile["connection"] == "connected" and not profile["revoked"]
                }
                if set(target_profiles) <= online:
                    recovered_ms = (time.perf_counter() - t_rec0) * 1000.0
                    break
            except (subprocess.SubprocessError, ValueError):
                pass
            time.sleep(0.25)
        assert recovered_ms is not None, "Profiles did not reconnect within 25s after restart"
        print(f"DAEMON_RESTART_RECOVERY: recovered_ms={recovered_ms:.1f} connected={len(target_profiles)}")

    finally:
        httpd.shutdown()


if __name__ == "__main__":
    main()
