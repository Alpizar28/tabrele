use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use clap::Parser;
use rmcp::{
    ServiceExt,
    handler::server::wrapper::{Json, Parameters},
    schemars, tool, tool_router,
    transport::stdio,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tabrele_core::{DaemonClient, default_socket_path, default_token_path};
use tracing::info;

#[derive(Debug, Parser)]
#[command(
    name = "tabrele-mcp",
    version,
    about = "TabRele compact Model Context Protocol (MCP) server"
)]
struct Args {
    /// Path to tabreled Unix domain socket.
    #[arg(long, value_name = "PATH")]
    socket: Option<PathBuf>,

    /// Path to local Bearer auth token file.
    #[arg(long, value_name = "PATH")]
    token_file: Option<PathBuf>,

    /// Agent identifier for tab isolation and quotas (e.g. opencode, codex, claude).
    #[arg(long, default_value = "mcp-agent")]
    agent_id: String,

    /// Optional explicit session ID (defaults to a fresh UUID per MCP connection).
    #[arg(long)]
    session_id: Option<String>,

    /// Optional config path (kept for compatibility with client snippets).
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Verify MCP server construction without starting stdio loop.
    #[arg(long)]
    check: bool,
}

#[derive(Default)]
struct LoopGuard {
    consecutive_failures: HashMap<String, u32>,
}

impl LoopGuard {
    fn check(&self, key: &str) -> Option<Value> {
        let count = self.consecutive_failures.get(key).copied().unwrap_or(0);
        if count >= 3 {
            Some(json!({
                "ok": false,
                "error": {
                    "error_code": "RETRY_LOOP_STOPPED",
                    "message": format!("Stopped after {count} consecutive identical failures for '{key}'."),
                    "retryable": false,
                    "hint": "Call tabrele_diagnostics or tabrele_tabs to inspect state instead of repeating the same call."
                }
            }))
        } else {
            None
        }
    }

    fn record(&mut self, key: String, ok: bool) {
        if ok {
            self.consecutive_failures.remove(&key);
        } else {
            *self.consecutive_failures.entry(key).or_insert(0) += 1;
        }
    }
}

