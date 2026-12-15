use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{Value, json};
use tabrele_core::{
    AcquireOutcome, AdapterTab, BrowserAction, BrowserAdapter, ConnectionState, DomainRouter,
    ManagedTab, OpenTabRequest, ProfileAlias, ProfilePolicy, ProfileRecord, ProfileRegistry,
    ProfileResolutionOutcome, ProfileSpec, TabOwner, TabPool, TabReleConfig, TabReleError,
    TabState, extract_host, fold_diacritics, validate_navigation_url, wrap_untrusted_web_content,
};
use tokio::sync::Mutex;

use crate::logging::RotatingFileWriter;
use crate::store::StateStore;

#[derive(Default)]
struct RateLimiter {
    windows: HashMap<String, VecDeque<u64>>,
}

impl RateLimiter {
    fn check(
        &mut self,
        actor: &str,
        now_secs: u64,
        limit_per_min: u32,
    ) -> Result<(), TabReleError> {
        let q = self.windows.entry(actor.to_string()).or_default();
        while let Some(&ts) = q.front() {
            if now_secs.saturating_sub(ts) >= 60 {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= limit_per_min as usize {
            let oldest = q.front().copied().unwrap_or(now_secs);
            let retry = 60u64.saturating_sub(now_secs.saturating_sub(oldest)).max(1);
            return Err(TabReleError::RateLimited {
                actor: actor.to_string(),
                retry_after_secs: retry,
            });
        }
        q.push_back(now_secs);
        Ok(())
    }
}

struct EngineState {
    config: TabReleConfig,
    config_path: Option<PathBuf>,
    registry: ProfileRegistry,
    router: DomainRouter,
    pool: TabPool,
    store: StateStore,
    limiter: RateLimiter,
    orphan_adapter_tabs: Vec<AdapterTab>,
    stale_leases_pruned: u64,
    missing_sync_ticks: HashMap<String, u8>,
}

/// Core stateful orchestration engine shared by the UDS IPC server and background supervisors.
pub struct OrchestrationEngine<A: BrowserAdapter> {
    adapter: Arc<A>,
    state: Arc<Mutex<EngineState>>,
    logger: Option<Arc<RotatingFileWriter>>,
}

/// Guarantees `pending_operation` blocks conflicting ops until post-cancellation reconciliation
/// confirms the adapter/relay has settled if an async adapter call is cancelled or times out.
struct PendingOpGuard<A: BrowserAdapter + 'static> {
    state: Arc<Mutex<EngineState>>,
    adapter: Arc<A>,
    tab_id: String,
    disarmed: bool,
}

impl<A: BrowserAdapter + 'static> PendingOpGuard<A> {
    fn new(state: Arc<Mutex<EngineState>>, adapter: Arc<A>, tab_id: String) -> Self {
        Self {
            state,
            adapter,
            tab_id,
            disarmed: false,
        }
    }

    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

impl<A: BrowserAdapter + 'static> Drop for PendingOpGuard<A> {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let state = Arc::clone(&self.state);
            let adapter = Arc::clone(&self.adapter);
            let tab_id = self.tab_id.clone();
            // Keep pending_operation = true until adapter reconciliation confirms settlement.
            handle.spawn(async move {
                let live_tabs = tokio::time::timeout(Duration::from_secs(2), adapter.list_tabs())
                    .await
                    .ok()
                    .and_then(Result::ok);
                let mut st = state.lock().await;
                if let Some(tabs) = live_tabs
                    && !tabs.iter().any(|t| t.tab_id == tab_id)
                {
                    st.pool.remove(&tab_id);
                    let _ = st.store.remove_tab_lease(&tab_id);
                } else {
                    st.pool.mark_idle(&tab_id, now_epoch_secs(), None);
                }
            });
        } else if let Ok(mut st) = self.state.try_lock() {
            st.pool.mark_idle(&self.tab_id, now_epoch_secs(), None);
        }
    }
}

