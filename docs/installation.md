# TabRele Installation Guide

## Prerequisites (Linux / Ubuntu)

- **For building from source:** Rust `1.89+` (`cargo`, `rustfmt`, `clippy`) and a C compiler (`gcc`/`cc` for bundled SQLite).
- **For live Chrome orchestration:** Google Chrome or Chromium, `systemd --user` (optional for background service), and the pinned upstream `anomalyco/browse v0.4.0` binary.

## Option 1: Install from Source (`scripts/install.sh`)

```bash
git clone https://github.com/Alpizar28/tabrele.git
cd tabrele
./scripts/install.sh --from-source
```

This builds release binaries (`tabrele`, `tabreled`, `tabrele-mcp`), installs them into `~/.local/bin` (`$XDG_BIN_HOME`), creates XDG config/data/state directories with `0700` permissions, and initializes `~/.config/tabrele/tabrele.toml` only if it does not already exist.

## Option 2: Verify Release Archive Installation (Planned `v0.1.0`)

```bash
./scripts/install.sh --tarball tabrele-v0.1.0-x86_64-unknown-linux-gnu.tar.gz --sha256 <expected-sha256>
```

## Guided Setup

```bash
tabrele doctor
tabrele setup
```

`tabrele setup` guides you through:
1. Checking Chrome, `systemd --user`, and upstream `browse` availability.
2. Defining your profile aliases and security policies in `~/.config/tabrele/tabrele.toml`.
3. Installing the `systemd --user` unit (`tabreled.service`).
4. Opt-in registering `tabrele-mcp` into OpenCode (`type: "local"`, array `command`) or Codex (always creating a timestamped `.bak.<epoch>` backup first and preserving existing MCP servers).

## Linking Real Chrome Profiles

1. Inspect existing Chrome profile display names (without touching cookies or sessions):
   ```bash
   tabrele profiles discover
   ```
2. Generate a pairing code against TabRele's isolated relay (`127.0.0.1:19989`):
   ```bash
   tabrele pair
   ```
3. In each Chrome profile's **browse** extension options (**Advanced**), set Relay address to `127.0.0.1:19989`, enter the pairing code, and enable **Name this browser after its profile** under **Labs**.
4. Verify live connections with `tabrele status` and `tabrele profiles discover`, then link any browser ID if needed via `tabrele profiles link <ALIAS> <BROWSER_ID>`.

## Safe Uninstallation

```bash
./scripts/uninstall.sh             # removes binaries & systemd unit; preserves config
./scripts/uninstall.sh --purge-data  # also removes TabRele XDG config/data/state
```

Uninstallation **never** modifies Chrome profiles, personal tabs, or third-party configs.
