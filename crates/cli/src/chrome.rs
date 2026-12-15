use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::Context;
use serde::Serialize;
use serde_json::Value;
use tabrele_browser_adapters::{BROWSE_EXTENSION_ID, BROWSE_EXTENSION_STORE_URL};
use tabrele_core::fold_diacritics;
#[cfg(not(windows))]
use tabrele_core::user_home_dir;

/// Metadata discovered read-only from Chrome/Chromium's `Local State` and extension folder.
/// Never reads cookies, tokens, history, or credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChromeLocalProfile {
    pub profile_dir: String,
    pub display_name: String,
    pub given_name: String,
    pub extension_installed: bool,
}

/// Discovers Chrome/Chromium local profiles across platform user-data directories.
pub fn discover_chrome_profiles() -> Vec<ChromeLocalProfile> {
    for root in chrome_user_data_roots() {
        let found = discover_chrome_profiles_in(&root);
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// Returns candidate Chrome/Chromium User Data directories for the current OS.
pub fn chrome_user_data_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.is_empty()
        {
            let base = PathBuf::from(local);
            roots.push(base.join("Google").join("Chrome").join("User Data"));
            roots.push(base.join("Chromium").join("User Data"));
            roots.push(base.join("Google").join("Chrome Beta").join("User Data"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = user_home_dir() {
            let base = home.join("Library").join("Application Support");
            roots.push(base.join("Google").join("Chrome"));
            roots.push(base.join("Chromium"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(home) = user_home_dir() {
            for rel in [".config/google-chrome", ".config/chromium"] {
                roots.push(home.join(rel));
            }
        }
    }
    roots
}

/// Finds an installed Google Chrome or Chromium executable path on the current OS.
pub fn find_chrome_binary() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut candidates = Vec::new();
        for env_key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(env_key)
                && !base.is_empty()
            {
                let b = PathBuf::from(base);
                candidates.push(
                    b.join("Google")
                        .join("Chrome")
                        .join("Application")
                        .join("chrome.exe"),
                );
                candidates.push(b.join("Chromium").join("Application").join("chrome.exe"));
            }
        }
        for cand in candidates {
            if cand.is_file() {
                return Some(cand);
            }
        }
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                let cand = dir.join("chrome.exe");
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        ["google-chrome", "chromium", "chromium-browser"]
            .into_iter()
            .find_map(|candidate| {
                Command::new("which")
                    .arg(candidate)
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .and_then(|o| String::from_utf8(o.stdout).ok())
                    .map(|s| PathBuf::from(s.trim()))
                    .filter(|p| !p.as_os_str().is_empty())
            })
    }
}

/// Detects the installed Chrome/Chromium version string for diagnostics.
pub fn detect_chrome_version() -> Option<String> {
    #[cfg(windows)]
    {
        let bin = find_chrome_binary()?;
        // Fast, zero-process detection: inspect versioned subdirectories under Chrome\Application\
        // or the `Last Version` file in User Data.
        if let Some(app_dir) = bin.parent()
            && let Ok(entries) = std::fs::read_dir(app_dir)
        {
            let mut versions: Vec<String> = entries
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| {
                    let mut parts = name.split('.');
                    parts.clone().count() >= 3
                        && parts.all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
                })
                .collect();
            versions.sort();
            if let Some(latest) = versions.pop() {
                return Some(format!("Google Chrome {latest} ({})", bin.display()));
            }
        }
        for root in chrome_user_data_roots() {
            let lv = root.join("Last Version");
            if let Ok(ver) = std::fs::read_to_string(lv) {
                let trimmed = ver.trim();
                if !trimmed.is_empty() {
                    return Some(format!("Google Chrome {trimmed} ({})", bin.display()));
                }
            }
        }
        Some(format!("found at {}", bin.display()))
    }
    #[cfg(not(windows))]
    {
        for bin in ["google-chrome", "chromium", "chromium-browser"] {
            if let Some(out) = Command::new(bin)
                .arg("--version")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.lines().next().unwrap_or("").trim().to_string())
                .filter(|s| !s.is_empty())
            {
                return Some(out);
            }
        }
        None
    }
}

/// Read-only discovery from a specific Chrome/Chromium user data root directory.
pub fn discover_chrome_profiles_in(chrome_root: &Path) -> Vec<ChromeLocalProfile> {
    let local_state = chrome_root.join("Local State");
    let Ok(raw) = std::fs::read_to_string(local_state) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(cache) = parsed
        .get("profile")
        .and_then(|p| p.get("info_cache"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(cache.len());
    for (dir, info) in cache {
        let name = info
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(dir)
            .to_string();
        let given = info
            .get("gaia_given_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let ext_dir = chrome_root
            .join(dir)
            .join("Extensions")
            .join(BROWSE_EXTENSION_ID);
        let extension_installed = ext_dir.is_dir();
        out.push(ChromeLocalProfile {
            profile_dir: dir.clone(),
            display_name: name,
            given_name: given,
            extension_installed,
        });
    }

    out.sort_by(
        |a, b| match (a.profile_dir.as_str(), b.profile_dir.as_str()) {
            ("Default", "Default") => std::cmp::Ordering::Equal,
            ("Default", _) => std::cmp::Ordering::Less,
            (_, "Default") => std::cmp::Ordering::Greater,
            _ => a.profile_dir.cmp(&b.profile_dir),
        },
    );
    out
}

/// Generates a unique, valid `ProfileAlias` slug from a Chrome profile display name or dir.
pub fn suggest_alias(display_name: &str, profile_dir: &str, used: &HashSet<String>) -> String {
    let mut base = slugify(display_name);
    if base.is_empty() {
        base = slugify(profile_dir);
    }
    if base.is_empty() {
        base = "profile".to_string();
    }
    if base.len() > 24 {
        base.truncate(24);
        base = base.trim_end_matches('-').to_string();
    }
    if !used.contains(&base) {
        return base;
    }
    let mut idx = 2usize;
    loop {
        let suffix = format!("-{idx}");
        let mut candidate = base.clone();
        let max_stem = 32usize.saturating_sub(suffix.len());
        if candidate.len() > max_stem {
            candidate.truncate(max_stem);
            candidate = candidate.trim_end_matches('-').to_string();
        }
        candidate.push_str(&suffix);
        if !used.contains(&candidate) {
            return candidate;
        }
        idx += 1;
    }
}

fn slugify(raw: &str) -> String {
    let folded = fold_diacritics(raw).to_ascii_lowercase();
    let mut slug = String::with_capacity(folded.len());
    let mut last_dash = true;
    for ch in folded.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    slug.trim_matches('-').to_string()
}

/// Opens the Chrome Web Store listing for the upstream `browse` extension in a specific Chrome
/// profile window without restarting Chrome or closing any user tabs.
pub fn open_extension_store_in_profile(profile_dir: &str) -> anyhow::Result<()> {
    let bin = find_chrome_binary().ok_or_else(|| {
        anyhow::anyhow!(
            "no Chrome or Chromium binary found; open {BROWSE_EXTENSION_STORE_URL} manually"
        )
    })?;

    Command::new(&bin)
        .arg(format!("--profile-directory={profile_dir}"))
        .arg(BROWSE_EXTENSION_STORE_URL)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to open Chrome Web Store for profile '{profile_dir}'"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_local_state_and_detects_extension_without_reading_secrets() {
        let tmp = std::env::temp_dir().join(format!("tabrele-chrome-disc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(
            tmp.join("Profile 2")
                .join("Extensions")
                .join(BROWSE_EXTENSION_ID),
        )
        .unwrap();
        std::fs::create_dir_all(tmp.join("Default")).unwrap();
        std::fs::write(
            tmp.join("Local State"),
            r#"{
              "profile": {
                "info_cache": {
                  "Profile 2": { "name": "Agency Lab", "gaia_given_name": "Alex" },
                  "Default": { "name": "Primary User", "gaia_given_name": "Primary" }
                }
              }
            }"#,
        )
        .unwrap();

        let profiles = discover_chrome_profiles_in(&tmp);
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].profile_dir, "Default");
        assert!(!profiles[0].extension_installed);
        assert_eq!(profiles[1].profile_dir, "Profile 2");
        assert_eq!(profiles[1].display_name, "Agency Lab");
        assert!(profiles[1].extension_installed);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn suggests_ascii_slug_aliases_with_deduplication() {
        let mut used = HashSet::new();
        let a1 = suggest_alias("José Pablo — Dev", "Default", &used);
        assert_eq!(a1, "jose-pablo-dev");
        used.insert(a1);
        let a2 = suggest_alias("José Pablo — Dev", "Profile 2", &used);
        assert_eq!(a2, "jose-pablo-dev-2");
        let a3 = suggest_alias("!!!", "Profile 10", &used);
        assert_eq!(a3, "profile-10");
    }
}
