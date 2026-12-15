use std::path::PathBuf;
#[cfg(unix)]
use std::process::Command;

#[cfg(unix)]
use anyhow::Context;

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
pub fn control_service(action: &str) -> anyhow::Result<String> {
    run_systemctl(&["--user", action, "tabreled.service"])
}

#[cfg(unix)]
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

#[cfg(windows)]
mod win_service {
    use std::fs::OpenOptions;
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use anyhow::Context;
    use tabrele_core::{
        IpcRequest, current_user_sid, default_bin_dir, default_config_path, default_socket_path,
        default_state_db_path, default_token_path, is_ipc_endpoint_active,
        is_windows_process_alive, read_windows_pipe_name, restrict_path_permissions, system32_exe,
        user_home_dir, windows_pipe_name_for_path,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const TASK_NAME: &str = "TabReleDaemon";
    const LEGACY_REG_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const LEGACY_REG_RUN_VALUE: &str = "TabRele";

    fn state_dir() -> PathBuf {
        default_state_db_path()
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".tabrele"))
    }

    pub fn pid_file_path() -> PathBuf {
        state_dir().join("tabreled.pid")
    }

    pub fn task_xml_path() -> PathBuf {
        state_dir().join("tabreled-task.xml")
    }

    fn resolve_tabreled_binary() -> anyhow::Result<PathBuf> {
        let bin_dir_cand = default_bin_dir().join("tabreled.exe");
        if bin_dir_cand.is_file() {
            return Ok(bin_dir_cand);
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let sibling = dir.join("tabreled.exe");
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
        if let Some(home) = user_home_dir() {
            let local = home.join(".local").join("bin").join("tabreled.exe");
            if local.is_file() {
                return Ok(local);
            }
        }
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                let cand = dir.join("tabreled.exe");
                if cand.is_file() {
                    return Ok(cand);
                }
            }
        }
        anyhow::bail!(
            "tabreled.exe not found in {}, next to tabrele.exe, or in PATH",
            default_bin_dir().display()
        )
    }

    fn xml_escape(raw: &str) -> String {
        raw.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    }

    fn write_utf16_le_bom(path: &Path, content: &str) -> anyhow::Result<()> {
        let mut bytes = Vec::with_capacity(2 + content.len() * 2);
        bytes.extend_from_slice(&[0xFF, 0xFE]);
        for unit in content.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        std::fs::write(path, bytes)
            .with_context(|| format!("failed to write {}", path.display()))?;
        let _ = restrict_path_permissions(path, false);
        Ok(())
    }

    fn render_task_xml(bin: &Path, cfg: &Path, enable_logon_trigger: bool) -> String {
        let cmd_esc = xml_escape(&bin.display().to_string());
        let args_esc = xml_escape(&format!("--config \"{}\"", cfg.display()));
        let sid_opt = current_user_sid();

        let triggers = if enable_logon_trigger {
            if let Some(sid) = sid_opt {
                format!(
                    "  <Triggers>\r\n    <LogonTrigger>\r\n      <Enabled>true</Enabled>\r\n      <UserId>{sid}</UserId>\r\n    </LogonTrigger>\r\n  </Triggers>\r\n"
                )
            } else {
                "  <Triggers>\r\n    <LogonTrigger>\r\n      <Enabled>true</Enabled>\r\n    </LogonTrigger>\r\n  </Triggers>\r\n"
                    .to_string()
            }
        } else {
            "  <Triggers />\r\n".to_string()
        };

        let principals = if let Some(sid) = sid_opt {
            format!(
                "  <Principals>\r\n    <Principal id=\"Author\">\r\n      <UserId>{sid}</UserId>\r\n      <LogonType>InteractiveToken</LogonType>\r\n      <RunLevel>LeastPrivilege</RunLevel>\r\n    </Principal>\r\n  </Principals>\r\n"
            )
        } else {
            String::new()
        };

        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <RegistrationInfo>\r\n\
    <Description>TabRele Local Browser Orchestration Daemon</Description>\r\n\
  </RegistrationInfo>\r\n\
{triggers}\
{principals}\
  <Settings>\r\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <RestartOnFailure>\r\n\
      <Interval>PT1M</Interval>\r\n\
      <Count>3</Count>\r\n\
    </RestartOnFailure>\r\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
    <Hidden>true</Hidden>\r\n\
    <Enabled>true</Enabled>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>{cmd_esc}</Command>\r\n\
      <Arguments>{args_esc}</Arguments>\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n"
        )
    }

    fn register_scheduled_task(
        bin: &Path,
        cfg: &Path,
        enable_logon: bool,
    ) -> anyhow::Result<PathBuf> {
        let xml_path = task_xml_path();
        if let Some(parent) = xml_path.parent() {
            std::fs::create_dir_all(parent)?;
            let _ = restrict_path_permissions(parent, true);
        }

        let xml = render_task_xml(bin, cfg, enable_logon);
        write_utf16_le_bom(&xml_path, &xml)?;

        let out = Command::new(system32_exe("schtasks.exe"))
            .args(["/Create", "/TN", TASK_NAME, "/XML"])
            .arg(&xml_path)
            .arg("/F")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("failed to execute schtasks.exe")?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            anyhow::bail!("schtasks /Create failed: {}", stderr.trim());
        }
        Ok(xml_path)
    }

    pub fn install_service(enable: bool) -> anyhow::Result<PathBuf> {
        let bin = resolve_tabreled_binary()?;
        let cfg = default_config_path();
        let xml_path = register_scheduled_task(&bin, &cfg, enable)?;

        // Clean up any legacy HKCU\Run entry so logon autostart is handled strictly by Task Scheduler LogonTrigger (no console flash).
        let _ = Command::new(system32_exe("reg.exe"))
            .args([
                "delete",
                LEGACY_REG_RUN_KEY,
                "/v",
                LEGACY_REG_RUN_VALUE,
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        Ok(xml_path)
    }

    pub fn is_autostart_enabled() -> bool {
        if let Ok(out) = Command::new(system32_exe("schtasks.exe"))
            .args(["/Query", "/TN", TASK_NAME, "/XML"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("<LogonTrigger>") {
                return true;
            }
        }
        Command::new(system32_exe("reg.exe"))
            .args(["query", LEGACY_REG_RUN_KEY, "/v", LEGACY_REG_RUN_VALUE])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn is_task_registered() -> bool {
        Command::new(system32_exe("schtasks.exe"))
            .args(["/Query", "/TN", TASK_NAME])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn read_pid() -> Option<u32> {
        let sock = default_socket_path();
        std::fs::read_to_string(sock)
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("pid="))
                    .and_then(|p| p.trim().parse::<u32>().ok())
            })
            .or_else(|| {
                std::fs::read_to_string(pid_file_path())
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok())
            })
    }

    fn is_tabreled_pid(pid: u32) -> bool {
        is_windows_process_alive(pid, Some("tabreled.exe"))
    }

    fn try_graceful_ipc_shutdown() -> bool {
        let sock = default_socket_path();
        let tok_path = default_token_path();
        let Ok(token) = std::fs::read_to_string(&tok_path).map(|s| s.trim().to_string()) else {
            return false;
        };
        if token.is_empty() {
            return false;
        }
        let pipe =
            read_windows_pipe_name(&sock).unwrap_or_else(|| windows_pipe_name_for_path(&sock));
        let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&pipe) else {
            return false;
        };
        let req = IpcRequest {
            id: "req-shutdown".to_string(),
            token,
            agent_id: "cli-service".to_string(),
            session_id: None,
            method: "daemon.shutdown".to_string(),
            params: serde_json::json!({}),
        };
        let Ok(mut raw) = serde_json::to_string(&req) else {
            return false;
        };
        raw.push('\n');
        if file.write_all(raw.as_bytes()).is_err() || file.flush().is_err() {
            return false;
        }
        let mut reader = BufReader::new(file);
        let mut line = String::new();
        reader.read_line(&mut line).is_ok_and(|n| n > 0)
    }

    fn start_daemon() -> anyhow::Result<String> {
        let sock = default_socket_path();
        if is_ipc_endpoint_active(&sock) {
            let pid_info = read_pid()
                .map(|p| format!(" (pid {p})"))
                .unwrap_or_default();
            return Ok(format!("already active{pid_info}"));
        }

        let bin = resolve_tabreled_binary()?;
        let cfg = default_config_path();

        // Prefer launching via Windows Task Scheduler so tabreled runs fully detached from caller terminals/Job Objects.
        let launched_via_task =
            if is_task_registered() || register_scheduled_task(&bin, &cfg, false).is_ok() {
                Command::new(system32_exe("schtasks.exe"))
                    .args(["/Run", "/TN", TASK_NAME])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .is_ok_and(|o| o.status.success())
            } else {
                false
            };

        let mut direct_pid = None;
        if !launched_via_task {
            let mut cmd = Command::new(&bin);
            if cfg.exists() {
                cmd.arg("--config").arg(&cfg);
            }
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);

            let child = cmd
                .spawn()
                .with_context(|| format!("failed to spawn {}", bin.display()))?;
            direct_pid = Some(child.id());
        }

        for _ in 0..60 {
            if is_ipc_endpoint_active(&sock) {
                let pid = read_pid().or(direct_pid);
                if let Some(p) = pid {
                    if let Some(parent) = pid_file_path().parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::write(pid_file_path(), format!("{p}\n"));
                    return Ok(format!("active (pid {p})"));
                }
                return Ok("active".to_string());
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        anyhow::bail!(
            "tabreled did not become ready within 6s; run `tabrele logs` or `{}` directly to inspect errors",
            bin.display()
        )
    }

    fn stop_daemon() -> anyhow::Result<String> {
        let sock = default_socket_path();
        let pid = read_pid();

        if try_graceful_ipc_shutdown() {
            for _ in 0..30 {
                if !is_ipc_endpoint_active(&sock) && pid.is_none_or(|p| !is_tabreled_pid(p)) {
                    let _ = std::fs::remove_file(pid_file_path());
                    return Ok("stopped cleanly".to_string());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }

        let _ = Command::new(system32_exe("schtasks.exe"))
            .args(["/End", "/TN", TASK_NAME])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        // Guard against PID reuse: only terminate if the PID still belongs specifically to `tabreled.exe`.
        if let Some(p) = pid
            && is_tabreled_pid(p)
        {
            let _ = Command::new(system32_exe("taskkill.exe"))
                .args(["/PID", &p.to_string(), "/T", "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            for _ in 0..20 {
                if !is_tabreled_pid(p) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }

        let _ = std::fs::remove_file(pid_file_path());
        if sock.exists() && !is_ipc_endpoint_active(&sock) {
            let _ = std::fs::remove_file(&sock);
        }
        Ok("stopped".to_string())
    }

    pub fn service_status() -> String {
        let sock = default_socket_path();
        let autostart = if is_autostart_enabled() {
            "autostart=enabled"
        } else {
            "autostart=disabled"
        };
        if is_ipc_endpoint_active(&sock) {
            let pid_part = read_pid().map(|p| format!("pid={p}, ")).unwrap_or_default();
            format!("active ({pid_part}{autostart})")
        } else if let Some(p) = read_pid()
            && is_tabreled_pid(p)
        {
            format!("starting (pid={p}, {autostart})")
        } else {
            format!("inactive ({autostart})")
        }
    }

    pub fn control_service(action: &str) -> anyhow::Result<String> {
        match action {
            "start" => start_daemon(),
            "stop" => stop_daemon(),
            "restart" => {
                let _ = stop_daemon();
                start_daemon()
            }
            "status" => Ok(service_status()),
            other => anyhow::bail!("unsupported service action '{other}' on Windows"),
        }
    }
}

#[cfg(windows)]
pub fn install_service(enable: bool) -> anyhow::Result<PathBuf> {
    win_service::install_service(enable)
}

#[cfg(windows)]
pub fn control_service(action: &str) -> anyhow::Result<String> {
    win_service::control_service(action)
}

#[cfg(windows)]
pub fn windows_service_status() -> String {
    win_service::service_status()
}
