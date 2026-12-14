use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
#[cfg(unix)]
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

        let stream = connect_ipc_stream(&self.socket_path).await?;
        let (reader, mut writer) = tokio::io::split(stream);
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

#[cfg(unix)]
async fn connect_ipc_stream(
    socket_path: &Path,
) -> Result<impl AsyncRead + AsyncWrite, TabReleError> {
    UnixStream::connect(socket_path).await.map_err(|e| {
        TabReleError::AdapterError(format!(
            "cannot connect to tabreled socket at {}: {e}. Start the daemon with `tabreled` or `tabrele service start`.",
            socket_path.display()
        ))
    })
}

#[cfg(windows)]
async fn connect_ipc_stream(
    socket_path: &Path,
) -> Result<impl AsyncRead + AsyncWrite, TabReleError> {
    use std::time::Duration;
    use tokio::net::windows::named_pipe::ClientOptions;

    const ERROR_PIPE_BUSY: i32 = 231;

    let pipe_name = read_windows_pipe_name(socket_path)
        .unwrap_or_else(|| windows_pipe_name_for_path(socket_path));

    let mut attempts = 0u32;
    loop {
        match ClientOptions::new().open(&pipe_name) {
            Ok(client) => return Ok(client),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempts < 40 => {
                attempts += 1;
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(e) => {
                return Err(TabReleError::AdapterError(format!(
                    "cannot connect to tabreled IPC endpoint at {} ({pipe_name}): {e}. Start the daemon with `tabreled` or `tabrele service start`.",
                    socket_path.display()
                )));
            }
        }
    }
}

/// Computes a deterministic local Windows Named Pipe path (`\\.\pipe\tabrele-<hash>`) from an endpoint file path.
#[cfg(windows)]
pub fn windows_pipe_name_for_path(socket_path: &Path) -> String {
    let abs = if socket_path.is_absolute() {
        socket_path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(socket_path))
            .unwrap_or_else(|_| socket_path.to_path_buf())
    };
    let normalized = abs
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in normalized.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!(r"\\.\pipe\tabrele-{hash:016x}-{}", normalized.len())
}

