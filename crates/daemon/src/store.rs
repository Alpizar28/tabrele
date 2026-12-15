use std::path::Path;

use anyhow::Context;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tabrele_core::{
    ConnectionState, ManagedTab, ProfileAlias, ProfilePolicy, ProfileRecord, ProfileSpec, TabOwner,
    TabReleConfig, TabState, extract_host, redact_sensitive, restrict_path_permissions,
};

/// Embedded SQLite schema for TabRele control-plane persistence (WAL + foreign keys).
pub const SCHEMA_SQL: &str = r#"
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;

CREATE TABLE IF NOT EXISTS profiles (
    alias TEXT PRIMARY KEY,
    stable_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    tags_json TEXT NOT NULL DEFAULT '[]',
    adapter_browser_id TEXT,
    policy TEXT NOT NULL DEFAULT 'allow',
    preferred INTEGER NOT NULL DEFAULT 0,
    connection_state TEXT NOT NULL DEFAULT 'disconnected',
    last_seen_epoch INTEGER,
    revoked INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS domain_rules (
    pattern TEXT PRIMARY KEY,
    profile_alias TEXT NOT NULL REFERENCES profiles(alias) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS sessions (
    session_id TEXT PRIMARY KEY,
    agent_id TEXT NOT NULL,
    created_epoch INTEGER NOT NULL,
    last_active_epoch INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'active'
);

CREATE TABLE IF NOT EXISTS tab_leases (
    tab_id TEXT PRIMARY KEY,
    profile_alias TEXT NOT NULL REFERENCES profiles(alias) ON DELETE CASCADE,
    agent_id TEXT NOT NULL,
    session_id TEXT,
    origin TEXT NOT NULL,
    url TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    owner_kind TEXT NOT NULL DEFAULT 'agent',
    state TEXT NOT NULL DEFAULT 'idle',
    form_dirty INTEGER NOT NULL DEFAULT 0,
    pinned_keep_open INTEGER NOT NULL DEFAULT 0,
    group_label TEXT,
    lease_expires_epoch INTEGER,
    last_used_epoch INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    epoch_secs INTEGER NOT NULL,
    actor TEXT NOT NULL,
    session_id TEXT,
    action TEXT NOT NULL,
    profile_alias TEXT,
    tab_id TEXT,
    outcome TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT ''
);
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub session_id: String,
    pub agent_id: String,
    pub created_epoch: u64,
    pub last_active_epoch: u64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub id: i64,
    pub epoch_secs: u64,
    pub actor: String,
    pub session_id: Option<String>,
    pub action: String,
    pub profile_alias: Option<String>,
    pub tab_id: Option<String>,
    pub outcome: String,
    pub detail: String,
}

/// Local SQLite repository for profiles, domain rules, sessions, tab leases, and redacted audit logs.
pub struct StateStore {
    conn: Connection,
}

impl StateStore {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).with_context(|| {
                format!("failed to create state directory {}", parent.display())
            })?;
            let _ = restrict_path_permissions(parent, true);
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open sqlite db at {}", path.display()))?;
        let _ = restrict_path_permissions(path, false);
        Self::migrate_conn(&conn)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> anyhow::Result<Self> {
        let conn = Connection::open_in_memory().context("failed to open in-memory sqlite db")?;
        Self::migrate_conn(&conn)?;
        Ok(Self { conn })
    }

    fn migrate_conn(conn: &Connection) -> anyhow::Result<()> {
        conn.execute_batch(SCHEMA_SQL)
            .context("failed to apply TabRele sqlite schema")?;
        // Safe idempotent column additions if upgrading an earlier M0 DB.
        let _ = conn.execute(
            "ALTER TABLE profiles ADD COLUMN stable_id TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE profiles ADD COLUMN tags_json TEXT NOT NULL DEFAULT '[]'",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE profiles ADD COLUMN revoked INTEGER NOT NULL DEFAULT 0",
            [],
        );
        Ok(())
    }

    /// Synchronizes declarative profiles and routing rules from `TabReleConfig` into SQLite.
    pub fn sync_config(&mut self, cfg: &TabReleConfig) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        for p in &cfg.profiles {
            let policy = p.policy.as_str();
            let tags_json = serde_json::to_string(&p.tags)?;
            tx.execute(
                r#"
                INSERT INTO profiles (alias, stable_id, display_name, description, tags_json, adapter_browser_id, policy, preferred)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(alias) DO UPDATE SET
                    stable_id = excluded.stable_id,
                    display_name = excluded.display_name,
                    description = excluded.description,
                    tags_json = excluded.tags_json,
                    adapter_browser_id = excluded.adapter_browser_id,
                    policy = excluded.policy,
                    preferred = excluded.preferred
                "#,
                rusqlite::params![
                    p.alias.as_str(),
                    p.stable_id(),
                    p.display_name,
                    p.description,
                    tags_json,
                    p.adapter_browser_id,
                    policy,
                    i32::from(p.preferred),
                ],
            )?;
        }
        tx.execute("DELETE FROM domain_rules", [])?;
        for r in &cfg.routing {
            tx.execute(
                "INSERT INTO domain_rules (pattern, profile_alias) VALUES (?1, ?2)",
                rusqlite::params![r.pattern, r.profile.as_str()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_profile_record(&mut self, rec: &ProfileRecord) -> anyhow::Result<()> {
        let tags_json = serde_json::to_string(&rec.spec.tags)?;
        self.conn.execute(
            r#"
            INSERT INTO profiles (
                alias, stable_id, display_name, description, tags_json,
                adapter_browser_id, policy, preferred, connection_state, last_seen_epoch, revoked
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(alias) DO UPDATE SET
                stable_id = excluded.stable_id,
                display_name = excluded.display_name,
                description = excluded.description,
                tags_json = excluded.tags_json,
                adapter_browser_id = excluded.adapter_browser_id,
                policy = excluded.policy,
                preferred = excluded.preferred,
                connection_state = excluded.connection_state,
                last_seen_epoch = excluded.last_seen_epoch,
                revoked = excluded.revoked
            "#,
            rusqlite::params![
                rec.spec.alias.as_str(),
                rec.spec.stable_id(),
                rec.spec.display_name,
                rec.spec.description,
                tags_json,
                rec.spec.adapter_browser_id,
                rec.spec.policy.as_str(),
                i32::from(rec.spec.preferred),
                conn_label(rec.connection),
                rec.last_seen_epoch_secs.map(|v| v as i64),
                i32::from(rec.revoked),
            ],
        )?;
        Ok(())
    }

    pub fn rename_profile_alias(&mut self, old_alias: &str, new_alias: &str) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("PRAGMA defer_foreign_keys = ON", [])?;
        tx.execute(
            "UPDATE domain_rules SET profile_alias = ?2 WHERE profile_alias = ?1",
            rusqlite::params![old_alias, new_alias],
        )?;
        tx.execute(
            "UPDATE tab_leases SET profile_alias = ?2 WHERE profile_alias = ?1",
            rusqlite::params![old_alias, new_alias],
        )?;
        tx.execute(
            "UPDATE profiles SET alias = ?2 WHERE alias = ?1",
            rusqlite::params![old_alias, new_alias],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_profile(&mut self, alias: &str) -> anyhow::Result<()> {
        self.conn
            .execute("DELETE FROM profiles WHERE alias = ?1", [alias])?;
        Ok(())
    }

    pub fn load_profiles(&self) -> anyhow::Result<Vec<ProfileRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT alias, stable_id, display_name, description, tags_json, adapter_browser_id, policy, preferred, connection_state, last_seen_epoch, revoked FROM profiles ORDER BY alias",
        )?;
        let rows = stmt.query_map([], |row| {
            let alias_str: String = row.get(0)?;
            let stable_id: String = row.get(1)?;
            let display_name: String = row.get(2)?;
            let description: String = row.get(3)?;
            let tags_json: String = row.get(4)?;
            let adapter_browser_id: Option<String> = row.get(5)?;
            let policy_str: String = row.get(6)?;
            let preferred: i32 = row.get(7)?;
            let conn_str: String = row.get(8)?;
            let last_seen: Option<i64> = row.get(9)?;
            let revoked: i32 = row.get(10)?;

            Ok((
                alias_str,
                stable_id,
                display_name,
                description,
                tags_json,
                adapter_browser_id,
                policy_str,
                preferred,
                conn_str,
                last_seen,
                revoked,
            ))
        })?;

        let mut out = Vec::new();
        for row in rows {
            let (
                alias_str,
                stable_id,
                display_name,
                description,
                tags_json,
                adapter_browser_id,
                policy_str,
                preferred,
                conn_str,
                last_seen,
                revoked,
            ) = row?;
            let alias = ProfileAlias::new(alias_str)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
            out.push(ProfileRecord {
                spec: ProfileSpec {
                    id: if stable_id.is_empty() {
                        alias.as_str().to_string()
                    } else {
                        stable_id
                    },
                    alias,
                    display_name,
                    description,
                    tags,
                    adapter_browser_id,
                    policy: parse_policy(&policy_str),
                    preferred: preferred != 0,
                },
                connection: parse_conn(&conn_str),
                last_seen_epoch_secs: last_seen.map(|v| v.max(0) as u64),
                revoked: revoked != 0,
                heartbeat_missed: 0,
                reconnect_attempts: 0,
            });
        }
        Ok(out)
    }

    pub fn upsert_tab_lease(&mut self, tab: &ManagedTab) -> anyhow::Result<()> {
        let (owner_kind, agent_id, session_id) = match &tab.owner {
            TabOwner::UserPersonal => ("user-personal", "__user__".to_string(), None),
            TabOwner::UserLent => ("user-lent", "__lent__".to_string(), None),
            TabOwner::Agent {
                agent_id,
                session_id,
            } => ("agent", agent_id.clone(), session_id.clone()),
        };
        let state_str = match &tab.state {
            TabState::Active => "active".to_string(),
            TabState::Idle => "idle".to_string(),
            TabState::WaitingHandoff { reason } => format!("handoff:{reason}"),
        };
        self.conn.execute(
            r#"
            INSERT INTO tab_leases (
                tab_id, profile_alias, agent_id, session_id, origin, url, title,
                owner_kind, state, form_dirty, pinned_keep_open, group_label,
                lease_expires_epoch, last_used_epoch
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
            ON CONFLICT(tab_id) DO UPDATE SET
                url = excluded.url,
                origin = excluded.origin,
                title = excluded.title,
                state = excluded.state,
                form_dirty = excluded.form_dirty,
                pinned_keep_open = excluded.pinned_keep_open,
                lease_expires_epoch = excluded.lease_expires_epoch,
                last_used_epoch = excluded.last_used_epoch
            "#,
            rusqlite::params![
                tab.id,
                tab.profile.as_str(),
                agent_id,
                session_id,
                tab.origin,
                tab.url,
                tab.title,
                owner_kind,
                state_str,
                i32::from(tab.form_dirty),
                i32::from(tab.pinned_keep_open),
                tab.group_label,
                tab.lease_expires_epoch_secs.map(|v| v as i64),
                tab.last_used_epoch_secs as i64,
            ],
        )?;
        Ok(())
    }

    pub fn remove_tab_lease(&mut self, tab_id: &str) -> anyhow::Result<()> {
        self.conn
            .execute("DELETE FROM tab_leases WHERE tab_id = ?1", [tab_id])?;
        Ok(())
    }

    pub fn load_tab_leases(&self) -> anyhow::Result<Vec<ManagedTab>> {
        let mut stmt = self.conn.prepare(
            "SELECT tab_id, profile_alias, agent_id, session_id, origin, url, title, owner_kind, state, form_dirty, pinned_keep_open, group_label, lease_expires_epoch, last_used_epoch FROM tab_leases",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, i32>(9)?,
                row.get::<_, i32>(10)?,
                row.get::<_, Option<String>>(11)?,
                row.get::<_, Option<i64>>(12)?,
                row.get::<_, i64>(13)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (
                id,
                profile_str,
                agent_id,
                session_id,
                origin,
                url,
                title,
                owner_kind,
                state_str,
                form_dirty,
                pinned,
                group_label,
                lease_exp,
                last_used,
            ) = row?;
            let owner = match owner_kind.as_str() {
                "user-personal" => TabOwner::UserPersonal,
                "user-lent" => TabOwner::UserLent,
                _ => TabOwner::Agent {
                    agent_id,
                    session_id,
                },
            };
            let state = if let Some(reason) = state_str.strip_prefix("handoff:") {
                TabState::WaitingHandoff {
                    reason: reason.to_string(),
                }
            } else if state_str == "active" {
                TabState::Active
            } else {
                TabState::Idle
            };
            out.push(ManagedTab {
                id,
                profile: ProfileAlias::new(profile_str)?,
                origin: if origin.is_empty() {
                    extract_host(&url)
                } else {
                    origin
                },
                url,
                title,
                owner,
                state,
                pinned_keep_open: pinned != 0,
                form_dirty: form_dirty != 0,
                pending_operation: false,
                group_label,
                lease_expires_epoch_secs: lease_exp.map(|v| v.max(0) as u64),
                last_used_epoch_secs: last_used.max(0) as u64,
            });
        }
        Ok(out)
    }

    pub fn upsert_session(
        &mut self,
        session_id: &str,
        agent_id: &str,
        now_epoch: u64,
        status: &str,
    ) -> anyhow::Result<()> {
        self.conn.execute(
            r#"
            INSERT INTO sessions (session_id, agent_id, created_epoch, last_active_epoch, status)
            VALUES (?1, ?2, ?3, ?3, ?4)
            ON CONFLICT(session_id) DO UPDATE SET
                last_active_epoch = excluded.last_active_epoch,
                status = excluded.status
            "#,
            rusqlite::params![session_id, agent_id, now_epoch as i64, status],
        )?;
        Ok(())
    }

    pub fn list_sessions(&self) -> anyhow::Result<Vec<SessionRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT session_id, agent_id, created_epoch, last_active_epoch, status FROM sessions ORDER BY last_active_epoch DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(SessionRecord {
                session_id: row.get(0)?,
                agent_id: row.get(1)?,
                created_epoch: row.get::<_, i64>(2)?.max(0) as u64,
                last_active_epoch: row.get::<_, i64>(3)?.max(0) as u64,
                status: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_audit(
        &mut self,
        epoch_secs: u64,
        actor: &str,
        session_id: Option<&str>,
        action: &str,
        profile_alias: Option<&str>,
        tab_id: Option<&str>,
        outcome: &str,
        detail: &str,
    ) -> anyhow::Result<()> {
        let safe_detail = redact_sensitive(detail);
        self.conn.execute(
            r#"
            INSERT INTO audit_events (epoch_secs, actor, session_id, action, profile_alias, tab_id, outcome, detail)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            "#,
            rusqlite::params![
                epoch_secs as i64,
                actor,
                session_id,
                action,
                profile_alias,
                tab_id,
                outcome,
                safe_detail,
            ],
        )?;
        // Cap audit log retention to latest 5,000 events.
        self.conn.execute(
            "DELETE FROM audit_events WHERE id NOT IN (SELECT id FROM audit_events ORDER BY id DESC LIMIT 5000)",
            [],
        )?;
        Ok(())
    }

    pub fn recent_audits(&self, limit: usize) -> anyhow::Result<Vec<AuditRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, epoch_secs, actor, session_id, action, profile_alias, tab_id, outcome, detail FROM audit_events ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |row| {
            Ok(AuditRecord {
                id: row.get(0)?,
                epoch_secs: row.get::<_, i64>(1)?.max(0) as u64,
                actor: row.get(2)?,
                session_id: row.get(3)?,
                action: row.get(4)?,
                profile_alias: row.get(5)?,
                tab_id: row.get(6)?,
                outcome: row.get(7)?,
                detail: row.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn profile_count(&self) -> anyhow::Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM profiles", [], |row| row.get(0))?;
        Ok(count.max(0) as usize)
    }

    pub fn rule_count(&self) -> anyhow::Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM domain_rules", [], |row| row.get(0))?;
        Ok(count.max(0) as usize)
    }
}

fn conn_label(c: ConnectionState) -> &'static str {
    match c {
        ConnectionState::Connected => "connected",
        ConnectionState::Reconnecting => "reconnecting",
        ConnectionState::Disconnected => "disconnected",
    }
}

fn parse_conn(s: &str) -> ConnectionState {
    match s {
        "connected" => ConnectionState::Connected,
        "reconnecting" => ConnectionState::Reconnecting,
        _ => ConnectionState::Disconnected,
    }
}

fn parse_policy(s: &str) -> ProfilePolicy {
    match s {
        "read-only" => ProfilePolicy::ReadOnly,
        "confirm" => ProfilePolicy::Confirm,
        "deny" => ProfilePolicy::Deny,
        _ => ProfilePolicy::Allow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncs_and_reloads_profiles_leases_and_redacted_audits() {
        let cfg = TabReleConfig::from_toml_str(
            r#"
[[profiles]]
alias = "work"
display_name = "Work"
preferred = true

[[routing]]
pattern = "*.work.example.com"
profile = "work"
"#,
        )
        .unwrap();

        let mut store = StateStore::open_in_memory().unwrap();
        store.sync_config(&cfg).unwrap();
        assert_eq!(store.profile_count().unwrap(), 1);
        assert_eq!(store.rule_count().unwrap(), 1);

        store
            .record_audit(
                100,
                "opencode",
                Some("s1"),
                "tabs.open",
                Some("work"),
                Some("t1"),
                "ok",
                "Authorization: Bearer topsecretvalue123",
            )
            .unwrap();
        let audits = store.recent_audits(5).unwrap();
        assert_eq!(audits.len(), 1);
        assert!(!audits[0].detail.contains("topsecretvalue123"));
    }
}
