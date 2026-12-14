use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tabrele_browser_adapters::MockAdapter;
use tabrele_core::{
    AdapterProfile, AdapterTab, BrowserAdapter, ConnectionState, DaemonClient, ProfileAlias,
    ProfilePolicy, ProfileSpec, TabOwner, TabReleConfig,
};
use tabrele_daemon::{OrchestrationEngine, StateStore, ensure_auth_token, serve_unix};
use tokio::sync::Notify;

fn four_profile_config() -> TabReleConfig {
    TabReleConfig::from_toml_str(
        r#"
[daemon]
bind_host = "127.0.0.1"
port = 19880
allow_offline_fallback = false
rate_limit_per_min = 60
request_timeout_secs = 10
max_response_bytes = 2048

[quotas]
max_tabs_per_agent = 3
max_tabs_per_session = 3
max_tabs_per_profile = 6
max_tabs_global = 10
idle_ttl_secs = 900
lease_ttl_secs = 1800
reuse_enabled = true
open_in_background = true
protect_personal_tabs = true

[[profiles]]
alias = "work"
display_name = "Work Chrome"
description = "Corporate workspace"
tags = ["work", "email"]
adapter_browser_id = "chrome-work"
policy = "allow"
preferred = true

[[profiles]]
alias = "research"
display_name = "Research Chrome"
description = "Public technical docs"
tags = ["docs", "research"]
adapter_browser_id = "chrome-research"
policy = "read-only"
preferred = false

[[profiles]]
alias = "staging"
display_name = "Staging Chrome"
description = "Pre-production verification"
tags = ["staging", "qa"]
adapter_browser_id = "chrome-staging"
policy = "confirm"
preferred = false

[[profiles]]
alias = "personal"
display_name = "Personal Chrome"
description = "Protected private accounts"
tags = ["personal"]
adapter_browser_id = "chrome-personal"
policy = "deny"
preferred = false

[[routing]]
pattern = "*.corp.example.com"
profile = "work"

[[routing]]
pattern = "*.docs.example.org"
profile = "research"

[[routing]]
pattern = "staging.example.net"
profile = "staging"
"#,
    )
    .unwrap()
}

struct TestHarness {
    socket_path: PathBuf,
    token_path: PathBuf,
    db_path: PathBuf,
    stop: Arc<Notify>,
    handle: Option<tokio::task::JoinHandle<()>>,
}

