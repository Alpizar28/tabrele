#!/usr/bin/env bash
# Sandbox test for scripts/install.sh and scripts/uninstall.sh + CLI completions/mcp-configure.
# Runs completely inside a temporary directory and never touches real user files.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SANDBOX="$(mktemp -d /tmp/tabrele-install-test-XXXXXX)"
trap 'rm -rf "$SANDBOX"' EXIT

export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export TABRELE_SKIP_SYSTEMCTL=1
export HOME="$SANDBOX/home"
export XDG_BIN_HOME="$SANDBOX/bin"
export XDG_CONFIG_HOME="$SANDBOX/config"
export XDG_DATA_HOME="$SANDBOX/data"
export XDG_STATE_HOME="$SANDBOX/state"
export XDG_RUNTIME_DIR="$SANDBOX/run"
mkdir -p "$XDG_RUNTIME_DIR" "$HOME/.config/opencode" "$HOME/.codex" "$HOME/.cursor"

# Pre-seed existing MCP configs to verify backup + surgical preservation.
echo '{"mcp":{"servers":{"existing_tool":{"command":"demo"}}}}' > "$HOME/.config/opencode/opencode.json"
printf '[mcp_servers.other]\ncommand = "demo"\n' > "$HOME/.codex/config.toml"
echo '{"mcpServers":{"existing_claude":{"type":"http","url":"https://example.invalid"}}}' > "$HOME/.claude.json"
echo '{"mcpServers":{"existing_cursor":{"command":"demo"}}}' > "$HOME/.cursor/mcp.json"

# With no arguments exercise a source build; otherwise pass archive installer arguments.
INSTALL_ARGS=("$@")
if [[ ${#INSTALL_ARGS[@]} -eq 0 ]]; then
  INSTALL_ARGS=(--from-source)
fi
"$REPO_ROOT/scripts/install.sh" "${INSTALL_ARGS[@]}" --bin-dir "$XDG_BIN_HOME" --install-skills

for bin in tabrele tabreled tabrele-mcp; do
  test -x "$XDG_BIN_HOME/$bin"
done
test -f "$XDG_CONFIG_HOME/tabrele/tabrele.toml"
for skill_dir in \
  "$HOME/.opencode/skills/tabrele" \
  "$HOME/.codex/skills/tabrele" \
  "$HOME/.claude/skills/tabrele" \
  "$HOME/.agents/skills/tabrele"
do
  test -f "$skill_dir/SKILL.md"
done

# 2. Idempotent re-install preserves custom config
echo "# custom-marker" >> "$XDG_CONFIG_HOME/tabrele/tabrele.toml"
"$REPO_ROOT/scripts/update.sh" "${INSTALL_ARGS[@]}"
grep -q "custom-marker" "$XDG_CONFIG_HOME/tabrele/tabrele.toml"

# 3. Verify CLI doctor, validate, completions, and opt-in MCP config backup
"$XDG_BIN_HOME/tabrele" doctor --json > "$SANDBOX/doctor.json"
grep -q '"tabrele_version"' "$SANDBOX/doctor.json"
"$XDG_BIN_HOME/tabrele" config validate "$XDG_CONFIG_HOME/tabrele/tabrele.toml"
"$XDG_BIN_HOME/tabrele" completions bash > "$SANDBOX/completions.bash"
grep -q "tabrele" "$SANDBOX/completions.bash"
"$XDG_BIN_HOME/tabrele" mcp-configure --agent opencode
"$XDG_BIN_HOME/tabrele" mcp-configure --agent codex
"$XDG_BIN_HOME/tabrele" mcp-configure --agent claude
"$XDG_BIN_HOME/tabrele" mcp-configure --agent cursor
grep -q '"existing_tool"' "$HOME/.config/opencode/opencode.json"
grep -q '"tabrele"' "$HOME/.config/opencode/opencode.json"
grep -q '\[mcp_servers.other\]' "$HOME/.codex/config.toml"
grep -q '\[mcp_servers.tabrele\]' "$HOME/.codex/config.toml"
grep -q '"existing_claude"' "$HOME/.claude.json"
grep -q '"tabrele"' "$HOME/.claude.json"
grep -q '"existing_cursor"' "$HOME/.cursor/mcp.json"
grep -q '"tabrele"' "$HOME/.cursor/mcp.json"
ls "$HOME/.config/opencode/opencode.json.bak."* >/dev/null
ls "$HOME/.codex/config.toml.bak."* >/dev/null
ls "$HOME/.claude.json.bak."* >/dev/null
ls "$HOME/.cursor/mcp.json.bak."* >/dev/null

# 4. Uninstall cleanly
"$REPO_ROOT/scripts/uninstall.sh" --bin-dir "$XDG_BIN_HOME" --purge-data
for bin in tabrele tabreled tabrele-mcp; do
  test ! -e "$XDG_BIN_HOME/$bin"
done
test ! -d "$XDG_CONFIG_HOME/tabrele"

echo "INSTALL_UNINSTALL_SANDBOX_PASSED"
