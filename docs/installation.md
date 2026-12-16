# TabRele Installation Guide

TabRele supports **Linux (`x86_64`)** and **Windows 10/11 (`x64` and `ARM64`, experimental RC.2)** with precompiled release archives that require **no Rust toolchain or C compiler** on end-user machines.

---

## Windows 10/11 (`ARM64` & `x64`)

### Option A: Precompiled Release Binaries (Recommended — No Rust, Compiler, or npm Required)

Downloads the matching Windows `ARM64` or `x64` `.zip` from GitHub Releases, verifies `SHA256SUMS`, installs `tabrele.exe`, `tabreled.exe`, `tabrele-mcp.exe` into `%LOCALAPPDATA%\tabrele\bin`, optionally installs pinned `anomalyco/browse v0.4.0` (`browse.exe`, SHA-256 verified directly without npm), installs the global Agent Skill, and adds TabRele to your User `PATH`:

```powershell
Invoke-WebRequest -UseBasicParsing https://raw.githubusercontent.com/Alpizar28/tabrele/v0.1.0-rc.2/scripts/install.ps1 -OutFile install.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1 -Release v0.1.0-rc.2 -InstallBrowse -InstallSkills -AddToPath
```

*(You can also install from a downloaded offline archive with `-Archive <path-to.zip> -Sha256 <expected-sha256>`.)*

> **Note on Windows ARM64:** `tabrele.exe`, `tabreled.exe`, and `tabrele-mcp.exe` run as native Windows ARM64 binaries (`0xAA64`). Upstream `anomalyco/browse v0.4.0` only publishes a Windows x64 binary (`@opencode/browse-windows-x64@0.4.0`), which runs cleanly on Windows 11 ARM64 under Prism x64 emulation.

### Option B: Build from Source on Windows

Requires Rust `1.89+` (`msvc` with Visual Studio C++ Build Tools, or `gnullvm` with portable `llvm-mingw` UCRT—no Administrator rights required):

```powershell
git clone https://github.com/Alpizar28/tabrele.git
cd tabrele
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\install.ps1 -FromSource -InstallBrowse -InstallSkills -AddToPath
```

### Windows Paths, Service, Updates & Uninstallation

- **Binaries:** `%LOCALAPPDATA%\tabrele\bin`
- **Config:** `%APPDATA%\tabrele\tabrele.toml`
- **State, SQLite WAL, Token, Logs, Isolated Relay:** `%LOCALAPPDATA%\tabrele\` (protected by owner-only NTFS ACLs)
- **Background Service:** `tabrele service install --enable` registers a non-admin hidden Windows Task Scheduler task (`TabReleDaemon`) with `<LogonTrigger>` and `<RunLevel>LeastPrivilege</RunLevel>`.
- **PowerShell Completions:** `tabrele completions powershell`
- **Safe Update / Uninstall:**
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\update.ps1 -Release v0.1.0-rc.2 -InstallSkills
  powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\uninstall.ps1              # preserves config
  powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\uninstall.ps1 -PurgeData   # removes all TabRele data
  ```

---

## Linux (`x86_64` — Ubuntu 24.04 Primary Target)

### Prerequisites

- **For precompiled releases:** `curl`, `tar`, `sha256sum`, Google Chrome or Chromium, `systemd --user` (optional), and pinned `anomalyco/browse v0.4.0`.
- **For building from source:** Rust `1.89+` (`cargo`, `rustfmt`, `clippy`) and a C compiler (`gcc`/`cc` for bundled SQLite).

### Installing Pinned Upstream `anomalyco/browse v0.4.0` (Linux)

