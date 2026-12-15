<#
.SYNOPSIS
    Idempotent local installer for TabRele on Windows (ARM64 and x64).
.DESCRIPTION
    Supports installing TabRele binaries (tabrele.exe, tabreled.exe, tabrele-mcp.exe) without
    requiring Rust or a C compiler on end-user machines via:
      -Release <tag>                  Official GitHub Release zip (verified via SHA256SUMS)
      -Archive <path> -Sha256 <hex>   Verified local release zip archive
      -FromSource                     Local cargo release build (requires Rust 1.89+)

    Also supports zero-npm, SHA-256-verified installation of pinned upstream
    anomalyco/browse v0.4.0 (-InstallBrowse), global Agent Skill installation (-InstallSkills),
    and User PATH registration (-AddToPath).
.EXAMPLE
    # End-user precompiled install (no Rust, no compiler, no npm required):
    powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1 -Release v0.1.0-rc.2 -InstallBrowse -InstallSkills -AddToPath
.EXAMPLE
    # Developer source install:
    powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\install.ps1 -FromSource -InstallBrowse -InstallSkills -AddToPath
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
    [switch]$InstallSkills,
    [switch]$AddToPath
)

$ErrorActionPreference = "Stop"

$RepoSlug = "Alpizar28/tabrele"
$BrowseTarballUrl = "https://registry.npmjs.org/@opencode/browse-windows-x64/-/browse-windows-x64-0.4.0.tgz"
$BrowseTarballSha256 = "bdc4059f40b484004d1eddd0a6eb93379ecc8314bfa9ee4fa6b0e20fb1a734ff"

$ScriptDir = if ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir "..") -ErrorAction SilentlyContinue)
if ($RepoRoot) { $RepoRoot = $RepoRoot.Path } else { $RepoRoot = $ScriptDir }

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
$LogsDir = Join-Path $StateDir "logs"

foreach ($d in @($BinDir, $ConfigDir, $DataDir, $StateDir, $LogsDir)) {
    New-Item -ItemType Directory -Force -Path $d | Out-Null
}

function Protect-UserPath([string]$Path, [bool]$IsDir) {
    try {
        $sys32 = Join-Path $env:SystemRoot "System32"
        $whoamiExe = Join-Path $sys32 "whoami.exe"
        $icaclsExe = Join-Path $sys32 "icacls.exe"
        $whoamiOut = & $whoamiExe /user /fo csv /nh 2>$null
        $sid = ($whoamiOut -split ',')[-1].Trim().Trim('"')
        if ($sid -like "S-1-*") {
            $grant = if ($IsDir) { "*${sid}:(OI)(CI)(F)" } else { "*${sid}:(F)" }
            & $icaclsExe $Path /inheritance:r /grant:r $grant /Q | Out-Null
        }
    } catch {
        Write-Warning "Could not tighten ACL on ${Path}: $_"
    }
}

Protect-UserPath -Path $DataDir -IsDir $true
if ($StateDir -ne $DataDir) {
    Protect-UserPath -Path $StateDir -IsDir $true
}

function Copy-BinarySafe([string]$SourcePath, [string]$DestPath) {
    $old = "$DestPath.old"
    if (Test-Path $old) {
        Remove-Item -Force -ErrorAction SilentlyContinue $old
    }
    if (Test-Path $DestPath) {
        $srcHash = (Get-FileHash -Algorithm SHA256 $SourcePath).Hash
        $dstHash = (Get-FileHash -Algorithm SHA256 $DestPath).Hash
        if ($srcHash -eq $dstHash) {
            return
        }
        try {
            Copy-Item -Force $SourcePath $DestPath
        } catch [System.IO.IOException] {
            # Windows locks running executables against overwrite, but allows renaming them aside.
            Move-Item -Force $DestPath $old
            Copy-Item -Force $SourcePath $DestPath
        }
    } else {
        Copy-Item -Force $SourcePath $DestPath
    }
}

function Download-File([string]$Url, [string]$OutFile) {
    $prevProgress = $ProgressPreference
    $ProgressPreference = "SilentlyContinue"
    try {
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $OutFile
    } finally {
        $ProgressPreference = $prevProgress
    }
}

