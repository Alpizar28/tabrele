use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use rand::Rng;
use tabrele_core::{
    BrowserAdapter, IpcRequest, IpcResponse, TabReleError, constant_time_eq,
    restrict_path_permissions,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
#[cfg(unix)]
use tokio::net::UnixListener;
use tokio::sync::watch;
use tracing::{error, warn};

use crate::engine::OrchestrationEngine;

const MAX_REQUEST_BYTES: usize = 256 * 1024;

/// Ensures a secure 32-byte hex Bearer token exists at `token_path` (`0600`/user-only ACL file, `0700`/user-only ACL dir).
pub fn ensure_auth_token(token_path: &Path) -> anyhow::Result<String> {
    if let Some(parent) = token_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
        let _ = restrict_path_permissions(parent, true);
    }

    if token_path.exists() {
        let _ = restrict_path_permissions(token_path, false);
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

    restrict_path_permissions(token_path, false)?;

    Ok(hex)
}

/// Binds the local IPC endpoint (Unix Domain Socket on Unix; local-only Named Pipe + descriptor on Windows)
/// and serves requests until `stop`.
pub async fn serve_unix<A: BrowserAdapter + 'static>(
    socket_path: &Path,
    expected_token: String,
    request_timeout: Duration,
    engine: Arc<OrchestrationEngine<A>>,
    stop: impl std::future::Future<Output = ()>,
) -> anyhow::Result<()> {
    serve_ipc_with_shutdown(
        socket_path,
        expected_token,
        request_timeout,
        engine,
        stop,
        None,
    )
    .await
}

/// Same as [`serve_unix`], with an optional `shutdown_tx` channel triggered by authenticated `daemon.shutdown` calls.
pub async fn serve_ipc_with_shutdown<A: BrowserAdapter + 'static>(
    socket_path: &Path,
    expected_token: String,
    request_timeout: Duration,
    engine: Arc<OrchestrationEngine<A>>,
    stop: impl std::future::Future<Output = ()>,
    shutdown_tx: Option<watch::Sender<bool>>,
) -> anyhow::Result<()> {
    if let Some(parent) = socket_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
        let _ = restrict_path_permissions(parent, true);
    }

    #[cfg(unix)]
    {
        serve_unix_impl(
            socket_path,
            expected_token,
            request_timeout,
            engine,
            stop,
            shutdown_tx,
        )
        .await
    }

    #[cfg(windows)]
    {
        serve_windows_named_pipe(
            socket_path,
            expected_token,
            request_timeout,
            engine,
            stop,
            shutdown_tx,
        )
        .await
    }
}

#[cfg(unix)]
async fn serve_unix_impl<A: BrowserAdapter + 'static>(
    socket_path: &Path,
    expected_token: String,
    request_timeout: Duration,
    engine: Arc<OrchestrationEngine<A>>,
    stop: impl std::future::Future<Output = ()>,
    shutdown_tx: Option<watch::Sender<bool>>,
) -> anyhow::Result<()> {
    if socket_path.exists() {
        std::fs::remove_file(socket_path)
            .with_context(|| format!("failed to remove stale socket {}", socket_path.display()))?;
    }

    let listener = UnixListener::bind(socket_path)
        .with_context(|| format!("failed to bind Unix socket {}", socket_path.display()))?;

    restrict_path_permissions(socket_path, false)?;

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
                        let sd = shutdown_tx.clone();
                        tokio::spawn(async move {
                            #[cfg(target_os = "linux")]
                            {
                                match stream.peer_cred() {
                                    Ok(cred) => {
                                        let current_uid = unsafe_current_uid();
                                        if cred.uid() != current_uid {
                                            warn!(
                                                uid = cred.uid(),
                                                "rejected IPC connection from foreign UID"
                                            );
                                            return;
                                        }
                                    }
                                    Err(err) => {
                                        warn!(error = %err, "failed to inspect peer_cred");
                                        return;
                                    }
                                }
                            }
                            if let Err(err) = handle_connection(stream, &tok, request_timeout, eng, sd).await {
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

#[cfg(windows)]
fn create_owner_only_named_pipe(
    pipe_name: &str,
    first_instance: bool,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    use std::ffi::c_void;
    use std::ptr;

    use tabrele_core::current_user_sid;
    use tokio::net::windows::named_pipe::ServerOptions;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

    struct OwnedSecDesc(*mut c_void);
    impl Drop for OwnedSecDesc {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    LocalFree(self.0);
                }
            }
        }
    }

    let mut opts = ServerOptions::new();
    opts.first_pipe_instance(first_instance)
        .reject_remote_clients(true);

    if let Some(sid) = current_user_sid() {
        // Protected DACL granting Generic All strictly to the current OS user SID (no Everyone/Users/inherited ACEs).
        let sddl = format!("D:P(A;;GA;;;{sid})");
        let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
        let mut sd_ptr: *mut c_void = ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut sd_ptr,
                ptr::null_mut(),
            )
        };
        if ok != 0 && !sd_ptr.is_null() {
            let _sd_guard = OwnedSecDesc(sd_ptr);
            let mut sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd_ptr,
                bInheritHandle: 0,
            };
            return unsafe {
                opts.create_with_security_attributes_raw(
                    pipe_name,
                    (&mut sa as *mut SECURITY_ATTRIBUTES).cast::<c_void>(),
                )
            };
        }
        warn!(
            "failed to build owner-only SDDL security descriptor for named pipe; falling back to default process DACL"
        );
    }

    opts.create(pipe_name)
}