TabRele executes Chrome automation through the pinned upstream [`anomalyco/browse`](https://github.com/anomalyco/browse) relay (`v0.4.0`, commit `196ff200874e29f9b571d7ccef8b7d2e37bea760`). Note that Ubuntu/Debian ships `/usr/bin/browse -> xdg-open`, which TabRele ignores—install the real binary to `~/.local/bin/browse`:

```bash
mkdir -p ~/.local/bin
# Extract the pinned npm package binary (@opencode/browse-linux-x64@0.4.0)
TMP_BROWSE="$(mktemp -d)"
npm pack @opencode/browse-linux-x64@0.4.0 --pack-destination "$TMP_BROWSE" >/dev/null
tar -xzf "$TMP_BROWSE"/opencode-browse-linux-x64-0.4.0.tgz -C "$TMP_BROWSE"
install -m 755 "$TMP_BROWSE/package/bin/browse" ~/.local/bin/browse
rm -rf "$TMP_BROWSE"

# Verify exact upstream version:
~/.local/bin/browse --version   # should print 0.4.0
```

*(Alternatively, build from source from `https://github.com/anomalyco/browse` at tag `v0.4.0` / commit `196ff200874e29f9b571d7ccef8b7d2e37bea760` and place the compiled binary at `~/.local/bin/browse`.)*

### Option 1: Verified Release Archive Installation (Linux `x86_64`)

```bash
curl -fsSLO https://raw.githubusercontent.com/Alpizar28/tabrele/v0.1.0-rc.2/scripts/install.sh
bash install.sh --release v0.1.0-rc.2 --install-skills
# Or from a downloaded tarball + SHA256SUMS:
./scripts/install.sh --tarball tabrele-v0.1.0-rc.2-x86_64-unknown-linux-gnu.tar.gz --sha256 <expected-sha256>
```

### Option 2: Install from Source (`scripts/install.sh`)

```bash
git clone https://github.com/Alpizar28/tabrele.git && cd tabrele && ./scripts/install.sh --from-source --install-skills
```

This builds release binaries (`tabrele`, `tabreled`, `tabrele-mcp`), installs them into `~/.local/bin` (`$XDG_BIN_HOME`), installs `SKILL.md` when `--install-skills` is passed, creates XDG config/data/state directories with `0700` permissions, and initializes `~/.config/tabrele/tabrele.toml` only if it does not already exist.

### Safe Updates & Uninstallation (Linux)

```bash
./scripts/update.sh                  # rebuilds/reinstalls, preserves config/SQLite/Chrome, restarts tabreled if active, runs doctor
./scripts/uninstall.sh               # removes binaries & systemd unit; preserves config
./scripts/uninstall.sh --purge-data  # also removes TabRele XDG config/data/state
```

---

## Interactive Setup (`tabrele setup`) — Linux & Windows

```bash
tabrele doctor
tabrele setup
```

`tabrele setup` guides you through everything without requiring manual port or browser ID management:
1. Checks Chrome, the local background service manager (`systemd --user` on Linux / Windows Task Scheduler on Windows), upstream `browse v0.4.0`, OpenCode, Codex, Claude Code, and Cursor.
2. Discovers existing Chrome profile display names read-only from `Local State` and checks whether the Browse Chrome extension is present in each profile (without reading cookies, tokens, or credentials).
3. Lets you pick profiles interactively (`1,2,4`, `1-3`, `all`), assign aliases, NL tags, and policies (`allow`/`read-only`/`confirm`/`deny`).
4. Installs, enables, and starts the local background daemon service (`tabreled`).
5. Opens the Chrome Web Store listing in selected profiles missing the extension (without restarting Chrome or closing existing tabs), runs isolated pairing (`127.0.0.1:19989`), and automatically links unique connected browser IDs—with a guided recovery menu (`[r]` retry, `[c]` pick from live browsers, `[o]` open store, `[s]` skip).
6. Optionally registers `tabrele-mcp` in OpenCode v2 (`mcp.servers.tabrele`), Codex (`[mcp_servers.tabrele]`), Claude Code (`~/.claude.json`), and Cursor (`~/.cursor/mcp.json`) with `.bak.<epoch>` backups and installs the global Agent Skill. Prefer the client's native setup for non-default configurations. OpenCode v2 accepts `opencode mcp add tabrele -- "<absolute path to tabrele-mcp>" --agent-id opencode`, or the [OpenCode v2 example](../examples/mcp/opencode.json). OpenCode v1 requires the local entry directly under `mcp.tabrele`.

## Linking Additional Chrome Profiles (`--pair-only`)

```bash
tabrele setup --pair-only --open-store
```

For manual inspection or scripting:
```bash
tabrele profiles discover
tabrele pair
tabrele profiles link <ALIAS> <BROWSER_ID>
tabrele status
```

Uninstallation **never** modifies Chrome profiles, personal tabs, or third-party configs.
