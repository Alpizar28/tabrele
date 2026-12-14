use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use rand::Rng;
use tabrele_core::{BrowserAdapter, IpcRequest, IpcResponse, TabReleError, constant_time_eq};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tracing::{error, warn};

use crate::engine::OrchestrationEngine;

const MAX_REQUEST_BYTES: usize = 256 * 1024;

/// Ensures a secure 32-byte hex Bearer token exists at `token_path` (`0600` file, `0700` dir).
pub fn ensure_auth_token(token_path: &Path) -> anyhow::Result<String> {
    if let Some(parent) = token_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }

    if token_path.exists() {
        let existing = std::fs::read_to_string(token_path)
            .with_context(|| format!("failed to read token {}", token_path.display()))?;
        let trimmed = existing.trim().to_string();
        if trimmed.len() >= 32 {
            return Ok(trimmed);
        }
    }

    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(token_path, format!("{hex}\n"))
        .with_context(|| format!("failed to write token {}", token_path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(token_path, std::fs::Permissions::from_mode(0o600))?;
    }

    Ok(hex)
}

/// Binds the local Unix Domain Socket (`0700` dir, `0600` socket) and serves requests until `stop`.
pub async fn serve_unix<A: BrowserAdapter + 'static>(
    socket_path: &Path,
    expected_token: String,
    request_timeout: Duration,
    engine: Arc<OrchestrationEngine<A>>,
    stop: impl std::future::Future<Output = ()>,
) -> anyhow::Result<()> {
    if let Some(parent) = socket_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }

    if socket_path.exists() {
        std::fs::remove_file(socket_path)
            .with_context(|| format!("failed to remove stale socket {}", socket_path.display()))?;
    }

    let listener = UnixListener::bind(socket_path)
        .with_context(|| format!("failed to bind Unix socket {}", socket_path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600))?;
    }

    let expected = Arc::new(expected_token);
    tokio::pin!(stop);

    loop {
        tokio::select! {
            _ = &mut stop => {
                break;
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => {
                        let eng = Arc::clone(&engine);
                        let tok = Arc::clone(&expected);
                        tokio::spawn(async move {
                            if let Err(err) = handle_connection(stream, &tok, request_timeout, eng).await {
                                warn!(error = %err, "IPC client connection error");
                            }
                        });
                    }
                    Err(err) => {
                        error!(error = %err, "Unix listener accept error");
                    }
                }
            }
        }
    }

    let _ = std::fs::remove_file(socket_path);
    Ok(())
}

async fn handle_connection<A: BrowserAdapter + 'static>(
    stream: UnixStream,
    expected_token: &str,
    request_timeout: Duration,
    engine: Arc<OrchestrationEngine<A>>,
) -> anyhow::Result<()> {
    // Enforce same-UID peer credential check on Linux.
    #[cfg(target_os = "linux")]
    {
        let cred = stream.peer_cred()?;
        let current_uid = unsafe_current_uid();
        if cred.uid() != current_uid {
            return Err(anyhow::anyhow!(
                "rejected IPC connection from foreign UID {}",
                cred.uid()
            ));
        }
    }

    let (reader, mut writer) = stream.into_split();
    let mut buf_reader = BufReader::new(reader);
    let mut line = String::new();
    let n = buf_reader.read_line(&mut line).await?;
    if n == 0 {
        return Ok(());
    }
    if line.len() > MAX_REQUEST_BYTES {
        let resp = IpcResponse::failure(
            "0",
            &TabReleError::PayloadTooLarge {
                max_bytes: MAX_REQUEST_BYTES,
            },
        );
        let mut raw = serde_json::to_string(&resp)?;
        raw.push('\n');
        writer.write_all(raw.as_bytes()).await?;
        return Ok(());
    }

    let req: IpcRequest = match serde_json::from_str(line.trim()) {
        Ok(r) => r,
        Err(e) => {
            let resp = IpcResponse::failure(
                "0",
                &TabReleError::ConfigInvalid(format!("invalid JSON request: {e}")),
            );
            let mut raw = serde_json::to_string(&resp)?;
            raw.push('\n');
            writer.write_all(raw.as_bytes()).await?;
            return Ok(());
        }
    };

    let response = if !constant_time_eq(req.token.as_bytes(), expected_token.as_bytes()) {
        IpcResponse::failure(
            &req.id,
            &TabReleError::Unauthorized("invalid daemon bearer token".to_string()),
        )
    } else {
        match tokio::time::timeout(
            request_timeout,
            engine.handle_call(
                &req.agent_id,
                req.session_id.as_deref(),
                &req.method,
                req.params,
            ),
        )
        .await
        {
            Ok(Ok(val)) => IpcResponse::success(&req.id, val),
            Ok(Err(err)) => IpcResponse::failure(&req.id, &err),
            Err(_) => IpcResponse::failure(
                &req.id,
                &TabReleError::AdapterError("daemon request timed out".to_string()),
            ),
        }
    };

    let mut out = serde_json::to_string(&response)?;
    out.push('\n');
    writer.write_all(out.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn unsafe_current_uid() -> u32 {
    // Read effective UID safely via /proc/self/status without adding libc direct dependency.
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:")
                && let Some(euid) = rest.split_whitespace().nth(1)
                && let Ok(uid) = euid.parse::<u32>()
            {
                return uid;
            }
        }
    }
    0
}
