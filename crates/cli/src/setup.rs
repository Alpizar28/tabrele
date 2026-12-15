use std::collections::HashSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tabrele_browser_adapters::{BROWSE_EXTENSION_STORE_URL, BrowseAdapter, BrowseAdapterConfig};
use tabrele_core::{
    AdapterProfile, BrowserAdapter, DaemonClient, ProfileAlias, ProfilePolicy, ProfileSpec,
    TabReleConfig, default_socket_path, default_token_path, fold_diacritics,
    is_ipc_endpoint_active, user_home_dir,
};

use crate::chrome::{
    ChromeLocalProfile, discover_chrome_profiles, open_extension_store_in_profile, suggest_alias,
};
use crate::doctor::run_doctor;
use crate::mcp_config::{McpClientTarget, configure_mcp_client};
use crate::service::{control_service, install_service};

const EMBEDDED_SKILL_MD: &str = include_str!("../../../skills/tabrele/SKILL.md");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoLinkOutcome {
    UniqueNew(AdapterProfile),
    UniqueNameMatch(AdapterProfile),
    Ambiguous(Vec<AdapterProfile>),
    NoneFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RowKind {
    LinkedConnected,
    ConfiguredAwaiting { alias: String },
    NewChromeProfile,
}

#[derive(Debug, Clone)]
struct SetupRow {
    display_name: String,
    chrome: Option<ChromeLocalProfile>,
    alias: Option<String>,
    kind: RowKind,
}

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

pub async fn run_interactive_setup(
    cfg_path: &Path,
    socket_override: Option<&Path>,
    non_interactive: bool,
    pair_only: bool,
    open_store: bool,
) -> anyhow::Result<()> {
    println!("=== TabRele Guided Setup ===");
    let report = run_doctor(Some(cfg_path), socket_override);
    let svc_label = if cfg!(windows) {
        "service (Windows)"
    } else {
        "systemd --user"
    };
    println!("  Chrome: {}", report.chrome);
    println!("  {svc_label}: {}", report.systemd_user);
    println!("  upstream browse: {}", report.upstream_browse);
    println!(
        "  opencode: {} | codex: {} | claude: {} | cursor: {}",
        report.opencode, report.codex, report.claude, report.cursor
    );

    if non_interactive {
        if !cfg_path.exists() {
            if let Some(parent) = cfg_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(cfg_path, default_starter_config().to_toml_pretty()?)?;
            println!("Created starter configuration at {}", cfg_path.display());
        } else {
            println!("Existing config preserved at {}", cfg_path.display());
        }
        println!(
            "\nNext steps:\n  1. Start daemon: tabreled --config {}\n  2. Run guided pairing: tabrele setup --pair-only\n  3. Check status: tabrele status",
            cfg_path.display()
        );
        return Ok(());
    }

    let mut cfg = if cfg_path.exists() {
        let raw = std::fs::read_to_string(cfg_path)?;
        let parsed = TabReleConfig::from_toml_str(&raw)?;
        println!("Loaded existing config at {}", cfg_path.display());
        parsed
    } else if pair_only {
        anyhow::bail!(
            "no config found at {}; run `tabrele setup` first to initialize profiles",
            cfg_path.display()
        );
    } else {
        TabReleConfig::default()
    };

    let sock_path = socket_override
        .map(Path::to_path_buf)
        .unwrap_or_else(default_socket_path);
    if !is_ipc_endpoint_active(&sock_path) && cfg_path.exists() {
        let prompt_msg = if cfg!(windows) {
            "tabreled daemon is not active. Install, enable autostart, and start background service now? [Y/n]: "
        } else {
            "tabreled daemon socket is not active. Install, enable, and start tabreled.service now? [Y/n]: "
        };
        let ans = prompt(prompt_msg)?;
        if ans.is_empty() || ans.eq_ignore_ascii_case("y") {
            let unit = install_service(true)?;
            control_service("start")?;
            wait_for_socket(&sock_path, 30).await;
            println!("Started background service ({})", unit.display());
        }
    }

    let adapter = BrowseAdapter::new(BrowseAdapterConfig {
        relay_port: cfg.upstream.browse_relay_port,
        binary_path: cfg.upstream.browse_binary_path.clone(),
        auto_start: false,
        ..Default::default()
    });
    let live_browsers = adapter.list_profiles().await.unwrap_or_default();
    let chrome_profiles = discover_chrome_profiles();
    let rows = build_setup_rows(&cfg, &chrome_profiles, &live_browsers);

    println!("\nDetected Profiles:");
    if rows.is_empty() {
        let chrome_hint = if cfg!(windows) {
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data"
        } else {
            "~/.config/google-chrome"
        };
        println!("  (No Chrome local profiles found in {chrome_hint} or configured yet.)");
    }
    for (idx, row) in rows.iter().enumerate() {
        let alias_col = row.alias.as_deref().unwrap_or("-");
        let dir_col = row
            .chrome
            .as_ref()
            .map(|c| c.profile_dir.as_str())
            .unwrap_or("-");
        let ext_col = match &row.chrome {
            Some(c) if c.extension_installed => "ext: installed",
            Some(_) => "ext: missing",
            None => "ext: unknown",
        };
        let status_col = match &row.kind {
            RowKind::LinkedConnected => "[LINKED & CONNECTED]",
            RowKind::ConfiguredAwaiting { .. } => "[CONFIGURED - AWAITING PAIRING]",
            RowKind::NewChromeProfile => "[NEW CHROME PROFILE]",
        };
        println!(
            "  [{}] {:<20} alias={:<14} dir={:<10} {:<14} {}",
            idx + 1,
            row.display_name,
            alias_col,
            dir_col,
            ext_col,
            status_col
        );
    }

    let mut target_aliases: Vec<(String, String, Option<String>)> = Vec::new();
    let mut missing_ext_dirs: Vec<String> = Vec::new();

    if rows.is_empty() && !pair_only {
        let alias_raw = prompt("Enter alias for primary browser profile [work]: ")?;
        let alias_str = if alias_raw.is_empty() {
            "work".to_string()
        } else {
            alias_raw
        };
        let alias = ProfileAlias::new(&alias_str)?;
        let name_raw = prompt("Display name [Primary Chrome]: ")?;
        let display_name = if name_raw.is_empty() {
            "Primary Chrome".to_string()
        } else {
            name_raw
        };
        cfg.profiles.push(ProfileSpec {
            id: alias.as_str().to_string(),
            alias: alias.clone(),
            display_name: display_name.clone(),
            description: "Configured during tabrele setup".to_string(),
            tags: vec!["default".to_string()],
            adapter_browser_id: None,
            policy: ProfilePolicy::Allow,
            preferred: true,
        });
        save_config(cfg_path, &cfg)?;
        target_aliases.push((alias.to_string(), display_name, None));
    } else if !rows.is_empty() {
        let default_awaiting: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(r.kind, RowKind::ConfiguredAwaiting { .. }))
            .map(|(i, _)| i + 1)
            .collect();

        let prompt_hint = if pair_only {
            "Select awaiting profiles to pair (e.g. 1,2, all, or Enter for all awaiting): "
        } else {
            "Select profiles to configure/pair (e.g. 1,2, 1-4, all, or Enter for awaiting): "
        };
        let sel_raw = prompt(prompt_hint)?;
        let selected_indices = if sel_raw.is_empty() {
            default_awaiting
        } else {
            parse_selection(&sel_raw, rows.len())?
        };

        let mut used_aliases: HashSet<String> =
            cfg.profiles.iter().map(|p| p.alias.to_string()).collect();
        let mut config_changed = false;

        for one_based in selected_indices {
            let row = &rows[one_based - 1];
            match &row.kind {
                RowKind::LinkedConnected => {
                    println!(
                        "  Skipping '{}' (alias '{}') — already linked and connected.",
                        row.display_name,
                        row.alias.as_deref().unwrap_or("-")
                    );
                }
                RowKind::ConfiguredAwaiting { alias } => {
                    if let Some(c) = &row.chrome
                        && !c.extension_installed
                        && !missing_ext_dirs.contains(&c.profile_dir)
                    {
                        missing_ext_dirs.push(c.profile_dir.clone());
                    }
                    target_aliases.push((
                        alias.clone(),
                        row.display_name.clone(),
                        row.chrome.as_ref().map(|c| c.profile_dir.clone()),
                    ));
                }
                RowKind::NewChromeProfile => {
                    if pair_only {
                        continue;
                    }
                    let c = row.chrome.as_ref().expect("new row has chrome profile");
                    let suggested = suggest_alias(&c.display_name, &c.profile_dir, &used_aliases);
                    let alias_raw = prompt(&format!(
                        "  Alias for '{}' [{}]: ",
                        c.display_name, suggested
                    ))?;
                    let alias_str = if alias_raw.is_empty() {
                        suggested
                    } else {
                        alias_raw
                    };
                    let alias = ProfileAlias::new(&alias_str)?;
                    used_aliases.insert(alias.to_string());

                    let tags_raw = prompt(&format!(
                        "  Optional comma-separated NL tags for '{}' []: ",
                        alias
                    ))?;
                    let mut tags: Vec<String> = tags_raw
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let lower_name = c.display_name.to_ascii_lowercase();
                    if !tags.contains(&lower_name) {
                        tags.push(lower_name);
                    }

                    let pol_raw = prompt(&format!(
                        "  Policy for '{}' [allow/read-only/confirm/deny, default allow]: ",
                        alias
                    ))?;
                    let policy = match pol_raw.to_ascii_lowercase().as_str() {
                        "read-only" | "readonly" => ProfilePolicy::ReadOnly,
                        "confirm" => ProfilePolicy::Confirm,
                        "deny" => ProfilePolicy::Deny,
                        _ => ProfilePolicy::Allow,
                    };
                    let pref = if cfg.profiles.iter().any(|p| p.preferred) {
                        false
                    } else {
                        !prompt(&format!(
                            "  Set '{}' as default preferred profile? [Y/n]: ",
                            alias
                        ))?
                        .eq_ignore_ascii_case("n")
                    };
                    cfg.profiles.push(ProfileSpec {
                        id: alias.as_str().to_string(),
                        alias: alias.clone(),
                        display_name: c.display_name.clone(),
                        description: format!("Chrome profile ({})", c.profile_dir),
                        tags,
                        adapter_browser_id: None,
                        policy,
                        preferred: pref,
                    });
                    config_changed = true;
                    if !c.extension_installed && !missing_ext_dirs.contains(&c.profile_dir) {
                        missing_ext_dirs.push(c.profile_dir.clone());
                    }
                    target_aliases.push((
                        alias.to_string(),
                        c.display_name.clone(),
                        Some(c.profile_dir.clone()),
                    ));
                }
            }
        }

        if config_changed || !cfg_path.exists() {
            save_config(cfg_path, &cfg)?;
            println!("Saved configuration at {}", cfg_path.display());
            if is_ipc_endpoint_active(&sock_path) {
                let _ = control_service("restart");
                wait_for_socket(&sock_path, 30).await;
            }
        }
    }

    if !is_ipc_endpoint_active(&sock_path) {
        let prompt_msg = if cfg!(windows) {
            "tabreled daemon is not running yet. Install, enable autostart, and start background service now? [Y/n]: "
        } else {
            "tabreled daemon is not running yet. Install, enable, and start systemd --user service now? [Y/n]: "
        };
        let ans = prompt(prompt_msg)?;
        if ans.is_empty() || ans.eq_ignore_ascii_case("y") {
            let unit = install_service(true)?;
            control_service("start")?;
            wait_for_socket(&sock_path, 30).await;
            println!("Installed and started {}", unit.display());
        }
    }

    if !missing_ext_dirs.is_empty() {
        println!("\nBrowse Chrome Extension URL: {BROWSE_EXTENSION_STORE_URL}");
        let should_open = if open_store {
            true
        } else {
            prompt(&format!(
                "Open the Chrome Web Store extension page in {} missing Chrome profile(s) now? [y/N]: ",
                missing_ext_dirs.len()
            ))?
            .eq_ignore_ascii_case("y")
        };
        if should_open {
            for dir in &missing_ext_dirs {
                match open_extension_store_in_profile(dir) {
                    Ok(()) => println!("  Opened extension store in Chrome profile dir '{dir}'"),
                    Err(e) => println!("  Warning: could not open '{dir}': {e}"),
                }
            }
            let _ = prompt(
                "Click 'Add to Chrome' in each opened window, then press Enter to start pairing...",
            )?;
        }
    }

    let client = DaemonClient::new(sock_path.clone(), default_token_path());
    for (alias, display_name, chrome_dir) in target_aliases {
        guided_pair_profile(
            &adapter,
            &client,
            cfg.upstream.browse_relay_port,
            &alias,
            &display_name,
            chrome_dir.as_deref(),
        )
        .await?;
    }

    if !pair_only {
        let oc_ans =
            prompt("\nOpt-in: register tabrele-mcp in OpenCode config (with backup)? [y/N]: ")?;
        if oc_ans.eq_ignore_ascii_case("y") {
            let (p, bak, _) = configure_mcp_client(McpClientTarget::OpenCode, None, false)?;
            println!("Updated {} (backup: {:?})", p.display(), bak);
        }
        let cx_ans = prompt("Opt-in: register tabrele-mcp in Codex config (with backup)? [y/N]: ")?;
        if cx_ans.eq_ignore_ascii_case("y") {
            let (p, bak, _) = configure_mcp_client(McpClientTarget::Codex, None, false)?;
            println!("Updated {} (backup: {:?})", p.display(), bak);
        }
        let cl_ans =
            prompt("Opt-in: register tabrele-mcp in Claude Code config (with backup)? [y/N]: ")?;
        if cl_ans.eq_ignore_ascii_case("y") {
            let (p, bak, _) = configure_mcp_client(McpClientTarget::Claude, None, false)?;
            println!("Updated {} (backup: {:?})", p.display(), bak);
        }
        let cu_ans =
            prompt("Opt-in: register tabrele-mcp in Cursor config (with backup)? [y/N]: ")?;
        if cu_ans.eq_ignore_ascii_case("y") {
            let (p, bak, _) = configure_mcp_client(McpClientTarget::Cursor, None, false)?;
            println!("Updated {} (backup: {:?})", p.display(), bak);
        }
        let skill_ans = prompt(
            "Install/update global TabRele Agent Skill (OpenCode, Codex, Claude Code)? [y/N]: ",
        )?;
        if skill_ans.eq_ignore_ascii_case("y") {
            let installed = install_global_skill()?;
            for p in installed {
                println!("Installed Agent Skill at {}", p.display());
            }
        }
    }

    println!(
        "\nSetup finished. Verify live state anytime with:\n  tabrele doctor\n  tabrele status\n  tabrele profiles list"
    );
    Ok(())
}

