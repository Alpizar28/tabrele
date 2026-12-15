use std::path::Path;
use std::process::Command;

use serde::Serialize;
use tabrele_browser_adapters::{
    BrowseAdapterConfig, BrowseRelaySupervisor, UPSTREAM_BROWSE_COMMIT, UPSTREAM_BROWSE_VERSION,
};
use tabrele_core::{
    TabReleConfig, default_config_path, default_socket_path, default_token_path,
    is_ipc_endpoint_active, user_home_dir,
};

use crate::chrome::detect_chrome_version;

#[derive(Debug, Serialize)]
pub struct DoctorReport {
    pub tabrele_version: &'static str,
    pub pinned_upstream: String,
    pub chrome: String,
    pub systemd_user: String,
    pub upstream_browse: String,
    pub opencode: String,
    pub codex: String,
    pub claude: String,
    pub cursor: String,
    pub config_path: String,
    pub config_valid: bool,
    pub daemon_socket_present: bool,
    pub daemon_token_present: bool,
    pub warnings: Vec<String>,
}

fn check_cmd(bin: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.lines().next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(windows)]
fn check_cmd_any(bins: &[&str], args: &[&str]) -> Option<String> {
    for bin in bins {
        if let Some(v) = check_cmd(bin, args) {
            return Some(v);
        }
    }
    None
}

#[cfg(unix)]
fn check_service_manager(warnings: &mut Vec<String>) -> String {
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
        (Some(sys), Some(svc)) => {
            if svc != "active" && svc != "activating" {
                warnings.push(format!(
                    "tabreled.service state is '{svc}'; run `tabrele service start` or `tabrele logs`"
                ));
            }
            if sys == "degraded" && svc == "active" {
                let unrelated_failed = count_unrelated_failed_user_units();
                if unrelated_failed > 0 {
                    return format!(
                        "degraded (tabreled.service: active; {unrelated_failed} unrelated user unit(s) failed)"
                    );
                }
            }
            format!("{sys} (tabreled.service: {svc})")
        }
        (Some(sys), None) => sys,
        _ => "unavailable".to_string(),
    }
}

#[cfg(windows)]
fn check_service_manager(warnings: &mut Vec<String>) -> String {
    let status = crate::service::windows_service_status();
    if !status.starts_with("active") && !status.starts_with("starting") {
        warnings.push(format!(
            "tabreled background service is '{status}'; run `tabrele service start` or `tabrele logs`"
        ));
    }
    format!("windows-user ({status})")
}