impl<A: BrowserAdapter + 'static> OrchestrationEngine<A> {
    pub fn new(
        config: TabReleConfig,
        config_path: Option<PathBuf>,
        mut store: StateStore,
        adapter: Arc<A>,
        logger: Option<Arc<RotatingFileWriter>>,
    ) -> anyhow::Result<Self> {
        store.sync_config(&config)?;

        let mut registry = ProfileRegistry::new(config.daemon.allow_offline_fallback);
        for rec in store.load_profiles()? {
            registry.register(rec.spec.clone());
            let _ =
                registry.set_connection(&rec.spec.alias, rec.connection, rec.last_seen_epoch_secs);
            if rec.revoked {
                let _ = registry.set_revoked(&rec.spec.alias, true);
            }
        }
        for spec in &config.profiles {
            registry.register(spec.clone());
        }

        let mut pool = TabPool::new(config.quotas);
        for tab in store.load_tab_leases()? {
            pool.upsert(tab);
        }

        let router = DomainRouter::new(config.routing.clone())?;

        Ok(Self {
            adapter,
            state: Arc::new(Mutex::new(EngineState {
                config,
                config_path,
                registry,
                router,
                pool,
                store,
                limiter: RateLimiter::default(),
                orphan_adapter_tabs: Vec::new(),
                stale_leases_pruned: 0,
                missing_sync_ticks: HashMap::new(),
            })),
            logger,
        })
    }

    pub fn adapter(&self) -> &Arc<A> {
        &self.adapter
    }

    fn log_line(&self, line: &str) {
        if let Some(logger) = &self.logger {
            let _ = logger.write_line(line);
        }
    }

    /// Synchronizes live adapter profile connectivity and performs heartbeat checks.
    pub async fn sync_adapter_state(&self) {
        let now = now_epoch_secs();
        let Ok(live_profiles) = self.adapter.list_profiles().await else {
            // Missed heartbeat for currently connected profiles.
            let mut st = self.state.lock().await;
            let aliases: Vec<ProfileAlias> = st
                .registry
                .list()
                .iter()
                .filter(|r| r.connection == ConnectionState::Connected)
                .map(|r| r.spec.alias.clone())
                .collect();
            for alias in aliases {
                let _ = st.registry.record_missed_heartbeat(&alias, 3);
                if let Some(rec) = st.registry.get(&alias).cloned() {
                    let _ = st.store.upsert_profile_record(&rec);
                }
            }
            return;
        };

        let mut st = self.state.lock().await;
        let aliases: Vec<ProfileAlias> = st
            .registry
            .list()
            .iter()
            .map(|r| r.spec.alias.clone())
            .collect();

        let mut claimed_browser_ids: HashSet<String> = HashSet::new();
        for alias in &aliases {
            let Some(rec) = st.registry.get(alias) else {
                continue;
            };
            if rec.revoked {
                continue;
            }
            let target_id = rec
                .spec
                .adapter_browser_id
                .as_deref()
                .unwrap_or(rec.spec.alias.as_str());
            if let Some(lp) = live_profiles
                .iter()
                .find(|lp| lp.browser_id == target_id || lp.browser_id == rec.spec.alias.as_str())
            {
                claimed_browser_ids.insert(lp.browser_id.clone());
            }
        }

        let live_id_set: HashSet<&str> = live_profiles
            .iter()
            .map(|lp| lp.browser_id.as_str())
            .collect();

        // Collect strictly unambiguous 1:1 auto-link candidates for unlinked/placeholder profiles
        // whose Chrome profile name matches the connected relay browser name.
        let mut candidate_pairs: Vec<(ProfileAlias, String)> = Vec::new();
        for alias in &aliases {
            let Some(rec) = st.registry.get(alias) else {
                continue;
            };
            if rec.revoked {
                continue;
            }
            let is_unlinked_or_placeholder = match rec.spec.adapter_browser_id.as_deref() {
                None => true,
                Some(id) => id.starts_with("chrome-") && !live_id_set.contains(id),
            };
            if !is_unlinked_or_placeholder {
                continue;
            }
            let name_fold = fold_diacritics(&rec.spec.display_name).to_ascii_lowercase();
            let alias_fold = fold_diacritics(rec.spec.alias.as_str()).to_ascii_lowercase();
            let matching_live: Vec<&tabrele_core::AdapterProfile> = live_profiles
                .iter()
                .filter(|lp| !claimed_browser_ids.contains(&lp.browser_id))
                .filter(|lp| {
                    let lp_name = fold_diacritics(&lp.display_name).to_ascii_lowercase();
                    !lp_name.is_empty() && (lp_name == name_fold || lp_name == alias_fold)
                })
                .collect();
            if matching_live.len() == 1 {
                candidate_pairs.push((alias.clone(), matching_live[0].browser_id.clone()));
            }
        }

        // Only bind if no two configured profiles claim the same live browser_id.
        let mut live_claim_counts: HashMap<String, usize> = HashMap::new();
        for (_, bid) in &candidate_pairs {
            *live_claim_counts.entry(bid.clone()).or_insert(0) += 1;
        }
        let mut auto_linked = false;
        for (alias, bid) in candidate_pairs {
            if live_claim_counts.get(&bid).copied().unwrap_or(0) != 1 {
                continue;
            }
            if let Some(mut spec) = st.registry.get(&alias).map(|r| r.spec.clone()) {
                spec.adapter_browser_id = Some(bid.clone());
                st.registry.register(spec);
                for p in &mut st.config.profiles {
                    if p.alias == alias {
                        p.adapter_browser_id = Some(bid.clone());
                    }
                }
                let _ = st.store.record_audit(
                    now,
                    "tabreled",
                    None,
                    "profiles.auto_link",
                    Some(alias.as_str()),
                    None,
                    "ok",
                    &format!("auto-linked unique live browser_id={bid}"),
                );
                auto_linked = true;
            }
        }
        if auto_linked {
            persist_config_if_present(&st);
        }

        for alias in aliases {
            let Some(rec) = st.registry.get(&alias).cloned() else {
                continue;
            };
            if rec.revoked {
                continue;
            }
            let target_id = rec
                .spec
                .adapter_browser_id
                .as_deref()
                .unwrap_or(rec.spec.alias.as_str());
            let matched = live_profiles
                .iter()
                .find(|lp| lp.browser_id == target_id || lp.browser_id == rec.spec.alias.as_str());
            let next_conn = matched
                .map(|lp| lp.connection)
                .unwrap_or(ConnectionState::Disconnected);
            let _ = st.registry.set_connection(&alias, next_conn, Some(now));
            if let Some(updated) = st.registry.get(&alias).cloned() {
                let _ = st.store.upsert_profile_record(&updated);
            }
        }
        drop(st);

        // Reconcile live adapter tabs: prune stale ghost leases, detect orphan agent tabs,
        // and synchronize user-lent tabs.
        if let Ok(live_tabs) = self.adapter.list_tabs().await {
            let mut st = self.state.lock().await;
            let live_ids: HashSet<String> = live_tabs.iter().map(|lt| lt.tab_id.clone()).collect();
            let connected_profiles: HashSet<ProfileAlias> = st
                .registry
                .list()
                .into_iter()
                .filter(|r| !r.revoked && r.connection == ConnectionState::Connected)
                .map(|r| r.spec.alias.clone())
                .collect();

            // Require 2 consecutive missing observations on a connected profile before pruning
            // so a brief WS reconnect window right after daemon restart never drops active leases.
            let candidates: HashSet<String> = st
                .pool
                .list()
                .into_iter()
                .filter(|t| {
                    matches!(t.owner, TabOwner::Agent { .. })
                        && !t.pending_operation
                        && connected_profiles.contains(&t.profile)
                        && !live_ids.contains(&t.id)
                })
                .map(|t| t.id.clone())
                .collect();
            st.missing_sync_ticks
                .retain(|id, _| candidates.contains(id));

            let mut stale_ids = Vec::new();
            for id in candidates {
                let count = st.missing_sync_ticks.entry(id.clone()).or_insert(0);
                *count = count.saturating_add(1);
                if *count >= 2 {
                    stale_ids.push(id);
                }
            }

            for id in stale_ids {
                st.missing_sync_ticks.remove(&id);
                st.pool.remove(&id);
                let _ = st.store.remove_tab_lease(&id);
                st.stale_leases_pruned = st.stale_leases_pruned.saturating_add(1);
                let _ = st.store.record_audit(
                    now,
                    "tabreled",
                    None,
                    "tabs.prune_stale",
                    None,
                    Some(&id),
                    "pruned",
                    "managed tab no longer present in connected adapter",
                );
            }

            let mut orphans = Vec::new();
            for lt in &live_tabs {
                if matches!(lt.owner, TabOwner::Agent { .. }) && st.pool.get(&lt.tab_id).is_none() {
                    orphans.push(lt.clone());
                }
            }
            st.orphan_adapter_tabs = orphans;

            let aliases_by_browser: HashMap<String, ProfileAlias> = st
                .registry
                .list()
                .into_iter()
                .map(|r| {
                    let bid = r
                        .spec
                        .adapter_browser_id
                        .clone()
                        .unwrap_or_else(|| r.spec.alias.as_str().to_string());
                    (bid, r.spec.alias.clone())
                })
                .collect();

            for lt in live_tabs {
                if matches!(lt.owner, TabOwner::UserLent)
                    && let Some(alias) = aliases_by_browser.get(&lt.browser_id).cloned()
                {
                    st.pool.upsert(ManagedTab {
                        id: lt.tab_id,
                        profile: alias,
                        origin: extract_host(&lt.url),
                        url: lt.url,
                        title: lt.title,
                        owner: TabOwner::UserLent,
                        state: TabState::Idle,
                        pinned_keep_open: true,
                        form_dirty: false,
                        pending_operation: false,
                        group_label: None,
                        lease_expires_epoch_secs: None,
                        last_used_epoch_secs: now,
                    });
                }
            }
        }
    }

    /// Reclaims idle non-dirty agent tabs and abandoned leases safely.
    pub async fn reap_idle_and_abandoned(&self) -> usize {
        let now = now_epoch_secs();
        let candidates = {
            let st = self.state.lock().await;
            let mut ids = st.pool.collect_expired_idle_tabs(now);
            for id in st.pool.collect_abandoned_leases(now) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            ids
        };

        let mut closed = 0usize;
        for tab_id in candidates {
            if self.adapter.close_tab(&tab_id).await.is_ok() {
                let mut st = self.state.lock().await;
                st.pool.remove(&tab_id);
                let _ = st.store.remove_tab_lease(&tab_id);
                let _ = st.store.record_audit(
                    now,
                    "tabreled",
                    None,
                    "tabs.reap",
                    None,
                    Some(&tab_id),
                    "closed",
                    "idle or abandoned lease cleanup",
                );
                closed += 1;
            }
        }
        closed
    }

    /// Dispatches one authenticated IPC method call.
    pub async fn handle_call(
        &self,
        agent_id: &str,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, TabReleError> {
        let now = now_epoch_secs();
        {
            let mut st = self.state.lock().await;
            let limit = st.config.daemon.rate_limit_per_min;
            st.limiter.check(agent_id, now, limit)?;
            if let Some(sid) = session_id {
                let _ = st.store.upsert_session(sid, agent_id, now, "active");
            }
        }

        let res = match method {
            "status" => self.op_status().await,
            "diagnostics" => self.op_diagnostics().await,
            "connections" => self.op_connections().await,
            "profiles.list" => self.op_profiles_list().await,
            "profiles.add" => self.op_profiles_add(agent_id, params, now).await,
            "profiles.rename" => self.op_profiles_rename(agent_id, params, now).await,
            "profiles.remove" => self.op_profiles_remove(agent_id, params, now).await,
            "profiles.connect" => {
                self.op_profiles_set_conn(agent_id, params, ConnectionState::Connected, now)
                    .await
            }
            "profiles.disconnect" => {
                self.op_profiles_set_conn(agent_id, params, ConnectionState::Disconnected, now)
                    .await
            }
            "profiles.revoke" => self.op_profiles_revoke(agent_id, params, now).await,
            "profiles.link" => self.op_profiles_link(agent_id, params, now).await,
            "profiles.resolve" => self.op_profiles_resolve(params).await,
            "tabs.list" => self.op_tabs_list(agent_id, session_id, params).await,
            "tabs.open" => self.op_tabs_open(agent_id, session_id, params, now).await,
            "tabs.release" => {
                self.op_tabs_release(agent_id, session_id, params, now)
                    .await
            }
            "tabs.cleanup" => self.op_tabs_cleanup(agent_id, params, now).await,
            "tabs.inspect" => {
                self.op_tabs_inspect(agent_id, session_id, params, now)
                    .await
            }
            "tabs.act" => self.op_tabs_act(agent_id, session_id, params, now).await,
            "tabs.screenshot" => {
                self.op_tabs_screenshot(agent_id, session_id, params, now)
                    .await
            }
            "tabs.handoff" => {
                self.op_tabs_handoff(agent_id, session_id, params, now)
                    .await
            }
            "sessions.list" => self.op_sessions_list().await,
            "sessions.stop" => self.op_sessions_stop(agent_id, params, now).await,
            _ => Err(TabReleError::ConfigInvalid(format!(
                "unknown IPC method '{method}'"
            ))),
        };

        let outcome = if res.is_ok() { "ok" } else { "err" };
        self.log_line(&format!(
            "epoch={now} actor={agent_id} method={method} outcome={outcome}"
        ));
        res
    }

    async fn op_status(&self) -> Result<Value, TabReleError> {
        let health = self.adapter.health().await?;
        let st = self.state.lock().await;
        let connected = st
            .registry
            .list()
            .iter()
            .filter(|r| r.connection == ConnectionState::Connected && !r.revoked)
            .count();
        let duplicate_tabs = st.pool.find_duplicates().len();
        Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "adapter": health,
            "profiles_total": st.registry.list().len(),
            "profiles_connected": connected,
            "preferred_default": st.registry.preferred_default().map(|a| a.as_str()),
            "agent_tabs_open": st.pool.agent_tab_count(),
            "orphan_adapter_tabs": st.orphan_adapter_tabs.len(),
            "duplicate_tabs": duplicate_tabs,
            "daemon_rss_kb": read_process_rss_kb(),
            "quotas": st.pool.quotas(),
        }))
    }

    async fn op_diagnostics(&self) -> Result<Value, TabReleError> {
        let health = self.adapter.health().await?;
        let st = self.state.lock().await;
        let audits = st.store.recent_audits(20).unwrap_or_default();
        let duplicates = st.pool.find_duplicates();
        Ok(json!({
            "adapter": health,
            "daemon_rss_kb": read_process_rss_kb(),
            "duplicate_tabs": duplicates,
            "orphan_adapter_tabs": st.orphan_adapter_tabs,
            "stale_leases_pruned": st.stale_leases_pruned,
            "recent_audits": audits,
            "sessions": st.store.list_sessions().unwrap_or_default(),
        }))
    }

    async fn op_connections(&self) -> Result<Value, TabReleError> {
        self.sync_adapter_state().await;
        let health = self.adapter.health().await?;
        let st = self.state.lock().await;
        let items: Vec<Value> = st
            .registry
            .list()
            .into_iter()
            .map(|r| {
                json!({
                    "alias": r.spec.alias,
                    "stable_id": r.spec.stable_id(),
                    "display_name": r.spec.display_name,
                    "connection": r.connection,
                    "policy": r.spec.policy,
                    "preferred": r.spec.preferred,
                    "revoked": r.revoked,
                    "last_seen_epoch_secs": r.last_seen_epoch_secs,
                })
            })
            .collect();
        Ok(json!({
            "adapter_reachable": health.reachable,
            "connections": items,
        }))
    }

    async fn op_profiles_list(&self) -> Result<Value, TabReleError> {
        let st = self.state.lock().await;
        let profiles: Vec<ProfileRecord> = st.registry.list().into_iter().cloned().collect();
        Ok(json!({ "profiles": profiles }))
    }

    async fn op_profiles_add(
        &self,
        actor: &str,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        #[derive(Deserialize)]
        struct Input {
            alias: String,
            display_name: String,
            #[serde(default)]
            description: String,
            #[serde(default)]
            tags: Vec<String>,
            #[serde(default)]
            adapter_browser_id: Option<String>,
            #[serde(default)]
            policy: ProfilePolicy,
            #[serde(default)]
            preferred: bool,
        }
        let inp: Input = serde_json::from_value(params)
            .map_err(|e| TabReleError::ConfigInvalid(e.to_string()))?;
        let alias = ProfileAlias::new(inp.alias)?;
        let spec = ProfileSpec {
            id: uuid_v4_string(),
            alias: alias.clone(),
            display_name: inp.display_name,
            description: inp.description,
            tags: inp.tags,
            adapter_browser_id: inp.adapter_browser_id,
            policy: inp.policy,
            preferred: inp.preferred,
        };

        let mut st = self.state.lock().await;
        if st.registry.get(&alias).is_some() {
            return Err(TabReleError::ProfileAlreadyExists(alias.to_string()));
        }
        st.registry.register(spec.clone());
        st.config.profiles.push(spec);
        let rec = st.registry.get(&alias).cloned().expect("just registered");
        st.store
            .upsert_profile_record(&rec)
            .map_err(|e| TabReleError::AdapterError(e.to_string()))?;
        persist_config_if_present(&st);
        let _ = st.store.record_audit(
            now,
            actor,
            None,
            "profiles.add",
            Some(alias.as_str()),
            None,
            "ok",
            "added profile",
        );
        Ok(json!({ "profile": rec }))
    }

    async fn op_profiles_rename(
        &self,
        actor: &str,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let old = ProfileAlias::new(
            params
                .get("old_alias")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )?;
        let new = ProfileAlias::new(
            params
                .get("new_alias")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )?;
        let mut st = self.state.lock().await;
        let rec = st.registry.rename_alias(&old, new.clone())?;
        for p in &mut st.config.profiles {
            if p.alias == old {
                p.alias = new.clone();
            }
        }
        for r in &mut st.config.routing {
            if r.profile == old {
                r.profile = new.clone();
            }
        }
        st.router = DomainRouter::new(st.config.routing.clone())?;
        st.store
            .rename_profile_alias(old.as_str(), new.as_str())
            .map_err(|e| TabReleError::AdapterError(e.to_string()))?;
        persist_config_if_present(&st);
        let _ = st.store.record_audit(
            now,
            actor,
            None,
            "profiles.rename",
            Some(new.as_str()),
            None,
            "ok",
            &format!("renamed from {}", old),
        );
        Ok(json!({ "profile": rec }))
    }

    async fn op_profiles_remove(
        &self,
        actor: &str,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let alias = ProfileAlias::new(
            params
                .get("alias")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )?;
        let mut st = self.state.lock().await;
        let removed = st.registry.remove(&alias)?;
        st.config.profiles.retain(|p| p.alias != alias);
        st.config.routing.retain(|r| r.profile != alias);
        st.router = DomainRouter::new(st.config.routing.clone())?;
        st.store
            .delete_profile(alias.as_str())
            .map_err(|e| TabReleError::AdapterError(e.to_string()))?;
        persist_config_if_present(&st);
        let _ = st.store.record_audit(
            now,
            actor,
            None,
            "profiles.remove",
            Some(alias.as_str()),
            None,
            "ok",
            "removed profile",
        );
        Ok(json!({ "removed": removed.spec.alias }))
    }

    async fn op_profiles_set_conn(
        &self,
        actor: &str,
        params: Value,
        target_state: ConnectionState,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let alias = ProfileAlias::new(
            params
                .get("alias")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )?;

        if self.adapter.name() != "mock" && target_state == ConnectionState::Connected {
            self.sync_adapter_state().await;
            let st = self.state.lock().await;
            let rec = st
                .registry
                .get(&alias)
                .cloned()
                .ok_or_else(|| TabReleError::ProfileNotFound(alias.to_string()))?;
            if rec.connection != ConnectionState::Connected {
                return Err(TabReleError::ProfileOffline(format!(
                    "{alias} (browser not paired/connected in live relay; run `tabrele pair` in Chrome profile '{}')",
                    rec.spec.display_name
                )));
            }
            return Ok(json!({ "profile": rec }));
        }

        let mut st = self.state.lock().await;
        st.registry
            .set_connection(&alias, target_state, Some(now))?;
        let rec = st.registry.get(&alias).cloned().expect("exists");
        st.store
            .upsert_profile_record(&rec)
            .map_err(|e| TabReleError::AdapterError(e.to_string()))?;
        let _ = st.store.record_audit(
            now,
            actor,
            None,
            "profiles.connection",
            Some(alias.as_str()),
            None,
            "ok",
            &format!("state={target_state:?}"),
        );
        Ok(json!({ "profile": rec }))
    }

    async fn op_profiles_link(
        &self,
        actor: &str,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let alias = ProfileAlias::new(
            params
                .get("alias")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )?;
        let browser_id = params
            .get("browser_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| TabReleError::ConfigInvalid("browser_id is required".to_string()))?
            .to_string();

        let rec = {
            let mut st = self.state.lock().await;
            let mut spec = st
                .registry
                .get(&alias)
                .ok_or_else(|| TabReleError::ProfileNotFound(alias.to_string()))?
                .spec
                .clone();
            spec.adapter_browser_id = Some(browser_id.clone());
            st.registry.register(spec.clone());
            for p in &mut st.config.profiles {
                if p.alias == alias {
                    p.adapter_browser_id = Some(browser_id.clone());
                }
            }
            let updated = st.registry.get(&alias).cloned().expect("exists");
            st.store
                .upsert_profile_record(&updated)
                .map_err(|e| TabReleError::AdapterError(e.to_string()))?;
            persist_config_if_present(&st);
            let _ = st.store.record_audit(
                now,
                actor,
                None,
                "profiles.link",
                Some(alias.as_str()),
                None,
                "ok",
                &format!("linked browser_id={browser_id}"),
            );
            updated
        };

        self.sync_adapter_state().await;
        let st = self.state.lock().await;
        Ok(json!({ "profile": st.registry.get(&alias).cloned().unwrap_or(rec) }))
    }

    async fn op_profiles_revoke(
        &self,
        actor: &str,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let alias = ProfileAlias::new(
            params
                .get("alias")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )?;
        let revoked = params
            .get("revoked")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let mut st = self.state.lock().await;
        st.registry.set_revoked(&alias, revoked)?;
        let rec = st.registry.get(&alias).cloned().expect("exists");
        st.store
            .upsert_profile_record(&rec)
            .map_err(|e| TabReleError::AdapterError(e.to_string()))?;
        let _ = st.store.record_audit(
            now,
            actor,
            None,
            "profiles.revoke",
            Some(alias.as_str()),
            None,
            "ok",
            &format!("revoked={revoked}"),
        );
        Ok(json!({ "profile": rec }))
    }

    async fn op_profiles_resolve(&self, params: Value) -> Result<Value, TabReleError> {
        let query = params
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let st = self.state.lock().await;

        if query.contains("://") || query.contains('.') {
            let default = st.registry.preferred_default().cloned();
            let decision = st.router.resolve(query, None, default.as_ref())?;
            return Ok(json!({
                "kind": "domain-route",
                "decision": decision,
            }));
        }

        let outcome = st.registry.resolve_deterministic(query);
        match outcome {
            ProfileResolutionOutcome::Ambiguous { query, candidates } => {
                Err(TabReleError::ProfileAmbiguous {
                    query,
                    candidates: candidates
                        .into_iter()
                        .map(|c| c.alias.to_string())
                        .collect(),
                })
            }
            other => Ok(json!({ "kind": "natural-language", "outcome": other })),
        }
    }

    async fn op_tabs_list(
        &self,
        agent_id: &str,
        session_id: Option<&str>,
        params: Value,
    ) -> Result<Value, TabReleError> {
        let limit = params
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .min(100) as usize;
        let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let include_all = params
            .get("all_internal")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && agent_id == "cli-admin";

        let st = self.state.lock().await;
        let tabs: Vec<ManagedTab> = if include_all {
            st.pool.list().into_iter().cloned().collect()
        } else {
            st.pool
                .list_for_agent(agent_id, session_id)
                .into_iter()
                .cloned()
                .collect()
        };
        let total = tabs.len();
        let page: Vec<ManagedTab> = tabs.into_iter().skip(offset).take(limit).collect();
        Ok(json!({
            "total": total,
            "limit": limit,
            "offset": offset,
            "tabs": page,
        }))
    }

    async fn op_tabs_open(
        &self,
        agent_id: &str,
        session_id: Option<&str>,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let raw_url = params
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("about:blank");
        let parsed_url = if raw_url == "about:blank" {
            None
        } else {
            Some(validate_navigation_url(raw_url)?)
        };
        let target_url = parsed_url
            .as_ref()
            .map(|u| u.as_str().to_string())
            .unwrap_or_else(|| "https://example.com".to_string());

        let explicit_profile_raw = params
            .get("profile")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let include_inspect = params
            .get("inspect")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let max_items = params
            .get("max_items")
            .and_then(Value::as_u64)
            .unwrap_or(60)
            .min(200) as usize;

        let (
            selected_alias,
            browser_id,
            policy,
            group_label,
            outcome,
            open_in_bg,
            max_response_bytes,
        ) = {
            let mut st = self.state.lock().await;

            // Resolve profile deterministically without silent cross-profile fallback!
            // Supports either exact alias ("work") or natural-language query ("Work Chrome", "Oracle Cloud").
            let resolved_alias = if let Some(raw_prof) = explicit_profile_raw {
                let target_alias = if let Ok(exact) = ProfileAlias::new(raw_prof)
                    && st.registry.get(&exact).is_some()
                {
                    exact
                } else {
                    match st.registry.resolve_deterministic(raw_prof) {
                        ProfileResolutionOutcome::Matched(m) => m.alias,
                        ProfileResolutionOutcome::Ambiguous { query, candidates } => {
                            return Err(TabReleError::ProfileAmbiguous {
                                query,
                                candidates: candidates
                                    .into_iter()
                                    .map(|c| c.alias.to_string())
                                    .collect(),
                            });
                        }
                        ProfileResolutionOutcome::NotFound { query } => {
                            return Err(TabReleError::ProfileNotFound(query));
                        }
                    }
                };
                let rec = st.registry.resolve_explicit(&target_alias)?;
                rec.spec.alias.clone()
            } else {
                let pref = st.registry.preferred_default().cloned();
                let route = st.router.resolve(&target_url, None, pref.as_ref())?;
                let rec = st.registry.resolve_explicit(&route.profile)?;
                rec.spec.alias.clone()
            };

            let rec = st
                .registry
                .get(&resolved_alias)
                .cloned()
                .ok_or_else(|| TabReleError::ProfileNotFound(resolved_alias.to_string()))?;
            let browser_id = rec
                .spec
                .adapter_browser_id
                .clone()
                .unwrap_or_else(|| rec.spec.alias.to_string());
            let group_label = st.pool.group_label_for(agent_id, session_id);
            let open_in_bg = st.pool.quotas().open_in_background;
            let max_bytes = st.config.daemon.max_response_bytes;
            let outcome =
                st.pool
                    .plan_acquire(agent_id, session_id, &resolved_alias, &target_url, now)?;
            if let AcquireOutcome::Reused { tab_id } = &outcome
                && let Some(tab) = st.pool.get_mut(tab_id)
            {
                tab.pending_operation = true;
            }
            (
                resolved_alias,
                browser_id,
                rec.spec.policy,
                group_label,
                outcome,
                open_in_bg,
                max_bytes,
            )
        };

        match outcome {
            AcquireOutcome::Reused { tab_id } => {
                let mut guard = PendingOpGuard::new(
                    Arc::clone(&self.state),
                    Arc::clone(&self.adapter),
                    tab_id.clone(),
                );
                let navigated =
                    retry_transient(|| self.adapter.navigate(&tab_id, &target_url)).await?;
                let snap = if include_inspect {
                    Some(retry_transient(|| self.adapter.snapshot(&tab_id, max_items)).await?)
                } else {
                    None
                };
                let mut st = self.state.lock().await;
                st.pool.mark_idle(&tab_id, now, Some(false));
                guard.disarm();
                if let Some(tab) = st.pool.get_mut(&tab_id) {
                    tab.url = navigated.url.clone();
                    tab.origin = extract_host(&navigated.url);
                    tab.title = navigated.title.clone();
                    let snapshot = tab.clone();
                    let _ = st.store.upsert_tab_lease(&snapshot);
                }
                let _ = st.store.record_audit(
                    now,
                    agent_id,
                    session_id,
                    "tabs.open",
                    Some(selected_alias.as_str()),
                    Some(&tab_id),
                    "reused",
                    &target_url,
                );
                let mut out = json!({
                    "tab_id": tab_id,
                    "profile": selected_alias,
                    "url": target_url,
                    "reused": true,
                });
                if let Some(s) = snap {
                    let (safe_outline, truncated) =
                        wrap_untrusted_web_content(&s.outline, max_response_bytes);
                    out["title"] = json!(s.title);
                    out["truncated"] = json!(truncated);
                    out["outline"] = json!(safe_outline);
                }
                Ok(out)
            }
            AcquireOutcome::OpenNew { evicted_tab_ids } => {
                for victim in &evicted_tab_ids {
                    let _ = self.adapter.close_tab(victim).await;
                    let mut st = self.state.lock().await;
                    let _ = st.store.remove_tab_lease(victim);
                }

                let opened = retry_transient(|| {
                    self.adapter.open_tab(OpenTabRequest {
                        browser_id: browser_id.clone(),
                        url: target_url.clone(),
                        background: open_in_bg,
                        group_label: group_label.clone(),
                        read_only: policy == ProfilePolicy::ReadOnly,
                    })
                })
                .await?;

                let managed = {
                    let mut st = self.state.lock().await;
                    let lease_ttl = st.pool.quotas().lease_ttl_secs;
                    let managed = ManagedTab {
                        id: opened.tab_id.clone(),
                        profile: selected_alias.clone(),
                        url: opened.url.clone(),
                        origin: extract_host(&opened.url),
                        title: opened.title.clone(),
                        owner: TabOwner::Agent {
                            agent_id: agent_id.to_string(),
                            session_id: session_id.map(str::to_string),
                        },
                        state: TabState::Idle,
                        pinned_keep_open: false,
                        form_dirty: false,
                        pending_operation: include_inspect,
                        group_label,
                        lease_expires_epoch_secs: Some(now.saturating_add(lease_ttl)),
                        last_used_epoch_secs: now,
                    };
                    st.pool.upsert(managed.clone());
                    let _ = st.store.upsert_tab_lease(&managed);
                    let _ = st.store.record_audit(
                        now,
                        agent_id,
                        session_id,
                        "tabs.open",
                        Some(selected_alias.as_str()),
                        Some(&managed.id),
                        "opened",
                        &target_url,
                    );
                    managed
                };

                let mut out = json!({
                    "tab_id": managed.id,
                    "profile": selected_alias,
                    "url": managed.url,
                    "reused": false,
                    "evicted_tabs": evicted_tab_ids,
                });
                if include_inspect {
                    let mut guard = PendingOpGuard::new(
                        Arc::clone(&self.state),
                        Arc::clone(&self.adapter),
                        managed.id.clone(),
                    );
                    let snap =
                        retry_transient(|| self.adapter.snapshot(&managed.id, max_items)).await?;
                    let mut st = self.state.lock().await;
                    st.pool.mark_idle(&managed.id, now, None);
                    guard.disarm();
                    let (safe_outline, truncated) =
                        wrap_untrusted_web_content(&snap.outline, max_response_bytes);
                    out["title"] = json!(snap.title);
                    out["truncated"] = json!(truncated);
                    out["outline"] = json!(safe_outline);
                }
                Ok(out)
            }
        }
    }

    async fn op_tabs_release(
        &self,
        agent_id: &str,
        session_id: Option<&str>,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let tab_id = params
            .get("tab_id")
            .and_then(Value::as_str)
            .ok_or_else(|| TabReleError::ConfigInvalid("tab_id is required".to_string()))?;
        let close = params.get("close").and_then(Value::as_bool).unwrap_or(true);
        let force = params
            .get("force")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let owner_kind = {
            let mut st = self.state.lock().await;
            let tab = st
                .pool
                .get(tab_id)
                .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;
            if close {
                st.pool.authorize_close(agent_id, session_id, tab_id)?;
                if tab.form_dirty && !force {
                    return Err(TabReleError::TabDirtyProtected {
                        tab_id: tab_id.to_string(),
                    });
                }
            } else {
                st.pool.authorize_use(agent_id, session_id, tab_id)?;
            }
            let owner = tab.owner.clone();
            if close || matches!(owner, TabOwner::UserLent) {
                if let Some(tab) = st.pool.get_mut(tab_id) {
                    tab.pending_operation = true;
                }
            } else {
                st.pool.mark_idle(tab_id, now, None);
                if let Some(tab) = st.pool.get(tab_id).cloned() {
                    let _ = st.store.upsert_tab_lease(&tab);
                }
                return Ok(json!({ "tab_id": tab_id, "status": "released-to-pool" }));
            }
            owner
        };

        let mut guard = PendingOpGuard::new(
            Arc::clone(&self.state),
            Arc::clone(&self.adapter),
            tab_id.to_string(),
        );
        if matches!(owner_kind, TabOwner::UserLent) {
            self.adapter.release_lent_tab(tab_id).await?;
            let mut st = self.state.lock().await;
            st.pool.remove(tab_id);
            guard.disarm();
            let _ = st.store.remove_tab_lease(tab_id);
            return Ok(json!({ "tab_id": tab_id, "status": "lent-tab-returned" }));
        }

        self.adapter.close_tab(tab_id).await?;
        let mut st = self.state.lock().await;
        st.pool.remove(tab_id);
        guard.disarm();
        let _ = st.store.remove_tab_lease(tab_id);
        let _ = st.store.record_audit(
            now,
            agent_id,
            session_id,
            "tabs.close",
            None,
            Some(tab_id),
            "ok",
            "closed by owner agent",
        );
        Ok(json!({ "tab_id": tab_id, "status": "closed" }))
    }

    async fn op_tabs_cleanup(
        &self,
        actor: &str,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let force_idle_all = params
            .get("all_idle")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let close_orphans = params
            .get("orphans")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        if (force_idle_all || close_orphans) && actor != "cli-admin" && actor != "cli" {
            return Err(TabReleError::Unauthorized(
                "tabs.cleanup with all_idle/orphans requires CLI admin".to_string(),
            ));
        }

        if close_orphans {
            self.sync_adapter_state().await;
        }

        let (candidates, orphan_candidates): (Vec<String>, Vec<String>) = {
            let st = self.state.lock().await;
            let ids = if force_idle_all {
                st.pool
                    .list()
                    .into_iter()
                    .filter(|t| {
                        matches!(t.owner, TabOwner::Agent { .. })
                            && t.state == TabState::Idle
                            && !t.form_dirty
                            && !t.pinned_keep_open
                            && !t.pending_operation
                    })
                    .map(|t| t.id.clone())
                    .collect()
            } else {
                st.pool.collect_expired_idle_tabs(now)
            };
            let orphans = if close_orphans {
                st.orphan_adapter_tabs
                    .iter()
                    .filter(|t| {
                        matches!(t.owner, TabOwner::Agent { .. })
                            && st.pool.get(&t.tab_id).is_none()
                    })
                    .map(|t| t.tab_id.clone())
                    .collect()
            } else {
                Vec::new()
            };
            (ids, orphans)
        };

        let mut closed = Vec::new();
        for id in candidates {
            if self.adapter.close_tab(&id).await.is_ok() {
                let mut st = self.state.lock().await;
                st.pool.remove(&id);
                let _ = st.store.remove_tab_lease(&id);
                closed.push(id);
            }
        }
        let mut closed_orphans = Vec::new();
        for oid in orphan_candidates {
            if self.adapter.close_tab(&oid).await.is_ok() {
                let mut st = self.state.lock().await;
                st.orphan_adapter_tabs.retain(|t| t.tab_id != oid);
                closed_orphans.push(oid);
            }
        }
        let mut st = self.state.lock().await;
        let _ = st.store.record_audit(
            now,
            actor,
            None,
            "tabs.cleanup",
            None,
            None,
            "ok",
            &format!(
                "closed {} idle tab(s) and {} orphan(s)",
                closed.len(),
                closed_orphans.len()
            ),
        );
        Ok(json!({ "closed_tabs": closed, "closed_orphans": closed_orphans }))
    }

    async fn op_tabs_inspect(
        &self,
        agent_id: &str,
        session_id: Option<&str>,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let tab_id = params
            .get("tab_id")
            .and_then(Value::as_str)
            .ok_or_else(|| TabReleError::ConfigInvalid("tab_id is required".to_string()))?;
        let max_items = params
            .get("max_items")
            .and_then(Value::as_u64)
            .unwrap_or(60)
            .min(200) as usize;

        let (max_bytes, fallback_url, fallback_title) = {
            let mut st = self.state.lock().await;
            st.pool.authorize_use(agent_id, session_id, tab_id)?;
            let (u, t) = st
                .pool
                .get(tab_id)
                .map(|m| (m.url.clone(), m.title.clone()))
                .unwrap_or_default();
            if let Some(tab) = st.pool.get_mut(tab_id) {
                tab.pending_operation = true;
            }
            (st.config.daemon.max_response_bytes, u, t)
        };
        let mut guard = PendingOpGuard::new(
            Arc::clone(&self.state),
            Arc::clone(&self.adapter),
            tab_id.to_string(),
        );

        let snap_res = retry_transient(|| self.adapter.snapshot(tab_id, max_items)).await;
        {
            let mut st = self.state.lock().await;
            st.pool.mark_idle(tab_id, now, None);
        }
        guard.disarm();
        let snap = snap_res?;
        let final_url = if snap.url.is_empty() {
            fallback_url
        } else {
            snap.url
        };
        let final_title = if snap.title.is_empty() {
            fallback_title
        } else {
            snap.title
        };
        let (safe_outline, truncated) = wrap_untrusted_web_content(&snap.outline, max_bytes);

        Ok(json!({
            "tab_id": snap.tab_id,
            "url": final_url,
            "title": final_title,
            "truncated": truncated,
            "outline": safe_outline,
        }))
    }

    async fn op_tabs_act(
        &self,
        agent_id: &str,
        session_id: Option<&str>,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let tab_id = params
            .get("tab_id")
            .and_then(Value::as_str)
            .ok_or_else(|| TabReleError::ConfigInvalid("tab_id is required".to_string()))?
            .to_string();
        let include_inspect = params
            .get("inspect")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let max_items = params
            .get("max_items")
            .and_then(Value::as_u64)
            .unwrap_or(60)
            .min(200) as usize;

        if let Some(nav_url) = params.get("navigate_url").and_then(Value::as_str) {
            let validated = validate_navigation_url(nav_url)?;
            let max_bytes = {
                let mut st = self.state.lock().await;
                st.pool.authorize_use(agent_id, session_id, &tab_id)?;
                let profile_alias = st.pool.get(&tab_id).unwrap().profile.clone();
                let pol = st
                    .registry
                    .get(&profile_alias)
                    .map(|r| r.spec.policy)
                    .unwrap_or(ProfilePolicy::Allow);
                if pol == ProfilePolicy::ReadOnly {
                    return Err(TabReleError::PolicyBlocked {
                        profile: profile_alias.to_string(),
                        action: "navigate".to_string(),
                        policy: "read-only".to_string(),
                    });
                }
                if let Some(t) = st.pool.get_mut(&tab_id) {
                    t.pending_operation = true;
                }
                st.config.daemon.max_response_bytes
            };
            let mut guard = PendingOpGuard::new(
                Arc::clone(&self.state),
                Arc::clone(&self.adapter),
                tab_id.clone(),
            );
            let nav_res =
                retry_transient(|| self.adapter.navigate(&tab_id, validated.as_str())).await;
            let tab = match nav_res {
                Ok(t) => t,
                Err(err) => {
                    let mut st = self.state.lock().await;
                    st.pool.mark_idle(&tab_id, now, None);
                    guard.disarm();
                    if let Some(managed) = st.pool.get(&tab_id).cloned() {
                        let _ = st.store.upsert_tab_lease(&managed);
                    }
                    return Err(err);
                }
            };
            {
                let mut st = self.state.lock().await;
                if let Some(managed) = st.pool.get_mut(&tab_id) {
                    managed.url = tab.url.clone();
                    managed.origin = extract_host(&tab.url);
                    managed.title = tab.title.clone();
                    managed.form_dirty = false;
                    let snap = managed.clone();
                    let _ = st.store.upsert_tab_lease(&snap);
                }
            }
            let snap = if include_inspect {
                Some(retry_transient(|| self.adapter.snapshot(&tab_id, max_items)).await?)
            } else {
                None
            };
            {
                let mut st = self.state.lock().await;
                st.pool.mark_idle(&tab_id, now, Some(false));
                guard.disarm();
                if let Some(managed) = st.pool.get(&tab_id).cloned() {
                    let _ = st.store.upsert_tab_lease(&managed);
                }
            }
            let mut out = json!({
                "tab_id": tab_id,
                "action": "navigate",
                "url": tab.url,
            });
            if let Some(s) = snap {
                let (safe_outline, truncated) = wrap_untrusted_web_content(&s.outline, max_bytes);
                out["title"] = json!(s.title);
                out["truncated"] = json!(truncated);
                out["outline"] = json!(safe_outline);
            }
            return Ok(out);
        }

        let action: BrowserAction = serde_json::from_value(
            params
                .get("action")
                .cloned()
                .ok_or_else(|| TabReleError::ConfigInvalid("action is required".to_string()))?,
        )
        .map_err(|e| TabReleError::ConfigInvalid(format!("invalid action payload: {e}")))?;

        let max_bytes = {
            let mut st = self.state.lock().await;
            st.pool.authorize_use(agent_id, session_id, &tab_id)?;
            let profile_alias = st.pool.get(&tab_id).unwrap().profile.clone();
            let policy = st
                .registry
                .get(&profile_alias)
                .map(|r| r.spec.policy)
                .unwrap_or(ProfilePolicy::Allow);
            if action.is_mutating() {
                match policy {
                    ProfilePolicy::Deny => {
                        return Err(TabReleError::ProfileDenied(profile_alias.to_string()));
                    }
                    ProfilePolicy::ReadOnly => {
                        return Err(TabReleError::PolicyBlocked {
                            profile: profile_alias.to_string(),
                            action: action.kind_name().to_string(),
                            policy: "read-only".to_string(),
                        });
                    }
                    ProfilePolicy::Confirm => {
                        return Err(TabReleError::ConfirmationRequired {
                            profile: profile_alias.to_string(),
                            action: action.kind_name().to_string(),
                            reason: "profile policy=confirm requires human approval".to_string(),
                        });
                    }
                    ProfilePolicy::Allow => {}
                }
            }
            if let Some(t) = st.pool.get_mut(&tab_id) {
                t.pending_operation = true;
            }
            st.config.daemon.max_response_bytes
        };

        let mut guard = PendingOpGuard::new(
            Arc::clone(&self.state),
            Arc::clone(&self.adapter),
            tab_id.clone(),
        );
        let marks_dirty = action.marks_form_dirty();
        let act_res = retry_transient(|| self.adapter.act(&tab_id, action.clone())).await;

        let outcome = match act_res {
            Ok(outcome) => outcome,
            Err(err) => {
                let mut st = self.state.lock().await;
                st.pool.mark_idle(&tab_id, now, None);
                guard.disarm();
                if let Some(managed) = st.pool.get(&tab_id).cloned() {
                    let _ = st.store.upsert_tab_lease(&managed);
                }
                return Err(err);
            }
        };

        if marks_dirty {
            let mut st = self.state.lock().await;
            if let Some(managed) = st.pool.get_mut(&tab_id) {
                managed.form_dirty = true;
                let snap = managed.clone();
                let _ = st.store.upsert_tab_lease(&snap);
            }
        }

        let snap = if include_inspect {
            Some(retry_transient(|| self.adapter.snapshot(&tab_id, max_items)).await?)
        } else {
            None
        };

        let mut st = self.state.lock().await;
        let dirty_update = if marks_dirty { Some(true) } else { None };
        st.pool.mark_idle(&tab_id, now, dirty_update);
        guard.disarm();
        if let Some(managed) = st.pool.get(&tab_id).cloned() {
            let _ = st.store.upsert_tab_lease(&managed);
        }
        let _ = st.store.record_audit(
            now,
            agent_id,
            session_id,
            "tabs.act",
            None,
            Some(&tab_id),
            "ok",
            &outcome.action,
        );
        let mut out = serde_json::to_value(outcome).unwrap_or_default();
        if let Some(s) = snap {
            let (safe_outline, truncated) = wrap_untrusted_web_content(&s.outline, max_bytes);
            out["title"] = json!(s.title);
            out["truncated"] = json!(truncated);
            out["outline"] = json!(safe_outline);
        }
        Ok(out)
    }

    async fn op_tabs_screenshot(
        &self,
        agent_id: &str,
        session_id: Option<&str>,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let tab_id = params
            .get("tab_id")
            .and_then(Value::as_str)
            .ok_or_else(|| TabReleError::ConfigInvalid("tab_id is required".to_string()))?;
        let full_page = params
            .get("full_page")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        {
            let mut st = self.state.lock().await;
            st.pool.authorize_use(agent_id, session_id, tab_id)?;
            if let Some(t) = st.pool.get_mut(tab_id) {
                t.pending_operation = true;
            }
        }
        let mut guard = PendingOpGuard::new(
            Arc::clone(&self.state),
            Arc::clone(&self.adapter),
            tab_id.to_string(),
        );
        let shot = self.adapter.screenshot(tab_id, full_page).await;
        let mut st = self.state.lock().await;
        st.pool.mark_idle(tab_id, now, None);
        guard.disarm();
        let shot = shot?;
        Ok(serde_json::to_value(shot).unwrap_or_default())
    }

    async fn op_tabs_handoff(
        &self,
        agent_id: &str,
        session_id: Option<&str>,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let tab_id = params
            .get("tab_id")
            .and_then(Value::as_str)
            .ok_or_else(|| TabReleError::ConfigInvalid("tab_id is required".to_string()))?;
        let reason = params
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("Human intervention requested");
        {
            let st = self.state.lock().await;
            st.pool.authorize_use(agent_id, session_id, tab_id)?;
        }
        let res = self.adapter.handoff(tab_id, reason).await?;
        let mut st = self.state.lock().await;
        if let Some(tab) = st.pool.get_mut(tab_id) {
            tab.state = TabState::WaitingHandoff {
                reason: reason.to_string(),
            };
            let snap = tab.clone();
            let _ = st.store.upsert_tab_lease(&snap);
        }
        let _ = st.store.record_audit(
            now,
            agent_id,
            session_id,
            "tabs.handoff",
            None,
            Some(tab_id),
            "waiting-human",
            reason,
        );
        Ok(serde_json::to_value(res).unwrap_or_default())
    }

    async fn op_sessions_list(&self) -> Result<Value, TabReleError> {
        let st = self.state.lock().await;
        let sessions = st
            .store
            .list_sessions()
            .map_err(|e| TabReleError::AdapterError(e.to_string()))?;
        Ok(json!({ "sessions": sessions }))
    }

    async fn op_sessions_stop(
        &self,
        actor: &str,
        params: Value,
        now: u64,
    ) -> Result<Value, TabReleError> {
        let sid = params
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| TabReleError::ConfigInvalid("session_id is required".to_string()))?;
        let force = params
            .get("force")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let tab_ids: Vec<String> = {
            let st = self.state.lock().await;
            st.pool
                .list()
                .into_iter()
                .filter(|t| {
                    matches!(
                        &t.owner,
                        TabOwner::Agent { agent_id: owner_aid, session_id: Some(s) }
                        if s == sid && (actor == "cli-admin" || owner_aid == actor)
                    ) && (!t.form_dirty || force)
                        && !t.pinned_keep_open
                        && !t.pending_operation
                })
                .map(|t| t.id.clone())
                .collect()
        };

        let mut closed = Vec::new();
        for id in tab_ids {
            if self.adapter.close_tab(&id).await.is_ok() {
                let mut st = self.state.lock().await;
                st.pool.remove(&id);
                let _ = st.store.remove_tab_lease(&id);
                closed.push(id);
            }
        }
        let mut st = self.state.lock().await;
        let _ = st.store.upsert_session(sid, actor, now, "stopped");
        let _ = st.store.record_audit(
            now,
            actor,
            Some(sid),
            "sessions.stop",
            None,
            None,
            "ok",
            &format!("closed {} session tab(s)", closed.len()),
        );
        Ok(json!({ "session_id": sid, "closed_tabs": closed }))
    }
}

