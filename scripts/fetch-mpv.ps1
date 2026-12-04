<#
.SYNOPSIS
Downloads and verifies Windows ARM64 (0xAA64) or x64 (0x8664) libmpv-wrapper.dll and libmpv-2.dll
for Nuvio Desktop packaging and local development.

.PARAMETER Arch
Target Windows architecture: "arm64" (default on ARM64 hosts) or "x64".

.PARAMETER WrapperTag
Pinned GitHub release tag for nini22P/libmpv-wrapper (ignored when -Latest is specified).

.PARAMETER MpvTag
Pinned GitHub release tag for shinchiro/mpv-winbuild-cmake (ignored when -Latest is specified).

.PARAMETER Latest
Query the latest releases instead of the pinned tags.

.PARAMETER WrapperSha256
Optional expected SHA-256 checksum for the libmpv-wrapper archive.

.PARAMETER MpvSha256
Optional expected SHA-256 checksum for the mpv archive.

.PARAMETER CopyToDebug
When specified, also copies both verified DLLs into target\debug\ for `cargo run` / `tauri dev`.
#>
[CmdletBinding()]
param(
    [ValidateSet("arm64", "x64")]
    [string]$Arch = $(if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x64" }),
    [string]$WrapperTag = "v0.1.1",
    [string]$MpvTag = "20261204",
    [switch]$Latest,
    [string]$WrapperSha256 = "",
    [string]$MpvSha256 = "",
    [switch]$CopyToDebug
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$PinnedChecksums = @{
    "v0.1.1:arm64:wrapper"  = "3e8e504dddaadf4464589bafae74175d21ea401adb60ca2e516bb6003e6aa19d"
    "v0.1.1:x64:wrapper"    = "d2ff8b2edcd34d2968e544adaa915e5e5c48eb1a0995945005269c2af119a492"
    "20261204:arm64:mpv"    = "fea8871269b75bb800f195173c20c1058d123719ed09e9e3634596c2835a9715"
    "20261204:x64:mpv"      = "eab23d8f7ccdc68e09c12372338a23fee8e279e6f74ddccc5b449cf2919ad201"
}

function Get-ArchSpec {
    param([Parameter(Mandatory = $true)][string]$TargetArch)

    if ($TargetArch -eq "arm64") {
        return @{
            Arch            = "arm64"
            ExpectedMachine = [uint16]0xAA64
            WrapperRegex    = "windows.*aarch64.*\.zip$"
            MpvRegex        = "^mpv-dev-aarch64-.*\.7z$"
        }
    }

    return @{
        Arch            = "x64"
        ExpectedMachine = [uint16]0x8664
        WrapperRegex    = "windows.*x86_64.*\.zip$"
        MpvRegex        = "^mpv-dev-x86_64-(?!v3).*\.7z$"
    }
}

function Test-PeBinaryArchitecture {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][uint16]$ExpectedMachine
    )

    if (-not (Test-Path -LiteralPath $Path)) {
        throw "DLL not found for PE verification: $Path"
    }

    $fs = [System.IO.File]::OpenRead($Path)
    try {
        $br = New-Object System.IO.BinaryReader($fs)
        $mz = $br.ReadUInt16()
        if ($mz -ne 0x5A4D) {
            throw "Invalid DOS header in $Path (expected 0x5A4D, got 0x$($mz.ToString('X4')))"
        }
        $fs.Seek(0x3C, [System.IO.SeekOrigin]::Begin) | Out-Null
        $peOffset = $br.ReadInt32()
        $fs.Seek($peOffset, [System.IO.SeekOrigin]::Begin) | Out-Null
        $peSig = $br.ReadUInt32()
        if ($peSig -ne 0x00004550) {
            throw "Invalid PE signature in $Path"
        }
        $machine = $br.ReadUInt16()
        if ($machine -ne $ExpectedMachine) {
            throw "Expected PE machine 0x$($ExpectedMachine.ToString('X4')) in $Path, got 0x$($machine.ToString('X4'))"
        }
        return $machine
    } finally {
        $fs.Dispose()
    }
}