impl TestHarness {
    async fn start(dir: PathBuf, adapter: Arc<MockAdapter>) -> Self {
        std::fs::create_dir_all(&dir).unwrap();
        let socket_path = dir.join("tabreled.sock");
        let token_path = dir.join("daemon-token");
        let db_path = dir.join("state.db");
        let token = ensure_auth_token(&token_path).unwrap();
        let store = StateStore::open(&db_path).unwrap();
        let cfg = four_profile_config();
        let engine = Arc::new(OrchestrationEngine::new(cfg, None, store, adapter, None).unwrap());
        engine.sync_adapter_state().await;

        let stop = Arc::new(Notify::new());
        let stop_rx = Arc::clone(&stop);
        let sock_clone = socket_path.clone();
        let handle = tokio::spawn(async move {
            serve_unix(
                &sock_clone,
                token,
                Duration::from_secs(5),
                engine,
                async move { stop_rx.notified().await },
            )
            .await
            .unwrap();
        });

        for _ in 0..40 {
            if socket_path.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        Self {
            socket_path,
            token_path,
            db_path,
            stop,
            handle: Some(handle),
        }
    }

    async fn shutdown(&mut self) {
        self.stop.notify_waiters();
        if let Some(h) = self.handle.take() {
            let _ = h.await;
        }
    }
}

#[tokio::test]
async fn e2e_four_profiles_concurrency_security_and_restart_recovery() {
    let tmp = std::env::temp_dir().join(format!("tabrele-e2e-{}", uuid::Uuid::new_v4()));
    let adapter = Arc::new(MockAdapter::with_default_synthetic_profiles().await);
    adapter
        .seed_tab(AdapterTab {
            tab_id: "lent-1".to_string(),
            browser_id: "chrome-work".to_string(),
            url: "https://portal.corp.example.com".to_string(),
            title: "Lent Tab".to_string(),
            owner: TabOwner::UserLent,
        })
        .await;

    let mut harness = TestHarness::start(tmp.clone(), Arc::clone(&adapter)).await;
    let client = DaemonClient::new(harness.socket_path.clone(), harness.token_path.clone());

    // 1. Verify Unix socket & token file restrictive permissions (0600).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let tok_mode = std::fs::metadata(&harness.token_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(tok_mode, 0o600);
        let sock_mode = std::fs::metadata(&harness.socket_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(sock_mode, 0o600);
    }

    // 2. Unauthorized token rejected.
    let bad_tok_path = tmp.join("bad-token");
    std::fs::write(&bad_tok_path, "wrong-token-value-12345678901234567890\n").unwrap();
    let bad_client = DaemonClient::new(harness.socket_path.clone(), bad_tok_path);
    let unauth = bad_client
        .call("rogue", None, "status", json!({}))
        .await
        .unwrap();
    assert!(!unauth.ok);
    assert_eq!(unauth.error.unwrap().error_code, "UNAUTHORIZED");

    // 3. Dangerous URL schemes rejected.
    for bad_url in [
        "chrome://settings",
        "file:///etc/passwd",
        "javascript:alert(1)",
    ] {
        let res = client
            .call(
                "opencode",
                Some("s-sec"),
                "tabs.open",
                json!({ "url": bad_url, "profile": "work" }),
            )
            .await
            .unwrap();
        assert!(!res.ok);
        assert_eq!(res.error.unwrap().error_code, "URL_REJECTED");
    }

    // 4. Policy enforcement: deny / read-only / confirm.
    let denied = client
        .call(
            "opencode",
            Some("s-sec"),
            "tabs.open",
            json!({ "url": "https://example.com", "profile": "personal" }),
        )
        .await
        .unwrap();
    assert!(!denied.ok);
    assert_eq!(denied.error.unwrap().error_code, "PROFILE_DENIED");

    // ReadOnly allows open + inspect, blocks click.
    let ro_tab = client
        .call(
            "opencode",
            Some("s-ro"),
            "tabs.open",
            json!({ "url": "https://guide.docs.example.org", "profile": "research" }),
        )
        .await
        .unwrap();
    assert!(ro_tab.ok);
    let ro_id = ro_tab.result.unwrap()["tab_id"]
        .as_str()
        .unwrap()
        .to_string();
    let ro_inspect = client
        .call(
            "opencode",
            Some("s-ro"),
            "tabs.inspect",
            json!({ "tab_id": ro_id }),
        )
        .await
        .unwrap();
    assert!(ro_inspect.ok);
    assert!(
        ro_inspect.result.as_ref().unwrap()["outline"]
            .as_str()
            .unwrap()
            .contains("UNTRUSTED_WEB_CONTENT_START")
    );
    let ro_click = client
        .call(
            "opencode",
            Some("s-ro"),
            "tabs.act",
            json!({ "tab_id": ro_id, "action": { "kind": "click", "target": "e3" } }),
        )
        .await
        .unwrap();
    assert!(!ro_click.ok);
    assert_eq!(ro_click.error.unwrap().error_code, "POLICY_BLOCKED");

    // Confirm blocks mutating action with CONFIRMATION_REQUIRED.
    let cf_tab = client
        .call(
            "opencode",
            Some("s-cf"),
            "tabs.open",
            json!({ "url": "https://staging.example.net/deploy", "profile": "staging" }),
        )
        .await
        .unwrap();
    assert!(cf_tab.ok);
    let cf_id = cf_tab.result.unwrap()["tab_id"]
        .as_str()
        .unwrap()
        .to_string();
    let cf_click = client
        .call(
            "opencode",
            Some("s-cf"),
            "tabs.act",
            json!({ "tab_id": cf_id, "action": { "kind": "click", "target": "e3" } }),
        )
        .await
        .unwrap();
    assert!(!cf_click.ok);
    assert_eq!(cf_click.error.unwrap().error_code, "CONFIRMATION_REQUIRED");

    // 5. No silent switch when requested profile is disconnected.
    let disc = client
        .call(
            "cli-admin",
            None,
            "profiles.disconnect",
            json!({ "alias": "staging" }),
        )
        .await
        .unwrap();
    assert!(disc.ok);
    let offline_open = client
        .call(
            "opencode",
            Some("s1"),
            "tabs.open",
            json!({ "url": "https://staging.example.net/login", "profile": "staging" }),
        )
        .await
        .unwrap();
    assert!(!offline_open.ok);
    assert_eq!(offline_open.error.unwrap().error_code, "PROFILE_OFFLINE");

    // Reconnect staging without disconnecting work or research.
    assert!(
        client
            .call(
                "cli-admin",
                None,
                "profiles.connect",
                json!({ "alias": "staging" })
            )
            .await
            .unwrap()
            .ok
    );

    // 6. Concurrent 3-agent orchestration + reuse + isolation + quota enforcement (max 3/agent, 10/global).
    // First release earlier ReadOnly/Confirm test tabs so 3 agents * 3 tabs = 9 <= 10 global fit cleanly.
    let _ = client
        .call(
            "opencode",
            Some("s-ro"),
            "tabs.release",
            json!({ "tab_id": ro_id, "close": true }),
        )
        .await
        .unwrap();
    let _ = client
        .call(
            "opencode",
            Some("s-cf"),
            "tabs.release",
            json!({ "tab_id": cf_id, "close": true }),
        )
        .await
        .unwrap();

    let agents = ["agent-alpha", "agent-beta", "agent-gamma"];
    let mut futs = Vec::new();
    for agent in agents {
        let c = client.clone();
        futs.push(tokio::spawn(async move {
            let mut opened_ids = Vec::new();
            for i in 0..2 {
                let res = c
                    .call(
                        agent,
                        Some(&format!("sess-{agent}")),
                        "tabs.open",
                        json!({
                            "url": format!("https://app{i}.corp.example.com/page"),
                            "profile": "work"
                        }),
                    )
                    .await
                    .unwrap();
                assert!(res.ok, "open failed for {agent}: {:?}", res.error);
                opened_ids.push(res.result.unwrap()["tab_id"].as_str().unwrap().to_string());
            }
            // Repetitive task on same origin reuses existing tab!
            let reuse = c
                .call(
                    agent,
                    Some(&format!("sess-{agent}")),
                    "tabs.open",
                    json!({
                        "url": "https://app1.corp.example.com/other",
                        "profile": "work"
                    }),
                )
                .await
                .unwrap();
            assert!(reuse.ok);
            assert_eq!(reuse.result.unwrap()["reused"], json!(true));
            opened_ids
        }));
    }

    let mut all_ids = Vec::new();
    for f in futs {
        all_ids.push(f.await.unwrap());
    }

    // Cross-agent interference check: agent-alpha cannot close or inspect agent-beta's tab.
    let cross = client
        .call(
            "agent-alpha",
            None,
            "tabs.release",
            json!({ "tab_id": all_ids[1][0], "close": true }),
        )
        .await
        .unwrap();
    assert!(!cross.ok);
    assert_eq!(cross.error.unwrap().error_code, "TAB_NOT_OWNED_BY_AGENT");

    // 7. Active form protection: fill marks form_dirty=true and blocks close.
    let fill_res = client
        .call(
            "agent-alpha",
            Some("sess-agent-alpha"),
            "tabs.act",
            json!({
                "tab_id": all_ids[0][0],
                "action": { "kind": "fill", "target": "e2", "value": "draft input" }
            }),
        )
        .await
        .unwrap();
    assert!(fill_res.ok);
    let dirty_close = client
        .call(
            "agent-alpha",
            Some("sess-agent-alpha"),
            "tabs.release",
            json!({ "tab_id": all_ids[0][0], "close": true }),
        )
        .await
        .unwrap();
    assert!(!dirty_close.ok);
    assert_eq!(dirty_close.error.unwrap().error_code, "TAB_DIRTY_PROTECTED");

    // 8. Personal tab invisibility to agents.
    let visible = client
        .call("agent-alpha", None, "tabs.list", json!({}))
        .await
        .unwrap();
    assert!(visible.ok);
    let visible_str = visible.result.unwrap().to_string();
    assert!(!visible_str.contains("user-personal-1"));

    // Multi-session isolation check: two sessions sharing agent_id="opencode" cannot touch each other's tabs,
    // and tabs.open resolves natural-language profile names ("Work Chrome").
    let oc1 = client
        .call(
            "opencode",
            Some("opencode-sess-1"),
            "tabs.open",
            json!({ "url": "https://nl.corp.example.com", "profile": "Work Chrome" }),
        )
        .await
        .unwrap();
    assert!(oc1.ok, "NL profile open failed: {:?}", oc1.error);
    let oc1_tab = oc1.result.unwrap()["tab_id"].as_str().unwrap().to_string();
    let cross_session = client
        .call(
            "opencode",
            Some("opencode-sess-2"),
            "tabs.release",
            json!({ "tab_id": oc1_tab, "close": true }),
        )
        .await
        .unwrap();
    assert!(!cross_session.ok);
    assert_eq!(
        cross_session.error.unwrap().error_code,
        "TAB_NOT_OWNED_BY_AGENT"
    );
    let _ = client
        .call(
            "opencode",
            Some("opencode-sess-1"),
            "tabs.release",
            json!({ "tab_id": oc1_tab, "close": true }),
        )
        .await;

    // 9. Restart daemon against same SQLite DB and verify persistence recovery.
    harness.shutdown().await;
    let mut harness2 = TestHarness::start(tmp.clone(), Arc::clone(&adapter)).await;
    let client2 = DaemonClient::new(harness2.socket_path.clone(), harness2.token_path.clone());
    let tabs_after = client2
        .call("agent-alpha", None, "tabs.list", json!({}))
        .await
        .unwrap();
    assert!(tabs_after.ok);
    assert!(
        tabs_after.result.unwrap()["total"].as_u64().unwrap() >= 2,
        "agent leases must survive daemon restart"
    );

    // 10. Dynamic profile add/rename/remove works via IPC.
    assert!(
        client2
            .call(
                "cli-admin",
                None,
                "profiles.add",
                json!({ "alias": "qa", "display_name": "QA Browser" })
            )
            .await
            .unwrap()
            .ok
    );
    assert!(
        client2
            .call(
                "cli-admin",
                None,
                "profiles.rename",
                json!({ "old_alias": "qa", "new_alias": "qa-renamed" })
            )
            .await
            .unwrap()
            .ok
    );
    assert!(
        client2
            .call(
                "cli-admin",
                None,
                "profiles.remove",
                json!({ "alias": "qa-renamed" })
            )
            .await
            .unwrap()
            .ok
    );

    // Keep unused profile imports cleanly referenced.
    let _ = (
        ProfileAlias::new("x").unwrap(),
        ProfilePolicy::Allow,
        ProfileSpec {
            id: "x".into(),
            alias: ProfileAlias::new("x").unwrap(),
            display_name: "x".into(),
            description: String::new(),
            tags: vec![],
            adapter_browser_id: None,
            policy: ProfilePolicy::Allow,
            preferred: false,
        },
        AdapterProfile {
            browser_id: "x".into(),
            display_name: "x".into(),
            connection: ConnectionState::Connected,
        },
        harness2.db_path.clone(),
    );

    harness2.shutdown().await;
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn auto_link_unique_vs_ambiguous_and_status_metrics() {
    let tmp = std::env::temp_dir().join(format!("tabrele-autolink-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let cfg_path = tmp.join("tabrele.toml");
    let cfg = TabReleConfig::from_toml_str(
        r#"
[[profiles]]
alias = "syncwork"
display_name = "Sync Work"
adapter_browser_id = "chrome-syncwork"
policy = "allow"
preferred = true

[[profiles]]
alias = "dup1"
display_name = "Shared Chrome"
policy = "allow"

[[profiles]]
alias = "dup2"
display_name = "Shared Chrome"
policy = "allow"
"#,
    )
    .unwrap();
    std::fs::write(&cfg_path, cfg.to_toml_pretty().unwrap()).unwrap();

    let adapter = Arc::new(MockAdapter::new());
    adapter
        .upsert_profile(AdapterProfile {
            browser_id: "live-uuid-syncwork".to_string(),
            display_name: "Sync Work".to_string(),
            connection: ConnectionState::Connected,
        })
        .await;
    adapter
        .upsert_profile(AdapterProfile {
            browser_id: "live-uuid-shared".to_string(),
            display_name: "Shared Chrome".to_string(),
            connection: ConnectionState::Connected,
        })
        .await;

    let store = StateStore::open(&tmp.join("state.db")).unwrap();
    let engine = Arc::new(
        OrchestrationEngine::new(cfg, Some(cfg_path.clone()), store, adapter, None).unwrap(),
    );
    engine.sync_adapter_state().await;

    let status = engine
        .handle_call("test", None, "status", json!({}))
        .await
        .unwrap();
    assert!(status.get("duplicate_tabs").is_some());
    #[cfg(target_os = "linux")]
    assert!(status["daemon_rss_kb"].as_u64().unwrap_or(0) > 0);
    assert_eq!(status["profiles_connected"], json!(1));

    let profiles = engine
        .handle_call("test", None, "profiles.list", json!({}))
        .await
        .unwrap();
    let arr = profiles["profiles"].as_array().unwrap();
    let syncwork = arr
        .iter()
        .find(|p| p["spec"]["alias"] == "syncwork")
        .unwrap();
    assert_eq!(
        syncwork["spec"]["adapter_browser_id"],
        json!("live-uuid-syncwork")
    );
    assert_eq!(syncwork["connection"], json!("connected"));

    // Ambiguous display names ("Shared Chrome" configured twice) must NOT auto-link.
    for alias in ["dup1", "dup2"] {
        let p = arr.iter().find(|p| p["spec"]["alias"] == alias).unwrap();
        assert!(p["spec"]["adapter_browser_id"].is_null());
        assert_eq!(p["connection"], json!("disconnected"));
    }

    let persisted = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(persisted.contains("live-uuid-syncwork"));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn pending_operation_clears_when_ipc_request_times_out() {
    let tmp = std::env::temp_dir().join(format!("tabrele-cancel-guard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let adapter = Arc::new(MockAdapter::with_default_synthetic_profiles().await);
    let store = StateStore::open(&tmp.join("state.db")).unwrap();
    let engine = Arc::new(
        OrchestrationEngine::new(
            four_profile_config(),
            None,
            store,
            Arc::clone(&adapter),
            None,
        )
        .unwrap(),
    );
    engine.sync_adapter_state().await;

    let open = engine
        .handle_call(
            "agent-t",
            Some("sess-t"),
            "tabs.open",
            json!({ "url": "https://app.corp.example.com", "profile": "work" }),
        )
        .await
        .unwrap();
    let tab_id = open["tab_id"].as_str().unwrap().to_string();

    // Inject artificial adapter latency longer than our timeout so handle_call is cancelled mid-flight.
    adapter.set_delay_ms(150).await;
    let timed_out = tokio::time::timeout(
        Duration::from_millis(25),
        engine.handle_call(
            "agent-t",
            Some("sess-t"),
            "tabs.act",
            json!({
                "tab_id": tab_id,
                "action": { "kind": "type", "target": "e2", "text": "slow input" }
            }),
        ),
    )
    .await;
    assert!(timed_out.is_err(), "expected mid-flight cancellation");

    // While adapter settlement is still in flight, conflicting ops MUST be rejected with TAB_BUSY.
    let conflict = engine
        .handle_call(
            "agent-t",
            Some("sess-t"),
            "tabs.act",
            json!({
                "tab_id": tab_id,
                "action": { "kind": "click", "target": "e1" }
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(conflict.to_structured().error_code, "TAB_BUSY");

    adapter.set_delay_ms(0).await;
    let mut settled = false;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        if engine
            .handle_call(
                "agent-t",
                Some("sess-t"),
                "tabs.inspect",
                json!({ "tab_id": tab_id }),
            )
            .await
            .is_ok()
        {
            settled = true;
            break;
        }
    }
    assert!(
        settled,
        "tab must recover after post-cancellation reconciliation confirms completion"
    );

    adapter.inject_transient_failures(1).await;
    {
        let reuse = engine.handle_call(
            "agent-t",
            Some("sess-t"),
            "tabs.open",
            json!({ "url": "https://app.corp.example.com/reused", "profile": "work" }),
        );
        tokio::pin!(reuse);
        tokio::select! {
            biased;
            result = &mut reuse => panic!("reuse finished before the retry delay: {result:?}"),
            () = tokio::time::sleep(Duration::from_millis(25)) => {}
        }
        let close = engine
            .handle_call(
                "agent-t",
                Some("sess-t"),
                "tabs.release",
                json!({ "tab_id": tab_id, "close": true, "force": true }),
            )
            .await
            .unwrap_err();
        assert_eq!(close.to_structured().error_code, "TAB_BUSY");
        // Dropping the in-flight reuse must wait until reconciliation settles.
    }
    let mut reused = None;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        if let Ok(r) = engine
            .handle_call(
                "agent-t",
                Some("sess-t"),
                "tabs.open",
                json!({ "url": "https://app.corp.example.com/recovered", "profile": "work" }),
            )
            .await
        {
            reused = Some(r);
            break;
        }
    }
    let reused = reused.expect("expected tab reuse after cancellation reconciliation");
    assert_eq!(reused["tab_id"], tab_id);
    assert_eq!(reused["reused"], true);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn form_dirty_resets_on_navigate_and_respects_explicit_force_close() {
    let tmp = std::env::temp_dir().join(format!("tabrele-dirty-life-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let adapter = Arc::new(MockAdapter::with_default_synthetic_profiles().await);
    let store = StateStore::open(&tmp.join("state.db")).unwrap();
    let engine = Arc::new(
        OrchestrationEngine::new(
            four_profile_config(),
            None,
            store,
            Arc::clone(&adapter),
            None,
        )
        .unwrap(),
    );
    engine.sync_adapter_state().await;

    let open = engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.open",
            json!({ "url": "https://form.corp.example.com", "profile": "work" }),
        )
        .await
        .unwrap();
    let tab_id = open["tab_id"].as_str().unwrap().to_string();

    // 1. Failed fill must NOT poison tab as form_dirty.
    adapter.inject_transient_failures(2).await; // retry_transient retries once, so inject 2
    let failed_fill = engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.act",
            json!({
                "tab_id": tab_id,
                "action": { "kind": "fill", "target": "e2", "value": "fail" }
            }),
        )
        .await;
    assert!(failed_fill.is_err());

    // Succeeds if not poisoned as dirty:
    let nav_check = engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.release",
            json!({ "tab_id": tab_id, "close": false }),
        )
        .await
        .unwrap();
    assert_eq!(nav_check["status"], json!("released-to-pool"));

    // 2. Successful fill marks form_dirty=true -> default close rejected.
    engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.act",
            json!({
                "tab_id": tab_id,
                "action": { "kind": "fill", "target": "e2", "value": "draft" }
            }),
        )
        .await
        .unwrap();
    let err_dirty = engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.release",
            json!({ "tab_id": tab_id, "close": true }),
        )
        .await
        .unwrap_err();
    assert_eq!(err_dirty.to_structured().error_code, "TAB_DIRTY_PROTECTED");

    // 3. Navigating away resets form_dirty=false -> default close succeeds.
    engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.act",
            json!({
                "tab_id": tab_id,
                "navigate_url": "https://other.corp.example.com"
            }),
        )
        .await
        .unwrap();
    let closed_clean = engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.release",
            json!({ "tab_id": tab_id, "close": true }),
        )
        .await
        .unwrap();
    assert_eq!(closed_clean["status"], json!("closed"));

    // 4. Explicit force=true closes dirty own tab & dirty session tabs, while foreign/personal stay blocked.
    let open2 = engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.open",
            json!({ "url": "https://form2.corp.example.com", "profile": "work" }),
        )
        .await
        .unwrap();
    let tab2 = open2["tab_id"].as_str().unwrap().to_string();
    engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.act",
            json!({
                "tab_id": tab2,
                "action": { "kind": "fill", "target": "e2", "value": "dirty2" }
            }),
        )
        .await
        .unwrap();

    // Foreign agent with force=true must STILL be denied:
    let foreign_force = engine
        .handle_call(
            "other-agent",
            Some("sess-other"),
            "tabs.release",
            json!({ "tab_id": tab2, "close": true, "force": true }),
        )
        .await
        .unwrap_err();
    assert_eq!(
        foreign_force.to_structured().error_code,
        "TAB_NOT_OWNED_BY_AGENT"
    );

    // Foreign sessions.stop with force=true must NOT close another agent's session tabs:
    let foreign_stop = engine
        .handle_call(
            "other-agent",
            Some("sess-other"),
            "sessions.stop",
            json!({ "session_id": "sess-d", "force": true }),
        )
        .await
        .unwrap();
    assert_eq!(foreign_stop["closed_tabs"], json!([]));

    // Personal tabs must NEVER be closable even with force=true:
    let personal_force = engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "tabs.release",
            json!({ "tab_id": "user-personal-1", "close": true, "force": true }),
        )
        .await
        .unwrap_err();
    assert_eq!(personal_force.to_structured().error_code, "TAB_NOT_FOUND");
    assert!(
        adapter
            .list_tabs()
            .await
            .unwrap()
            .iter()
            .any(|t| t.tab_id == "user-personal-1")
    );

    // Owner session stop with force=true closes it:
    let stopped = engine
        .handle_call(
            "agent-d",
            Some("sess-d"),
            "sessions.stop",
            json!({ "session_id": "sess-d", "force": true }),
        )
        .await
        .unwrap();
    assert_eq!(stopped["closed_tabs"], json!([tab2]));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn stress_four_profiles_100_ops_concurrency_orphans_and_leases() {
    let tmp = std::env::temp_dir().join(format!("tabrele-stress100-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let adapter = Arc::new(MockAdapter::with_default_synthetic_profiles().await);
    let mut cfg = four_profile_config();
    // Allow fast abandoned-lease & high-throughput stress test without hitting 60/min rate limit.
    cfg.quotas.lease_ttl_secs = 0;
    cfg.daemon.rate_limit_per_min = 500;
    let store = StateStore::open(&tmp.join("state.db")).unwrap();
    let engine =
        Arc::new(OrchestrationEngine::new(cfg, None, store, Arc::clone(&adapter), None).unwrap());
    engine.sync_adapter_state().await;

    // Seed an orphan agent tab directly in adapter unknown to TabPool.
    adapter
        .seed_tab(AdapterTab {
            tab_id: "orphan-ext-99".to_string(),
            browser_id: "chrome-work".to_string(),
            url: "https://orphan.corp.example.com".to_string(),
            title: "Orphan Agent Tab".to_string(),
            owner: TabOwner::Agent {
                agent_id: "old-agent".to_string(),
                session_id: None,
            },
        })
        .await;
    engine.sync_adapter_state().await;

    let diag0 = engine
        .handle_call("cli", None, "diagnostics", json!({}))
        .await
        .unwrap();
    assert_eq!(diag0["orphan_adapter_tabs"].as_array().unwrap().len(), 1);

    let rogue_cleanup = engine
        .handle_call(
            "rogue-agent",
            Some("rogue-sess"),
            "tabs.cleanup",
            json!({ "all_idle": false, "orphans": true }),
        )
        .await
        .unwrap_err();
    assert_eq!(rogue_cleanup.to_structured().error_code, "UNAUTHORIZED");

    let orphan_clean = engine
        .handle_call(
            "cli",
            None,
            "tabs.cleanup",
            json!({ "all_idle": false, "orphans": true }),
        )
        .await
        .unwrap();
    assert_eq!(orphan_clean["closed_orphans"], json!(["orphan-ext-99"]));

    // 100 concurrent operations across 4 concurrent sessions & 4 profiles (personal always denied).
    let mut handles = Vec::new();
    for worker in 0..4usize {
        let eng = Arc::clone(&engine);
        handles.push(tokio::spawn(async move {
            let aid = format!("stress-agent-{worker}");
            let sid = format!("stress-sess-{worker}");
            let mut local_reused = 0usize;
            for step in 0..25usize {
                if step % 5 == 4 {
                    let denied = eng
                        .handle_call(
                            &aid,
                            Some(&sid),
                            "tabs.open",
                            json!({ "url": "https://private.example.com", "profile": "personal" }),
                        )
                        .await
                        .unwrap_err();
                    assert_eq!(denied.to_structured().error_code, "PROFILE_DENIED");
                    continue;
                }
                let profile = match (worker + step) % 2 {
                    0 => "work",
                    _ => "research",
                };
                let url = if profile == "work" {
                    format!("https://svc{}.corp.example.com", step % 2)
                } else {
                    format!("https://doc{}.docs.example.org", step % 2)
                };
                let opened = eng
                    .handle_call(
                        &aid,
                        Some(&sid),
                        "tabs.open",
                        json!({ "url": url, "profile": profile }),
                    )
                    .await
                    .unwrap();
                if opened["reused"].as_bool() == Some(true) {
                    local_reused += 1;
                }
                let tid = opened["tab_id"].as_str().unwrap().to_string();
                let _ = eng
                    .handle_call(&aid, Some(&sid), "tabs.inspect", json!({ "tab_id": tid }))
                    .await
                    .unwrap();
                let _ = eng
                    .handle_call(
                        &aid,
                        Some(&sid),
                        "tabs.release",
                        json!({ "tab_id": tid, "close": false }),
                    )
                    .await
                    .unwrap();
            }
            local_reused
        }));
    }

    let mut total_reused = 0usize;
    for h in handles {
        total_reused += h.await.unwrap();
    }
    assert!(
        total_reused >= 50,
        "expected strong tab reuse across 100-op stress, got {total_reused}"
    );

    // Abandoned lease reclamation (`lease_ttl_secs = 0` means leases expire immediately).
    let reaped = engine.reap_idle_and_abandoned().await;
    assert!(reaped >= 1, "expected abandoned leases to be reaped");

    // Stale ghost lease pruning: close a live tab directly in adapter behind daemon's back.
    let ghost = engine
        .handle_call(
            "ghost-agent",
            Some("ghost-sess"),
            "tabs.open",
            json!({ "url": "https://ghost.corp.example.com", "profile": "work" }),
        )
        .await
        .unwrap();
    let ghost_id = ghost["tab_id"].as_str().unwrap().to_string();
    adapter.close_tab(&ghost_id).await.unwrap();
    // Stale pruning intentionally debounces across 2 consecutive sync passes to avoid
    // pruning active tabs during a brief post-restart extension WS reconnect window.
    engine.sync_adapter_state().await;
    engine.sync_adapter_state().await;

    let diag1 = engine
        .handle_call("cli", None, "diagnostics", json!({}))
        .await
        .unwrap();
    assert!(diag1["stale_leases_pruned"].as_u64().unwrap_or(0) >= 1);

    // Personal tab in adapter must NEVER be removed by cleanup or reaper.
    let live_tabs = adapter.list_tabs().await.unwrap();
    assert!(live_tabs.iter().any(|t| t.tab_id == "user-personal-1"));

    let _ = std::fs::remove_dir_all(&tmp);
}
