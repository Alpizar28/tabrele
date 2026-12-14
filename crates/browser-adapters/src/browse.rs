use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tabrele_core::{
    ActionResult, AdapterHealth, AdapterProfile, AdapterTab, BackoffPolicy, BrowserAction,
    BrowserAdapter, ConnectionState, HandoffResult, OpenTabRequest, PageSnapshot, ScreenshotResult,
    TabOwner, TabReleError, default_bin_dir, default_browse_xdg_root, restrict_path_permissions,
    user_home_dir,
};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tracing::{info, warn};

/// Pinned upstream repository URL for `anomalyco/browse`.
pub const UPSTREAM_BROWSE_REPO: &str = "https://github.com/anomalyco/browse";

/// Pinned upstream release tag validated during M0.
pub const UPSTREAM_BROWSE_VERSION: &str = "0.4.0";

/// Pinned upstream commit SHA for `v0.4.0` for reproducible builds and audits.
pub const UPSTREAM_BROWSE_COMMIT: &str = "196ff200874e29f9b571d7ccef8b7d2e37bea760";

/// Chrome Web Store extension ID for the upstream `anomalyco/browse` Chrome extension.
pub const BROWSE_EXTENSION_ID: &str = "mfnicocicmmlkpjnaffgihfjhdgjkdjg";

/// Chrome Web Store listing URL for the upstream `anomalyco/browse` Chrome extension.
pub const BROWSE_EXTENSION_STORE_URL: &str =
    "https://chromewebstore.google.com/detail/mfnicocicmmlkpjnaffgihfjhdgjkdjg";

/// Configuration for connecting `BrowseAdapter` to a supervised local `anomalyco/browse` relay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseAdapterConfig {
    pub relay_host: String,
    pub relay_port: u16,
    pub binary_path: Option<String>,
    pub token_path: Option<String>,
    /// Isolated XDG root owned by TabRele so the relay runs independently from user global configs.
    pub isolated_xdg_root: Option<PathBuf>,
    pub request_timeout_secs: u64,
    pub auto_start: bool,
}

impl Default for BrowseAdapterConfig {
    fn default() -> Self {
        let xdg_root = default_browse_xdg_root();
        Self {
            relay_host: "127.0.0.1".to_string(),
            relay_port: 19989,
            binary_path: None,
            token_path: None,
            isolated_xdg_root: Some(xdg_root),
            request_timeout_secs: 30,
            auto_start: true,
        }
    }
}

impl BrowseAdapterConfig {
    pub fn effective_xdg_root(&self) -> PathBuf {
        self.isolated_xdg_root
            .clone()
            .unwrap_or_else(default_browse_xdg_root)
    }

    pub fn effective_token_path(&self) -> PathBuf {
        if let Some(p) = &self.token_path {
            return PathBuf::from(p);
        }
        self.effective_xdg_root()
            .join("data")
            .join("browse")
            .join("relay-token")
    }
}

/// Supervises a TabRele-isolated `anomalyco/browse` child relay (`browse serve`).
pub struct BrowseRelaySupervisor {
    config: BrowseAdapterConfig,
    child: Mutex<Option<Child>>,
    backoff: BackoffPolicy,
}

impl BrowseRelaySupervisor {
    pub fn new(config: BrowseAdapterConfig) -> Self {
        Self {
            config,
            child: Mutex::new(None),
            backoff: BackoffPolicy::default(),
        }
    }

    /// Resolves the `browse` executable path from config, `TABRELE_BROWSE_BIN`, TabRele bin dirs,
    /// or Windows `PATH` (explicitly ignoring Debian/Ubuntu's `/usr/bin/browse -> xdg-open` on Unix).
    pub fn resolve_binary(&self) -> Option<PathBuf> {
        if let Some(p) = &self.config.binary_path
            && !p.is_empty()
        {
            let pb = PathBuf::from(p);
            if pb.is_file() {
                return Some(pb);
            }
        }
        if let Ok(env_bin) = std::env::var("TABRELE_BROWSE_BIN")
            && !env_bin.is_empty()
        {
            let pb = PathBuf::from(env_bin);
            if pb.is_file() {
                return Some(pb);
            }
        }

        let exe_name = if cfg!(windows) {
            "browse.exe"
        } else {
            "browse"
        };

        let bin_dir_candidate = default_bin_dir().join(exe_name);
        if bin_dir_candidate.is_file() {
            return Some(bin_dir_candidate);
        }

        if let Some(home) = user_home_dir() {
            let local_bin = home.join(".local").join("bin").join(exe_name);
            if local_bin.is_file() {
                return Some(local_bin);
            }
        }

        if let Ok(current_exe) = std::env::current_exe()
            && let Some(dir) = current_exe.parent()
        {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return Some(sibling);
            }
        }

