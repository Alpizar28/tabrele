<#
.SYNOPSIS
    Sandbox integration test for scripts/install.ps1, update.ps1, uninstall.ps1, and CLI config backups on Windows.
.DESCRIPTION
    Runs completely inside a temporary directory with TABRELE_SKIP_SERVICE=1 and never touches
    real user configs, Chrome profiles, or Task Scheduler tasks.
#>
[CmdletBinding()]
param(
    [string]$Archive = "",
    [string]$Sha256 = "",
    [string]$Target = ""
)

$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$Sandbox = Join-Path ([System.IO.Path]::GetTempPath()) ("tabrele-install-test-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $Sandbox | Out-Null

$savedEnv = @{}
$envKeys = @("TABRELE_SKIP_SERVICE", "HOME", "XDG_BIN_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR", "TABRELE_BIN_DIR")
foreach ($k in $envKeys) {
    $savedEnv[$k] = [Environment]::GetEnvironmentVariable($k, "Process")
}

try {
    $homeDir = Join-Path $Sandbox "home"
    $binDir = Join-Path $Sandbox "bin"
    $cfgDir = Join-Path $Sandbox "config"
    $dataDir = Join-Path $Sandbox "data"
    $stateDir = Join-Path $Sandbox "state"
    $runDir = Join-Path $Sandbox "run"

    foreach ($d in @($homeDir, $binDir, $cfgDir, $dataDir, $stateDir, $runDir,
        (Join-Path $homeDir ".config\opencode"),
        (Join-Path $homeDir ".codex"),
        (Join-Path $homeDir ".cursor"))) {
        New-Item -ItemType Directory -Force -Path $d | Out-Null
    }

    $env:TABRELE_SKIP_SERVICE = "1"
    $env:HOME = $homeDir
    $env:TABRELE_BIN_DIR = $binDir
    $env:XDG_BIN_HOME = $binDir
    $env:XDG_CONFIG_HOME = $cfgDir
    $env:XDG_DATA_HOME = $dataDir
    $env:XDG_STATE_HOME = $stateDir
    $env:XDG_RUNTIME_DIR = $runDir

    # Pre-seed existing MCP configs to verify backup + surgical preservation.
    [IO.File]::WriteAllText((Join-Path $homeDir ".config\opencode\opencode.json"), '{"mcp":{"servers":{"existing_tool":{"type":"local","command":["demo"]}}}}', [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText((Join-Path $homeDir ".codex\config.toml"), "[mcp_servers.other]`ncommand = `"demo`"`n", [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText((Join-Path $homeDir ".claude.json"), '{"mcpServers":{"existing_claude":{"type":"http","url":"https://example.invalid"}}}', [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText((Join-Path $homeDir ".cursor\mcp.json"), '{"mcpServers":{"existing_cursor":{"command":"demo"}}}', [Text.UTF8Encoding]::new($false))

    $installParams = @{ BinDir = $binDir; InstallSkills = $true }
    if (-not [string]::IsNullOrWhiteSpace($Archive)) {
        $installParams["Archive"] = $Archive
        $installParams["Sha256"] = $Sha256
    } else {
        $installParams["FromSource"] = $true
        if (-not [string]::IsNullOrWhiteSpace($Target)) {
            $installParams["Target"] = $Target
        }
    }

    # 1. Install
    & (Join-Path $RepoRoot "scripts\install.ps1") @installParams

    foreach ($bin in @("tabrele.exe", "tabreled.exe", "tabrele-mcp.exe")) {
        if (-not (Test-Path (Join-Path $binDir $bin))) {
            throw "Expected installed binary missing: $bin"
        }
    }
    $tomlPath = Join-Path $cfgDir "tabrele\tabrele.toml"
    if (-not (Test-Path $tomlPath)) {
        throw "Expected initialized config missing: $tomlPath"
    }
    foreach ($sd in @(".opencode", ".codex", ".claude", ".agents")) {
        $skillPath = Join-Path $homeDir "$sd\skills\tabrele\SKILL.md"
        if (-not (Test-Path $skillPath)) {
            throw "Expected installed skill missing: $skillPath"
        }
    }

    # 2. Idempotent update preserves custom config
    Add-Content -Path $tomlPath -Value "`n# custom-marker"
    & (Join-Path $RepoRoot "scripts\update.ps1") @installParams
    if (-not ((Get-Content $tomlPath -Raw) -match "custom-marker")) {
        throw "update.ps1 did not preserve custom config marker"
    }

    # 3. Verify CLI doctor, validate, PowerShell completions, and MCP config surgical backup
    $tabrele = Join-Path $binDir "tabrele.exe"
    $docJson = (& $tabrele doctor --json | Out-String)
    if ($docJson -notmatch '"tabrele_version"') {
        throw "doctor --json missing tabrele_version"
    }
    & $tabrele config validate $tomlPath
    if ($LASTEXITCODE -ne 0) { throw "config validate failed" }

    $comp = (& $tabrele completions powershell | Out-String)
    if ($comp -notmatch "Register-ArgumentCompleter") {
        throw "completions powershell output invalid"
    }

    foreach ($agent in @("opencode", "codex", "claude", "cursor")) {
        & $tabrele mcp-configure --agent $agent
        if ($LASTEXITCODE -ne 0) { throw "mcp-configure --agent $agent failed" }
    }

    $checks = @(
        @{ Path = (Join-Path $homeDir ".config\opencode\opencode.json"); Patterns = @('"existing_tool"', '"tabrele"') },
        @{ Path = (Join-Path $homeDir ".codex\config.toml"); Patterns = @('\[mcp_servers\.other\]', '\[mcp_servers\.tabrele\]') },
        @{ Path = (Join-Path $homeDir ".claude.json"); Patterns = @('"existing_claude"', '"tabrele"') },
        @{ Path = (Join-Path $homeDir ".cursor\mcp.json"); Patterns = @('"existing_cursor"', '"tabrele"') }
    )
    foreach ($c in $checks) {
        $content = Get-Content $c.Path -Raw
        foreach ($pat in $c.Patterns) {
            if ($content -notmatch $pat) {
                throw "Expected pattern '$pat' missing in $($c.Path)"
            }
        }
        $baks = Get-ChildItem -Path (Split-Path $c.Path) -Filter "$(Split-Path $c.Path -Leaf).bak.*"
        if (-not $baks) {
            throw "Expected timestamped .bak backup missing for $($c.Path)"
        }
    }

    # 4. Uninstall cleanly
    & (Join-Path $RepoRoot "scripts\uninstall.ps1") -BinDir $binDir -PurgeData
    foreach ($bin in @("tabrele.exe", "tabreled.exe", "tabrele-mcp.exe")) {
        if (Test-Path (Join-Path $binDir $bin)) {
            throw "Binary still exists after uninstall: $bin"
        }
    }
    if (Test-Path (Join-Path $cfgDir "tabrele")) {
        throw "Config directory still exists after uninstall -PurgeData"
    }

    Write-Host "INSTALL_UNINSTALL_WINDOWS_SANDBOX_PASSED"
} finally {
    foreach ($k in $envKeys) {
        [Environment]::SetEnvironmentVariable($k, $savedEnv[$k], "Process")
    }
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $Sandbox
}
