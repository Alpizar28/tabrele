use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tabrele_browser_adapters::MockAdapter;
use tabrele_core::TabReleConfig;
use tabrele_daemon::{OrchestrationEngine, StateStore, ensure_auth_token, serve_unix};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::Notify;

#[tokio::test]
async fn mcp_stdio_end_to_end_protocol_and_loop_guard() {
    let tmp = std::env::temp_dir().join(format!("tabrele-mcp-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    let sock = tmp.join("tabreled.sock");
    let tok_file = tmp.join("daemon-token");
    let db_file = tmp.join("state.db");

    let cfg = TabReleConfig::from_toml_str(
        r#"
[[profiles]]
alias = "work"
display_name = "Work Chrome"
tags = ["work"]
adapter_browser_id = "chrome-work"
policy = "allow"
preferred = true

[[routing]]
pattern = "*.corp.example.com"
profile = "work"
"#,
    )
    .unwrap();

    let adapter = Arc::new(MockAdapter::with_default_synthetic_profiles().await);
    let token = ensure_auth_token(&tok_file).unwrap();
    let store = StateStore::open(&db_file).unwrap();
    let engine = Arc::new(OrchestrationEngine::new(cfg, None, store, adapter, None).unwrap());
    engine.sync_adapter_state().await;

    let stop = Arc::new(Notify::new());
    let stop_rx = Arc::clone(&stop);
    let sock_c = sock.clone();
    let daemon_task = tokio::spawn(async move {
        serve_unix(&sock_c, token, Duration::from_secs(5), engine, async move {
            stop_rx.notified().await
        })
        .await
        .unwrap();
    });

    for _ in 0..40 {
        if sock.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let mcp_bin = env!("CARGO_BIN_EXE_tabrele-mcp");
    let mut child = Command::new(mcp_bin)
        .arg("--socket")
        .arg(&sock)
        .arg("--token-file")
        .arg(&tok_file)
        .arg("--agent-id")
        .arg("opencode-e2e")
        .arg("--session-id")
        .arg("sess-e2e-1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn tabrele-mcp");

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);

    async fn rpc(
        stdin: &mut tokio::process::ChildStdin,
        reader: &mut BufReader<tokio::process::ChildStdout>,
        msg: Value,
    ) -> Value {
        let mut s = serde_json::to_string(&msg).unwrap();
        s.push('\n');
        stdin.write_all(s.as_bytes()).await.unwrap();
        stdin.flush().await.unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        serde_json::from_str(line.trim()).unwrap()
    }

    // 1. Initialize
    let init = rpc(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "e2e-test", "version": "1.0" }
            }
        }),
    )
    .await;
    assert!(init.get("result").is_some(), "init failed: {init}");

    let notif = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n";
    stdin.write_all(notif.as_bytes()).await.unwrap();
    stdin.flush().await.unwrap();

    // 2. List all 12 tools
    let tools = rpc(
        &mut stdin,
        &mut reader,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
    )
    .await;
    let tool_arr = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tool_arr.len(), 12, "expected 12 compact MCP tools");

    // 3. Open tab + inspect in a single compound MCP call
    let opened = rpc(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "tabrele_open",
                "arguments": {
                    "url": "https://portal.corp.example.com/home",
                    "inspect": true,
                    "max_items": 40
                }
            }
        }),
    )
    .await;
    let open_payload: Value =
        serde_json::from_str(opened["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(open_payload["ok"], json!(true));
    assert!(
        open_payload["data"]["outline"]
            .as_str()
            .unwrap()
            .contains("UNTRUSTED_WEB_CONTENT_START")
    );
    let tab_id = open_payload["data"]["tab_id"].as_str().unwrap().to_string();

    // 4. Typed action + inspect in a single compound MCP call
    let insp = rpc(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "tabrele_act",
                "arguments": {
                    "tab_id": tab_id,
                    "kind": "click",
                    "target": "e1",
                    "inspect": true,
                    "max_items": 40
                }
            }
        }),
    )
    .await;
    let insp_payload: Value =
        serde_json::from_str(insp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(insp_payload["ok"], json!(true));
    assert!(
        insp_payload["data"]["outline"]
            .as_str()
            .unwrap()
            .contains("UNTRUSTED_WEB_CONTENT_START")
    );

    // 5. Trigger loop guard after 3 consecutive identical failing calls
    for req_id in 5..=8 {
        let res = rpc(
            &mut stdin,
            &mut reader,
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "tools/call",
                "params": {
                    "name": "tabrele_open",
                    "arguments": { "url": "chrome://settings", "profile": "work" }
                }
            }),
        )
        .await;
        let p: Value =
            serde_json::from_str(res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(p["ok"], json!(false));
        if req_id == 8 {
            assert_eq!(p["error"]["error_code"], json!("RETRY_LOOP_STOPPED"));
        }
    }

    // 6. Session end cleans up session tabs
    let end = rpc(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "tabrele_session_end",
                "arguments": {}
            }
        }),
    )
    .await;
    let end_payload: Value =
        serde_json::from_str(end["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(end_payload["ok"], json!(true));

    drop(stdin);
    let _ = child.wait().await;
    stop.notify_waiters();
    let _ = daemon_task.await;
    let _ = std::fs::remove_dir_all(&tmp);
}
