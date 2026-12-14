use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Context;
use clap::{Parser, Subcommand};
use tabrele_browser_adapters::{UPSTREAM_BROWSE_COMMIT, UPSTREAM_BROWSE_VERSION};
use tabrele_core::{DomainRouter, ProfileAlias, ProfileRegistry, TabReleConfig};

#[derive(Debug, Parser)]
#[command(
    name = "tabrele",
    version,
    about = "Your browser. Your profiles. Your agents. Local browser orchestration CLI."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Inspect local toolchain, Chrome, systemd --user, and upstream browse readiness.
    Doctor,
    /// Configuration validation and inspection commands.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Profile registry and natural-language / domain routing commands.
    Profiles {
        #[command(subcommand)]
        action: ProfilesAction,
    },
}

#[derive(Debug, Subcommand)]
enum ConfigAction {
    /// Validate a tabrele.toml configuration file.
    Validate {
        #[arg(value_name = "PATH")]
        path: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum ProfilesAction {
    /// List configured browser profiles from a config file.
    List {
        #[arg(long, value_name = "PATH")]
        config: PathBuf,
    },
    /// Resolve a URL or natural-language query to a target profile.
    Resolve {
        #[arg(long, value_name = "PATH")]
        config: PathBuf,
        #[arg(value_name = "QUERY_OR_URL")]
        input: String,
    },
}

fn load_config(path: &Path) -> anyhow::Result<TabReleConfig> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    TabReleConfig::from_toml_str(&raw).map_err(Into::into)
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

fn detect_upstream_browse() -> String {
    if let Ok(path) = std::env::var("TABRELE_BROWSE_BIN")
        && !path.is_empty()
    {
        return format!("configured via TABRELE_BROWSE_BIN ({path})");
    }
    if let Ok(target) = std::fs::read_link("/usr/bin/browse")
        && target.to_string_lossy().contains("xdg-open")
    {
        return "not found in PATH (/usr/bin/browse is Debian's xdg-open symlink)".to_string();
    }
    match check_cmd("browse", &["--version"]) {
        Some(v) => format!("found ({v})"),
        None => "not found in PATH".to_string(),
    }
}

fn run_doctor() {
    println!("TabRele Doctor (v{})", env!("CARGO_PKG_VERSION"));
    println!(
        "Pinned upstream adapter target: anomalyco/browse v{UPSTREAM_BROWSE_VERSION} ({})",
        &UPSTREAM_BROWSE_COMMIT[..12]
    );
    println!(
        "  - Chrome: {}",
        check_cmd("google-chrome", &["--version"])
            .or_else(|| check_cmd("chromium", &["--version"]))
            .unwrap_or_else(|| "not found".to_string())
    );
    println!(
        "  - systemd --user: {}",
        check_cmd("systemctl", &["--user", "is-system-running"])
            .unwrap_or_else(|| "unavailable".to_string())
    );
    println!("  - upstream browse: {}", detect_upstream_browse());
    println!(
        "  - opencode: {}",
        check_cmd("opencode", &["--version"]).unwrap_or_else(|| "not found".to_string())
    );
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Doctor => {
            run_doctor();
        }
        Commands::Config {
            action: ConfigAction::Validate { path },
        } => {
            let cfg = load_config(&path)?;
            println!(
                "Valid config: {} profile(s), {} domain rule(s), quotas: {}/agent, {} global",
                cfg.profiles.len(),
                cfg.routing.len(),
                cfg.quotas.max_tabs_per_agent,
                cfg.quotas.max_tabs_global
            );
        }
        Commands::Profiles { action } => match action {
            ProfilesAction::List { config } => {
                let cfg = load_config(&config)?;
                let mut reg = ProfileRegistry::new(cfg.daemon.allow_offline_fallback);
                for p in cfg.profiles {
                    reg.register(p);
                }
                for rec in reg.list() {
                    println!(
                        "{}\tpolicy={:?}\tpreferred={}\t{}",
                        rec.spec.alias, rec.spec.policy, rec.spec.preferred, rec.spec.display_name
                    );
                }
            }
            ProfilesAction::Resolve { config, input } => {
                let cfg = load_config(&config)?;
                let mut reg = ProfileRegistry::new(cfg.daemon.allow_offline_fallback);
                let mut preferred: Option<ProfileAlias> = None;
                for p in cfg.profiles {
                    if p.preferred {
                        preferred = Some(p.alias.clone());
                    }
                    reg.register(p);
                }

                if input.contains("://") || input.contains('.') {
                    let router = DomainRouter::new(cfg.routing)?;
                    let decision = router.resolve(&input, None, preferred.as_ref())?;
                    println!("{}", serde_json::to_string_pretty(&decision)?);
                } else {
                    let matches = reg.resolve_natural_language(&input);
                    println!("{}", serde_json::to_string_pretty(&matches)?);
                }
            }
        },
    }
    Ok(())
}