async fn guided_pair_profile(
    adapter: &BrowseAdapter,
    client: &DaemonClient,
    relay_port: u16,
    alias: &str,
    display_name: &str,
    chrome_dir: Option<&str>,
) -> anyhow::Result<()> {
    let ans = prompt(&format!(
        "\nPair Chrome profile '{}' (alias: '{}') now? [Y/n]: ",
        display_name, alias
    ))?;
    if ans.eq_ignore_ascii_case("n") {
        return Ok(());
    }

    loop {
        let before_profiles = adapter.list_profiles().await.unwrap_or_default();
        let before_ids: HashSet<String> = before_profiles
            .iter()
            .map(|p| p.browser_id.clone())
            .collect();

        println!(
            "\n--- Pairing '{display_name}' (alias: '{alias}') ---\n\
             Relay address (extension Advanced settings): 127.0.0.1:{relay_port}\n\
             Tip: In extension Labs, enable 'Name this browser after its profile'."
        );
        let pair_args = vec!["--wait-seconds".to_string(), "120".to_string()];
        if let Err(err) = adapter.run_isolated_pair(&pair_args) {
            println!("Pairing helper did not complete cleanly: {err}");
        }

        let after_profiles = adapter.list_profiles().await.unwrap_or_default();
        match choose_safe_auto_link_candidate(&before_ids, &after_profiles, alias, display_name) {
            AutoLinkOutcome::UniqueNew(b) | AutoLinkOutcome::UniqueNameMatch(b) => {
                link_via_daemon(client, alias, &b.browser_id).await?;
                println!(
                    "Auto-linked alias '{}' -> live browser '{}' ({})!",
                    alias, b.display_name, b.browser_id
                );
                return Ok(());
            }
            AutoLinkOutcome::Ambiguous(candidates) => {
                println!(
                    "Multiple live browsers detected; choose one below to bind to alias '{alias}':"
                );
                if handle_manual_candidate_pick(client, alias, &candidates).await? {
                    return Ok(());
                }
            }
            AutoLinkOutcome::NoneFound => {
                println!("No new browser connected for '{alias}'.");
            }
        }

        let choice = prompt(
            "Recovery menu for this profile:\n  [r] Retry pairing with fresh code\n  [c] Check live connected browsers and pick from list\n  [o] Open Chrome Web Store extension page in this profile\n  [s] Skip for now\nChoice [r/c/o/s]: ",
        )?;
        match choice.to_ascii_lowercase().as_str() {
            "r" => continue,
            "c" => {
                let current = adapter.list_profiles().await.unwrap_or_default();
                if current.is_empty() {
                    println!("No live browsers currently connected to relay port {relay_port}.");
                } else if handle_manual_candidate_pick(client, alias, &current).await? {
                    return Ok(());
                }
            }
            "o" => {
                if let Some(dir) = chrome_dir {
                    let _ = open_extension_store_in_profile(dir);
                    let _ = prompt("After installing extension, press Enter to continue...");
                } else {
                    println!("Open manually: {BROWSE_EXTENSION_STORE_URL}");
                }
            }
            _ => {
                println!("Skipped pairing for '{alias}'. Run `tabrele setup --pair-only` later.");
                return Ok(());
            }
        }
    }
}

