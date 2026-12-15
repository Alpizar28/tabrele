<#
.SYNOPSIS
    Packages a verifiable Windows release archive (.zip) and SHA256SUMS for TabRele.
.DESCRIPTION
    Mirrors scripts/package-release.sh for Windows x64 and ARM64 targets.
    Validates that the built tabrele.exe --version matches the requested tag (unless -SkipVersionCheck
    is passed for cross-compiled targets that cannot execute on the host runner).
.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\package-release.ps1 -Tag v0.1.0-rc.2 -Target x86_64-pc-windows-msvc
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Tag,
    [string]$Target = "",
    [string]$OutDir = "",
    [switch]$SkipVersionCheck
)

$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $RepoRoot "dist"
}
if ([string]::IsNullOrWhiteSpace($Target)) {
    $osArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    $Target = if ($osArch -eq "Arm64") { "aarch64-pc-windows-msvc" } else { "x86_64-pc-windows-msvc" }
}

Push-Location $RepoRoot
try {
    & cargo build --release --locked --target $Target -p tabrele-cli -p tabrele-daemon -p tabrele-mcp
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed for target $Target with exit code $LASTEXITCODE"
    }

    $cargoTargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoRoot "target" }
    $buildDir = Join-Path $cargoTargetDir "$Target\release"

    if (-not $SkipVersionCheck) {
        $verOut = (& (Join-Path $buildDir "tabrele.exe") --version).Trim()
        $expectedVer = "tabrele " + ($Tag -replace '^v', '')
        if ($verOut -ne $expectedVer) {
            throw "Release tag $Tag does not match built version '$verOut' (expected '$expectedVer')."
        }
    }

    $pkgName = "tabrele-${Tag}-${Target}"
    $staging = Join-Path ([System.IO.Path]::GetTempPath()) ("tabrele-stage-" + [Guid]::NewGuid().ToString("N"))
    $pkgDir = Join-Path $staging $pkgName
    New-Item -ItemType Directory -Force -Path $OutDir, (Join-Path $pkgDir "skills\tabrele") | Out-Null

    try {
        foreach ($bin in @("tabrele.exe", "tabreled.exe", "tabrele-mcp.exe")) {
            Copy-Item -Force (Join-Path $buildDir $bin) (Join-Path $pkgDir $bin)
        }
        Copy-Item -Force (Join-Path $RepoRoot "LICENSE") (Join-Path $pkgDir "LICENSE")
        Copy-Item -Force (Join-Path $RepoRoot "NOTICE") (Join-Path $pkgDir "NOTICE")
        Copy-Item -Force (Join-Path $RepoRoot "skills\tabrele\SKILL.md") (Join-Path $pkgDir "skills\tabrele\SKILL.md")

        $zipName = "$pkgName.zip"
        $zipPath = Join-Path $OutDir $zipName
        if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
        Compress-Archive -Path $pkgDir -DestinationPath $zipPath -CompressionLevel Optimal

        $hash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLowerInvariant()
        $sumLine = "$hash  $zipName"
        $sumsPath = Join-Path $OutDir "SHA256SUMS.$Target"
        [IO.File]::WriteAllText($sumsPath, "$sumLine`n", [Text.UTF8Encoding]::new($false))
        Write-Host "Packaged $zipPath"
        Write-Host "SHA256: $sumLine"
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $staging
    }
} finally {
    Pop-Location
}
