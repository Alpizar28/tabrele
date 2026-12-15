# TabRele Release & Distribution Strategy

## Target Platforms & Packaging

- **Primary Supported Target:** Ubuntu / Linux (`x86_64-unknown-linux-gnu`) with `systemd --user` service units.
- **Experimental Multi-Platform Target (RC.2):** Windows 10/11 (`x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`) with local Named Pipe IPC + SDDL DACLs and Windows Task Scheduler `<LogonTrigger>`.
- **M6 Evaluation:** macOS (`launchd`, `LOCAL_PEERCRED`, `/Applications/Google Chrome.app` discovery — evaluated but not declared supported until verified on real macOS hardware) and Linux `aarch64`.

## Distribution Channels (`v0.1.0-rc.2` -> `v0.1.0`)

1. **GitHub Releases (Primary):**
   - Pre-built release binaries (`tabrele`, `tabreled`, `tabrele-mcp`) packaged as `.tar.gz` (Linux `x86_64`) and `.zip` (Windows `x64` and `ARM64`), each bundling `LICENSE`, `NOTICE`, and `skills/tabrele/SKILL.md`.
   - Unified `SHA256SUMS` covering all platform archives published with every tag.
2. **Verifiable Zero-Compiler Installers:**
   - Linux: single-command `scripts/install.sh --release <TAG> --install-skills` (SHA-256 verified before unpacking into `~/.local/bin`).
   - Windows: single-command `scripts/install.ps1 -Release <TAG> -InstallBrowse -InstallSkills -AddToPath` (SHA-256 verified for both TabRele archives and pinned `anomalyco/browse v0.4.0` without requiring Rust, C compilers, or npm).
3. **crates.io Publishing:**
   - Namespace reserved/checked free (`tabrele`, `tabreled`, `tabrele-mcp`, `tabrele-core`). Publish `tabrele-core` and CLI binaries once `v0.1.0` stabilizes.
4. **Visual Demos & Technical Benchmarks:**
   - Terminal recordings (multi-profile natural-language resolution, concurrent agent isolation, automatic reconnect recovery).
   - Reproducible Criterion & N-tab benchmark reports in `benchmarks/`.
5. **Community Launch Checklist (M5):**
   - OpenCode ecosystem showcase, Rust community (`r/rust`, `This Week in Rust`), GitHub Release announcement, Hacker News (`Show HN`), X, and Reddit (`r/LocalLLaMA`, `r/ClaudeAI`).
