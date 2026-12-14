# TabRele Quickstart (3 Minutes)

Get real Chrome profile orchestration running cleanly with OpenCode, Codex, Claude Code, or Cursor without managing ports, tokens, or browser IDs by hand.

## 1. Install

```bash
# Verified Linux x86_64 release candidate tarball:
curl -fsSLO https://raw.githubusercontent.com/Alpizar28/tabrele/v0.1.0-rc.1/scripts/install.sh
bash install.sh --release v0.1.0-rc.1 --install-skills

# Or build directly from source:
git clone https://github.com/Alpizar28/tabrele.git
cd tabrele
./scripts/install.sh --from-source --install-skills
```

Make sure `anomalyco/browse v0.4.0` is installed in `~/.local/bin/browse` (see [docs/installation.md](installation.md)).

## 2. Guided Setup & Pairing

Run the interactive setup wizard:

```bash
tabrele setup
```

`tabrele setup` automatically:
1. Checks Chrome, `systemd --user`, `browse v0.4.0`, OpenCode, Codex, Claude Code, and Cursor (`tabrele doctor`).
2. Discovers your local Chrome profile names (read-only from `Local State`—no cookies or passwords read) and whether the Browse Chrome extension is installed.
3. Lets you select profiles interactively (`1,2,4` or `all`), assign short aliases and natural-language tags, and choose security policies (`allow`, `read-only`, `confirm`, `deny`).
4. Installs and starts `tabreled.service` under `systemd --user`.
5. Opens the Chrome Web Store page for any selected profile missing the extension (grouped once, without restarting Chrome or closing tabs), guides one-click pairing on isolated relay `127.0.0.1:19989`, and auto-links connected browser IDs to your aliases.
6. Optionally registers `tabrele-mcp` in OpenCode, Codex, Claude Code, and Cursor (creating `.bak.<epoch>` backups first) and installs the global Agent Skill.

To pair additional profiles later without re-running config creation:

```bash
tabrele setup --pair-only --open-store
```

## 3. Use Naturally from OpenCode, Codex, Claude Code, or Cursor

Agents automatically prefer `tabrele_open(url, profile, inspect=true)` for one-call navigation + inspection and ask naturally:

- *"Check my connected TabRele profiles."*
- *"Open GitHub in my work profile and reuse the tab."*
- *"Inspect the page, pause for me to sign in, and close your session tabs when done."*

Need to verify everything or diagnose issues at any time?

```bash
tabrele doctor
tabrele status
```