#[cfg(unix)]
fn count_unrelated_failed_user_units() -> usize {
    let Ok(out) = Command::new("systemctl")
        .args(["--user", "--failed", "--no-legend", "--plain"])
        .output()
    else {
        return 0;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter(|l| !l.contains("tabreled.service"))
        .count()
}

pub fn detect_upstream_browse() -> String {
    if let Ok(path) = std::env::var("TABRELE_BROWSE_BIN")
        && !path.is_empty()
    {
        let ver = check_cmd(&path, &["--version"]).unwrap_or_else(|| "configured".to_string());
        return format!("configured via TABRELE_BROWSE_BIN ({path}, {ver})");
    }

    let supervisor = BrowseRelaySupervisor::new(BrowseAdapterConfig::default());
    if let Some(local) = supervisor.resolve_binary() {
        let ver = check_cmd(&local.display().to_string(), &["--version"])
            .unwrap_or_else(|| "installed".to_string());
        return format!("found at {} ({ver})", local.display());
    }

    #[cfg(unix)]
    {
        if let Ok(target) = std::fs::read_link("/usr/bin/browse")
            && target.to_string_lossy().contains("xdg-open")
        {
            return "not found in ~/.local/bin (/usr/bin/browse is Debian's xdg-open symlink)"
                .to_string();
        }
    }

    let exe = if cfg!(windows) {
        "browse.exe"
    } else {
        "browse"
    };
    match check_cmd(exe, &["--version"]) {
        Some(v) => format!("found ({v})"),
        None => "not found in TabRele bin dir or PATH".to_string(),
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
    if let Some(home) = user_home_dir() {
        for candidate in [
            home.join(".config").join("opencode").join("opencode.json"),
            home.join(".config").join("opencode").join("opencode.jsonc"),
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

    let systemd_user = check_service_manager(&mut warnings);
    check_orphan_processes(&mut warnings);

    #[cfg(unix)]
    let cursor = if std::fs::metadata("/usr/bin/cursor").is_ok()
        || check_cmd("cursor", &["--version"]).is_some()
    {
        "installed".to_string()
    } else {
        "not found".to_string()
    };

    #[cfg(windows)]
    let cursor = {
        let local_cursor = std::env::var("LOCALAPPDATA").ok().map(|l| {
            std::path::PathBuf::from(l)
                .join("Programs")
                .join("cursor")
                .join("Cursor.exe")
        });
        if local_cursor.is_some_and(|p| p.is_file())
            || check_cmd_any(&["cursor.cmd", "cursor.exe"], &["--version"]).is_some()
        {
            "installed".to_string()
        } else {
            "not found".to_string()
        }
    };

    #[cfg(windows)]
    let (opencode, codex, claude) = (
        check_cmd_any(
            &["opencode.exe", "opencode.cmd", "opencode"],
            &["--version"],
        )
        .unwrap_or_else(|| "not found".to_string()),
        check_cmd_any(&["codex.exe", "codex.cmd", "codex"], &["--version"])
            .unwrap_or_else(|| "not found".to_string()),
        check_cmd_any(&["claude.exe", "claude.cmd", "claude"], &["--version"])
            .unwrap_or_else(|| "not found".to_string()),
    );

    #[cfg(not(windows))]
    let (opencode, codex, claude) = (
        check_cmd("opencode", &["--version"]).unwrap_or_else(|| "not found".to_string()),
        check_cmd("codex", &["--version"]).unwrap_or_else(|| "not found".to_string()),
        check_cmd("claude", &["--version"]).unwrap_or_else(|| "not found".to_string()),
    );

    DoctorReport {
        tabrele_version: env!("CARGO_PKG_VERSION"),
        pinned_upstream: format!(
            "anomalyco/browse v{UPSTREAM_BROWSE_VERSION} ({})",
            &UPSTREAM_BROWSE_COMMIT[..12]
        ),
        chrome: detect_chrome_version().unwrap_or_else(|| "not found".to_string()),
        systemd_user,
        upstream_browse: detect_upstream_browse(),
        opencode,
        codex,
        claude,
        cursor,
        config_path: cfg_path.display().to_string(),
        config_valid,
        daemon_socket_present: is_ipc_endpoint_active(&sock_path),
        daemon_token_present: token_path.exists(),
        warnings,
    }
}

#[cfg(unix)]
fn check_orphan_processes(warnings: &mut Vec<String>) {
    let Ok(out) = Command::new("ps").args(["-eo", "pid,args"]).output() else {
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut tabreled_count = 0usize;
    let mut browse_serve_count = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if (trimmed.contains("/tabreled") || trimmed.contains(" tabreled"))
            && !trimmed.contains("--check-config")
        {
            tabreled_count += 1;
        }
        if trimmed.contains("/browse serve") || trimmed.ends_with("browse serve") {
            browse_serve_count += 1;
        }
    }
    if tabreled_count > 1 {
        warnings.push(format!(
            "Detected {tabreled_count} running `tabreled` processes; run `tabrele service restart` to consolidate"
        ));
    }
    if browse_serve_count > 1 {
        warnings.push(format!(
            "Detected {browse_serve_count} `browse serve` processes; check for an un-owned standalone relay"
        ));
    }
}

#[cfg(windows)]
fn check_orphan_processes(warnings: &mut Vec<String>) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let count_image = |image: &str| -> usize {
        let Ok(out) = Command::new(tabrele_core::system32_exe("tasklist.exe"))
            .args(["/FI", &format!("IMAGENAME eq {image}"), "/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        else {
            return 0;
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let prefix = format!("\"{image}\"");
        text.lines()
            .filter(|l| l.trim_start().to_ascii_lowercase().starts_with(&prefix))
            .count()
    };

    let tabreled_count = count_image("tabreled.exe");
    let browse_count = count_image("browse.exe");
    if tabreled_count > 1 {
        warnings.push(format!(
            "Detected {tabreled_count} running `tabreled.exe` processes; run `tabrele service restart` to consolidate"
        ));
    }
    if browse_count > 1 {
        warnings.push(format!(
            "Detected {browse_count} `browse.exe` processes; check for an un-owned standalone relay"
        ));
    }
}
