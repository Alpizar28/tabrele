<#
.SYNOPSIS
    Idempotent local installer for TabRele on Windows (ARM64 and x64).
.DESCRIPTION
    Builds or installs TabRele binaries (tabrele.exe, tabreled.exe, tabrele-mcp.exe) into
    %LOCALAPPDATA%\tabrele\bin (or -BinDir), creates user-restricted config/data/state
    directories, optionally installs pinned upstream anomalyco/browse v0.4.0 (browse.exe),
    and optionally installs the global TabRele Agent Skill.
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\scripts\install.ps1 -FromSource -InstallBrowse -InstallSkills -AddToPath
#>
[CmdletBinding()]
param(
    [switch]$FromSource,
    [string]$Target = "",
    [string]$BinDir = "",
    [switch]$InstallBrowse,
    [switch]$InstallSkills,
    [switch]$AddToPath
)

$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if ([string]::IsNullOrWhiteSpace($BinDir)) {
    if ($env:TABRELE_BIN_DIR) {
        $BinDir = $env:TABRELE_BIN_DIR
    } else {
        $BinDir = Join-Path $env:LOCALAPPDATA "tabrele\bin"
    }
}

$ConfigDir = Join-Path $env:APPDATA "tabrele"
$DataDir = Join-Path $env:LOCALAPPDATA "tabrele"
$LogsDir = Join-Path $DataDir "logs"

foreach ($d in @($BinDir, $ConfigDir, $DataDir, $LogsDir)) {
    New-Item -ItemType Directory -Force -Path $d | Out-Null
}

# Restrict sensitive data/state directory to current user SID (Windows equivalent of chmod 700).
try {
    $whoamiOut = & whoami /user /fo csv /nh 2>$null
    $sid = ($whoamiOut -split ',')[-1].Trim().Trim('"')
    if ($sid -like "S-1-*") {
        & icacls.exe $DataDir /inheritance:r /grant:r "*${sid}:(OI)(CI)(F)" /Q | Out-Null
    }
} catch {
    Write-Warning "Could not tighten ACL on ${DataDir}: $_"
}

$CargoToml = Join-Path $RepoRoot "Cargo.toml"
if (-not (Test-Path $CargoToml)) {
    throw "Cargo.toml not found at $CargoToml. Run from a cloned TabRele repository."
}

$cargoArgs = @("build", "--release", "--manifest-path", $CargoToml, "-p", "tabrele-cli", "-p", "tabrele-daemon", "-p", "tabrele-mcp")
if (-not [string]::IsNullOrWhiteSpace($Target)) {
    $cargoArgs += @("--target", $Target)
}

Write-Host "Building TabRele release binaries..."
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) {
    throw "cargo build failed with exit code $LASTEXITCODE"
}

$TargetDir = if ([string]::IsNullOrWhiteSpace($Target)) {
    Join-Path $RepoRoot "target\release"
} else {
    Join-Path $RepoRoot "target\$Target\release"
}

foreach ($bin in @("tabrele.exe", "tabreled.exe", "tabrele-mcp.exe")) {
    $src = Join-Path $TargetDir $bin
    if (-not (Test-Path $src)) {
        throw "Expected built binary not found: $src"
    }
    $dst = Join-Path $BinDir $bin
    $old = "$dst.old"
    if (Test-Path $old) {
        Remove-Item -Force -ErrorAction SilentlyContinue $old
    }
    if (Test-Path $dst) {
        $srcHash = (Get-FileHash -Algorithm SHA256 $src).Hash
        $dstHash = (Get-FileHash -Algorithm SHA256 $dst).Hash
        if ($srcHash -eq $dstHash) {
            continue
        }
        try {
            Copy-Item -Force $src $dst
        } catch [System.IO.IOException] {
            # Windows locks running executables against overwrite, but allows renaming them aside.
            Move-Item -Force $dst $old
            Copy-Item -Force $src $dst
        }
    } else {
        Copy-Item -Force $src $dst
    }
}

if ($InstallBrowse) {
    $browseDst = Join-Path $BinDir "browse.exe"
    Write-Host "Installing pinned upstream anomalyco/browse v0.4.0 (@opencode/browse-windows-x64@0.4.0)..."
    $tmpBrowse = Join-Path ([System.IO.Path]::GetTempPath()) ("tabrele-browse-" + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $tmpBrowse | Out-Null
    try {
        & npm.cmd pack "@opencode/browse-windows-x64@0.4.0" --pack-destination $tmpBrowse | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "npm.cmd pack @opencode/browse-windows-x64@0.4.0 failed"
        }
        $tgz = Join-Path $tmpBrowse "opencode-browse-windows-x64-0.4.0.tgz"
        & tar.exe -xzf $tgz -C $tmpBrowse
        if ($LASTEXITCODE -ne 0) {
            throw "tar.exe extraction failed"
        }
        $extractedBin = Join-Path $tmpBrowse "package\bin\browse.exe"
        Copy-Item -Force $extractedBin $browseDst
        $ver = (& $browseDst --version 2>&1 | Select-Object -First 1)
        Write-Host "Installed browse.exe ($ver) to $browseDst"
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmpBrowse
    }
}

$ConfigPath = Join-Path $ConfigDir "tabrele.toml"
$TabreleBin = Join-Path $BinDir "tabrele.exe"
if (-not (Test-Path $ConfigPath)) {
    & $TabreleBin --config $ConfigPath init | Out-Null
}

if ($InstallSkills) {
    $skillSrc = Join-Path $RepoRoot "skills\tabrele\SKILL.md"
    if (Test-Path $skillSrc) {
        $skillDirs = @(
            (Join-Path $env:USERPROFILE ".opencode\skills\tabrele"),
            (Join-Path $env:USERPROFILE ".codex\skills\tabrele"),
            (Join-Path $env:USERPROFILE ".claude\skills\tabrele"),
            (Join-Path $env:USERPROFILE ".agents\skills\tabrele")
        )
        foreach ($sd in $skillDirs) {
            New-Item -ItemType Directory -Force -Path $sd | Out-Null
            Copy-Item -Force $skillSrc (Join-Path $sd "SKILL.md")
        }
        Write-Host "Installed TabRele Agent Skill to OpenCode, Codex, Claude Code, and Agents skill dirs."
    }
}

if ($AddToPath) {
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $parts = @()
    if ($userPath) {
        $parts = $userPath -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
    }
    if ($parts -notcontains $BinDir) {
        $newPath = ($parts + $BinDir) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        Write-Host "Added $BinDir to User PATH (open a new terminal to pick it up)."
    }
}

Write-Host "Installed tabrele.exe, tabreled.exe, and tabrele-mcp.exe to $BinDir"
Write-Host "Config path: $ConfigPath (existing config preserved)"
Write-Host "Next: run '$TabreleBin doctor' and '$TabreleBin setup'."