function Assert-Sha256Match {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [string]$ExpectedSha256
    )

    if ([string]::IsNullOrWhiteSpace($ExpectedSha256)) {
        return
    }
    $cleanExpected = $ExpectedSha256.Trim().ToLowerInvariant()
    if ($cleanExpected.StartsWith("sha256:")) {
        $cleanExpected = $cleanExpected.Substring(7)
    }
    $actual = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $cleanExpected) {
        throw "SHA-256 mismatch for ${Path}: expected $cleanExpected, got $actual"
    }
    Write-Host "Verified SHA-256 ($cleanExpected): $(Split-Path -Leaf $Path)"
}

$Spec = Get-ArchSpec -TargetArch $Arch
$RepoRoot = Split-Path -Parent $PSScriptRoot
$ResourcesMpvDir = Join-Path $RepoRoot "apps\nuvio-tauri\src-tauri\resources\mpv"
$DebugDir = Join-Path $RepoRoot "target\debug"
$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("nuvio-fetch-mpv-" + [Guid]::NewGuid().ToString("N"))

New-Item -ItemType Directory -Force -Path $ResourcesMpvDir | Out-Null
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

$ApiHeaders = @{
    "User-Agent" = "nuvio-rs-fetch-mpv"
    "Accept"     = "application/vnd.github+json"
}
$GitHubToken = if (-not [string]::IsNullOrWhiteSpace($env:GH_TOKEN)) { $env:GH_TOKEN } else { $env:GITHUB_TOKEN }
if (-not [string]::IsNullOrWhiteSpace($GitHubToken)) {
    $ApiHeaders["Authorization"] = "Bearer $GitHubToken"
}
$DownloadHeaders = @{
    "User-Agent" = "nuvio-rs-fetch-mpv"
}

