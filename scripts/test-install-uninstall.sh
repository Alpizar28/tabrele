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
mkdir -p "$HOME/.config/opencode" "$HOME/.codex"

# Pre-seed existing MCP configs to verify backup + surgical preservation.
echo '{"mcp":{"servers":{"existing_tool":{"command":"demo"}}}}' > "$HOME/.config/opencode/opencode.json"
printf '[mcp_servers.other]\ncommand = "demo"\n' > "$HOME/.codex/config.toml"

# 1. Install from source into sandbox
"$REPO_ROOT/scripts/install.sh" --from-source --bin-dir "$XDG_BIN_HOME"

for bin in tabrele tabreled tabrele-mcp; do
  test -x "$XDG_BIN_HOME/$bin"
done
test -f "$XDG_CONFIG_HOME/tabrele/tabrele.toml"

# 2. Idempotent re-install preserves custom config
echo "# custom-marker" >> "$XDG_CONFIG_HOME/tabrele/tabrele.toml"
"$REPO_ROOT/scripts/install.sh" --from-source --bin-dir "$XDG_BIN_HOME"
grep -q "custom-marker" "$XDG_CONFIG_HOME/tabrele/tabrele.toml"

# 3. Verify CLI doctor, validate, completions, and opt-in MCP config backup
"$XDG_BIN_HOME/tabrele" doctor --json | grep -q '"tabrele_version"'
"$XDG_BIN_HOME/tabrele" config validate "$XDG_CONFIG_HOME/tabrele/tabrele.toml"
"$XDG_BIN_HOME/tabrele" completions bash | grep -q "tabrele"
"$XDG_BIN_HOME/tabrele" mcp-configure --agent opencode
"$XDG_BIN_HOME/tabrele" mcp-configure --agent codex
grep -q '"existing_tool"' "$HOME/.config/opencode/opencode.json"
grep -q '"tabrele"' "$HOME/.config/opencode/opencode.json"
grep -q '\[mcp_servers.other\]' "$HOME/.codex/config.toml"
grep -q '\[mcp_servers.tabrele\]' "$HOME/.codex/config.toml"
ls "$HOME/.config/opencode/opencode.json.bak."* >/dev/null
ls "$HOME/.codex/config.toml.bak."* >/dev/null

# 4. Uninstall cleanly
"$REPO_ROOT/scripts/uninstall.sh" --bin-dir "$XDG_BIN_HOME" --purge-data
for bin in tabrele tabreled tabrele-mcp; do
  test ! -e "$XDG_BIN_HOME/$bin"
done
test ! -d "$XDG_CONFIG_HOME/tabrele"

echo "INSTALL_UNINSTALL_SANDBOX_PASSED"
