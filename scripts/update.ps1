<#
.SYNOPSIS
    Safe idempotent updater for TabRele on Windows.
.DESCRIPTION
    Rebuilds and reinstalls TabRele binaries while preserving user config, SQLite state,
    and Chrome profiles. Restarts tabreled if currently active, then runs tabrele doctor.
#>
[CmdletBinding()]
param(
    [string]$Target = "",
    [string]$BinDir = "",
    [switch]$InstallBrowse,
    [switch]$InstallSkills
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($BinDir)) {
    if ($env:TABRELE_BIN_DIR) {
        $BinDir = $env:TABRELE_BIN_DIR
    } else {
        $BinDir = Join-Path $env:LOCALAPPDATA "tabrele\bin"
    }
}

$TabreleBin = Join-Path $BinDir "tabrele.exe"
$wasActive = $false
if (Test-Path $TabreleBin) {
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
$params = @{ FromSource = $true; BinDir = $BinDir }
if (-not [string]::IsNullOrWhiteSpace($Target)) { $params["Target"] = $Target }
if ($InstallBrowse) { $params["InstallBrowse"] = $true }
if ($InstallSkills) { $params["InstallSkills"] = $true }
& $installScript @params

if ($wasActive) {
    Write-Host "Restarting tabreled background service..."
    & $TabreleBin service start
}

& $TabreleBin doctor
