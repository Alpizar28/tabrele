mod chrome;
mod doctor;
mod mcp_config;
mod service;
mod setup;

use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{Shell, generate};
use serde_json::{Value, json};
use tabrele_browser_adapters::{BrowseAdapter, BrowseAdapterConfig};
use tabrele_core::{
    BrowserAdapter, DaemonClient, DomainRouter, ProfileAlias, ProfilePolicy, ProfileRegistry,
    TabReleConfig, default_config_path, default_log_dir, default_socket_path, default_token_path,
    is_ipc_endpoint_active,
};

use crate::chrome::discover_chrome_profiles;
use crate::doctor::run_doctor;
use crate::mcp_config::{McpClientTarget, configure_mcp_client};
use crate::service::{control_service, install_service};
use crate::setup::{default_starter_config, run_interactive_setup};

#[derive(Debug, Parser)]
#[command(
    name = "tabrele",
    version,
    about = "Your browser. Your profiles. Your agents. Local browser orchestration CLI."
)]
struct Cli {
    /// Emit machine-readable JSON output.
    #[arg(long, global = true)]
    json: bool,

    /// Path to tabrele.toml configuration file.
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Path to tabreled Unix domain socket.
    #[arg(long, global = true, value_name = "PATH")]
    socket: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Create an initial XDG tabrele.toml configuration without overwriting existing files.
    Init {
        #[arg(long)]
        force: bool,
    },
    /// Interactive guided setup for profiles, extension pairing, systemd --user service, and opt-in MCP clients.
    Setup {
        #[arg(long)]
        non_interactive: bool,
        /// Skip starter setup and jump directly to pairing/linking unlinked profiles.
        #[arg(long)]
        pair_only: bool,
        /// Open Chrome Web Store extension listing in selected profiles missing the extension.
        #[arg(long)]
        open_store: bool,
    },
    /// Query live daemon status and profile/tab summary.
    Status,
    /// Inspect local toolchain, Chrome, systemd --user, relay, and permissions.
    Doctor,
    /// Manage browser profiles and natural-language / domain routing.
    Profiles {
        #[command(subcommand)]
        action: ProfilesAction,
    },
    /// Inspect and clean up managed browser tabs.
    Tabs {
        #[command(subcommand)]
        action: TabsAction,
    },
    /// Inspect and stop agent orchestration sessions.
    Sessions {
        #[command(subcommand)]
        action: SessionsAction,
    },
    /// Configuration validation commands.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Manage the systemd --user background service for tabreled.
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
    /// View recent daemon logs.
    Logs {
        #[arg(long, default_value_t = 50)]
        lines: usize,
    },
    /// Generate shell autocompletion scripts.
    Completions {
        #[arg(value_enum)]
        shell: ShellArg,
    },
    /// Pair a Chrome profile extension with TabRele's isolated relay (supports --list / --revoke).
    Pair {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Safely opt-in configure OpenCode or Codex MCP entry (creates backup before edit).
    McpConfigure {
        #[arg(long, value_enum)]
        agent: AgentArg,
        #[arg(long)]
        config_path: Option<PathBuf>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ShellArg {
    Bash,
    Zsh,
    Fish,
    Powershell,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum AgentArg {
    Opencode,
    Codex,
    Claude,
    Cursor,
}

#[derive(Debug, Subcommand)]
enum ConfigAction {
    Validate {
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum ProfilesAction {
    List,
    Add {
        alias: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "")]
        description: String,
        #[arg(long)]
        tags: Vec<String>,
        #[arg(long)]
        browser_id: Option<String>,
        #[arg(long, default_value = "allow")]
        policy: String,
        #[arg(long)]
        preferred: bool,
    },
    Rename {
        old_alias: String,
        new_alias: String,
    },
    Connect {
        alias: String,
    },
    Disconnect {
        alias: String,
    },
    Remove {
        alias: String,
    },
    Revoke {
        alias: String,
        #[arg(long)]
        undo: bool,
    },
    Resolve {
        #[arg(value_name = "QUERY_OR_URL")]
        input: String,
    },
    /// Discover local Chrome profile names (no cookies/tokens read) and live relay browser IDs.
    Discover,
    /// Link a live adapter browser ID to a configured TabRele profile alias.
    Link {
        alias: String,
        browser_id: String,
    },
}

#[derive(Debug, Subcommand)]
enum TabsAction {
    List,
    Cleanup {
        #[arg(long)]
        all_idle: bool,
        /// Also safely close orphan agent tabs detected in the live adapter (never closes user tabs).
        #[arg(long)]
        orphans: bool,
    },
}

#[derive(Debug, Subcommand)]
enum SessionsAction {
    List,
    Stop {
        session_id: String,
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ServiceAction {
    Install {
        #[arg(long)]
        enable: bool,
    },
    Start,
    Stop,
    Restart,
    Status,
}

fn load_config(path: &Path) -> anyhow::Result<TabReleConfig> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    TabReleConfig::from_toml_str(&raw).map_err(Into::into)
}

fn daemon_client(socket_override: Option<&Path>) -> DaemonClient {
    let sock = socket_override
        .map(Path::to_path_buf)
        .unwrap_or_else(default_socket_path);
    DaemonClient::new(sock, default_token_path())
}

async fn call_daemon(
    socket_override: Option<&Path>,
    method: &str,
    params: Value,
) -> anyhow::Result<Value> {
    let client = daemon_client(socket_override);
    let resp = client.call("cli-admin", None, method, params).await?;
    if resp.ok {
        Ok(resp.result.unwrap_or(Value::Null))
    } else if let Some(err) = resp.error {
        anyhow::bail!("{} ({}): {}", err.message, err.error_code, err.hint);
    } else {
        anyhow::bail!("daemon returned unknown error");
    }
}

fn print_value(val: &Value, json_mode: bool) -> anyhow::Result<()> {
    if json_mode {
        println!("{}", serde_json::to_string(val)?);
    } else {
        println!("{}", serde_json::to_string_pretty(val)?);
    }
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let cfg_path = cli.config.clone().unwrap_or_else(default_config_path);
    let sock_ref = cli.socket.as_deref();

    match cli.command {
        Commands::Init { force } => {
            if cfg_path.exists() && !force {
                anyhow::bail!(
                    "config already exists at {} (pass --force to overwrite)",
                    cfg_path.display()
                );
            }
            if let Some(parent) = cfg_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let cfg = default_starter_config();
            std::fs::write(&cfg_path, cfg.to_toml_pretty()?)?;
            let out = json!({ "initialized": cfg_path.display().to_string() });
            print_value(&out, cli.json)?;
        }
        Commands::Setup {
            non_interactive,
            pair_only,
            open_store,
        } => {
            run_interactive_setup(&cfg_path, sock_ref, non_interactive, pair_only, open_store)
                .await?;
        }
        Commands::Status => {
            let val = call_daemon(sock_ref, "status", json!({})).await?;
            print_value(&val, cli.json)?;
        }
        Commands::Doctor => {
            let report = run_doctor(Some(&cfg_path), sock_ref);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("TabRele Doctor (v{})", report.tabrele_version);
                println!("Pinned upstream adapter target: {}", report.pinned_upstream);
                let svc_label = if cfg!(windows) {
                    "service (Windows)"
                } else {
                    "systemd --user"
                };
                println!("  - Chrome: {}", report.chrome);
                println!("  - {svc_label}: {}", report.systemd_user);
                println!("  - upstream browse: {}", report.upstream_browse);
                println!("  - opencode: {}", report.opencode);
                println!("  - codex: {}", report.codex);
                println!("  - claude: {}", report.claude);
                println!("  - cursor: {}", report.cursor);
                println!(
                    "  - config: {} (valid={})",
                    report.config_path, report.config_valid
                );
                println!(
                    "  - daemon socket present: {}, token present: {}",
                    report.daemon_socket_present, report.daemon_token_present
                );
                for w in report.warnings {
                    println!("  ! WARNING: {w}");
                }
            }
        }
        Commands::Config {
            action: ConfigAction::Validate { path },
        } => {
            let target = path.unwrap_or(cfg_path);
            let cfg = load_config(&target)?;
            let out = json!({
                "valid": true,
                "path": target.display().to_string(),
                "profiles": cfg.profiles.len(),
                "routing_rules": cfg.routing.len(),
                "quotas": cfg.quotas,
            });
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!(
                    "Valid config: {} profile(s), {} domain rule(s), quotas: {}/agent, {} global",
                    cfg.profiles.len(),
                    cfg.routing.len(),
                    cfg.quotas.max_tabs_per_agent,
                    cfg.quotas.max_tabs_global
                );
            }
        }
        Commands::Profiles { action } => match action {
            ProfilesAction::List => {
                if sock_ref.is_some_and(is_ipc_endpoint_active)
                    || is_ipc_endpoint_active(&default_socket_path())
                {
                    let val = call_daemon(sock_ref, "profiles.list", json!({})).await?;
                    print_value(&val, cli.json)?;
                } else {
                    let cfg = load_config(&cfg_path)?;
                    if cli.json {
                        println!("{}", serde_json::to_string_pretty(&cfg.profiles)?);
                    } else {
                        for p in cfg.profiles {
                            println!(
                                "{}\tpolicy={}\tpreferred={}\t{}",
                                p.alias,
                                p.policy.as_str(),
                                p.preferred,
                                p.display_name
                            );
                        }
                    }
                }
            }
            ProfilesAction::Add {
                alias,
                name,
                description,
                tags,
                browser_id,
                policy,
                preferred,
            } => {
                let pol = match policy.as_str() {
                    "read-only" => ProfilePolicy::ReadOnly,
                    "confirm" => ProfilePolicy::Confirm,
                    "deny" => ProfilePolicy::Deny,
                    _ => ProfilePolicy::Allow,
                };
                let val = call_daemon(
                    sock_ref,
                    "profiles.add",
                    json!({
                        "alias": alias,
                        "display_name": name,
                        "description": description,
                        "tags": tags,
                        "adapter_browser_id": browser_id,
                        "policy": pol,
                        "preferred": preferred,
                    }),
                )
                .await?;
                print_value(&val, cli.json)?;
            }
            ProfilesAction::Rename {
                old_alias,
                new_alias,
            } => {
                let val = call_daemon(
                    sock_ref,
                    "profiles.rename",
                    json!({ "old_alias": old_alias, "new_alias": new_alias }),
                )
                .await?;
                print_value(&val, cli.json)?;
            }
            ProfilesAction::Connect { alias } => {
                let val =
                    call_daemon(sock_ref, "profiles.connect", json!({ "alias": alias })).await?;
                print_value(&val, cli.json)?;
            }
            ProfilesAction::Disconnect { alias } => {
                let val =
                    call_daemon(sock_ref, "profiles.disconnect", json!({ "alias": alias })).await?;
                print_value(&val, cli.json)?;
            }
            ProfilesAction::Remove { alias } => {
                let val =
                    call_daemon(sock_ref, "profiles.remove", json!({ "alias": alias })).await?;
                print_value(&val, cli.json)?;
            }
            ProfilesAction::Revoke { alias, undo } => {
                let val = call_daemon(
                    sock_ref,
                    "profiles.revoke",
                    json!({ "alias": alias, "revoked": !undo }),
                )
                .await?;
                print_value(&val, cli.json)?;
            }
            ProfilesAction::Resolve { input } => {
                if sock_ref.is_some_and(is_ipc_endpoint_active)
                    || is_ipc_endpoint_active(&default_socket_path())
                {
                    let val = call_daemon(sock_ref, "profiles.resolve", json!({ "query": input }))
                        .await?;
                    print_value(&val, cli.json)?;
                } else {
                    let cfg = load_config(&cfg_path)?;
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
            }
            ProfilesAction::Discover => {
                let chrome_profiles = discover_chrome_profiles();
                let live_browsers = if sock_ref.is_some_and(is_ipc_endpoint_active)
                    || is_ipc_endpoint_active(&default_socket_path())
                {
                    let cfg = if cfg_path.exists() {
                        load_config(&cfg_path)?
                    } else {
                        TabReleConfig::default()
                    };
                    let adapter = BrowseAdapter::new(BrowseAdapterConfig {
                        relay_port: cfg.upstream.browse_relay_port,
                        binary_path: cfg.upstream.browse_binary_path.clone(),
                        auto_start: false,
                        ..Default::default()
                    });
                    adapter.list_profiles().await.unwrap_or_default()
                } else {
                    Vec::new()
                };
                let out = json!({
                    "chrome_local_profiles": chrome_profiles,
                    "live_connected_browsers": live_browsers,
                });
                print_value(&out, cli.json)?;
            }
            ProfilesAction::Link { alias, browser_id } => {
                let val = call_daemon(
                    sock_ref,
                    "profiles.link",
                    json!({ "alias": alias, "browser_id": browser_id }),
                )
                .await?;
                print_value(&val, cli.json)?;
            }
        },
        Commands::Tabs { action } => match action {
            TabsAction::List => {
                let val = call_daemon(
                    sock_ref,
                    "tabs.list",
                    json!({ "all_internal": true, "limit": 100 }),
                )
                .await?;
                print_value(&val, cli.json)?;
            }
            TabsAction::Cleanup { all_idle, orphans } => {
                let val = call_daemon(
                    sock_ref,
                    "tabs.cleanup",
                    json!({ "all_idle": all_idle, "orphans": orphans }),
                )
                .await?;
                print_value(&val, cli.json)?;
            }
        },
        Commands::Sessions { action } => match action {
            SessionsAction::List => {
                let val = call_daemon(sock_ref, "sessions.list", json!({})).await?;
                print_value(&val, cli.json)?;
            }
            SessionsAction::Stop { session_id, force } => {
                let val = call_daemon(
                    sock_ref,
                    "sessions.stop",
                    json!({ "session_id": session_id, "force": force }),
                )
                .await?;
                print_value(&val, cli.json)?;
            }
        },
        Commands::Service { action } => match action {
            ServiceAction::Install { enable } => {
                let p = install_service(enable)?;
                let out = json!({ "installed": p.display().to_string(), "enabled": enable });
                print_value(&out, cli.json)?;
            }
            ServiceAction::Start => {
                let out = control_service("start")?;
                println!("tabreled service started: {out}");
            }
            ServiceAction::Stop => {
                let out = control_service("stop")?;
                println!("tabreled service stopped: {out}");
            }
            ServiceAction::Restart => {
                let out = control_service("restart")?;
                println!("tabreled service restarted: {out}");
            }
            ServiceAction::Status => {
                let out = control_service("status")?;
                println!("{out}");
            }
        },
        Commands::Logs { lines } => {
            let log_path = default_log_dir().join("tabreled.log");
            if !log_path.exists() {
                println!("No logs yet at {}", log_path.display());
            } else {
                let content = std::fs::read_to_string(&log_path)?;
                let all: Vec<&str> = content.lines().collect();
                let start = all.len().saturating_sub(lines);
                for line in &all[start..] {
                    println!("{line}");
                }
            }
        }
        Commands::Completions { shell } => {
            let mut cmd = Cli::command();
            let s = match shell {
                ShellArg::Bash => Shell::Bash,
                ShellArg::Zsh => Shell::Zsh,
                ShellArg::Fish => Shell::Fish,
                ShellArg::Powershell => Shell::PowerShell,
            };
            generate(s, &mut cmd, "tabrele", &mut std::io::stdout());
        }
        Commands::Pair { args } => {
            let cfg = if cfg_path.exists() {
                load_config(&cfg_path)?
            } else {
                TabReleConfig::default()
            };
            let adapter = BrowseAdapter::new(BrowseAdapterConfig {
                relay_port: cfg.upstream.browse_relay_port,
                binary_path: cfg.upstream.browse_binary_path,
                auto_start: false,
                ..Default::default()
            });
            println!(
                "Running TabRele isolated pairing against relay port {}...",
                cfg.upstream.browse_relay_port
            );
            adapter.run_isolated_pair(&args)?;
        }
        Commands::McpConfigure {
            agent,
            config_path,
            dry_run,
        } => {
            let target = match agent {
                AgentArg::Opencode => McpClientTarget::OpenCode,
                AgentArg::Codex => McpClientTarget::Codex,
                AgentArg::Claude => McpClientTarget::Claude,
                AgentArg::Cursor => McpClientTarget::Cursor,
            };
            let (path, backup, preview) =
                configure_mcp_client(target, config_path.as_deref(), dry_run)?;
            if dry_run {
                println!("Dry-run for {}:\n{preview}", path.display());
            } else {
                println!(
                    "Updated {} (backup: {})",
                    path.display(),
                    backup
                        .map(|b| b.display().to_string())
                        .unwrap_or_else(|| "none (new file)".to_string())
                );
            }
        }
    }

    Ok(())
}
