# TabRele Installation Guide

## Prerequisites (Linux / Ubuntu)

- **For building from source:** Rust `1.89+` (`cargo`, `rustfmt`, `clippy`) and a C compiler (`gcc`/`cc` for bundled SQLite).
- **For live Chrome orchestration:** Google Chrome or Chromium, `systemd --user` (optional for background service), and the pinned upstream `anomalyco/browse v0.4.0` binary.

## Installing Pinned Upstream `anomalyco/browse v0.4.0`

TabRele executes Chrome automation through the pinned upstream [`anomalyco/browse`](https://github.com/anomalyco/browse) relay (`v0.4.0`, commit `196ff200874e29f9b571d7ccef8b7d2e37bea760`). Note that Ubuntu/Debian ships `/usr/bin/browse -> xdg-open`, which TabRele ignores—install the real binary to `~/.local/bin/browse`:

```bash
mkdir -p ~/.local/bin
# Option A: Extract the pinned npm package binary (@opencode/browse-linux-x64@0.4.0)
TMP_BROWSE="$(mktemp -d)"
npm pack @opencode/browse-linux-x64@0.4.0 --pack-destination "$TMP_BROWSE" >/dev/null
tar -xzf "$TMP_BROWSE"/opencode-browse-linux-x64-0.4.0.tgz -C "$TMP_BROWSE"
install -m 755 "$TMP_BROWSE/package/bin/browse" ~/.local/bin/browse
rm -rf "$TMP_BROWSE"

# Verify exact upstream version:
~/.local/bin/browse --version   # should print 0.4.0
```

*(Alternatively, build from source from `https://github.com/anomalyco/browse` at tag `v0.4.0` / commit `196ff200874e29f9b571d7ccef8b7d2e37bea760` and place the compiled binary at `~/.local/bin/browse`.)*

## Option 1: Install from Source (`scripts/install.sh`)

```bash
git clone https://github.com/Alpizar28/tabrele.git && cd tabrele && ./scripts/install.sh --from-source --install-skills
```

This builds release binaries (`tabrele`, `tabreled`, `tabrele-mcp`), installs them into `~/.local/bin` (`$XDG_BIN_HOME`), installs `SKILL.md` when `--install-skills` is passed, creates XDG config/data/state directories with `0700` permissions, and initializes `~/.config/tabrele/tabrele.toml` only if it does not already exist.

## Option 2: Verify Release Archive Installation (Release Candidate `v0.1.0-rc.1`)

```bash
./scripts/install.sh --release v0.1.0-rc.1 --install-skills
# Or from a downloaded tarball + SHA256SUMS:
./scripts/install.sh --tarball tabrele-v0.1.0-rc.1-x86_64-unknown-linux-gnu.tar.gz --sha256 <expected-sha256>
```

## Safe Updates

```bash
./scripts/update.sh              # rebuilds/reinstalls, preserves config/SQLite/Chrome, restarts tabreled if active, runs doctor
```

## Interactive Setup (`tabrele setup`)

```bash
tabrele doctor
tabrele setup
```

`tabrele setup` guides you through everything without requiring manual port or browser ID management:
1. Checks Chrome, `systemd --user` (reporting `tabreled.service` independently even if unrelated user units are `degraded`), upstream `browse v0.4.0`, OpenCode, and Codex.
2. Discovers existing Chrome profile display names read-only from `Local State` and checks whether the Browse Chrome extension is present in each profile (without reading cookies, tokens, or credentials).
3. Lets you pick profiles interactively (`1,2,4`, `1-3`, `all`), assign aliases, NL tags, and policies (`allow`/`read-only`/`confirm`/`deny`) in `~/.config/tabrele/tabrele.toml`.
4. Installs, enables, and starts `tabreled.service` under `systemd --user`.
5. Opens the Chrome Web Store listing in selected profiles missing the extension (without restarting Chrome or closing existing tabs), runs isolated pairing (`127.0.0.1:19989`), and automatically links unique connected browser IDs—with a guided recovery menu (`[r]` retry, `[c]` pick from live browsers, `[o]` open store, `[s]` skip) if pairing doesn't complete on the first attempt.
6. Optionally registers `tabrele-mcp` in OpenCode (`type: "local"`, array `command`), Codex (`[mcp_servers.tabrele]`), Claude Code (`~/.claude.json`), and Cursor (`~/.cursor/mcp.json`) with `.bak.<epoch>` backups and installs the global Agent Skill.

## Linking Additional Chrome Profiles (`--pair-only`)

Already configured profiles? Jump straight into pairing unlinked profiles (already linked and connected profiles are skipped automatically):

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

## Safe Uninstallation

```bash
./scripts/uninstall.sh             # removes binaries & systemd unit; preserves config
./scripts/uninstall.sh --purge-data  # also removes TabRele XDG config/data/state
```

Uninstallation **never** modifies Chrome profiles, personal tabs, or third-party configs.