        #[cfg(windows)]
        {
            if let Ok(local) = std::env::var("LOCALAPPDATA")
                && !local.is_empty()
            {
                let prog = PathBuf::from(&local)
                    .join("Programs")
                    .join("browse")
                    .join(exe_name);
                if prog.is_file() {
                    return Some(prog);
                }
            }
            if let Some(paths) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&paths) {
                    let cand = dir.join(exe_name);
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
            }
        }

        None
    }

    /// Ensures the supervised `browse serve` process is running, starting it in an isolated
    /// XDG sandbox with `OPENCODE_BROWSER_AUTO_UPDATE=off` and dedicated port.
    pub async fn ensure_running(
        &self,
        client: &Client,
        base_url: &str,
    ) -> Result<(), TabReleError> {
        if self.probe_version(client, base_url).await.is_ok() {
            return Ok(());
        }
        if !self.config.auto_start {
            return Err(TabReleError::AdapterError(format!(
                "upstream browse relay at {base_url} is not reachable and auto_start=false"
            )));
        }

        let bin = self.resolve_binary().ok_or_else(|| {
            TabReleError::AdapterError(
                "upstream browse binary not configured; pass --browse-bin or set upstream.browse_binary_path"
                    .to_string(),
            )
        })?;

        let mut guard = self.child.lock().await;
        if let Some(child) = guard.as_mut()
            && child.try_wait().ok().flatten().is_none()
        {
            // Already starting/running; wait briefly for /version.
            drop(guard);
            return self.wait_until_ready(client, base_url).await;
        }

        let xdg_root = self.config.effective_xdg_root();
        let xdg_config = xdg_root.join("config");
        let xdg_data = xdg_root.join("data");
        let xdg_state = xdg_root.join("state");
        let xdg_cache = xdg_root.join("cache");
        for dir in [&xdg_root, &xdg_config, &xdg_data, &xdg_state, &xdg_cache] {
            std::fs::create_dir_all(dir).map_err(|e| {
                TabReleError::AdapterError(format!("failed to create {}: {e}", dir.display()))
            })?;
        }
        let _ = restrict_path_permissions(&xdg_root, true);

        info!(
            binary = %bin.display(),
            port = self.config.relay_port,
            xdg_root = %xdg_root.display(),
            "starting supervised anomalyco/browse relay"
        );

        let mut cmd = Command::new(&bin);
        cmd.arg("serve")
            .env("XDG_CONFIG_HOME", &xdg_config)
            .env("XDG_DATA_HOME", &xdg_data)
            .env("XDG_STATE_HOME", &xdg_state)
            .env("XDG_CACHE_HOME", &xdg_cache)
            .env("OPENCODE_BROWSER_PORT", self.config.relay_port.to_string())
            .env("OPENCODE_BROWSER_AUTO_UPDATE", "off")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let child = cmd.spawn().map_err(|e| {
            TabReleError::AdapterError(format!(
                "failed to spawn browse serve ({}): {e}",
                bin.display()
            ))
        })?;

        *guard = Some(child);
        drop(guard);

        self.wait_until_ready(client, base_url).await
    }

    async fn wait_until_ready(&self, client: &Client, base_url: &str) -> Result<(), TabReleError> {
        for attempt in 0..10u32 {
            if self.probe_version(client, base_url).await.is_ok() {
                return Ok(());
            }
            let delay = self.backoff.next_delay_ms(attempt.min(3), 0.5).min(400);
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        Err(TabReleError::AdapterError(format!(
            "timed out waiting for supervised browse relay at {base_url}/version"
        )))
    }

    async fn probe_version(&self, client: &Client, base_url: &str) -> Result<Value, TabReleError> {
        let resp = client
            .get(format!("{base_url}/version"))
            .send()
            .await
            .map_err(|e| TabReleError::AdapterError(format!("GET /version failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(TabReleError::AdapterError(format!(
                "GET /version returned HTTP {}",
                resp.status()
            )));
        }
        resp.json::<Value>()
            .await
            .map_err(|e| TabReleError::AdapterError(format!("invalid /version JSON: {e}")))
    }

    /// Gracefully stops the supervised relay (`POST /shutdown`), then kills child if still alive.
    pub async fn stop(&self, client: &Client, base_url: &str, token: Option<&str>) {
        if let Some(tok) = token {
            let _ = client
                .post(format!("{base_url}/shutdown"))
                .bearer_auth(tok)
                .send()
                .await;
        }
        let mut guard = self.child.lock().await;
        if let Some(mut child) = guard.take() {
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            let _ = child.kill().await;
        }
    }
}

