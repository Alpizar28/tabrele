use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use clap::Parser;
use rmcp::{
    ServiceExt,
    handler::server::wrapper::{Json, Parameters},
    schemars, tool, tool_router,
    transport::stdio,
};
use serde::{Deserialize, Serialize};
use tabrele_core::{DomainRouter, ProfileAlias, ProfileRegistry, TabReleConfig};
use tracing::info;

#[derive(Debug, Parser)]
#[command(
    name = "tabrele-mcp",
    version,
    about = "TabRele Model Context Protocol (MCP) server"
)]
struct Args {
    /// Path to tabrele.toml configuration file.
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Verify configuration and MCP server initialization without running stdio loop.
    #[arg(long)]
    check: bool,
}

#[derive(Clone)]
struct TabReleMcpServer {
    config: Arc<TabReleConfig>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct StatusOutput {
    service: &'static str,
    version: &'static str,
    mode: &'static str,
    profile_count: usize,
    rule_count: usize,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct ProfileSummary {
    alias: String,
    display_name: String,
    description: String,
    tags: Vec<String>,
    preferred: bool,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct ListProfilesOutput {
    profiles: Vec<ProfileSummary>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ResolveProfileInput {
    /// Target URL, hostname, or natural-language description (e.g. "work email").
    query_or_url: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct ResolveProfileOutput {
    selected_profile: Option<String>,
    reason: String,
    candidates: Vec<String>,
}

#[tool_router(server_handler)]
impl TabReleMcpServer {
    fn new(config: TabReleConfig) -> Self {
        Self {
            config: Arc::new(config),
        }
    }

    #[tool(
        name = "tabrele_status",
        description = "Return TabRele MCP server status, version, and loaded profile/routing counts."
    )]
    fn status(&self) -> Json<StatusOutput> {
        Json(StatusOutput {
            service: "tabrele-mcp",
            version: env!("CARGO_PKG_VERSION"),
            mode: "m0-scaffold",
            profile_count: self.config.profiles.len(),
            rule_count: self.config.routing.len(),
        })
    }

    #[tool(
        name = "tabrele_list_profiles",
        description = "List configured browser profiles and aliases known to TabRele."
    )]
    fn list_profiles(&self) -> Json<ListProfilesOutput> {
        let profiles = self
            .config
            .profiles
            .iter()
            .map(|p| ProfileSummary {
                alias: p.alias.to_string(),
                display_name: p.display_name.clone(),
                description: p.description.clone(),
                tags: p.tags.clone(),
                preferred: p.preferred,
            })
            .collect();
        Json(ListProfilesOutput { profiles })
    }

    #[tool(
        name = "tabrele_resolve_profile",
        description = "Resolve a URL, domain, or natural-language query to a matching browser profile alias."
    )]
    fn resolve_profile(
        &self,
        Parameters(ResolveProfileInput { query_or_url }): Parameters<ResolveProfileInput>,
    ) -> Json<ResolveProfileOutput> {
        let mut reg = ProfileRegistry::new(self.config.daemon.allow_offline_fallback);
        let mut preferred: Option<ProfileAlias> = None;
        for p in &self.config.profiles {
            if p.preferred {
                preferred = Some(p.alias.clone());
            }
            reg.register(p.clone());
        }

        if (query_or_url.contains("://") || query_or_url.contains('.'))
            && let Ok(router) = DomainRouter::new(self.config.routing.clone())
            && let Ok(decision) = router.resolve(&query_or_url, None, preferred.as_ref())
        {
            return Json(ResolveProfileOutput {
                selected_profile: Some(decision.profile.to_string()),
                reason: format!("{:?}", decision.reason),
                candidates: vec![decision.profile.to_string()],
            });
        }

        let matches = reg.resolve_natural_language(&query_or_url);
        let candidates: Vec<String> = matches.iter().map(|m| m.alias.to_string()).collect();
        Json(ResolveProfileOutput {
            selected_profile: candidates.first().cloned(),
            reason: "natural-language".to_string(),
            candidates,
        })
    }
}

fn load_config(path: Option<&PathBuf>) -> anyhow::Result<TabReleConfig> {
    match path {
        Some(p) => {
            let raw = std::fs::read_to_string(p)
                .with_context(|| format!("failed to read config {}", p.display()))?;
            TabReleConfig::from_toml_str(&raw).map_err(Into::into)
        }
        None => {
            let cfg = TabReleConfig::default();
            cfg.validate()?;
            Ok(cfg)
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Log to stderr only so stdout stays exclusively reserved for MCP JSON-RPC frames.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let args = Args::parse();
    let cfg = load_config(args.config.as_ref())?;
    let server = TabReleMcpServer::new(cfg);

    if args.check {
        let out = server.status();
        println!(
            "tabrele-mcp check ok: {} v{} ({} profiles)",
            out.0.service, out.0.version, out.0.profile_count
        );
        return Ok(());
    }

    info!("starting tabrele-mcp stdio server");
    let running = server.serve(stdio()).await?;
    running.waiting().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_server_resolves_profile_without_runtime() {
        let cfg = TabReleConfig::from_toml_str(
            r#"
[[profiles]]
alias = "work"
display_name = "Work Profile"
tags = ["email", "calendar"]
preferred = true

[[routing]]
pattern = "mail.example.com"
profile = "work"
"#,
        )
        .unwrap();

        let server = TabReleMcpServer::new(cfg);
        let status = server.status();
        assert_eq!(status.0.profile_count, 1);

        let by_url = server.resolve_profile(Parameters(ResolveProfileInput {
            query_or_url: "https://mail.example.com".to_string(),
        }));
        assert_eq!(by_url.0.selected_profile.as_deref(), Some("work"));

        let by_nl = server.resolve_profile(Parameters(ResolveProfileInput {
            query_or_url: "calendar".to_string(),
        }));
        assert_eq!(by_nl.0.selected_profile.as_deref(), Some("work"));
    }
}
