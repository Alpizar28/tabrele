use std::path::PathBuf;
use std::process::Command;

use anyhow::Context;

pub fn systemd_unit_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg)
            .join("systemd")
            .join("user")
            .join("tabreled.service");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join(".config")
        .join("systemd")
        .join("user")
        .join("tabreled.service")
}

pub fn render_unit_file(tabreled_bin: &str, config_path: &str) -> String {
    format!(
        "[Unit]\n\
Description=TabRele Local Browser Orchestration Daemon\n\
After=network.target graphical-session.target\n\
\n\
[Service]\n\
Type=simple\n\
Environment=PATH=%h/.local/bin:/usr/local/bin:/usr/bin:/bin\n\
Environment=TABRELE_BROWSE_BIN=%h/.local/bin/browse\n\
ExecStart={tabreled_bin} --config {config_path}\n\
Restart=on-failure\n\
RestartSec=3\n\
NoNewPrivileges=true\n\
PrivateTmp=true\n\
\n\
[Install]\n\
WantedBy=default.target\n"
    )
}

pub fn install_service(enable: bool) -> anyhow::Result<PathBuf> {
    let unit_path = systemd_unit_path();
    if let Some(parent) = unit_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let bin = format!("{home}/.local/bin/tabreled");
    let cfg = format!("{home}/.config/tabrele/tabrele.toml");
    let unit = render_unit_file(&bin, &cfg);
    std::fs::write(&unit_path, unit)
        .with_context(|| format!("failed to write {}", unit_path.display()))?;

    run_systemctl(&["--user", "daemon-reload"])?;
    if enable {
        run_systemctl(&["--user", "enable", "tabreled.service"])?;
    }
    Ok(unit_path)
}

pub fn control_service(action: &str) -> anyhow::Result<String> {
    run_systemctl(&["--user", action, "tabreled.service"])
}

fn run_systemctl(args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("systemctl")
        .args(args)
        .output()
        .context("failed to execute systemctl")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("systemctl {} failed: {}", args.join(" "), stderr.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}
