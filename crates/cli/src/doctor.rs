use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use tabrele_browser_adapters::{UPSTREAM_BROWSE_COMMIT, UPSTREAM_BROWSE_VERSION};
use tabrele_core::{TabReleConfig, default_config_path, default_socket_path, default_token_path};

#[derive(Debug, Serialize)]
pub struct DoctorReport {
    pub tabrele_version: &'static str,
    pub pinned_upstream: String,
    pub chrome: String,
    pub systemd_user: String,
    pub upstream_browse: String,
    pub opencode: String,
    pub config_path: String,
    pub config_valid: bool,
    pub daemon_socket_present: bool,
    pub daemon_token_present: bool,
    pub warnings: Vec<String>,
}

fn check_cmd(bin: &str, args: &[&str]) -> Option<String> {
    Command::new(bin)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.lines().next().unwrap_or("").trim().to_string())
}

fn check_systemd_user() -> String {
    let sys_state = Command::new("systemctl")
        .args(["--user", "is-system-running"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.lines().next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty());
    let svc_state = Command::new("systemctl")
        .args(["--user", "is-active", "tabreled.service"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.lines().next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty());
    match (sys_state, svc_state) {
        (Some(sys), Some(svc)) => format!("{sys} (tabreled.service: {svc})"),
        (Some(sys), None) => sys,
        _ => "unavailable".to_string(),
    }
}

pub fn detect_upstream_browse() -> String {
    if let Ok(path) = std::env::var("TABRELE_BROWSE_BIN")
        && !path.is_empty()
    {
        return format!("configured via TABRELE_BROWSE_BIN ({path})");
    }
    if let Ok(home) = std::env::var("HOME") {
        let local = PathBuf::from(home).join(".local/bin/browse");
        if local.is_file() {
            let ver = check_cmd(&local.display().to_string(), &["--version"])
                .unwrap_or_else(|| "installed".to_string());
            return format!("found at {} ({ver})", local.display());
        }
    }
    if let Ok(target) = std::fs::read_link("/usr/bin/browse")
        && target.to_string_lossy().contains("xdg-open")
    {
        return "not found in ~/.local/bin (/usr/bin/browse is Debian's xdg-open symlink)"
            .to_string();
    }
    match check_cmd("browse", &["--version"]) {
        Some(v) => format!("found ({v})"),
        None => "not found in PATH".to_string(),
    }
}

pub fn run_doctor(config_override: Option<&Path>, socket_override: Option<&Path>) -> DoctorReport {
    let cfg_path = config_override
        .map(Path::to_path_buf)
        .unwrap_or_else(default_config_path);
    let sock_path = socket_override
        .map(Path::to_path_buf)
        .unwrap_or_else(default_socket_path);
    let token_path = default_token_path();

    let mut warnings = Vec::new();
    let config_valid = if cfg_path.exists() {
        match std::fs::read_to_string(&cfg_path)
            .ok()
            .and_then(|raw| TabReleConfig::from_toml_str(&raw).ok())
        {
            Some(_) => true,
            None => {
                warnings.push(format!(
                    "Config at {} failed validation",
                    cfg_path.display()
                ));
                false
            }
        }
    } else {
        warnings.push(format!(
            "No config at {} yet; run `tabrele init` or `tabrele setup`",
            cfg_path.display()
        ));
        false
    };

    // Warn if a competing raw `browse` MCP entry exists in OpenCode config (relay bypass risk).
    if let Ok(home) = std::env::var("HOME") {
        for candidate in [
            PathBuf::from(&home).join(".config/opencode/opencode.json"),
            PathBuf::from(&home).join(".config/opencode/opencode.jsonc"),
        ] {
            if candidate.exists()
                && let Ok(text) = std::fs::read_to_string(&candidate)
                && text.contains("\"browse\"")
            {
                warnings.push(format!(
                    "Detected raw `browse` MCP entry in {}; consider disabling it when using `tabrele-mcp` to prevent policy bypass",
                    candidate.display()
                ));
            }
        }
    }

    DoctorReport {
        tabrele_version: env!("CARGO_PKG_VERSION"),
        pinned_upstream: format!(
            "anomalyco/browse v{UPSTREAM_BROWSE_VERSION} ({})",
            &UPSTREAM_BROWSE_COMMIT[..12]
        ),
        chrome: check_cmd("google-chrome", &["--version"])
            .or_else(|| check_cmd("chromium", &["--version"]))
            .unwrap_or_else(|| "not found".to_string()),
        systemd_user: check_systemd_user(),
        upstream_browse: detect_upstream_browse(),
        opencode: check_cmd("opencode", &["--version"]).unwrap_or_else(|| "not found".to_string()),
        config_path: cfg_path.display().to_string(),
        config_valid,
        daemon_socket_present: sock_path.exists(),
        daemon_token_present: token_path.exists(),
        warnings,
    }
}