#[cfg(windows)]
async fn serve_windows_named_pipe<A: BrowserAdapter + 'static>(
    socket_path: &Path,
    expected_token: String,
    request_timeout: Duration,
    engine: Arc<OrchestrationEngine<A>>,
    stop: impl std::future::Future<Output = ()>,
    shutdown_tx: Option<watch::Sender<bool>>,
) -> anyhow::Result<()> {
    use tabrele_core::windows_pipe_name_for_path;

    let pipe_name = windows_pipe_name_for_path(socket_path);
    let mut server = create_owner_only_named_pipe(&pipe_name, true).with_context(|| {
        format!(
            "failed to create local Windows named pipe {pipe_name} for {}",
            socket_path.display()
        )
    })?;

    // Write local endpoint descriptor with user-only NTFS ACL so CLI/MCP and tests can discover it.
    let descriptor = format!("pipe={pipe_name}\npid={}\n", std::process::id());
    std::fs::write(socket_path, descriptor).with_context(|| {
        format!(
            "failed to write IPC endpoint descriptor {}",
            socket_path.display()
        )
    })?;
    let _ = restrict_path_permissions(socket_path, false);

    let expected = Arc::new(expected_token);
    tokio::pin!(stop);

    loop {
        tokio::select! {
            _ = &mut stop => {
                break;
            }
            connected = server.connect() => {
                match connected {
                    Ok(()) => {
                        let connected_stream = server;
                        server = match create_owner_only_named_pipe(&pipe_name, false) {
                            Ok(next) => next,
                            Err(err) => {
                                error!(error = %err, pipe = %pipe_name, "failed to create next named pipe instance");
                                break;
                            }
                        };
                        let eng = Arc::clone(&engine);
                        let tok = Arc::clone(&expected);
                        let sd = shutdown_tx.clone();
                        tokio::spawn(async move {
                            if let Err(err) = handle_connection(connected_stream, &tok, request_timeout, eng, sd).await {
                                warn!(error = %err, "IPC client connection error");
                            }
                        });
                    }
                    Err(err) => {
                        error!(error = %err, "Windows named pipe accept error");
                    }
                }
            }
        }
    }

    let _ = std::fs::remove_file(socket_path);
    Ok(())
}

async fn handle_connection<S, A>(
    stream: S,
    expected_token: &str,
    request_timeout: Duration,
    engine: Arc<OrchestrationEngine<A>>,
    shutdown_tx: Option<watch::Sender<bool>>,
) -> anyhow::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: BrowserAdapter + 'static,
{
    let (reader, mut writer) = tokio::io::split(stream);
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

    let mut trigger_shutdown = false;
    let response = if !constant_time_eq(req.token.as_bytes(), expected_token.as_bytes()) {
        IpcResponse::failure(
            &req.id,
            &TabReleError::Unauthorized("invalid daemon bearer token".to_string()),
        )
    } else if req.method == "daemon.shutdown" {
        trigger_shutdown = true;
        IpcResponse::success(&req.id, serde_json::json!({ "shutting_down": true }))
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
    if trigger_shutdown && let Some(tx) = shutdown_tx {
        let _ = tx.send(true);
    }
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