$TmpDirs = New-Object System.Collections.Generic.List[string]
$BundledSkillFile = ""

try {
    function Install-FromZip([string]$ZipPath, [string]$ExpectedHash) {
        $actual = (Get-FileHash -Algorithm SHA256 $ZipPath).Hash.ToLowerInvariant()
        $expected = $ExpectedHash.Trim().ToLowerInvariant()
        if ($actual -ne $expected) {
            throw "SHA-256 mismatch for ${ZipPath}: actual=$actual expected=$expected"
        }

        $tmpExt = Join-Path ([System.IO.Path]::GetTempPath()) ("tabrele-ext-" + [Guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Force -Path $tmpExt | Out-Null
        $TmpDirs.Add($tmpExt) | Out-Null

        Expand-Archive -Path $ZipPath -DestinationPath $tmpExt -Force
        foreach ($bin in @("tabrele.exe", "tabreled.exe", "tabrele-mcp.exe")) {
            $found = Get-ChildItem -Recurse -File -Path $tmpExt -Filter $bin | Select-Object -First 1
            if (-not $found) {
                throw "Binary '$bin' missing from archive $ZipPath"
            }
            Copy-BinarySafe -SourcePath $found.FullName -DestPath (Join-Path $BinDir $bin)
        }

        $skill = Get-ChildItem -Recurse -File -Path $tmpExt -Filter "SKILL.md" | Select-Object -First 1
        if ($skill) {
            $script:BundledSkillFile = $skill.FullName
        }
    }

    if (-not [string]::IsNullOrWhiteSpace($Archive)) {
        if ([string]::IsNullOrWhiteSpace($Sha256)) {
            throw "-Archive requires -Sha256 for verifiable installation"
        }
        Install-FromZip -ZipPath $Archive -ExpectedHash $Sha256
    } elseif (-not [string]::IsNullOrWhiteSpace($Release)) {
        $osArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
        $candidateTargets = switch ($osArch) {
            "Arm64" { @("aarch64-pc-windows-msvc", "aarch64-pc-windows-gnullvm") }
            "X64"   { @("x86_64-pc-windows-msvc", "x86_64-pc-windows-gnullvm") }
            default { throw "Unsupported Windows architecture '$osArch'; use -FromSource instead." }
        }
        if (-not [string]::IsNullOrWhiteSpace($Target)) {
            $candidateTargets = @($Target)
        }

        $tmpDl = Join-Path ([System.IO.Path]::GetTempPath()) ("tabrele-dl-" + [Guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Force -Path $tmpDl | Out-Null
        $TmpDirs.Add($tmpDl) | Out-Null

        $baseUrl = "https://github.com/$RepoSlug/releases/download/$Release"
        $sumsFile = Join-Path $tmpDl "SHA256SUMS"
        Write-Host "Fetching SHA256SUMS for release $Release..."
        Download-File -Url "$baseUrl/SHA256SUMS" -OutFile $sumsFile

        $selectedPkg = ""
        $expectedSum = ""
        $lines = Get-Content $sumsFile
        foreach ($cand in $candidateTargets) {
            $pkg = "tabrele-${Release}-${cand}.zip"
            foreach ($line in $lines) {
                if ($line -match '^\s*([0-9a-fA-F]{64})\s+\*?(.+?)\s*$') {
                    if ($Matches[2] -eq $pkg) {
                        $selectedPkg = $pkg
                        $expectedSum = $Matches[1].ToLowerInvariant()
                        break
                    }
                }
            }
            if ($selectedPkg) { break }
        }

        if (-not $selectedPkg) {
            throw "No prebuilt Windows archive matching ($($candidateTargets -join ', ')) found in $Release SHA256SUMS."
        }

        $zipDst = Join-Path $tmpDl $selectedPkg
        Write-Host "Downloading $selectedPkg..."
        Download-File -Url "$baseUrl/$selectedPkg" -OutFile $zipDst
        Install-FromZip -ZipPath $zipDst -ExpectedHash $expectedSum
    } else {
        $CargoToml = Join-Path $RepoRoot "Cargo.toml"
        if (-not (Test-Path $CargoToml)) {
            throw "Cargo.toml not found at $CargoToml. Pass -Release <tag> or -Archive <path> -Sha256 <hex>."
        }

        $cargoArgs = @("build", "--release", "--manifest-path", $CargoToml, "-p", "tabrele-cli", "-p", "tabrele-daemon", "-p", "tabrele-mcp")
        if (-not [string]::IsNullOrWhiteSpace($Target)) {
            $cargoArgs += @("--target", $Target)
        }

        Write-Host "Building TabRele release binaries from source..."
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
            Copy-BinarySafe -SourcePath $src -DestPath (Join-Path $BinDir $bin)
        }
    }

    if ($InstallBrowse) {
        $browseDst = Join-Path $BinDir "browse.exe"
        Write-Host "Installing pinned upstream anomalyco/browse v0.4.0 (SHA-256 verified, no npm required)..."
        $tmpBrowse = Join-Path ([System.IO.Path]::GetTempPath()) ("tabrele-browse-" + [Guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Force -Path $tmpBrowse | Out-Null
        $TmpDirs.Add($tmpBrowse) | Out-Null

        $tgz = Join-Path $tmpBrowse "browse-windows-x64-0.4.0.tgz"
        Download-File -Url $BrowseTarballUrl -OutFile $tgz
        $actualBrowseHash = (Get-FileHash -Algorithm SHA256 $tgz).Hash.ToLowerInvariant()
        if ($actualBrowseHash -ne $BrowseTarballSha256) {
            throw "SHA-256 mismatch for browse-windows-x64-0.4.0.tgz: actual=$actualBrowseHash expected=$BrowseTarballSha256"
        }
        $tarExe = Join-Path (Join-Path $env:SystemRoot "System32") "tar.exe"
        & $tarExe -xzf $tgz -C $tmpBrowse
        if ($LASTEXITCODE -ne 0) {
            throw "tar.exe extraction failed for browse-windows-x64-0.4.0.tgz"
        }
        $extractedBin = Join-Path $tmpBrowse "package\bin\browse.exe"
        Copy-BinarySafe -SourcePath $extractedBin -DestPath $browseDst
        $ver = (& $browseDst --version 2>&1 | Select-Object -First 1)
        Write-Host "Installed browse.exe ($ver) to $browseDst"
    }

    $ConfigPath = Join-Path $ConfigDir "tabrele.toml"
    $TabreleBin = Join-Path $BinDir "tabrele.exe"
    if (-not (Test-Path $ConfigPath)) {
        & $TabreleBin --config $ConfigPath init | Out-Null
    }

    $SkillSrc = ""
    if (-not [string]::IsNullOrWhiteSpace($BundledSkillFile) -and (Test-Path $BundledSkillFile)) {
        $SkillSrc = $BundledSkillFile
    } elseif (Test-Path (Join-Path $RepoRoot "skills\tabrele\SKILL.md")) {
        $SkillSrc = Join-Path $RepoRoot "skills\tabrele\SKILL.md"
    }

    if ($InstallSkills -and -not [string]::IsNullOrWhiteSpace($SkillSrc)) {
        $homeDir = if ($env:HOME) { $env:HOME } else { $env:USERPROFILE }
        $skillDirs = @(
            (Join-Path $homeDir ".opencode\skills\tabrele"),
            (Join-Path $homeDir ".codex\skills\tabrele"),
            (Join-Path $homeDir ".claude\skills\tabrele"),
            (Join-Path $homeDir ".agents\skills\tabrele")
        )
        foreach ($sd in $skillDirs) {
            New-Item -ItemType Directory -Force -Path $sd | Out-Null
            Copy-Item -Force $SkillSrc (Join-Path $sd "SKILL.md")
        }
        Write-Host "Installed TabRele Agent Skill to OpenCode, Codex, Claude Code, and Agents skill dirs."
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
} finally {
    foreach ($d in $TmpDirs) {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $d
    }
}