async fn handle_manual_candidate_pick(
    client: &DaemonClient,
    alias: &str,
    candidates: &[AdapterProfile],
) -> anyhow::Result<bool> {
    for (idx, b) in candidates.iter().enumerate() {
        println!("  [{}] {} ({})", idx + 1, b.display_name, b.browser_id);
    }
    let pick = prompt("Enter number to link (or Enter to cancel): ")?;
    if pick.is_empty() {
        return Ok(false);
    }
    if let Ok(n) = pick.parse::<usize>()
        && n >= 1
        && n <= candidates.len()
    {
        let chosen = &candidates[n - 1];
        link_via_daemon(client, alias, &chosen.browser_id).await?;
        println!(
            "Linked alias '{}' -> '{}' ({})",
            alias, chosen.display_name, chosen.browser_id
        );
        return Ok(true);
    }
    println!("Invalid selection.");
    Ok(false)
}

async fn link_via_daemon(
    client: &DaemonClient,
    alias: &str,
    browser_id: &str,
) -> anyhow::Result<()> {
    let resp = client
        .call(
            "cli-setup",
            None,
            "profiles.link",
            serde_json::json!({ "alias": alias, "browser_id": browser_id }),
        )
        .await?;
    if !resp.ok {
        let msg = resp
            .error
            .map(|e| format!("{} ({}): {}", e.message, e.error_code, e.hint))
            .unwrap_or_else(|| "unknown error".to_string());
        anyhow::bail!("failed to link '{alias}': {msg}");
    }
    Ok(())
}