/// Live adapter bridging TabRele's control plane to a pinned `anomalyco/browse` local HTTP relay.
#[derive(Clone)]
pub struct BrowseAdapter {
    config: BrowseAdapterConfig,
    client: Client,
    supervisor: Arc<BrowseRelaySupervisor>,
}

impl BrowseAdapter {
    pub fn new(config: BrowseAdapterConfig) -> Self {
        let timeout = Duration::from_secs(config.request_timeout_secs.max(1));
        let client = Client::builder()
            .timeout(timeout)
            .build()
            .unwrap_or_else(|_| Client::new());
        let supervisor = Arc::new(BrowseRelaySupervisor::new(config.clone()));
        Self {
            config,
            client,
            supervisor,
        }
    }

    pub fn relay_base_url(&self) -> String {
        format!(
            "http://{}:{}",
            self.config.relay_host, self.config.relay_port
        )
    }

    pub fn config(&self) -> &BrowseAdapterConfig {
        &self.config
    }

    /// Proactively ensures the supervised `browse serve` relay is up (used on daemon startup).
    pub async fn ensure_started(&self) -> Result<(), TabReleError> {
        let base_url = self.relay_base_url();
        self.supervisor
            .ensure_running(&self.client, &base_url)
            .await
    }

    /// Runs `browse pair` inside TabRele's isolated XDG sandbox so the user can pair a Chrome profile
    /// against TabRele's dedicated relay port without knowing internal XDG paths.
    pub fn run_isolated_pair(&self, extra_args: &[String]) -> Result<(), TabReleError> {
        let bin = self.supervisor.resolve_binary().ok_or_else(|| {
            let expected = default_bin_dir().join(if cfg!(windows) {
                "browse.exe"
            } else {
                "browse"
            });
            TabReleError::AdapterError(format!(
                "upstream browse binary not found; install it to {} or set TABRELE_BROWSE_BIN",
                expected.display()
            ))
        })?;
        let xdg_root = self.config.effective_xdg_root();
        let xdg_config = xdg_root.join("config");
        let xdg_data = xdg_root.join("data");
        let xdg_state = xdg_root.join("state");
        let xdg_cache = xdg_root.join("cache");
        for dir in [&xdg_root, &xdg_config, &xdg_data, &xdg_state, &xdg_cache] {
            std::fs::create_dir_all(dir).map_err(|e| {
                TabReleError::AdapterError(format!("failed to create {}: {e}", dir.display()))
            })?;
        }
        let status = std::process::Command::new(&bin)
            .arg("pair")
            .args(extra_args)
            .env("XDG_CONFIG_HOME", &xdg_config)
            .env("XDG_DATA_HOME", &xdg_data)
            .env("XDG_STATE_HOME", &xdg_state)
            .env("XDG_CACHE_HOME", &xdg_cache)
            .env("OPENCODE_BROWSER_PORT", self.config.relay_port.to_string())
            .env("OPENCODE_BROWSER_AUTO_UPDATE", "off")
            .status()
            .map_err(|e| TabReleError::AdapterError(format!("failed to run browse pair: {e}")))?;
        if !status.success() {
            return Err(TabReleError::AdapterError(format!(
                "browse pair exited with status {status}"
            )));
        }
        Ok(())
    }

    fn read_relay_token(&self) -> Result<String, TabReleError> {
        let path = self.config.effective_token_path();
        read_token_file(&path)
    }