/// Reads the Windows Named Pipe address from a TabRele IPC descriptor file (or returns the path directly if already a pipe).
#[cfg(windows)]
pub fn read_windows_pipe_name(socket_path: &Path) -> Option<String> {
    let raw_str = socket_path.to_string_lossy();
    if raw_str.starts_with(r"\\.\pipe\") {
        return Some(raw_str.into_owned());
    }
    let content = std::fs::read_to_string(socket_path).ok()?;
    for line in content.lines() {
        if let Some(pipe) = line.strip_prefix("pipe=") {
            let trimmed = pipe.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Returns the user's home directory across Unix (`HOME`) and Windows (`HOME`, `USERPROFILE`, `HOMEDRIVE`+`HOMEPATH`).
pub fn user_home_dir() -> Option<PathBuf> {
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return Some(PathBuf::from(home));
    }
    #[cfg(windows)]
    {
        if let Ok(profile) = std::env::var("USERPROFILE")
            && !profile.is_empty()
        {
            return Some(PathBuf::from(profile));
        }
        if let (Ok(drive), Ok(path)) = (std::env::var("HOMEDRIVE"), std::env::var("HOMEPATH"))
            && !drive.is_empty()
            && !path.is_empty()
        {
            return Some(PathBuf::from(format!("{drive}{path}")));
        }
    }
    None
}

/// Default binary installation directory (`$TABRELE_BIN_DIR`, `$XDG_BIN_HOME`, `%LOCALAPPDATA%\tabrele\bin` on Windows, or `~/.local/bin` on Unix).
pub fn default_bin_dir() -> PathBuf {
    if let Ok(val) = std::env::var("TABRELE_BIN_DIR")
        && !val.is_empty()
    {
        return PathBuf::from(val);
    }
    if let Ok(val) = std::env::var("XDG_BIN_HOME")
        && !val.is_empty()
    {
        return PathBuf::from(val);
    }
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.is_empty()
        {
            return PathBuf::from(local).join("tabrele").join("bin");
        }
    }
    if let Some(home) = user_home_dir() {
        return home.join(".local").join("bin");
    }
    PathBuf::from(".tabrele").join("bin")
}

/// Restricts filesystem permissions on sensitive TabRele paths to the current OS user only.
///
/// On Unix: sets mode `0700` for directories and `0600` for files.
/// On Windows: strips inherited ACLs and grants Full Control strictly to the current user's SID via `icacls`.
pub fn restrict_path_permissions(path: &Path, is_dir: bool) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if is_dir { 0o700 } else { 0o600 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::sync::OnceLock;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        static CURRENT_SID: OnceLock<Option<String>> = OnceLock::new();

        let sid = CURRENT_SID.get_or_init(|| {
            let out = std::process::Command::new("whoami")
                .args(["/user", "/fo", "csv", "/nh"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            let text = String::from_utf8_lossy(&out.stdout);
            let line = text.lines().next()?.trim();
            let sid_part = line.rsplit(',').next()?.trim().trim_matches('"');
            if sid_part.starts_with("S-1-") {
                Some(sid_part.to_string())
            } else {
                None
            }
        });

        let Some(sid) = sid.as_deref() else {
            return Ok(());
        };
        let grant = if is_dir {
            format!("*{sid}:(OI)(CI)(F)")
        } else {
            format!("*{sid}:(F)")
        };
        let status = std::process::Command::new("icacls")
            .arg(path)
            .args(["/inheritance:r", "/grant:r", &grant, "/Q"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if !status.success() {
            return Err(std::io::Error::other(format!(
                "icacls failed for {} with status {status}",
                path.display()
            )));
        }
        Ok(())
    }
}

/// Checks whether the local IPC endpoint appears active (handling stale descriptor files on Windows).
pub fn is_ipc_endpoint_active(socket_path: &Path) -> bool {
    #[cfg(not(windows))]
    {
        socket_path.exists()
    }
    #[cfg(windows)]
    {
        if !socket_path.exists() {
            return false;
        }
        if let Ok(content) = std::fs::read_to_string(socket_path)
            && let Some(pid_line) = content.lines().find(|l| l.starts_with("pid="))
            && let Ok(pid) = pid_line.trim_start_matches("pid=").trim().parse::<u32>()
        {
            return is_windows_pid_alive(pid);
        }
        true
    }
}

#[cfg(windows)]
fn is_windows_pid_alive(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(out) = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return true;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let pid_token = format!("\"{pid}\"");
    text.lines().any(|line| line.contains(&pid_token))
}

/// Config path: `$XDG_CONFIG_HOME/tabrele/tabrele.toml` (`%APPDATA%\tabrele\tabrele.toml` on Windows, `~/.config/tabrele/tabrele.toml` on Unix).
pub fn default_config_path() -> PathBuf {
    platform_config_root().join("tabrele").join("tabrele.toml")
}

/// State DB path: `$XDG_STATE_HOME/tabrele/state.db` (`%LOCALAPPDATA%\tabrele\state.db` on Windows, `~/.local/state/tabrele/state.db` on Unix).
pub fn default_state_db_path() -> PathBuf {
    platform_state_root().join("tabrele").join("state.db")
}

/// Log directory: `$XDG_STATE_HOME/tabrele/logs` (`%LOCALAPPDATA%\tabrele\logs` on Windows, `~/.local/state/tabrele/logs` on Unix).
pub fn default_log_dir() -> PathBuf {
    platform_state_root().join("tabrele").join("logs")
}

/// Daemon auth token path: `$XDG_DATA_HOME/tabrele/daemon-token` (`%LOCALAPPDATA%\tabrele\daemon-token` on Windows).
pub fn default_token_path() -> PathBuf {
    platform_data_root().join("tabrele").join("daemon-token")
}

/// Isolated upstream relay state directory: `$XDG_DATA_HOME/tabrele/browse-relay` (`%LOCALAPPDATA%\tabrele\browse-relay` on Windows).
pub fn default_browse_xdg_root() -> PathBuf {
    platform_data_root().join("tabrele").join("browse-relay")
}

/// Runtime IPC endpoint path: `$XDG_RUNTIME_DIR/tabrele/tabreled.sock` (Windows: `%LOCALAPPDATA%\tabrele\tabreled.sock`; Unix fallback: `$XDG_STATE_HOME/tabrele/tabreled.sock`).
pub fn default_socket_path() -> PathBuf {
    if let Ok(rt) = std::env::var("XDG_RUNTIME_DIR")
        && !rt.is_empty()
    {
        return PathBuf::from(rt).join("tabrele").join("tabreled.sock");
    }
    platform_state_root().join("tabrele").join("tabreled.sock")
}

fn platform_config_root() -> PathBuf {
    if let Ok(val) = std::env::var("XDG_CONFIG_HOME")
        && !val.is_empty()
    {
        return PathBuf::from(val);
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA")
            && !appdata.is_empty()
        {
            return PathBuf::from(appdata);
        }
    }
    if let Some(home) = user_home_dir() {
        #[cfg(windows)]
        return home.join("AppData").join("Roaming");
        #[cfg(not(windows))]
        return home.join(".config");
    }
    PathBuf::from(".tabrele")
}

fn platform_data_root() -> PathBuf {
    if let Ok(val) = std::env::var("XDG_DATA_HOME")
        && !val.is_empty()
    {
        return PathBuf::from(val);
    }
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.is_empty()
        {
            return PathBuf::from(local);
        }
    }
    if let Some(home) = user_home_dir() {
        #[cfg(windows)]
        return home.join("AppData").join("Local");
        #[cfg(not(windows))]
        return home.join(".local/share");
    }
    PathBuf::from(".tabrele")
}

fn platform_state_root() -> PathBuf {
    if let Ok(val) = std::env::var("XDG_STATE_HOME")
        && !val.is_empty()
    {
        return PathBuf::from(val);
    }
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.is_empty()
        {
            return PathBuf::from(local);
        }
    }
    if let Some(home) = user_home_dir() {
        #[cfg(windows)]
        return home.join("AppData").join("Local");
        #[cfg(not(windows))]
        return home.join(".local/state");
    }
    PathBuf::from(".tabrele")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_user_home_and_default_paths() {
        assert!(user_home_dir().is_some());
        assert!(default_config_path().ends_with("tabrele.toml"));
        assert!(default_state_db_path().ends_with("state.db"));
        assert!(default_token_path().ends_with("daemon-token"));
        assert!(default_socket_path().ends_with("tabreled.sock"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_named_pipe_is_deterministic_and_case_insensitive() {
        let p1 = PathBuf::from(r"C:\Users\Test\AppData\Local\tabrele\tabreled.sock");
        let p2 = PathBuf::from(r"c:/users/test/appdata/local/tabrele/tabreled.sock");
        let n1 = windows_pipe_name_for_path(&p1);
        let n2 = windows_pipe_name_for_path(&p2);
        assert_eq!(n1, n2);
        assert!(n1.starts_with(r"\\.\pipe\tabrele-"));
    }

    #[test]
    fn restricts_permissions_on_temp_file() {
        let tmp = std::env::temp_dir().join(format!(
            "tabrele-perm-test-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&tmp, "secret").unwrap();
        restrict_path_permissions(&tmp, false).unwrap();
        let _ = std::fs::remove_file(&tmp);
    }
}