try {
    $wrapperApiUrl = if ($Latest) {
        "https://api.github.com/repos/nini22P/libmpv-wrapper/releases/latest"
    } else {
        "https://api.github.com/repos/nini22P/libmpv-wrapper/releases/tags/$WrapperTag"
    }
    Write-Host "Fetching nini22P/libmpv-wrapper ($($Spec.Arch)) from $wrapperApiUrl..."
    $wrapperRelease = Invoke-RestMethod -Uri $wrapperApiUrl -Headers $ApiHeaders
    $wrapperAsset = $wrapperRelease.assets | Where-Object { $_.name -match $Spec.WrapperRegex } | Select-Object -First 1
    if (-not $wrapperAsset) {
        throw "Could not find wrapper zip matching '$($Spec.WrapperRegex)' in release $($wrapperRelease.tag_name)"
    }

    $expectedWrapperHash = $WrapperSha256
    if ([string]::IsNullOrWhiteSpace($expectedWrapperHash) -and -not $Latest) {
        $expectedWrapperHash = $PinnedChecksums["$($WrapperTag):$($Spec.Arch):wrapper"]
    }
    if ([string]::IsNullOrWhiteSpace($expectedWrapperHash) -and $wrapperAsset.digest) {
        $expectedWrapperHash = $wrapperAsset.digest
    }

    $wrapperZip = Join-Path $TempDir $wrapperAsset.name
    $wrapperExtractDir = Join-Path $TempDir "wrapper"
    Write-Host "Downloading $($wrapperAsset.name)..."
    Invoke-WebRequest -Uri $wrapperAsset.browser_download_url -OutFile $wrapperZip -Headers $DownloadHeaders
    Assert-Sha256Match -Path $wrapperZip -ExpectedSha256 $expectedWrapperHash
    Expand-Archive -Path $wrapperZip -DestinationPath $wrapperExtractDir -Force

    $wrapperDll = Get-ChildItem -Path $wrapperExtractDir -Recurse -Filter "libmpv-wrapper.dll" | Select-Object -First 1
    if (-not $wrapperDll) {
        throw "libmpv-wrapper.dll not found inside $($wrapperAsset.name)"
    }

    $mpvApiUrl = if ($Latest) {
        "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/latest"
    } else {
        "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/tags/$MpvTag"
    }
    Write-Host "Fetching shinchiro/mpv-winbuild-cmake ($($Spec.Arch)) from $mpvApiUrl..."
    $mpvRelease = Invoke-RestMethod -Uri $mpvApiUrl -Headers $ApiHeaders
    $mpvAsset = $mpvRelease.assets | Where-Object { $_.name -match $Spec.MpvRegex } | Select-Object -First 1
    if (-not $mpvAsset) {
        throw "Could not find mpv archive matching '$($Spec.MpvRegex)' in release $($mpvRelease.tag_name)"
    }

    $expectedMpvHash = $MpvSha256
    if ([string]::IsNullOrWhiteSpace($expectedMpvHash) -and -not $Latest) {
        $expectedMpvHash = $PinnedChecksums["$($MpvTag):$($Spec.Arch):mpv"]
    }
    if ([string]::IsNullOrWhiteSpace($expectedMpvHash) -and $mpvAsset.digest) {
        $expectedMpvHash = $mpvAsset.digest
    }

    $mpvArchive = Join-Path $TempDir $mpvAsset.name
    $mpvExtractDir = Join-Path $TempDir "mpv"
    New-Item -ItemType Directory -Force -Path $mpvExtractDir | Out-Null
    Write-Host "Downloading $($mpvAsset.name)..."
    Invoke-WebRequest -Uri $mpvAsset.browser_download_url -OutFile $mpvArchive -Headers $DownloadHeaders
    Assert-Sha256Match -Path $mpvArchive -ExpectedSha256 $expectedMpvHash

    $sevenZip = Get-Command 7z -ErrorAction SilentlyContinue
    if ($sevenZip) {
        & $sevenZip.Source x $mpvArchive "-o$mpvExtractDir" -y | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "7z failed extracting $mpvArchive (exit code $LASTEXITCODE)"
        }
    } else {
        $tarCmd = Get-Command tar.exe -ErrorAction SilentlyContinue
        if (-not $tarCmd) {
            throw "Neither 7z nor tar.exe is available to extract .7z archive: $mpvArchive"
        }
        & $tarCmd.Source -xf $mpvArchive -C $mpvExtractDir
        if ($LASTEXITCODE -ne 0) {
            throw "tar.exe failed extracting $mpvArchive (exit code $LASTEXITCODE). Install 7-Zip to extract .7z archives."
        }
    }

    $mpvDll = Get-ChildItem -Path $mpvExtractDir -Recurse -Include "libmpv-2.dll", "mpv-2.dll" | Select-Object -First 1
    if (-not $mpvDll) {
        throw "libmpv-2.dll not found inside $($mpvAsset.name)"
    }

    $destWrapper = Join-Path $ResourcesMpvDir "libmpv-wrapper.dll"
    $destMpv = Join-Path $ResourcesMpvDir "libmpv-2.dll"

    Copy-Item -LiteralPath $wrapperDll.FullName -Destination $destWrapper -Force
    Copy-Item -LiteralPath $mpvDll.FullName -Destination $destMpv -Force

    $wrapperMachine = Test-PeBinaryArchitecture -Path $destWrapper -ExpectedMachine $Spec.ExpectedMachine
    $mpvMachine = Test-PeBinaryArchitecture -Path $destMpv -ExpectedMachine $Spec.ExpectedMachine

    Write-Host ("Verified $($Spec.Arch.ToUpperInvariant()) PE (0x{0:X4}): {1}" -f $wrapperMachine, $destWrapper)
    Write-Host ("Verified $($Spec.Arch.ToUpperInvariant()) PE (0x{0:X4}): {1}" -f $mpvMachine, $destMpv)

    if ($CopyToDebug) {
        New-Item -ItemType Directory -Force -Path $DebugDir | Out-Null
        Copy-Item -LiteralPath $destWrapper -Destination (Join-Path $DebugDir "libmpv-wrapper.dll") -Force
        Copy-Item -LiteralPath $destMpv -Destination (Join-Path $DebugDir "libmpv-2.dll") -Force
        Write-Host "Copied both DLLs to $DebugDir"
    }
} finally {
    if (Test-Path -LiteralPath $TempDir) {
        Remove-Item -LiteralPath $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
