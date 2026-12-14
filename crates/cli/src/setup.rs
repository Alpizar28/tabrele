use std::io::{self, Write};
use std::path::Path;

use tabrele_core::{ProfileAlias, ProfilePolicy, ProfileSpec, TabReleConfig};

use crate::doctor::run_doctor;
use crate::mcp_config::{McpClientTarget, configure_mcp_client};
use crate::service::install_service;

pub fn default_starter_config() -> TabReleConfig {
    let mut cfg = TabReleConfig::default();
    cfg.profiles.push(ProfileSpec {
        id: "work".to_string(),
        alias: ProfileAlias::new("work").expect("valid"),
        display_name: "Work Chrome".to_string(),
        description: "Primary workspace profile".to_string(),
        tags: vec!["work".to_string(), "email".to_string()],
        adapter_browser_id: Some("chrome-work".to_string()),
        policy: ProfilePolicy::Allow,
        preferred: true,
    });
    cfg.profiles.push(ProfileSpec {
        id: "personal".to_string(),
        alias: ProfileAlias::new("personal").expect("valid"),
        display_name: "Personal Chrome".to_string(),
        description: "Protected private profile".to_string(),
        tags: vec!["personal".to_string()],
        adapter_browser_id: Some("chrome-personal".to_string()),
        policy: ProfilePolicy::Deny,
        preferred: false,
    });
    cfg
}

pub fn run_interactive_setup(cfg_path: &Path, non_interactive: bool) -> anyhow::Result<()> {
    println!("=== TabRele Guided Setup ===");
    let report = run_doctor(Some(cfg_path), None);
    println!("  Chrome: {}", report.chrome);
    println!("  systemd --user: {}", report.systemd_user);
    println!("  upstream browse: {}", report.upstream_browse);

    if !cfg_path.exists() {
        let mut cfg = TabReleConfig::default();
        if non_interactive {
            cfg = default_starter_config();
        } else {
            let alias_raw = prompt("Enter alias for your primary browser profile [work]: ")?;
            let alias_str = if alias_raw.is_empty() {
                "work".to_string()
            } else {
                alias_raw
            };
            let alias = ProfileAlias::new(alias_str)?;
            let name_raw = prompt("Display name [Primary Chrome]: ")?;
            let display_name = if name_raw.is_empty() {
                "Primary Chrome".to_string()
            } else {
                name_raw
            };
            cfg.profiles.push(ProfileSpec {
                id: alias.as_str().to_string(),
                alias,
                display_name,
                description: "Configured during tabrele setup".to_string(),
                tags: vec!["default".to_string()],
                adapter_browser_id: None,
                policy: ProfilePolicy::Allow,
                preferred: true,
            });
        }
        if let Some(parent) = cfg_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(cfg_path, cfg.to_toml_pretty()?)?;
        println!("Created configuration at {}", cfg_path.display());
    } else {
        println!("Existing config preserved at {}", cfg_path.display());
    }

    if !non_interactive {
        let svc_ans = prompt("Install systemd --user unit for tabreled? [y/N]: ")?;
        if svc_ans.eq_ignore_ascii_case("y") {
            let unit = install_service(false)?;
            println!("Installed systemd unit at {}", unit.display());
        }
        let oc_ans =
            prompt("Opt-in: register tabrele-mcp in OpenCode config (with backup)? [y/N]: ")?;
        if oc_ans.eq_ignore_ascii_case("y") {
            let (p, bak, _) = configure_mcp_client(McpClientTarget::OpenCode, None, false)?;
            println!("Updated {} (backup: {:?})", p.display(), bak);
        }
        let cx_ans = prompt("Opt-in: register tabrele-mcp in Codex config (with backup)? [y/N]: ")?;
        if cx_ans.eq_ignore_ascii_case("y") {
            let (p, bak, _) = configure_mcp_client(McpClientTarget::Codex, None, false)?;
            println!("Updated {} (backup: {:?})", p.display(), bak);
        }
    }

    println!(
        "\nNext steps:\n  1. Start daemon: tabreled --config {}\n  2. Pair Chrome profiles via `browse pair` using TabRele's isolated relay\n  3. Check status: tabrele status",
        cfg_path.display()
    );
    Ok(())
}

fn prompt(label: &str) -> anyhow::Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}