async fn retry_transient<F, Fut, T>(mut op: F) -> Result<T, TabReleError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, TabReleError>>,
{
    match op().await {
        Ok(v) => Ok(v),
        Err(err) if err.retryable() => {
            tokio::time::sleep(std::time::Duration::from_millis(75)).await;
            op().await
        }
        Err(err) => Err(err),
    }
}

fn persist_config_if_present(st: &EngineState) {
    if let Some(path) = &st.config_path
        && let Ok(toml_str) = st.config.to_toml_pretty()
    {
        let _ = std::fs::write(path, toml_str);
    }
}

fn read_process_rss_kb() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb_str = rest.split_whitespace().next()?;
                return kb_str.parse::<u64>().ok();
            }
        }
        None
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let pid = std::process::id();
        let out = std::process::Command::new(tabrele_core::system32_exe("tasklist.exe"))
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().next()?.trim();
        // CSV format: "image","pid","session","session#","11,234 K" (or "11.234 KB" depending on locale)
        let mem_field = line.rsplit(',').next()?.trim().trim_matches('"');
        let digits: String = mem_field.chars().filter(|c| c.is_ascii_digit()).collect();
        digits.parse::<u64>().ok()
    }
    #[cfg(all(not(target_os = "linux"), not(windows)))]
    {
        None
    }
}

fn uuid_v4_string() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
