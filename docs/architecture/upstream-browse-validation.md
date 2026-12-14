# Upstream Technical Validation: `anomalyco/browse`

- **Repository:** `https://github.com/anomalyco/browse`
- **License:** MIT (`Copyright (c) 2025 opencode`)
- **Pinned Reference Version:** `v0.4.0` (published 2026-12-12, commit `196ff200874e29f9b571d7ccef8b7d2e37bea760`, tag `9f66c2429fec`)
- **Latest `dev` Commit Inspected:** `c36a3ed18e603d644bb3e9fc4b24d7fcd84678d8` (2026-12-13)
- **Validation Date:** 2026-12-13

## 1. Upstream Architecture & Strengths (What We Reuse)

Inspecting `rust/PLAN.md`, `rust/crates/browse-relay/`, `rust/crates/browse/`, and `src/` confirmed that `anomalyco/browse` already solves the hardest low-level browser-driving problems:

- **Native Rust relay + MV3 extension:** `browse-core`, `browse-cdp`, `browse-bidi`, `browse-relay`, `browse-page`, `browse-capture`, `browse-script`, and `browse` CLI/MCP proxy.
- **Stealth CDP:** Avoids `Runtime.enable` and `Console.enable` by default, executes page logic in `Page.createIsolatedWorld` isolated worlds, and provides curved/paced human-like input.
- **Real authenticated Chrome profiles:** Pairs via one-time ECDH code (`opencode-browser-pairing-v3`) with per-browser keys without relaunching Chrome or stripping user cookies.
- **Personal tab protection & handoff:** Distinguishes `Owner::Agent` tabs from toolbar-lent `Owner::User` tabs and renders an interactive handoff card for logins, 2FA, and captchas.
- **Local HTTP relay API:** Exposes `GET /version`, `GET /tools`, `GET /instructions`, `POST /tools/call`, and `POST /shutdown` protected by a local `relay-token` and `Sec-Fetch-Site` checks.

## 2. Verified Gaps vs. TabRele Requirements

Evidence from `rust/PLAN.md`, `rust/crates/browse-relay/src/relay.rs`, and open upstream issues confirms why a control plane on top of `browse` is required:

| Requirement | Upstream `browse` (`v0.4.0`) Status | Evidence |
|---|---|---|
| Persistent profile aliases & NL matching | Missing (uses auto-slugs / Labs profile names) | `relay.rs`, README Labs section |
| Domain-to-profile routing | Missing | Open issue `#478` (*Route a site to a browser profile*) |
| Preferred default auto-restore on reconnect | Missing (sticks with fallback order) | Open issue `#555` (*restore preferred browser after reconnect*), PR `#562` |
| Caller/agent identity & concurrent isolation | Explicitly omitted | `rust/PLAN.md`: *"No caller identity is needed... the MCP proxy is a dumb pipe"* |
| Strict per-agent & global tab quotas | Missing (only idle TTL close) | `tabs.rs`, `relay.rs` |
| Operator-enforced profile policies | Missing (caller supplies `readOnly` per tab) | `README.md` Guardrails section |
| Upstream PR contributions | Blocked by policy | `README.md`: *"We don't take pull requests."* |

## 3. Experimental Validation Results (Isolated Sandbox)

Executed on Ubuntu Linux (`google-chrome 159.0.8154.58`, `systemd 255`) using isolated temporary `XDG_*` directories and dedicated port `19997` (`OPENCODE_BROWSER_AUTO_UPDATE=off`), never touching personal Chrome profiles or `~/.local/share/browse`:

1. **Artifact Integrity:** Downloaded `@opencode/browse-linux-x64@0.4.0` from npm registry and verified SHA-512 (`682659947f387d4a56ee2cd9...`). `browse --version` printed `0.4.0`.
2. **Version & Protocol Probe (`GET /version`):**
   - Returned `version: "0.4.0"`, `runtime: "rust"`, `managed: true`, `shutdownProtocol: 2`, `extensionProtocol: { min: 3, version: 3 }`, `pairing: "opencode-browser-pairing-v3"`.
3. **Local Authentication & Origin Enforcement:**
   - `GET /tools` without `Authorization: Bearer <token>` returned **`HTTP 401`**.
   - `GET /tools` with `Sec-Fetch-Site: cross-site` returned **`HTTP 403`**.
   - Valid Bearer `relay-token` (43 chars) from `$XDG_DATA_HOME/browse/relay-token` returned **`HTTP 200`**.
4. **Client-Aware MCP Surface (`GET /tools`):**
   - `OpenCode-Browser-Client: opencode` returned **26 plain tools** (`status`, `tabs`, `handoff`, `demonstrate`, `settings`, `navigate`, `snapshot`, `click`, `fill`, `type`, `press`, `select`, `hover`, `drag`, `scroll`, `eval`, `wait_for`, `dialog`, `upload`, `emulate`, `webmcp`, `screenshot`, `screenshot_diff`, `network`, `console`, `recording`).
   - `OpenCode-Browser-Client: cursor` returned **3 tools** (`execute`, `status`, `tabs`).
5. **Concurrent Calls (`POST /tools/call`):**
   - 10 parallel `status` calls all returned **`HTTP 200`** in **85.77 ms** total wall time (`min=65.12ms`, `max=79.74ms`).
6. **Clean Shutdown & Restart Recovery:**
   - `POST /shutdown` returned `{"stopping":true}`.
   - Restarting `browse serve` preserved the exact 43-char `relay-token` and issued a fresh `instanceId`.
7. **Live Multi-Profile Chrome Extension Note:**
   - Automated headless pairing of the Chrome Web Store MV3 extension across two personal profiles was intentionally skipped to preserve user Chrome configurations. Reproducible manual verification with two synthetic Chrome user-data directories (`--user-data-dir=$(mktemp -d)`) is documented in `scripts/validate-upstream-browse.sh`.

## 4. Decision Summary

TabRele pins `anomalyco/browse v0.4.0` (`196ff200874e29f9b571d7ccef8b7d2e37bea760`) behind `BrowseAdapter` (see [ADR-0001](../adr/0001-control-plane-adapter-over-browse.md)), eliminating CDP/extension reimplementation while giving TabRele full ownership of profile aliases, routing, quotas, isolation, and security policies.
