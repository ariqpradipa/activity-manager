<#
.SYNOPSIS
    Package Activity Manager for Windows (x86_64 or arm64) into a clean portable .zip archive.
.EXAMPLE
    .\scripts\package-windows.ps1 -Target x86_64-pc-windows-msvc -Arch x86_64 -Version 1.0.0 -OutDir dist
#>
[CmdletBinding()]
param(
    [string]$Target = "",
    [string]$Arch = "",
    [string]$Version = "",
    [string]$OutDir = "dist",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path

if ([string]::IsNullOrWhiteSpace($Version)) {
    $CargoToml = Get-Content (Join-Path $RootDir "Cargo.toml") -Raw
    if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw "Could not determine version from Cargo.toml"
    }
}
$Version = $Version.TrimStart("v")

if ([string]::IsNullOrWhiteSpace($Arch)) {
    if ($Target -like "aarch64*") {
        $Arch = "arm64"
    } else {
        $Arch = "x86_64"
    }
}

if (-not $SkipBuild) {
    if ([string]::IsNullOrWhiteSpace($Target)) {
        cargo build --release --locked --manifest-path (Join-Path $RootDir "Cargo.toml")
    } else {
        cargo build --release --locked --target $Target --manifest-path (Join-Path $RootDir "Cargo.toml")
    }
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }
}

$BinPath = if ([string]::IsNullOrWhiteSpace($Target)) {
    Join-Path $RootDir "target\release\activity-manager.exe"
} else {
    Join-Path $RootDir "target\$Target\release\activity-manager.exe"
}

if (-not (Test-Path $BinPath)) {
    throw "Expected binary not found: $BinPath"
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$PkgName = "Activity-Manager-$Version-windows-$Arch"
$StageRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("am-stage-" + [System.Guid]::NewGuid().ToString("N"))
$StageDir = Join-Path $StageRoot $PkgName

try {
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
    Copy-Item $BinPath (Join-Path $StageDir "Activity Manager.exe")
    Copy-Item (Join-Path $RootDir "assets\ActivityManager.ico") (Join-Path $StageDir "ActivityManager.ico")
    Copy-Item (Join-Path $RootDir "README.md") (Join-Path $StageDir "README.md")
    Copy-Item (Join-Path $RootDir "LICENSE") (Join-Path $StageDir "LICENSE")

    $ZipPath = Join-Path $OutDir "$PkgName.zip"
    if (Test-Path $ZipPath) {
        Remove-Item $ZipPath -Force
    }
    Compress-Archive -Path $StageDir -DestinationPath $ZipPath -CompressionLevel Optimal
    Write-Host "Built Windows archive: $ZipPath"
} finally {
    if (Test-Path $StageRoot) {
        Remove-Item $StageRoot -Recurse -Force
    }
}
