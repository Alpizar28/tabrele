use std::path::PathBuf;

use tabrele_browser_adapters::{BrowseAdapter, BrowseAdapterConfig, UPSTREAM_BROWSE_VERSION};
use tabrele_core::BrowserAdapter;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn browse_adapter_handles_http_auth_and_status_wire_contract() {
    let tmp = std::env::temp_dir().join(format!("tabrele-browse-wire-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let data_browse = tmp.join("data").join("browse");
    std::fs::create_dir_all(&data_browse).unwrap();
    let token_path = data_browse.join("relay-token");
    std::fs::write(&token_path, "test-relay-token-123456\n").unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");

                let body = if first_line.starts_with("GET /version") {
                    format!(
                        r#"{{"version":"{UPSTREAM_BROWSE_VERSION}","runtime":"rust","managed":true}}"#
                    )
                } else if first_line.starts_with("POST /tools/call")
                    && req.contains("Bearer test-relay-token-123456")
                    && req.contains("\"status\"")
                {
                    r#"{"structuredContent":{"connected":true,"extension":{"browsers":[{"id":"chrome-work","name":"Chrome - Work"}]}}}"#.to_string()
                } else if first_line.starts_with("POST /tools/call")
                    && req.contains("Bearer test-relay-token-123456")
                    && req.contains("\"tabs\"")
                {
                    r#"{"structuredContent":{"tabs":[{"tab":42,"browser":"chrome-work","url":"https://docs.example.com","title":"Docs","lent":true}]}}"#.to_string()
                } else {
                    r#"{"error":"unauthorized"}"#.to_string()
                };

                let status_line = if body.contains("unauthorized") {
                    "HTTP/1.1 401 Unauthorized"
                } else {
                    "HTTP/1.1 200 OK"
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });

    let adapter = BrowseAdapter::new(BrowseAdapterConfig {
        relay_host: "127.0.0.1".to_string(),
        relay_port: port,
        binary_path: None,
        token_path: Some(token_path.display().to_string()),
        isolated_xdg_root: Some(tmp.clone()),
        request_timeout_secs: 5,
        auto_start: false,
    });

    let health = adapter.health().await.unwrap();
    assert!(health.reachable);
    assert_eq!(
        health.upstream_version.as_deref(),
        Some(UPSTREAM_BROWSE_VERSION)
    );

    let profiles = adapter.list_profiles().await.unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].browser_id, "chrome-work");

    let tabs = adapter.list_tabs().await.unwrap();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].tab_id, "42");
    assert!(matches!(tabs[0].owner, tabrele_core::TabOwner::UserLent));

    drop(server);
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = PathBuf::from(".");
}

#[tokio::test]
async fn browse_adapter_cancels_underlying_http_request_on_timeout() {
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::Notify;

    let tmp = std::env::temp_dir().join(format!("tabrele-browse-cancel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let data_browse = tmp.join("data").join("browse");
    std::fs::create_dir_all(&data_browse).unwrap();
    let token_path = data_browse.join("relay-token");
    std::fs::write(&token_path, "cancel-token-123456\n").unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let client_dropped = Arc::new(Notify::new());
    let dropped_tx = Arc::clone(&client_dropped);

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let dropped = Arc::clone(&dropped_tx);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                if first_line.starts_with("GET /version") {
                    let body = format!(
                        r#"{{"version":"{UPSTREAM_BROWSE_VERSION}","runtime":"rust","managed":true}}"#
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }
                // Hold /tools/call response open until the client drops its HTTP socket.
                let mut drain = [0u8; 64];
                let _ = stream.read(&mut drain).await;
                dropped.notify_waiters();
            });
        }
    });

    let adapter = BrowseAdapter::new(BrowseAdapterConfig {
        relay_host: "127.0.0.1".to_string(),
        relay_port: port,
        binary_path: None,
        token_path: Some(token_path.display().to_string()),
        isolated_xdg_root: Some(tmp.clone()),
        request_timeout_secs: 5,
        auto_start: false,
    });

    let notified = client_dropped.notified();
    let timed_out = tokio::time::timeout(
        Duration::from_millis(80),
        adapter.act(
            "42",
            tabrele_core::BrowserAction::Click {
                target: "e1".to_string(),
            },
        ),
    )
    .await;
    assert!(timed_out.is_err(), "expected HTTP act call to time out");

    let eof_seen = tokio::time::timeout(Duration::from_millis(500), notified).await;
    assert!(
        eof_seen.is_ok(),
        "underlying Browse HTTP TCP socket must close promptly upon timeout cancellation"
    );

    drop(server);
    let _ = std::fs::remove_dir_all(&tmp);
}