    async fn call_tool(&self, tool_name: &str, arguments: Value) -> Result<Value, TabReleError> {
        let base_url = self.relay_base_url();
        self.supervisor
            .ensure_running(&self.client, &base_url)
            .await?;

        let token = self.read_relay_token()?;
        let body = json!({
            "name": tool_name,
            "arguments": arguments,
        });

        let resp = self
            .client
            .post(format!("{base_url}/tools/call"))
            .bearer_auth(&token)
            .header("OpenCode-Browser-Client", "opencode")
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                TabReleError::AdapterError(format!("browse POST /tools/call failed: {e}"))
            })?;

        let status = resp.status();
        let payload: Value = resp.json().await.map_err(|e| {
            TabReleError::AdapterError(format!("invalid JSON from browse /tools/call: {e}"))
        })?;

        if !status.is_success() {
            let msg = payload
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown relay error");
            return Err(TabReleError::AdapterError(format!(
                "browse tool '{tool_name}' failed (HTTP {status}): {msg}"
            )));
        }

        if payload.get("isError").and_then(Value::as_bool) == Some(true) {
            let err_text = extract_text_content(&payload).unwrap_or_else(|| payload.to_string());
            return Err(TabReleError::AdapterError(format!(
                "browse tool '{tool_name}' error: {err_text}"
            )));
        }

        if let Some(sc) = payload.get("structuredContent") {
            return Ok(sc.clone());
        }
        if let Some(text) = extract_text_content(&payload) {
            if let Ok(parsed) = serde_json::from_str::<Value>(&text) {
                return Ok(parsed);
            }
            return Ok(json!({ "text": text }));
        }
        Ok(payload)
    }

    /// Stops the supervised relay cleanly (if running).
    pub async fn shutdown(&self) {
        let token = self.read_relay_token().ok();
        if token.is_none() {
            warn!("relay token missing during BrowseAdapter shutdown");
        }
        self.supervisor
            .stop(&self.client, &self.relay_base_url(), token.as_deref())
            .await;
    }
}

fn read_token_file(path: &Path) -> Result<String, TabReleError> {
    let raw = std::fs::read_to_string(path).map_err(|e| {
        TabReleError::Unauthorized(format!(
            "cannot read browse relay-token at {}: {e}",
            path.display()
        ))
    })?;
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        return Err(TabReleError::Unauthorized(format!(
            "browse relay-token at {} is empty",
            path.display()
        )));
    }
    Ok(trimmed)
}