fn build_setup_rows(
    cfg: &TabReleConfig,
    chrome_profiles: &[ChromeLocalProfile],
    live_browsers: &[AdapterProfile],
) -> Vec<SetupRow> {
    let live_ids: HashSet<&str> = live_browsers
        .iter()
        .map(|b| b.browser_id.as_str())
        .collect();
    let mut matched_chrome_dirs: HashSet<String> = HashSet::new();
    let mut rows = Vec::new();

    for p in &cfg.profiles {
        let matched_chrome = chrome_profiles
            .iter()
            .find(|c| !matched_chrome_dirs.contains(&c.profile_dir) && chrome_matches_profile(c, p))
            .cloned();
        if let Some(ref c) = matched_chrome {
            matched_chrome_dirs.insert(c.profile_dir.clone());
        }
        let connected = p
            .adapter_browser_id
            .as_deref()
            .is_some_and(|id| live_ids.contains(id));
        let kind = if connected {
            RowKind::LinkedConnected
        } else {
            RowKind::ConfiguredAwaiting {
                alias: p.alias.to_string(),
            }
        };
        rows.push(SetupRow {
            display_name: p.display_name.clone(),
            chrome: matched_chrome,
            alias: Some(p.alias.to_string()),
            kind,
        });
    }

    for c in chrome_profiles {
        if matched_chrome_dirs.contains(&c.profile_dir) {
            continue;
        }
        rows.push(SetupRow {
            display_name: c.display_name.clone(),
            chrome: Some(c.clone()),
            alias: None,
            kind: RowKind::NewChromeProfile,
        });
    }

    rows
}

