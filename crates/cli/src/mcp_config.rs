use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Context;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy)]
pub enum McpClientTarget {
    OpenCode,
    Codex,
}

fn resolve_mcp_binary() -> String {
    if let Ok(home) = std::env::var("HOME") {
        let local_bin = PathBuf::from(home).join(".local/bin/tabrele-mcp");
        if local_bin.is_file() {
            return local_bin.display().to_string();
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("tabrele-mcp");
        if sibling.is_file() {
            return sibling.display().to_string();
        }
    }
    "tabrele-mcp".to_string()
}

/// Surgically adds/updates the `tabrele` MCP entry in OpenCode or Codex config,
/// creating a timestamped backup BEFORE writing and preserving all existing servers.
pub fn configure_mcp_client(
    target: McpClientTarget,
    override_path: Option<&Path>,
    dry_run: bool,
) -> anyhow::Result<(PathBuf, Option<PathBuf>, String)> {
    let path = match override_path {
        Some(p) => p.to_path_buf(),
        None => default_client_config_path(target),
    };

    let existing = if path.exists() {
        std::fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?
    } else {
        String::new()
    };

    let mcp_bin = resolve_mcp_binary();
    let updated = match target {
        McpClientTarget::OpenCode => update_opencode_json(&existing, &mcp_bin)?,
        McpClientTarget::Codex => update_codex_toml(&existing, &mcp_bin),
    };

    if dry_run {
        return Ok((path, None, updated));
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let backup = if path.exists() {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let bak = PathBuf::from(format!("{}.bak.{ts}", path.display()));
        std::fs::copy(&path, &bak)
            .with_context(|| format!("failed to create backup {}", bak.display()))?;
        Some(bak)
    } else {
        None
    };

    std::fs::write(&path, &updated)
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok((path, backup, updated))
}

fn default_client_config_path(target: McpClientTarget) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    match target {
        McpClientTarget::OpenCode => PathBuf::from(home).join(".config/opencode/opencode.json"),
        McpClientTarget::Codex => PathBuf::from(home).join(".codex/config.toml"),
    }
}

fn update_opencode_json(existing: &str, mcp_bin: &str) -> anyhow::Result<String> {
    let mut root: Value = if existing.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(existing).context(
            "existing OpenCode config is not plain JSON (use manual snippet for JSONC comments)",
        )?
    };

    let obj = root
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("OpenCode config root must be a JSON object"))?;
    let mcp = obj.entry("mcp").or_insert_with(|| json!({}));
    let mcp_obj = mcp
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("`mcp` field must be a JSON object"))?;
    let servers = mcp_obj.entry("servers").or_insert_with(|| json!({}));
    let servers_obj = servers
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("`mcp.servers` field must be a JSON object"))?;

    servers_obj.insert(
        "tabrele".to_string(),
        json!({
            "type": "local",
            "command": [mcp_bin, "--agent-id", "opencode"],
            "enabled": true
        }),
    );

    Ok(format!("{}\n", serde_json::to_string_pretty(&root)?))
}

fn update_codex_toml(existing: &str, mcp_bin: &str) -> String {
    if existing.contains("[mcp_servers.tabrele]") {
        return existing.to_string();
    }
    let mut out = existing.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&format!(
        "[mcp_servers.tabrele]\n\
command = \"{mcp_bin}\"\n\
args = [\"--agent-id\", \"codex\"]\n"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_existing_opencode_servers_and_creates_backup() {
        let dir = std::env::temp_dir().join(format!("tabrele-mcp-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("opencode.json");
        std::fs::write(
            &path,
            r#"{"mcp":{"servers":{"existing":{"type":"local","command":["foo"]}}}}"#,
        )
        .unwrap();

        let (written, backup, content) =
            configure_mcp_client(McpClientTarget::OpenCode, Some(&path), false).unwrap();
        assert_eq!(written, path);
        assert!(backup.unwrap().exists());
        let parsed: Value = serde_json::from_str(&content).unwrap();
        assert!(parsed["mcp"]["servers"]["existing"].is_object());
        assert_eq!(parsed["mcp"]["servers"]["tabrele"]["type"], json!("local"));
        assert!(parsed["mcp"]["servers"]["tabrele"]["command"].is_array());
        assert_eq!(parsed["mcp"]["servers"]["tabrele"]["enabled"], json!(true));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_existing_codex_toml() {
        let dir = std::env::temp_dir().join(format!("tabrele-codex-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "[mcp_servers.other]\ncommand = \"bar\"\n").unwrap();

        let (_, backup, content) =
            configure_mcp_client(McpClientTarget::Codex, Some(&path), false).unwrap();
        assert!(backup.unwrap().exists());
        assert!(content.contains("[mcp_servers.other]"));
        assert!(content.contains("[mcp_servers.tabrele]"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