fn extract_text_content(payload: &Value) -> Option<String> {
    payload
        .get("content")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn parse_tab_id_arg(tab_id: &str) -> Value {
    if let Ok(n) = tab_id.parse::<i64>() {
        json!(n)
    } else {
        json!(tab_id)
    }
}

fn is_snapshot_ref(target: &str) -> bool {
    let t = target.trim();
    if let Some(rest) = t.strip_prefix(['e', 'a']) {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    if let Some(rest) = t.strip_prefix('f')
        && let Some((frame, elem)) = rest.split_once(['a', 'e'])
    {
        return !frame.is_empty()
            && frame.chars().all(|c| c.is_ascii_digit())
            && !elem.is_empty()
            && elem.chars().all(|c| c.is_ascii_digit());
    }
    false
}

fn target_arg_key(target: &str) -> &'static str {
    if is_snapshot_ref(target) {
        "ref"
    } else {
        "selector"
    }
}

#[async_trait]
impl BrowserAdapter for BrowseAdapter {
    fn name(&self) -> &'static str {
        "browse"
    }

    async fn health(&self) -> Result<AdapterHealth, TabReleError> {
        let base_url = self.relay_base_url();
        match self.supervisor.probe_version(&self.client, &base_url).await {
            Ok(v) => {
                let version = v.get("version").and_then(Value::as_str).map(str::to_string);
                Ok(AdapterHealth {
                    adapter_name: "browse".to_string(),
                    reachable: true,
                    upstream_version: version,
                    detail: format!("relay reachable at {base_url}"),
                })
            }
            Err(e) => Ok(AdapterHealth {
                adapter_name: "browse".to_string(),
                reachable: false,
                upstream_version: Some(UPSTREAM_BROWSE_VERSION.to_string()),
                detail: e.to_string(),
            }),
        }
    }

    async fn list_profiles(&self) -> Result<Vec<AdapterProfile>, TabReleError> {
        let status = self.call_tool("status", json!({})).await?;
        let mut profiles = Vec::new();
        if let Some(browsers) = status
            .get("extension")
            .and_then(|e| e.get("browsers"))
            .and_then(Value::as_array)
        {
            for b in browsers {
                let Some(id) = b.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let name = b
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .to_string();
                profiles.push(AdapterProfile {
                    browser_id: id.to_string(),
                    display_name: name,
                    connection: ConnectionState::Connected,
                });
            }
        }
        Ok(profiles)
    }

    async fn list_tabs(&self) -> Result<Vec<AdapterTab>, TabReleError> {
        let res = self.call_tool("tabs", json!({ "action": "list" })).await?;
        let mut tabs = Vec::new();
        let items = res
            .get("tabs")
            .and_then(Value::as_array)
            .or_else(|| res.as_array());
        if let Some(arr) = items {
            for item in arr {
                let tab_id = item
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        item.get("tab").and_then(|v| {
                            v.as_i64()
                                .map(|n| n.to_string())
                                .or_else(|| v.as_str().map(str::to_string))
                        })
                    });
                let Some(tab_id) = tab_id else {
                    continue;
                };
                let browser_id = item
                    .get("browser")
                    .and_then(|b| {
                        b.as_str()
                            .map(str::to_string)
                            .or_else(|| b.get("id").and_then(Value::as_str).map(str::to_string))
                    })
                    .unwrap_or_default();
                let url = item
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let title = item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let lent = item.get("lent").and_then(Value::as_bool).unwrap_or(false);
                let owner = if lent {
                    TabOwner::UserLent
                } else {
                    TabOwner::Agent {
                        agent_id: "browse-managed".to_string(),
                        session_id: None,
                    }
                };
                tabs.push(AdapterTab {
                    tab_id,
                    browser_id,
                    url,
                    title,
                    owner,
                });
            }
        }
        Ok(tabs)
    }

    async fn open_tab(&self, req: OpenTabRequest) -> Result<AdapterTab, TabReleError> {
        let mut args = json!({
            "action": "new",
            "url": req.url,
            "browser": req.browser_id,
            "readOnly": req.read_only,
        });
        if let Some(group) = &req.group_label {
            args["group"] = json!(group);
        }
        let res = self.call_tool("tabs", args).await?;
        let tab_id = res
            .get("tab")
            .and_then(|v| {
                v.as_i64()
                    .map(|n| n.to_string())
                    .or_else(|| v.as_str().map(str::to_string))
            })
            .or_else(|| res.get("id").and_then(Value::as_str).map(str::to_string))
            .ok_or_else(|| {
                TabReleError::AdapterError(format!("browse tabs new did not return tab id: {res}"))
            })?;
        Ok(AdapterTab {
            tab_id,
            browser_id: req.browser_id,
            url: res
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or(&req.url)
                .to_string(),
            title: res
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            owner: TabOwner::Agent {
                agent_id: "browse-managed".to_string(),
                session_id: None,
            },
        })
    }

    async fn close_tab(&self, tab_id: &str) -> Result<(), TabReleError> {
        self.call_tool(
            "tabs",
            json!({
                "action": "close",
                "tab": parse_tab_id_arg(tab_id),
            }),
        )
        .await?;
        Ok(())
    }

    async fn release_lent_tab(&self, tab_id: &str) -> Result<(), TabReleError> {
        // Browse's `tabs close` on a lent tab releases it back to the user without closing it.
        self.close_tab(tab_id).await
    }

    async fn navigate(&self, tab_id: &str, url: &str) -> Result<AdapterTab, TabReleError> {
        let res = self
            .call_tool(
                "navigate",
                json!({
                    "tab": parse_tab_id_arg(tab_id),
                    "url": url,
                }),
            )
            .await?;
        Ok(AdapterTab {
            tab_id: tab_id.to_string(),
            browser_id: res
                .get("browser")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            url: res
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or(url)
                .to_string(),
            title: res
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            owner: TabOwner::Agent {
                agent_id: "browse-managed".to_string(),
                session_id: None,
            },
        })
    }

    async fn snapshot(&self, tab_id: &str, max_items: usize) -> Result<PageSnapshot, TabReleError> {
        let res = self
            .call_tool(
                "snapshot",
                json!({
                    "tab": parse_tab_id_arg(tab_id),
                    "maxItems": max_items,
                }),
            )
            .await?;
        let outline = res
            .get("snapshot")
            .and_then(Value::as_str)
            .or_else(|| res.get("text").and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_else(|| res.to_string());
        Ok(PageSnapshot {
            tab_id: tab_id.to_string(),
            url: res
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            title: res
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            outline,
        })
    }

    async fn act(&self, tab_id: &str, action: BrowserAction) -> Result<ActionResult, TabReleError> {
        let tab = parse_tab_id_arg(tab_id);
        let (tool, args) = match &action {
            BrowserAction::Click { target } => (
                "click",
                json!({ "tab": tab, target_arg_key(target): target }),
            ),
            BrowserAction::Fill { target, value } => (
                "fill",
                json!({ "tab": tab, target_arg_key(target): target, "value": value }),
            ),
            BrowserAction::Type { target, text } => (
                "type",
                json!({ "tab": tab, target_arg_key(target): target, "text": text }),
            ),
            BrowserAction::Press { key } => ("press", json!({ "tab": tab, "key": key })),
            BrowserAction::Select { target, value } => (
                "select",
                json!({ "tab": tab, target_arg_key(target): target, "value": value }),
            ),
            BrowserAction::Hover { target } => (
                "hover",
                json!({ "tab": tab, target_arg_key(target): target }),
            ),
            BrowserAction::Scroll { direction, amount } => (
                "scroll",
                json!({ "tab": tab, "direction": direction, "amount": amount.unwrap_or(400) }),
            ),
            BrowserAction::WaitFor { text, timeout_ms } => (
                "wait_for",
                json!({ "tab": tab, "text": text, "timeoutMs": timeout_ms.unwrap_or(5000) }),
            ),
        };

        let res = self.call_tool(tool, args).await?;
        Ok(ActionResult {
            tab_id: tab_id.to_string(),
            action: action.kind_name().to_string(),
            detail: res
                .get("text")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| res.to_string()),
        })
    }

    async fn screenshot(
        &self,
        tab_id: &str,
        full_page: bool,
    ) -> Result<ScreenshotResult, TabReleError> {
        let res = self
            .call_tool(
                "screenshot",
                json!({
                    "tab": parse_tab_id_arg(tab_id),
                    "fullPage": full_page,
                }),
            )
            .await?;
        let summary = res
            .get("path")
            .and_then(Value::as_str)
            .or_else(|| res.get("text").and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_else(|| res.to_string());
        Ok(ScreenshotResult {
            tab_id: tab_id.to_string(),
            mime_type: "image/png".to_string(),
            byte_len: summary.len(),
            path_or_summary: summary,
        })
    }

    async fn handoff(&self, tab_id: &str, reason: &str) -> Result<HandoffResult, TabReleError> {
        let res = self
            .call_tool(
                "handoff",
                json!({
                    "tab": parse_tab_id_arg(tab_id),
                    "message": reason,
                }),
            )
            .await?;
        Ok(HandoffResult {
            tab_id: tab_id.to_string(),
            status: "waiting-human".to_string(),
            message: res
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or(reason)
                .to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_isolated_xdg_paths_without_touching_global_browse() {
        let cfg = BrowseAdapterConfig {
            isolated_xdg_root: Some(PathBuf::from("/tmp/tabrele-test-xdg")),
            ..Default::default()
        };
        assert_eq!(
            cfg.effective_token_path(),
            PathBuf::from("/tmp/tabrele-test-xdg/data/browse/relay-token")
        );
        assert_eq!(cfg.relay_port, 19989);
    }

    #[test]
    fn distinguishes_snapshot_refs_from_css_selectors() {
        assert_eq!(target_arg_key("e12"), "ref");
        assert_eq!(target_arg_key("a3"), "ref");
        assert_eq!(target_arg_key("f1a3"), "ref");
        assert_eq!(target_arg_key("f2e10"), "ref");
        assert_eq!(target_arg_key("#q"), "selector");
        assert_eq!(target_arg_key("button"), "selector");
        assert_eq!(target_arg_key("input[name='email']"), "selector");
    }
}
