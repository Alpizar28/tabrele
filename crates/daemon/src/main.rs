use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, ValueEnum};
use tabrele_browser_adapters::{
    BrowseAdapter, BrowseAdapterConfig, MockAdapter, UPSTREAM_BROWSE_VERSION,
};
use tabrele_core::{
    TabReleConfig, default_config_path, default_log_dir, default_socket_path,
    default_state_db_path, default_token_path,
};
use tabrele_daemon::{
    OrchestrationEngine, RotatingFileWriter, StateStore, ensure_auth_token, serve_ipc_with_shutdown,
};
use tokio::sync::watch;
use tracing::info;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum AdapterKind {
    Browse,
    Mock,
}

#[derive(Debug, Parser)]
#[command(
    name = "tabreled",
    version,
    about = "TabRele local browser orchestration daemon"
)]
struct Args {
    /// Path to tabrele.toml configuration file.
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Path to SQLite state database.
    #[arg(long, value_name = "PATH")]
    db: Option<PathBuf>,

    /// Path to Unix domain socket for local IPC.
    #[arg(long, value_name = "PATH")]
    socket: Option<PathBuf>,

    /// Path to local Bearer authentication token file.
    #[arg(long, value_name = "PATH")]
    token_file: Option<PathBuf>,

    /// Browser adapter backend (`browse` for live Chrome/Browse, `mock` for deterministic tests).
    #[arg(long, value_enum, default_value_t = AdapterKind::Browse)]
    adapter: AdapterKind,

    /// Optional path to upstream `anomalyco/browse` executable.
    #[arg(long, value_name = "PATH")]
    browse_bin: Option<PathBuf>,

    /// Validate configuration and SQLite schema without starting the IPC server.
    #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "")]
    check_config: Option<PathBuf>,
}

fn load_config(path: Option<&PathBuf>) -> anyhow::Result<(TabReleConfig, Option<PathBuf>)> {
    if let Some(p) = path
        && !p.as_os_str().is_empty()
    {
        let raw = std::fs::read_to_string(p)
            .with_context(|| format!("failed to read config {}", p.display()))?;
        return Ok((TabReleConfig::from_toml_str(&raw)?, Some(p.clone())));
    }
    let default_cfg = default_config_path();
    if default_cfg.exists() {
        let raw = std::fs::read_to_string(&default_cfg)
            .with_context(|| format!("failed to read config {}", default_cfg.display()))?;
        return Ok((TabReleConfig::from_toml_str(&raw)?, Some(default_cfg)));
    }
    let cfg = TabReleConfig::default();
    cfg.validate()?;
    Ok((cfg, None))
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
        let (cfg, _) = load_config(effective)?;
        let mut store = StateStore::open_in_memory()?;
        store.sync_config(&cfg)?;
        println!(
            "tabreled check ok: {} profile(s), {} routing rule(s), sqlite schema ready",
            store.profile_count()?,
            store.rule_count()?
        );
        return Ok(());
    }

    let (cfg, resolved_cfg_path) = load_config(args.config.as_ref())?;
    let db_path = args.db.unwrap_or_else(default_state_db_path);
    let socket_path = args
        .socket
        .or_else(|| cfg.daemon.socket_path.as_ref().map(PathBuf::from))
        .unwrap_or_else(default_socket_path);
    let token_path = args
        .token_file
        .or_else(|| cfg.daemon.token_path.as_ref().map(PathBuf::from))
        .unwrap_or_else(default_token_path);

    let token = ensure_auth_token(&token_path)?;
    let store = StateStore::open(&db_path)?;
    let log_file = default_log_dir().join("tabreled.log");
    let logger =
        RotatingFileWriter::new(log_file, cfg.daemon.log_max_bytes, cfg.daemon.log_max_files)
            .ok()
            .map(Arc::new);

    let (stop_tx, stop_rx) = watch::channel(false);
    let signal_stop_tx = stop_tx.clone();
    tokio::spawn(async move {
        wait_for_shutdown().await;
        let _ = signal_stop_tx.send(true);
    });

    let req_timeout = Duration::from_secs(cfg.daemon.request_timeout_secs.max(1));

    match args.adapter {
        AdapterKind::Mock => {
            let adapter = Arc::new(MockAdapter::with_default_synthetic_profiles().await);
            let engine = Arc::new(OrchestrationEngine::new(
                cfg,
                resolved_cfg_path,
                store,
                adapter,
                logger,
            )?);
            engine.sync_adapter_state().await;
            run_with_engine(engine, &socket_path, token, req_timeout, stop_rx, stop_tx).await?;
        }
        AdapterKind::Browse => {
            let binary_path = args
                .browse_bin
                .map(|p| p.display().to_string())
                .or_else(|| cfg.upstream.browse_binary_path.clone());
            let auto_start = cfg.upstream.auto_start_relay;
            let adapter = Arc::new(BrowseAdapter::new(BrowseAdapterConfig {
                relay_port: cfg.upstream.browse_relay_port,
                binary_path,
                request_timeout_secs: cfg.daemon.request_timeout_secs,
                auto_start,
                ..Default::default()
            }));
            if auto_start && let Err(err) = adapter.ensure_started().await {
                tracing::warn!(error = %err, "initial supervised browse relay startup failed; will retry on heartbeat/use");
            }
            let engine = Arc::new(OrchestrationEngine::new(
                cfg,
                resolved_cfg_path,
                store,
                adapter,
                logger,
            )?);
            engine.sync_adapter_state().await;
            info!(
                upstream_browse = UPSTREAM_BROWSE_VERSION,
                socket = %socket_path.display(),
                "starting tabreled control plane"
            );
            run_with_engine(
                Arc::clone(&engine),
                &socket_path,
                token,
                req_timeout,
                stop_rx,
                stop_tx,
            )
            .await?;
            engine.adapter().shutdown().await;
        }
    }

    info!("tabreled shut down cleanly");
    Ok(())
}

async fn wait_for_stop(mut rx: watch::Receiver<bool>) {
    while !*rx.borrow_and_update() {
        if rx.changed().await.is_err() {
            break;
        }
    }
}

async fn run_with_engine<A: tabrele_core::BrowserAdapter + 'static>(
    engine: Arc<OrchestrationEngine<A>>,
    socket_path: &std::path::Path,
    token: String,
    req_timeout: Duration,
    stop_rx: watch::Receiver<bool>,
    stop_tx: watch::Sender<bool>,
) -> anyhow::Result<()> {
    let hb_engine = Arc::clone(&engine);
    let hb_stop = stop_rx.clone();
    let hb_handle = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        loop {
            tokio::select! {
                _ = wait_for_stop(hb_stop.clone()) => break,
                _ = interval.tick() => {
                    hb_engine.sync_adapter_state().await;
                    let _ = hb_engine.reap_idle_and_abandoned().await;
                }
            }
        }
    });

    info!(socket = %socket_path.display(), "tabreled IPC listening");
    serve_ipc_with_shutdown(
        socket_path,
        token,
        req_timeout,
        engine,
        wait_for_stop(stop_rx),
        Some(stop_tx),
    )
    .await?;

    let _ = hb_handle.await;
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
