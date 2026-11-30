#Requires -Version 5.1
<#
.SYNOPSIS
    Package WenLan Office (文澜办公) as a self-contained Windows x64 portable ZIP with SHA-256 manifest.
.EXAMPLE
    .\packaging\windows\build-portable.ps1 -Version 0.1.0 -SkipBuild
#>
[CmdletBinding()]
param(
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+(?:[-.][A-Za-z0-9.-]+)?$')]
    [string]$Version = "0.1.0",
    [string]$OutputDir = "",
    [string]$BinaryPath = "",
    [string]$LibreOfficeDir = "",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $RepoRoot "target\dist"
}
if ([string]::IsNullOrWhiteSpace($BinaryPath)) {
    $BinaryPath = Join-Path $RepoRoot "target\release\wenlan-app.exe"
}

if (-not $SkipBuild) {
    Write-Host "[WenLan Portable] Building Release binary (wenlan-app)..." -ForegroundColor Cyan
    Push-Location $RepoRoot
    try {
        cargo build --release --locked --offline -p wenlan-app
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

if (-not (Test-Path -LiteralPath $BinaryPath)) {
    throw "Release binary not found: $BinaryPath (run without -SkipBuild or pass -BinaryPath)"
}

$IconPath = Join-Path $PSScriptRoot "wenlan.ico"
if (-not (Test-Path -LiteralPath $IconPath)) {
    throw "Application icon not found: $IconPath"
}

New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

$BundleName = "wenlan-office-$Version-windows-x64-portable"
$OutputDir = (Resolve-Path -LiteralPath $OutputDir).Path
$StageRoot = Join-Path $OutputDir ([Guid]::NewGuid().ToString("N"))
$StageDir = Join-Path $StageRoot $BundleName
$ZipPath = Join-Path $OutputDir "$BundleName.zip"
$HashPath = Join-Path $OutputDir "$BundleName.sha256.txt"

try {
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $StageDir "portable-data") | Out-Null

    Copy-Item -LiteralPath $BinaryPath -Destination (Join-Path $StageDir "wenlan-app.exe")
    Copy-Item -LiteralPath $IconPath -Destination (Join-Path $StageDir "wenlan.ico")

    $ReadmeLines = @(
        "文澜办公 WenLan Office v$Version (Windows x64 Portable)"
        "================================================================"
        ""
        "启动方式："
        "  1. 双击 wenlan-app.exe 直接启动（默认 GPU 渲染，兼容 DirectX 12 / Vulkan）。"
        "  2. 若目标机器无独立/现代显卡驱动，可运行 wenlan-software.cmd 强制软渲染模式。"
        ""
        "便携模式说明："
        "  - 同级 portable-data 目录用于存放本地设置、历史快照与临时缓存。"
        "  - 如需旧版 .doc / .xls / .ppt 二进制格式自动转换，可将绿色版 LibreOffice"
        "    放置于 LibreOffice\ 目录，或在系统中设置 WENLAN_LIBREOFFICE 环境变量。"
        ""
        "项目主页：https://github.com/ZhaoZan010903/wenlan-office"
    )
    Set-Content -LiteralPath (Join-Path $StageDir "README-PORTABLE.txt") -Value $ReadmeLines -Encoding UTF8

    $SoftwareLauncher = @(
        "@echo off"
        "setlocal"
        "start `"`" `"%~dp0wenlan-app.exe`" --software %*"
    )
    Set-Content -LiteralPath (Join-Path $StageDir "wenlan-software.cmd") -Value $SoftwareLauncher -Encoding ASCII

    if (-not [string]::IsNullOrWhiteSpace($LibreOfficeDir)) {
        if (-not (Test-Path -LiteralPath $LibreOfficeDir)) {
            throw "Specified LibreOfficeDir does not exist: $LibreOfficeDir"
        }
        $ToolsLo = Join-Path $StageDir "LibreOffice"
        New-Item -ItemType Directory -Force -Path $ToolsLo | Out-Null
        Copy-Item -Recurse -Force -Path (Join-Path $LibreOfficeDir "*") -Destination $ToolsLo
        Write-Host "[WenLan Portable] Bundled optional portable LibreOffice from $LibreOfficeDir" -ForegroundColor DarkCyan
    }

    Write-Host "[WenLan Portable] Compressing $ZipPath ..." -ForegroundColor Cyan
    Compress-Archive -LiteralPath $StageDir -DestinationPath $ZipPath -CompressionLevel Optimal -Force

    $ExeHash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $StageDir "wenlan-app.exe")).Hash.ToLowerInvariant()
    $ZipHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $ZipPath).Hash.ToLowerInvariant()
    $ZipSize = (Get-Item -LiteralPath $ZipPath).Length

    $Manifest = @(
        "$ZipHash  $BundleName.zip"
        "$ExeHash  $BundleName/wenlan-app.exe"
    )
    Set-Content -LiteralPath $HashPath -Value $Manifest -Encoding ASCII
} finally {
    if (Test-Path -LiteralPath $StageRoot) {
        $resolved = (Resolve-Path -LiteralPath $StageRoot).Path
        if ([IO.Path]::GetDirectoryName($resolved) -ne $OutputDir -or [IO.Path]::GetFileName($resolved) -notmatch '^[0-9a-f]{32}$') {
            throw "Unexpected temporary package directory: $resolved"
        }
        Remove-Item -Recurse -Force -LiteralPath $resolved
    }
}

Write-Host "[WenLan Portable] Done!" -ForegroundColor Green
Write-Host "  ZIP    : $ZipPath ($ZipSize bytes)"
Write-Host "  SHA256 : $ZipHash"
Write-Host "  Verify : $HashPath"