fn chrome_matches_profile(chrome: &ChromeLocalProfile, spec: &ProfileSpec) -> bool {
    let c_name = fold_diacritics(&chrome.display_name).to_ascii_lowercase();
    let c_given = fold_diacritics(&chrome.given_name).to_ascii_lowercase();
    let s_name = fold_diacritics(&spec.display_name).to_ascii_lowercase();
    let s_alias = fold_diacritics(spec.alias.as_str()).to_ascii_lowercase();
    c_name == s_name
        || c_name == s_alias
        || (!c_given.is_empty() && (c_given == s_name || c_given == s_alias))
        || spec.tags.iter().any(|t| {
            let tf = fold_diacritics(t).to_ascii_lowercase();
            tf == c_name || (!c_given.is_empty() && tf == c_given)
        })
}

/// Safely chooses a newly paired live browser candidate without guessing ambiguously.
pub fn choose_safe_auto_link_candidate(
    before_ids: &HashSet<String>,
    after_profiles: &[AdapterProfile],
    alias: &str,
    display_name: &str,
) -> AutoLinkOutcome {
    let newly_connected: Vec<AdapterProfile> = after_profiles
        .iter()
        .filter(|p| !before_ids.contains(&p.browser_id))
        .cloned()
        .collect();
    if newly_connected.len() == 1 {
        return AutoLinkOutcome::UniqueNew(newly_connected[0].clone());
    }
    if newly_connected.len() > 1 {
        return AutoLinkOutcome::Ambiguous(newly_connected);
    }

    let name_fold = fold_diacritics(display_name).to_ascii_lowercase();
    let alias_fold = fold_diacritics(alias).to_ascii_lowercase();
    let name_matches: Vec<AdapterProfile> = after_profiles
        .iter()
        .filter(|p| {
            let lp_name = fold_diacritics(&p.display_name).to_ascii_lowercase();
            !lp_name.is_empty() && (lp_name == name_fold || lp_name == alias_fold)
        })
        .cloned()
        .collect();
    match name_matches.len() {
        1 => AutoLinkOutcome::UniqueNameMatch(name_matches[0].clone()),
        n if n > 1 => AutoLinkOutcome::Ambiguous(name_matches),
        _ => AutoLinkOutcome::NoneFound,
    }
}

