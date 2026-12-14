use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use crate::error::{StructuredError, TabReleError};

/// Line-delimited authenticated IPC request sent over Unix socket from `tabrele` / `tabrele-mcp` to `tabreled`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcRequest {
    pub id: String,
    pub token: String,
    pub agent_id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// Line-delimited IPC response returned by `tabreled`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub id: String,
    pub ok: bool,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<StructuredError>,
}

impl IpcResponse {
    pub fn success(id: impl Into<String>, result: Value) -> Self {
        Self {
            id: id.into(),
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn failure(id: impl Into<String>, err: &TabReleError) -> Self {
        Self {
            id: id.into(),
            ok: false,
            result: None,
            error: Some(err.to_structured()),
        }
    }
}

/// Async client talking to `tabreled` over a local Unix domain socket with Bearer token auth.
#[derive(Debug, Clone)]
pub struct DaemonClient {
    socket_path: PathBuf,
    token_path: PathBuf,
}

impl DaemonClient {
    pub fn new(socket_path: PathBuf, token_path: PathBuf) -> Self {
        Self {
            socket_path,
            token_path,
        }
    }

    pub fn from_defaults() -> Self {
        Self {
            socket_path: default_socket_path(),
            token_path: default_token_path(),
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn token_path(&self) -> &Path {
        &self.token_path
    }

    /// Sends one authenticated request to `tabreled` and awaits the response line.
    pub async fn call(
        &self,
        agent_id: &str,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<IpcResponse, TabReleError> {
        let token = std::fs::read_to_string(&self.token_path)
            .map_err(|e| {
                TabReleError::Unauthorized(format!(
                    "failed to read daemon token at {}: {e}",
                    self.token_path.display()
                ))
            })?
            .trim()
            .to_string();

        let stream = UnixStream::connect(&self.socket_path).await.map_err(|e| {
            TabReleError::AdapterError(format!(
                "cannot connect to tabreled socket at {}: {e}. Start the daemon with `tabreled` or `tabrele service start`.",
                self.socket_path.display()
            ))
        })?;

        let (reader, mut writer) = stream.into_split();
        let req = IpcRequest {
            id: format!("req-{}", method),
            token,
            agent_id: agent_id.to_string(),
            session_id: session_id.map(str::to_string),
            method: method.to_string(),
            params,
        };
        let mut line = serde_json::to_string(&req)
            .map_err(|e| TabReleError::AdapterError(format!("serialize error: {e}")))?;
        line.push('\n');

        writer
            .write_all(line.as_bytes())
            .await
            .map_err(|e| TabReleError::AdapterError(format!("socket write failed: {e}")))?;
        writer
            .flush()
            .await
            .map_err(|e| TabReleError::AdapterError(format!("socket flush failed: {e}")))?;

        let mut buf = String::new();
        let mut buf_reader = BufReader::new(reader);
        let n = buf_reader
            .read_line(&mut buf)
            .await
            .map_err(|e| TabReleError::AdapterError(format!("socket read failed: {e}")))?;
        if n == 0 {
            return Err(TabReleError::AdapterError(
                "tabreled closed the connection before responding".to_string(),
            ));
        }

        serde_json::from_str::<IpcResponse>(buf.trim())
            .map_err(|e| TabReleError::AdapterError(format!("invalid IPC response JSON: {e}")))
    }
}

/// XDG config path: `$XDG_CONFIG_HOME/tabrele/tabrele.toml` or `~/.config/tabrele/tabrele.toml`.
pub fn default_config_path() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
        .join("tabrele")
        .join("tabrele.toml")
}

/// XDG state DB path: `$XDG_STATE_HOME/tabrele/state.db` or `~/.local/state/tabrele/state.db`.
pub fn default_state_db_path() -> PathBuf {
    xdg_dir("XDG_STATE_HOME", ".local/state")
        .join("tabrele")
        .join("state.db")
}

/// XDG log directory: `$XDG_STATE_HOME/tabrele/logs` or `~/.local/state/tabrele/logs`.
pub fn default_log_dir() -> PathBuf {
    xdg_dir("XDG_STATE_HOME", ".local/state")
        .join("tabrele")
        .join("logs")
}

/// XDG daemon auth token path: `$XDG_DATA_HOME/tabrele/daemon-token`.
pub fn default_token_path() -> PathBuf {
    xdg_dir("XDG_DATA_HOME", ".local/share")
        .join("tabrele")
        .join("daemon-token")
}

/// XDG isolated upstream relay state directory: `$XDG_DATA_HOME/tabrele/browse-relay`.
pub fn default_browse_xdg_root() -> PathBuf {
    xdg_dir("XDG_DATA_HOME", ".local/share")
        .join("tabrele")
        .join("browse-relay")
}

/// XDG runtime Unix socket path: `$XDG_RUNTIME_DIR/tabrele/tabreled.sock` (fallback `$XDG_STATE_HOME/tabrele/tabreled.sock`).
pub fn default_socket_path() -> PathBuf {
    if let Ok(rt) = std::env::var("XDG_RUNTIME_DIR")
        && !rt.is_empty()
    {
        return PathBuf::from(rt).join("tabrele").join("tabreled.sock");
    }
    xdg_dir("XDG_STATE_HOME", ".local/state")
        .join("tabrele")
        .join("tabreled.sock")
}

fn xdg_dir(env_key: &str, home_fallback: &str) -> PathBuf {
    if let Ok(val) = std::env::var(env_key)
        && !val.is_empty()
    {
        return PathBuf::from(val);
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home).join(home_fallback);
    }
    PathBuf::from(".tabrele")
}
