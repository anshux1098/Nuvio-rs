<#
.SYNOPSIS
Downloads and verifies Windows ARM64 (0xAA64) libmpv-wrapper.dll and libmpv-2.dll
for Nuvio Desktop packaging and local development.

.PARAMETER CopyToDebug
When specified, also copies both verified DLLs into target\debug\ for `cargo run` / `tauri dev`.
#>
[CmdletBinding()]
param(
    [switch]$CopyToDebug
)

$ErrorActionPreference = "Stop"

function Test-Arm64PeBinary {
    param([Parameter(Mandatory = $true)][string]$Path)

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
        if ($machine -ne 0xAA64) {
            throw "Expected Windows ARM64 PE machine 0xAA64 in $Path, got 0x$($machine.ToString('X4'))"
        }
        return $machine
    } finally {
        $fs.Dispose()
    }
}

$RepoRoot = Split-Path -Parent $PSScriptRoot
$ResourcesMpvDir = Join-Path $RepoRoot "apps\nuvio-tauri\src-tauri\resources\mpv"
$DebugDir = Join-Path $RepoRoot "target\debug"
$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("nuvio-fetch-mpv-" + [Guid]::NewGuid().ToString("N"))

New-Item -ItemType Directory -Force -Path $ResourcesMpvDir | Out-Null
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

$Headers = @{
    "User-Agent" = "nuvio-rs-fetch-mpv"
    "Accept"     = "application/vnd.github+json"
}

try {
    Write-Host "Querying latest nini22P/libmpv-wrapper release..."
    $wrapperRelease = Invoke-RestMethod -Uri "https://api.github.com/repos/nini22P/libmpv-wrapper/releases/latest" -Headers $Headers
    $wrapperAsset = $wrapperRelease.assets | Where-Object { $_.name -match "windows.*aarch64.*\.zip$" } | Select-Object -First 1
    if (-not $wrapperAsset) {
        throw "Could not find windows-aarch64 zip asset in nini22P/libmpv-wrapper latest release"
    }

    $wrapperZip = Join-Path $TempDir $wrapperAsset.name
    $wrapperExtractDir = Join-Path $TempDir "wrapper"
    Write-Host "Downloading $($wrapperAsset.name)..."
    Invoke-WebRequest -Uri $wrapperAsset.browser_download_url -OutFile $wrapperZip -Headers $Headers
    Expand-Archive -Path $wrapperZip -DestinationPath $wrapperExtractDir -Force

    $wrapperDll = Get-ChildItem -Path $wrapperExtractDir -Recurse -Filter "libmpv-wrapper.dll" | Select-Object -First 1
    if (-not $wrapperDll) {
        throw "libmpv-wrapper.dll not found inside $($wrapperAsset.name)"
    }

    Write-Host "Querying latest shinchiro/mpv-winbuild-cmake release..."
    $mpvRelease = Invoke-RestMethod -Uri "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/latest" -Headers $Headers
    $mpvAsset = $mpvRelease.assets | Where-Object { $_.name -match "^mpv-dev-aarch64-.*\.7z$" } | Select-Object -First 1
    if (-not $mpvAsset) {
        throw "Could not find mpv-dev-aarch64-*.7z asset in shinchiro/mpv-winbuild-cmake latest release"
    }

    $mpvArchive = Join-Path $TempDir $mpvAsset.name
    $mpvExtractDir = Join-Path $TempDir "mpv"
    New-Item -ItemType Directory -Force -Path $mpvExtractDir | Out-Null
    Write-Host "Downloading $($mpvAsset.name)..."
    Invoke-WebRequest -Uri $mpvAsset.browser_download_url -OutFile $mpvArchive -Headers $Headers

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

    $wrapperMachine = Test-Arm64PeBinary -Path $destWrapper
    $mpvMachine = Test-Arm64PeBinary -Path $destMpv

    Write-Host ("Verified ARM64 PE (0x{0:X4}): {1}" -f $wrapperMachine, $destWrapper)
    Write-Host ("Verified ARM64 PE (0x{0:X4}): {1}" -f $mpvMachine, $destMpv)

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
