# TabRele Release & Distribution Strategy

## Target Platforms & Packaging

- **M1–M5 Primary Target:** Ubuntu / Linux (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) with `systemd --user` service units.
- **M6 Expansion:** macOS (`launchd`) and Windows evaluation.

## Distribution Channels (Planned for M5 — `v0.1.0`)

1. **GitHub Releases (Primary):**
   - Pre-built stripped release binaries (`tabrele`, `tabreled`, `tabrele-mcp`) packaged as `.tar.gz` archives.
   - `SHA256SUMS` and build provenance attestations published with every tag.
2. **Verifiable Shell Installer:**
   - Single-command `install.sh` that downloads the matching release archive, verifies SHA-256 before unpacking into `~/.local/bin`, and checks `tabrele doctor`.
3. **crates.io Publishing:**
   - Namespace reserved/checked free (`tabrele`, `tabreled`, `tabrele-mcp`, `tabrele-core`). Publish `tabrele-core` and CLI binaries once `v0.1.0` stabilizes.
4. **Visual Demos & Technical Benchmarks:**
   - Terminal recordings (multi-profile natural-language resolution, concurrent agent isolation, automatic reconnect recovery).
   - Reproducible Criterion & N-tab benchmark reports in `benchmarks/`.
5. **Community Launch Checklist (M5):**
   - OpenCode ecosystem showcase, Rust community (`r/rust`, `This Week in Rust`), GitHub Release announcement, Hacker News (`Show HN`), X, and Reddit (`r/LocalLLaMA`, `r/ClaudeAI`).
