# TabRele CLI Reference

Global flags available on all subcommands:
- `--json`: emit compact machine-readable JSON
- `--config <PATH>`: override `$XDG_CONFIG_HOME/tabrele/tabrele.toml`
- `--socket <PATH>`: override `$XDG_RUNTIME_DIR/tabrele/tabreled.sock`

## Commands

| Command | Purpose |
|---|---|
| `tabrele init [--force]` | Create initial starter `tabrele.toml` without overwriting existing config |
| `tabrele setup [--non-interactive] [--pair-only] [--open-store]` | Interactive profile discovery, checkbox selection, extension Web Store launcher, pairing + auto-link, `systemd --user`, and opt-in MCP setup |
| `tabrele status` | Query live `tabreled` status, adapter health, profile counts, and quotas |
| `tabrele doctor` | Inspect Chrome, `systemd --user` (isolating unrelated failed units), upstream `browse`, OpenCode, Codex, socket/token, and bypass risks |
| `tabrele config validate [PATH]` | Validate TOML schema, loopback binding, quotas, and routing conflicts |
| `tabrele profiles list` | List configured/live profiles and connection states |
| `tabrele profiles discover` | Read local Chrome `Local State` display names + extension status (no cookies/tokens) and live connected browsers |
| `tabrele profiles link <ALIAS> <BROWSER_ID>` | Bind a live relay browser ID to a configured TabRele profile alias |
| `tabrele profiles add <ALIAS> --name <NAME> ...` | Register a new profile alias with policy and tags |
| `tabrele profiles rename <OLD> <NEW>` | Rename profile alias while preserving stable ID and rules |
| `tabrele profiles connect <ALIAS>` / `disconnect <ALIAS>` | Verify live profile connection (returns `PROFILE_OFFLINE` with pairing hint if disconnected) or disconnect |
| `tabrele profiles remove <ALIAS>` | Remove a profile alias |
| `tabrele profiles revoke <ALIAS> [--undo]` | Revoke or restore agent access to a profile |
| `tabrele profiles resolve <QUERY_OR_URL>` | Deterministically resolve domain rule or NL query (diacritic-aware, flags ambiguity) |
| `tabrele pair [ARGS...]` | Run `browse pair` inside TabRele's isolated relay sandbox (`127.0.0.1:19989`) |
| `tabrele tabs list` | List managed tabs and user-lent tabs |
| `tabrele tabs cleanup [--all-idle] [--orphans]` | Reap expired or idle non-dirty agent tabs safely (`--orphans` closes un-owned orphan adapter tabs) |
| `tabrele sessions list` | List tracked agent orchestration sessions |
| `tabrele sessions stop <SESSION_ID> [--force]` | Stop session and clean up its non-pinned tabs (`--force` closes form-dirty agent tabs) |
| `tabrele service install [--enable]` | Install `~/.config/systemd/user/tabreled.service` |
| `tabrele service start \| stop \| restart \| status` | Control `tabreled` via `systemctl --user` |
| `tabrele logs [--lines N]` | Print recent redacted daemon log lines |
| `tabrele completions <bash\|zsh\|fish>` | Generate shell completion scripts |
| `tabrele mcp-configure --agent <opencode\|codex\|claude\|cursor> [--dry-run]` | Opt-in backup-first MCP config registration |
