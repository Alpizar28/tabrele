# TabRele MCP Reference (`tabrele-mcp`)

`tabrele-mcp` is an `rmcp`-based stdio MCP server exposing **12 compact, strict-schema tools** designed to keep context overhead minimal for both frontier and smaller models.

## CLI Options

```sh
tabrele-mcp [--socket <PATH>] [--token-file <PATH>] [--agent-id <ID>] [--session-id <UUID>] [--check]
```

All logs are written to **stderr** so **stdout** stays strictly reserved for JSON-RPC frames.

## Tool Catalog (12 Tools)

| Tool | Required Params | Behavior & Policy Enforcement |
|---|---|---|
| `tabrele_profiles` | *(none)* | Lists configured profiles, aliases, policies (`allow`/`read-only`/`confirm`/`deny`), and connection states. |
| `tabrele_resolve` | `query` | Resolves URL, domain, or NL query; surfaces `PROFILE_AMBIGUOUS` on close ties instead of guessing. |
| `tabrele_connections` | *(none)* | Checks live adapter reachability and per-profile connectivity. |
| `tabrele_tabs` | *(none)* (`limit`, `offset`) | Paginated list of authorized tabs (`UserPersonal` tabs are never exposed). |
| `tabrele_open` | `url` (`profile`, `inspect`, `max_items`) | Composite call: validates `http(s)://`, resolves profile without silent cross-profile switch, enforces quotas, reuses idle same-agent tab or opens background tab, navigates, and optionally returns the bounded outline when `inspect=true`. |
| `tabrele_release` | `tab_id` (`close`, `force`) | Returns tab to pool (`close=false`) or closes owned agent tab (`close=true`, optional `force=true` for form-dirty tabs). Returns `UserLent` tabs without closing. |
| `tabrele_inspect` | `tab_id` (`max_items`) | Bounded accessibility outline wrapped in `[UNTRUSTED_WEB_CONTENT_START]...[UNTRUSTED_WEB_CONTENT_END]`. |
| `tabrele_act` | `tab_id`, `kind` (`target`, `value`, `inspect`, `max_items`) | Executes typed action (`click`, `fill`, `type`, `press`, `select`, `hover`, `scroll`, `wait-for`, `navigate`) subject to profile policy, and optionally returns an updated bounded outline when `inspect=true`. |
| `tabrele_screenshot` | `tab_id` (`full_page`) | Captures visual screenshot when needed. |
| `tabrele_handoff` | `tab_id`, `reason` | Pauses and requests human intervention (login, 2FA, captcha, payment, or `confirm` policy). |
| `tabrele_session_end` | *(none)* (`force`) | Ends current session and closes its non-pinned agent tabs (optional `force=true` closes form-dirty tabs). |
| `tabrele_diagnostics` | *(none)* | Returns adapter health, duplicate tab warnings, active sessions, and redacted audit events. |

## Built-in Small-Model Protections

- **Structured error envelope:** `{ error_code, message, retryable, hint }` tells any model exactly what failed and what single next call to make.
- **Retry-loop guard:** After 3 consecutive identical failing calls (`open`, `inspect`, `act`), `tabrele-mcp` stops repeating and returns `RETRY_LOOP_STOPPED` with diagnostic guidance.
- **No bypass surface:** Raw `eval`, raw CDP pass-through, and direct relay tokens are intentionally excluded.