/// Parses interactive selection syntax such as `"all"`, `"1,3"`, or `"1-3"` (1-based).
pub fn parse_selection(input: &str, max: usize) -> anyhow::Result<Vec<usize>> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.eq_ignore_ascii_case("all") {
        return Ok((1..=max).collect());
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for part in trimmed.split(',') {
        let tok = part.trim();
        if tok.is_empty() {
            continue;
        }
        if let Some((a, b)) = tok.split_once('-') {
            let start: usize = a
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("invalid selection range '{tok}'"))?;
            let end: usize = b
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("invalid selection range '{tok}'"))?;
            if start == 0 || end == 0 || start > end || end > max {
                anyhow::bail!("selection range '{tok}' out of bounds (1..={max})");
            }
            for n in start..=end {
                if seen.insert(n) {
                    out.push(n);
                }
            }
        } else {
            let n: usize = tok
                .parse()
                .map_err(|_| anyhow::anyhow!("invalid selection item '{tok}'"))?;
            if n == 0 || n > max {
                anyhow::bail!("selection '{n}' out of bounds (1..={max})");
            }
            if seen.insert(n) {
                out.push(n);
            }
        }
    }
    Ok(out)
}

fn save_config(path: &Path, cfg: &TabReleConfig) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, cfg.to_toml_pretty()?)?;
    Ok(())
}

