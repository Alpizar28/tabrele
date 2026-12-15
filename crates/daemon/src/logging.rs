use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tabrele_core::{redact_sensitive, restrict_path_permissions};

/// Size-rotating, sensitive-data-redacting local log writer (`$XDG_STATE_HOME/tabrele/logs/tabreled.log`).
pub struct RotatingFileWriter {
    path: PathBuf,
    max_bytes: u64,
    max_files: usize,
    file: Mutex<Option<File>>,
}

impl RotatingFileWriter {
    pub fn new(path: PathBuf, max_bytes: u64, max_files: usize) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            let _ = restrict_path_permissions(parent, true);
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let _ = restrict_path_permissions(&path, false);
        Ok(Self {
            path,
            max_bytes: max_bytes.max(4096),
            max_files: max_files.max(1),
            file: Mutex::new(Some(file)),
        })
    }

    pub fn write_line(&self, raw: &str) -> std::io::Result<()> {
        let redacted = redact_sensitive(raw);
        let mut guard = self.file.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(f) = guard.as_mut() {
            f.write_all(redacted.as_bytes())?;
            if !redacted.ends_with('\n') {
                f.write_all(b"\n")?;
            }
            f.flush()?;
            let size = f.metadata()?.len();
            if size >= self.max_bytes {
                drop(guard.take());
                rotate_files(&self.path, self.max_files)?;
                let reopened = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&self.path)?;
                *guard = Some(reopened);
            }
        }
        Ok(())
    }
}

fn rotate_files(base: &Path, max_files: usize) -> std::io::Result<()> {
    for idx in (1..max_files).rev() {
        let src = base.with_extension(format!("log.{idx}"));
        let dst = base.with_extension(format!("log.{}", idx + 1));
        if src.exists() {
            let _ = std::fs::rename(&src, &dst);
        }
    }
    let first = base.with_extension("log.1");
    if base.exists() {
        std::fs::rename(base, first)?;
    }
    Ok(())
}
