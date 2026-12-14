# TabRele Quickstart (3 Minutes)

Get real Chrome profile orchestration running cleanly with OpenCode or Codex without managing ports, tokens, or browser IDs by hand.

## 1. Install

```bash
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
1. Checks Chrome, `systemd --user`, `browse v0.4.0`, OpenCode, and Codex (`tabrele doctor`).
2. Discovers your local Chrome profile names (read-only from `Local State`—no cookies or passwords read) and whether the Browse Chrome extension is installed.
3. Lets you select profiles interactively (`1,2,4` or `all`), assign short aliases and natural-language tags, and choose security policies (`allow`, `read-only`, `confirm`, `deny`).
4. Installs and starts `tabreled.service` under `systemd --user`.
5. Opens the Chrome Web Store page for any selected profile missing the extension (grouped once, without restarting Chrome or closing tabs), guides one-click pairing on isolated relay `127.0.0.1:19989`, and auto-links connected browser IDs to your aliases.
6. Optionally registers `tabrele-mcp` in OpenCode and Codex (creating `.bak.<epoch>` backups first) and installs the global Agent Skill.

To pair additional profiles later without re-running config creation:

```bash
tabrele setup --pair-only
```

## 3. Use Naturally from OpenCode or Codex

Once paired, ask your agent naturally:

- *"Check my connected TabRele profiles."*
- *"Open GitHub in my work profile and reuse the tab."*
- *"Inspect the page, pause for me to sign in, and close your session tabs when done."*

Need to verify everything or diagnose issues at any time?

```bash
tabrele doctor
tabrele status
```
