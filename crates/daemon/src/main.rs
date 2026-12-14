mod store;

use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use tabrele_browser_adapters::{BrowseAdapter, BrowseAdapterConfig, UPSTREAM_BROWSE_VERSION};
use tabrele_core::{BrowserAdapter, TabReleConfig};
use tracing::{info, warn};

use crate::store::StateStore;

#[derive(Debug, Parser)]
#[command(
    name = "tabreled",
    version,
    about = "TabRele local control-plane daemon"
)]
struct Args {
    /// Path to tabrele.toml configuration file.
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Path to SQLite state database.
    #[arg(long, value_name = "PATH")]
    db: Option<PathBuf>,

    /// Validate configuration and database schema without starting the daemon loop.
    #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "")]
    check_config: Option<PathBuf>,
}

fn default_state_db_path() -> PathBuf {
    if let Ok(xdg_state) = std::env::var("XDG_STATE_HOME")
        && !xdg_state.is_empty()
    {
        return PathBuf::from(xdg_state).join("tabrele").join("state.db");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("tabrele")
            .join("state.db");
    }
    PathBuf::from(".tabrele-state.db")
}

fn load_config(path: Option<&PathBuf>) -> anyhow::Result<TabReleConfig> {
    match path {
        Some(p) if !p.as_os_str().is_empty() => {
            let raw = std::fs::read_to_string(p)
                .with_context(|| format!("failed to read config {}", p.display()))?;
            TabReleConfig::from_toml_str(&raw).map_err(Into::into)
        }
        _ => {
            let cfg = TabReleConfig::default();
            cfg.validate()?;
            Ok(cfg)
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let args = Args::parse();

    if let Some(check_path) = args.check_config {
        let effective = if check_path.as_os_str().is_empty() {
            args.config.as_ref()
        } else {
            Some(&check_path)
        };
        let cfg = load_config(effective)?;
        let mut store = StateStore::open_in_memory()?;
        store.sync_config(&cfg)?;
        println!(
            "tabreled check ok: {} profile(s), {} routing rule(s), sqlite schema ready",
            store.profile_count()?,
            store.rule_count()?
        );
        return Ok(());
    }

    let cfg = load_config(args.config.as_ref())?;
    let db_path = args.db.unwrap_or_else(default_state_db_path);
    let mut store = StateStore::open(&db_path)?;
    store.sync_config(&cfg)?;

    let adapter = BrowseAdapter::new(BrowseAdapterConfig {
        relay_port: cfg.upstream.browse_relay_port,
        binary_path: cfg.upstream.browse_binary_path.clone(),
        ..Default::default()
    });
    let health = adapter.health().await?;

    info!(
        bind_host = %cfg.daemon.bind_host,
        port = cfg.daemon.port,
        profiles = store.profile_count()?,
        rules = store.rule_count()?,
        upstream_browse_pinned = UPSTREAM_BROWSE_VERSION,
        adapter = %health.adapter_name,
        "tabreled control plane initialized"
    );
    if !health.reachable {
        warn!(detail = %health.detail, "browser adapter not yet connected");
    }

    info!("waiting for shutdown signal (SIGINT/SIGTERM)");
    wait_for_shutdown().await;
    info!("tabreled shutting down cleanly");
    Ok(())
}

async fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
