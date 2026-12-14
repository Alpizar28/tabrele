<#
.SYNOPSIS
    Safe uninstaller for TabRele on Windows.
.DESCRIPTION
    Stops tabreled, removes user logon autostart entry and binaries, and optionally purges
    TabRele config/data/state directories. Never touches Chrome profiles or personal tabs.
#>
[CmdletBinding()]
param(
    [string]$BinDir = "",
    [switch]$PurgeData
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($BinDir)) {
    if ($env:TABRELE_BIN_DIR) {
        $BinDir = $env:TABRELE_BIN_DIR
    } else {
        $BinDir = Join-Path $env:LOCALAPPDATA "tabrele\bin"
    }
}

$ConfigDir = Join-Path $env:APPDATA "tabrele"
$DataDir = Join-Path $env:LOCALAPPDATA "tabrele"
$TabreleBin = Join-Path $BinDir "tabrele.exe"

if (Test-Path $TabreleBin) {
    try {
        & $TabreleBin service stop | Out-Null
    } catch {}
}

# Remove Windows Task Scheduler task and per-user autostart registry entry if present.
& schtasks.exe /Delete /TN "TabReleDaemon" /F 2>$null | Out-Null
& reg.exe delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v "TabRele" /f 2>$null | Out-Null

foreach ($bin in @("tabrele.exe", "tabreled.exe", "tabrele-mcp.exe")) {
    $p = Join-Path $BinDir $bin
    if (Test-Path $p) {
        Remove-Item -Force $p
    }
}

foreach ($helper in @("start-tabreled.cmd", "tabreled-task.xml", "tabreled.pid")) {
    $hp = Join-Path $DataDir $helper
    if (Test-Path $hp) {
        Remove-Item -Force $hp
    }
}

if ($PurgeData) {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $ConfigDir, $DataDir
    Write-Host "Removed TabRele binaries, autostart entry, and TabRele config/data/state directories."
} else {
    Write-Host "Removed TabRele binaries and autostart entry (config preserved at $ConfigDir)."
}
