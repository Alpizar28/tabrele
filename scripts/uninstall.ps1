<#
.SYNOPSIS
    Safe uninstaller for TabRele on Windows.
.DESCRIPTION
    Stops tabreled, removes the Windows Task Scheduler task, legacy autostart registry entry,
    and installed binaries, and optionally purges TabRele config/data/state directories.
    Never touches Chrome profiles, personal tabs, or third-party agent configs.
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
    } elseif ($env:XDG_BIN_HOME) {
        $BinDir = $env:XDG_BIN_HOME
    } else {
        $BinDir = Join-Path $env:LOCALAPPDATA "tabrele\bin"
    }
}

$ConfigRoot = if ($env:XDG_CONFIG_HOME) { $env:XDG_CONFIG_HOME } else { $env:APPDATA }
$DataRoot = if ($env:XDG_DATA_HOME) { $env:XDG_DATA_HOME } else { $env:LOCALAPPDATA }
$StateRoot = if ($env:XDG_STATE_HOME) { $env:XDG_STATE_HOME } else { $env:LOCALAPPDATA }

$ConfigDir = Join-Path $ConfigRoot "tabrele"
$DataDir = Join-Path $DataRoot "tabrele"
$StateDir = Join-Path $StateRoot "tabrele"
$TabreleBin = Join-Path $BinDir "tabrele.exe"
$SkipService = ($env:TABRELE_SKIP_SERVICE -eq "1")

if (-not $SkipService) {
    if (Test-Path $TabreleBin) {
        try {
            & $TabreleBin service stop | Out-Null
        } catch {}
    }
    $sys32 = Join-Path $env:SystemRoot "System32"
    & (Join-Path $sys32 "schtasks.exe") /Delete /TN "TabReleDaemon" /F 2>$null | Out-Null
    & (Join-Path $sys32 "reg.exe") delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v "TabRele" /f 2>$null | Out-Null
}

foreach ($bin in @("tabrele.exe", "tabreled.exe", "tabrele-mcp.exe", "tabrele.exe.old", "tabreled.exe.old", "tabrele-mcp.exe.old")) {
    $p = Join-Path $BinDir $bin
    if (Test-Path $p) {
        Remove-Item -Force -ErrorAction SilentlyContinue $p
    }
}

foreach ($helper in @("start-tabreled.cmd", "tabreled-task.xml", "tabreled.pid")) {
    $hp = Join-Path $StateDir $helper
    if (Test-Path $hp) {
        Remove-Item -Force -ErrorAction SilentlyContinue $hp
    }
}

if ($PurgeData) {
    foreach ($dir in @($ConfigDir, $DataDir, $StateDir) | Select-Object -Unique) {
        if (Test-Path $dir) {
            Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $dir
        }
    }
    Write-Host "Removed TabRele binaries, service task, and TabRele config/data/state directories."
} else {
    Write-Host "Removed TabRele binaries and service task (config preserved at $ConfigDir)."
}
