<#
.SYNOPSIS
    Safe idempotent updater for TabRele on Windows.
.DESCRIPTION
    Reinstalls TabRele binaries (from a release tag, verified archive, or source) while
    preserving user config, SQLite state, and Chrome profiles. Restarts tabreled if
    currently active, then runs tabrele doctor.
#>
[CmdletBinding()]
param(
    [switch]$FromSource,
    [string]$Release = "",
    [string]$Archive = "",
    [string]$Sha256 = "",
    [string]$Target = "",
    [string]$BinDir = "",
    [switch]$InstallBrowse,
    [switch]$InstallSkills
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($BinDir)) {
    if ($env:TABRELE_BIN_DIR) {
        $BinDir = $env:TABRELE_BIN_DIR
    } elseif ($env:XDG_BIN_HOME) {
        $BinDir = $env:XDG_BIN_HOME
    } else {
        $BinDir = Join-Path $env:LOCALAPPDATA "tabrele\bin"
    }
}

$SkipService = ($env:TABRELE_SKIP_SERVICE -eq "1")
$TabreleBin = Join-Path $BinDir "tabrele.exe"
$wasActive = $false
if (-not $SkipService -and (Test-Path $TabreleBin)) {
    try {
        $status = & $TabreleBin service status 2>$null
        if ($status -match '^active') {
            $wasActive = $true
            Write-Host "Stopping running tabreled before updating binaries..."
            & $TabreleBin service stop | Out-Null
        }
    } catch {}
}

$installScript = Join-Path $PSScriptRoot "install.ps1"
$params = @{ BinDir = $BinDir }
if (-not [string]::IsNullOrWhiteSpace($Archive)) {
    $params["Archive"] = $Archive
    $params["Sha256"] = $Sha256
} elseif (-not [string]::IsNullOrWhiteSpace($Release)) {
    $params["Release"] = $Release
} else {
    $params["FromSource"] = $true
}
if (-not [string]::IsNullOrWhiteSpace($Target)) { $params["Target"] = $Target }
if ($InstallBrowse) { $params["InstallBrowse"] = $true }
if ($InstallSkills) { $params["InstallSkills"] = $true }

& $installScript @params

if (-not $SkipService -and $wasActive) {
    Write-Host "Restarting tabreled background service..."
    & $TabreleBin service start
}

& $TabreleBin doctor