async fn wait_for_socket(sock: &Path, attempts: u32) {
    for _ in 0..attempts {
        if is_ipc_endpoint_active(sock) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn install_global_skill() -> anyhow::Result<Vec<PathBuf>> {
    let home =
        user_home_dir().ok_or_else(|| anyhow::anyhow!("cannot resolve user home directory"))?;
    let dirs = [
        home.join(".opencode").join("skills").join("tabrele"),
        home.join(".codex").join("skills").join("tabrele"),
        home.join(".claude").join("skills").join("tabrele"),
        home.join(".agents").join("skills").join("tabrele"),
    ];
    let mut written = Vec::new();
    for dir in dirs {
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("SKILL.md");
        std::fs::write(&path, EMBEDDED_SKILL_MD)?;
        written.push(path);
    }
    Ok(written)
}

fn prompt(label: &str) -> anyhow::Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tabrele_core::ConnectionState;

    #[test]
    fn parses_ranges_lists_and_all_selections() {
        assert_eq!(parse_selection("all", 4).unwrap(), vec![1, 2, 3, 4]);
        assert_eq!(parse_selection("1, 3, 2-4", 5).unwrap(), vec![1, 3, 2, 4]);
        assert!(parse_selection("0,2", 4).is_err());
        assert!(parse_selection("2-6", 4).is_err());
    }

    #[test]
    fn auto_link_picks_single_new_browser_or_unique_name_and_refuses_ambiguity() {
        let before: HashSet<String> = ["b1".to_string()].into_iter().collect();
        let b1 = AdapterProfile {
            browser_id: "b1".into(),
            display_name: "Alpha".into(),
            connection: ConnectionState::Connected,
        };
        let b2 = AdapterProfile {
            browser_id: "b2".into(),
            display_name: "Work".into(),
            connection: ConnectionState::Connected,
        };
        assert_eq!(
            choose_safe_auto_link_candidate(&before, &[b1.clone(), b2.clone()], "work", "Work"),
            AutoLinkOutcome::UniqueNew(b2.clone())
        );

        let b3 = AdapterProfile {
            browser_id: "b3".into(),
            display_name: "Extra".into(),
            connection: ConnectionState::Connected,
        };
        assert_eq!(
            choose_safe_auto_link_candidate(&before, &[b1, b2, b3], "work", "Work"),
            AutoLinkOutcome::Ambiguous(vec![
                AdapterProfile {
                    browser_id: "b2".into(),
                    display_name: "Work".into(),
                    connection: ConnectionState::Connected,
                },
                AdapterProfile {
                    browser_id: "b3".into(),
                    display_name: "Extra".into(),
                    connection: ConnectionState::Connected,
                }
            ])
        );
    }
}