#[derive(Clone)]
struct TabReleMcpServer {
    client: DaemonClient,
    agent_id: String,
    session_id: String,
    loop_guard: Arc<Mutex<LoopGuard>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct EmptyInput {}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ResolveInput {
    /// URL, hostname, or short natural-language description (e.g. "work email").
    query: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct TabsListInput {
    /// Max tabs to return (default 20, max 100).
    #[serde(default)]
    limit: Option<u64>,
    /// Pagination offset (default 0).
    #[serde(default)]
    offset: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct OpenTabInput {
    /// Target http:// or https:// URL.
    url: String,
    /// Optional profile alias or natural-language profile name (e.g. "work", "research", "docs").
    #[serde(default)]
    profile: Option<String>,
    /// If true, also return a compact bounded page outline in the same call (saves a tabrele_inspect call).
    #[serde(default)]
    inspect: Option<bool>,
    /// Max outline items when inspect=true (default 60, max 200).
    #[serde(default)]
    max_items: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ReleaseTabInput {
    /// Tab ID to release or close.
    tab_id: String,
    /// Close agent tab (true, default) or mark idle in pool for reuse (false).
    #[serde(default)]
    close: Option<bool>,
    /// Explicitly close even if marked form-dirty (personal/lent/foreign tabs remain protected).
    #[serde(default)]
    force: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct SessionEndInput {
    /// Explicitly close even form-dirty tabs owned by this session.
    #[serde(default)]
    force: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct InspectTabInput {
    /// Tab ID returned by tabrele_open or tabrele_tabs.
    tab_id: String,
    /// Max outline items (default 60, max 200).
    #[serde(default)]
    max_items: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
enum ActionKind {
    Click,
    Fill,
    Type,
    Press,
    Select,
    Hover,
    Scroll,
    WaitFor,
    Navigate,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ActInput {
    /// Tab ID to act on.
    tab_id: String,
    /// Compact action kind.
    kind: ActionKind,
    /// Element ref (e.g. "e3"), CSS selector, direction, or key depending on kind.
    #[serde(default)]
    target: Option<String>,
    /// Value/text/URL depending on kind.
    #[serde(default)]
    value: Option<String>,
    /// If true, also return an updated compact bounded page outline in the same call.
    #[serde(default)]
    inspect: Option<bool>,
    /// Max outline items when inspect=true (default 60, max 200).
    #[serde(default)]
    max_items: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ScreenshotInput {
    /// Tab ID to capture.
    tab_id: String,
    /// Capture full scrollable page (default false).
    #[serde(default)]
    full_page: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct HandoffInput {
    /// Tab ID waiting for human action (login, 2FA, captcha, payment, confirmation).
    tab_id: String,
    /// Clear instruction describing what the user should complete.
    reason: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct McpToolResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "response_object_schema")]
    data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "response_object_schema")]
    error: Option<Value>,
}

// Each daemon operation returns an object with its own fields. Explicit object
// schemas preserve that shape for MCP clients that reject boolean sub-schemas.
fn response_object_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "object" })
}

impl TabReleMcpServer {
    fn new(client: DaemonClient, agent_id: String, session_id: String) -> Self {
        Self {
            client,
            agent_id,
            session_id,
            loop_guard: Arc::new(Mutex::new(LoopGuard::default())),
        }
    }

    async fn forward(
        &self,
        method: &str,
        params: Value,
        guard_key: Option<String>,
    ) -> Json<McpToolResponse> {
        if let Some(ref k) = guard_key {
            let guard = self.loop_guard.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(blocked) = guard.check(k) {
                return Json(McpToolResponse {
                    ok: false,
                    data: None,
                    error: blocked.get("error").cloned(),
                });
            }
        }

        let resp = match self
            .client
            .call(&self.agent_id, Some(&self.session_id), method, params)
            .await
        {
            Ok(r) => r,
            Err(err) => {
                if let Some(k) = guard_key {
                    self.loop_guard
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .record(k, false);
                }
                return Json(McpToolResponse {
                    ok: false,
                    data: None,
                    error: Some(serde_json::to_value(err.to_structured()).unwrap_or_default()),
                });
            }
        };

        if let Some(k) = guard_key {
            self.loop_guard
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .record(k, resp.ok);
        }

        if resp.ok {
            Json(McpToolResponse {
                ok: true,
                data: resp.result,
                error: None,
            })
        } else {
            Json(McpToolResponse {
                ok: false,
                data: None,
                error: resp.error.and_then(|e| serde_json::to_value(e).ok()),
            })
        }
    }
}

#[tool_router(server_handler)]
impl TabReleMcpServer {
    #[tool(
        name = "tabrele_profiles",
        description = "List configured real Chrome profiles, aliases, policies, and live connection states (preferred over Playwright for user profiles)."
    )]
    async fn profiles(&self, Parameters(_): Parameters<EmptyInput>) -> Json<McpToolResponse> {
        self.forward("profiles.list", json!({}), None).await
    }

    #[tool(
        name = "tabrele_resolve",
        description = "Resolve a URL, domain, or natural-language profile name to an authorized Chrome profile alias."
    )]
    async fn resolve(
        &self,
        Parameters(ResolveInput { query }): Parameters<ResolveInput>,
    ) -> Json<McpToolResponse> {
        self.forward("profiles.resolve", json!({ "query": query }), None)
            .await
    }

    #[tool(
        name = "tabrele_connections",
        description = "Check live browser adapter connectivity and per-profile connection health."
    )]
    async fn connections(&self, Parameters(_): Parameters<EmptyInput>) -> Json<McpToolResponse> {
        self.forward("connections", json!({}), None).await
    }

    #[tool(
        name = "tabrele_tabs",
        description = "List authorized tabs visible to this agent (personal user tabs are excluded)."
    )]
    async fn tabs(
        &self,
        Parameters(TabsListInput { limit, offset }): Parameters<TabsListInput>,
    ) -> Json<McpToolResponse> {
        self.forward(
            "tabs.list",
            json!({ "limit": limit.unwrap_or(20), "offset": offset.unwrap_or(0) }),
            None,
        )
        .await
    }

    #[tool(
        name = "tabrele_open",
        description = "Preferred tool for real Chrome profiles: open URL in a profile alias or natural-language name, reusing an idle tab and enforcing quotas. Set inspect=true to also receive a bounded outline in one call. Fails cleanly with PROFILE_OFFLINE if disconnected."
    )]
    async fn open(
        &self,
        Parameters(OpenTabInput {
            url,
            profile,
            inspect,
            max_items,
        }): Parameters<OpenTabInput>,
    ) -> Json<McpToolResponse> {
        let key = format!("open:{}:{url}", profile.as_deref().unwrap_or("auto"));
        let mut params = json!({ "url": url, "profile": profile });
        if let Some(insp) = inspect {
            params["inspect"] = json!(insp);
        }
        if let Some(m) = max_items {
            params["max_items"] = json!(m);
        }
        self.forward("tabs.open", params, Some(key)).await
    }

    #[tool(
        name = "tabrele_release",
        description = "Release a tab back to the idle pool (close=false) or close an owned agent tab (close=true). Pass force=true to override form_dirty; personal/lent tabs are never closed."
    )]
    async fn release(
        &self,
        Parameters(ReleaseTabInput {
            tab_id,
            close,
            force,
        }): Parameters<ReleaseTabInput>,
    ) -> Json<McpToolResponse> {
        self.forward(
            "tabs.release",
            json!({
                "tab_id": tab_id,
                "close": close.unwrap_or(true),
                "force": force.unwrap_or(false),
            }),
            None,
        )
        .await
    }

    #[tool(
        name = "tabrele_inspect",
        description = "Return a compact, bounded accessibility outline of an authorized tab wrapped as untrusted web data."
    )]
    async fn inspect(
        &self,
        Parameters(InspectTabInput { tab_id, max_items }): Parameters<InspectTabInput>,
    ) -> Json<McpToolResponse> {
        let key = format!("inspect:{tab_id}");
        self.forward(
            "tabs.inspect",
            json!({ "tab_id": tab_id, "max_items": max_items.unwrap_or(60) }),
            Some(key),
        )
        .await
    }

    #[tool(
        name = "tabrele_act",
        description = "Execute a typed browser action (click, fill, type, press, select, hover, scroll, wait-for, navigate) on an authorized tab. Set inspect=true to also return an updated bounded outline in one call."
    )]
    async fn act(
        &self,
        Parameters(ActInput {
            tab_id,
            kind,
            target,
            value,
            inspect,
            max_items,
        }): Parameters<ActInput>,
    ) -> Json<McpToolResponse> {
        let key = format!(
            "act:{tab_id}:{}",
            serde_json::to_string(&kind).unwrap_or_default()
        );
        let mut params = match kind {
            ActionKind::Navigate => json!({
                "tab_id": tab_id,
                "navigate_url": value.or(target).unwrap_or_default(),
            }),
            ActionKind::Click => json!({
                "tab_id": tab_id,
                "action": { "kind": "click", "target": target.unwrap_or_default() },
            }),
            ActionKind::Fill => json!({
                "tab_id": tab_id,
                "action": { "kind": "fill", "target": target.unwrap_or_default(), "value": value.unwrap_or_default() },
            }),
            ActionKind::Type => json!({
                "tab_id": tab_id,
                "action": { "kind": "type", "target": target.unwrap_or_default(), "text": value.unwrap_or_default() },
            }),
            ActionKind::Press => json!({
                "tab_id": tab_id,
                "action": { "kind": "press", "key": value.or(target).unwrap_or_default() },
            }),
            ActionKind::Select => json!({
                "tab_id": tab_id,
                "action": { "kind": "select", "target": target.unwrap_or_default(), "value": value.unwrap_or_default() },
            }),
            ActionKind::Hover => json!({
                "tab_id": tab_id,
                "action": { "kind": "hover", "target": target.unwrap_or_default() },
            }),
            ActionKind::Scroll => json!({
                "tab_id": tab_id,
                "action": { "kind": "scroll", "direction": target.unwrap_or_else(|| "down".to_string()), "amount": value.and_then(|v| v.parse::<i32>().ok()) },
            }),
            ActionKind::WaitFor => json!({
                "tab_id": tab_id,
                "action": { "kind": "wait-for", "text": value.or(target), "timeout_ms": 5000 },
            }),
        };
        if let Some(insp) = inspect {
            params["inspect"] = json!(insp);
        }
        if let Some(m) = max_items {
            params["max_items"] = json!(m);
        }
        self.forward("tabs.act", params, Some(key)).await
    }

    #[tool(
        name = "tabrele_screenshot",
        description = "Capture a screenshot of an authorized tab when visual inspection is required."
    )]
    async fn screenshot(
        &self,
        Parameters(ScreenshotInput { tab_id, full_page }): Parameters<ScreenshotInput>,
    ) -> Json<McpToolResponse> {
        self.forward(
            "tabs.screenshot",
            json!({ "tab_id": tab_id, "full_page": full_page.unwrap_or(false) }),
            None,
        )
        .await
    }

    #[tool(
        name = "tabrele_handoff",
        description = "Pause and request human intervention on a tab (login, 2FA, captcha, payment, or confirm policy)."
    )]
    async fn handoff(
        &self,
        Parameters(HandoffInput { tab_id, reason }): Parameters<HandoffInput>,
    ) -> Json<McpToolResponse> {
        self.forward(
            "tabs.handoff",
            json!({ "tab_id": tab_id, "reason": reason }),
            None,
        )
        .await
    }

    #[tool(
        name = "tabrele_session_end",
        description = "End the current agent session and clean up tabs owned by this session (pass force=true to include form-dirty tabs)."
    )]
    async fn session_end(
        &self,
        Parameters(SessionEndInput { force }): Parameters<SessionEndInput>,
    ) -> Json<McpToolResponse> {
        self.forward(
            "sessions.stop",
            json!({ "session_id": self.session_id, "force": force.unwrap_or(false) }),
            None,
        )
        .await
    }

    #[tool(
        name = "tabrele_diagnostics",
        description = "Inspect adapter health, duplicate tabs, active sessions, and recent redacted audit events."
    )]
    async fn diagnostics(&self, Parameters(_): Parameters<EmptyInput>) -> Json<McpToolResponse> {
        self.forward("diagnostics", json!({}), None).await
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Log exclusively to stderr so stdout carries only MCP JSON-RPC messages.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let args = Args::parse();
    let socket = args.socket.unwrap_or_else(default_socket_path);
    let token_file = args.token_file.unwrap_or_else(default_token_path);
    let session_id = args
        .session_id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let client = DaemonClient::new(socket, token_file);
    let server = TabReleMcpServer::new(client, args.agent_id, session_id);

    if args.check {
        println!(
            "tabrele-mcp check ok: tabrele-mcp v{} (12 tools, socket={})",
            env!("CARGO_PKG_VERSION"),
            server.client.socket_path().display()
        );
        return Ok(());
    }

    info!("starting tabrele-mcp stdio server");
    let running = server.serve(stdio()).await?;
    running.waiting().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_guard_stops_after_three_identical_failures() {
        let mut g = LoopGuard::default();
        assert!(g.check("open:work:https://x.example").is_none());
        g.record("open:work:https://x.example".to_string(), false);
        g.record("open:work:https://x.example".to_string(), false);
        g.record("open:work:https://x.example".to_string(), false);
        assert!(g.check("open:work:https://x.example").is_some());
    }
}
