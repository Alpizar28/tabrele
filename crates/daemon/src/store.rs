use std::path::Path;

use anyhow::Context;
use rusqlite::Connection;
use tabrele_core::TabReleConfig;

/// Embedded SQLite schema for TabRele control-plane persistence.
pub const SCHEMA_SQL: &str = r#"
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;

CREATE TABLE IF NOT EXISTS profiles (
    alias TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    adapter_browser_id TEXT,
    policy TEXT NOT NULL DEFAULT 'allow',
    preferred INTEGER NOT NULL DEFAULT 0,
    connection_state TEXT NOT NULL DEFAULT 'disconnected',
    last_seen_epoch INTEGER
);

CREATE TABLE IF NOT EXISTS domain_rules (
    pattern TEXT PRIMARY KEY,
    profile_alias TEXT NOT NULL REFERENCES profiles(alias) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS tab_leases (
    tab_id TEXT PRIMARY KEY,
    profile_alias TEXT NOT NULL REFERENCES profiles(alias) ON DELETE CASCADE,
    agent_id TEXT NOT NULL,
    origin TEXT NOT NULL,
    url TEXT NOT NULL,
    state TEXT NOT NULL,
    pinned_keep_open INTEGER NOT NULL DEFAULT 0,
    last_used_epoch INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    epoch_secs INTEGER NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    profile_alias TEXT,
    tab_id TEXT,
    outcome TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT ''
);
"#;

/// Local SQLite repository for profiles, domain rules, tab leases, and audit logs.
pub struct StateStore {
    conn: Connection,
}

impl StateStore {
    /// Opens (or creates) a SQLite database at `path` and applies the schema idempotently.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).with_context(|| {
                format!("failed to create state directory {}", parent.display())
            })?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open sqlite db at {}", path.display()))?;
        conn.execute_batch(SCHEMA_SQL)
            .context("failed to apply TabRele sqlite schema")?;
        Ok(Self { conn })
    }

    /// Opens an isolated in-memory SQLite database (useful for `--check-config` and tests).
    pub fn open_in_memory() -> anyhow::Result<Self> {
        let conn = Connection::open_in_memory().context("failed to open in-memory sqlite db")?;
        conn.execute_batch(SCHEMA_SQL)
            .context("failed to apply TabRele sqlite schema")?;
        Ok(Self { conn })
    }

    /// Synchronizes declarative profiles and routing rules from `TabReleConfig` into SQLite.
    pub fn sync_config(&mut self, cfg: &TabReleConfig) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        for p in &cfg.profiles {
            let policy = serde_policy_label(p.policy);
            tx.execute(
                r#"
                INSERT INTO profiles (alias, display_name, description, adapter_browser_id, policy, preferred)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(alias) DO UPDATE SET
                    display_name = excluded.display_name,
                    description = excluded.description,
                    adapter_browser_id = excluded.adapter_browser_id,
                    policy = excluded.policy,
                    preferred = excluded.preferred
                "#,
                rusqlite::params![
                    p.alias.as_str(),
                    p.display_name,
                    p.description,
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

    /// Returns the number of persisted profiles.
    pub fn profile_count(&self) -> anyhow::Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM profiles", [], |row| row.get(0))?;
        Ok(count.max(0) as usize)
    }

    /// Returns the number of persisted routing rules.
    pub fn rule_count(&self) -> anyhow::Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM domain_rules", [], |row| row.get(0))?;
        Ok(count.max(0) as usize)
    }
}

fn serde_policy_label(policy: tabrele_core::ProfilePolicy) -> &'static str {
    match policy {
        tabrele_core::ProfilePolicy::Allow => "allow",
        tabrele_core::ProfilePolicy::ReadOnly => "read-only",
        tabrele_core::ProfilePolicy::Confirm => "confirm",
        tabrele_core::ProfilePolicy::Deny => "deny",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncs_profiles_and_rules_into_sqlite() {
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
    }
}
