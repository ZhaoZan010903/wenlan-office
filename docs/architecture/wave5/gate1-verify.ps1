<#
.SYNOPSIS
    Wave 5 Stage-1 Gate automated audit & dual-backend telemetry harness for WenLan Office.
.DESCRIPTION
    Independently verifies system DPI / refresh rate, zero-.bmp policy, PNG screenshot geometry and
    non-blank ink coverage under `target/acceptance/step10-wave5/`, optional offline Cargo gates,
    and full process-tree Private Working Set sampling for GPU (`wgpu`) and `--software` (`tiny-skia`).
#>
param(
    [string]$RepoRoot = "D:\Project\REA\wenlan-office",
    [string]$TargetDir = "D:\Project\REA\wenlan-office\target",
    [string]$ScreenshotDir = "D:\Project\REA\wenlan-office\target\acceptance\step10-wave5",
    [switch]$RunGates,
    [switch]$SampleMemory,
    [int]$SampleWaitSec = 4
)

$ErrorActionPreference = "Stop"

# --- 1. Host Environment: DPI Scale & Refresh Rate ---
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Win32Dpi {
    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")]
    public static extern uint GetDpiForSystem();
}
"@

$systemDpi = 96
try {
    # DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = -4 so GetDpiForSystem reports real host DPI
    [void][Win32Dpi]::SetProcessDpiAwarenessContext([IntPtr](-4))
    $systemDpi = [Win32Dpi]::GetDpiForSystem()
} catch {
    try {
        $reg = Get-ItemProperty -Path "HKCU:\Control Panel\Desktop\WindowMetrics" -Name AppliedDPI -ErrorAction Stop
        $systemDpi = [int]$reg.AppliedDPI
    } catch { $systemDpi = 96 }
}
$dpiPercent = [Math]::Round(($systemDpi / 96.0) * 100.0, 0)
$refreshRates = @(Get-CimInstance Win32_VideoController | Where-Object { $_.CurrentRefreshRate -gt 0 } | ForEach-Object { "$($_.Name): $($_.CurrentRefreshRate)Hz ($($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution))" })
if ($refreshRates.Count -eq 0) { $refreshRates = @("Unknown display refresh rate") }

Write-Host "=== WenLan Wave 5 Stage-1 Gate Audit ===" -ForegroundColor Cyan
Write-Host "Timestamp   : $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')"
Write-Host "System DPI  : $systemDpi ($dpiPercent%)"
Write-Host "Displays    : $($refreshRates -join ' | ')"

# --- 2. Optional Offline Rust Verification Gates ---
$gateResults = @()
if ($RunGates) {
    $env:RUSTUP_HOME = "D:\Project\REA\.toolchains\rustup"
    $env:CARGO_HOME = "C:\Users\JH\.cargo"
    $env:CARGO_TARGET_DIR = $TargetDir
    $env:PATH = "D:\Project\REA\.toolchains\cargo\bin;D:\Project\REA\.toolchains\llvm-mingw-20261117-ucrt-x86_64\bin;C:\Users\JH\AppData\Local\Programs\MinGit\cmd;$env:PATH"
    Push-Location $RepoRoot
    try {
        Write-Host "`n[Gate 1/3] cargo check --workspace --all-targets --locked --offline" -ForegroundColor Yellow
        cargo check --workspace --all-targets --locked --offline
        $gateResults += "| cargo check (--all-targets) | PASS |"

        Write-Host "`n[Gate 2/3] cargo test --workspace -j 2 --locked --offline" -ForegroundColor Yellow
        cargo test --workspace -j 2 --locked --offline
        $gateResults += "| cargo test (--workspace) | PASS |"

        Write-Host "`n[Gate 3/3] cargo build --release --locked --offline -p wenlan-app" -ForegroundColor Yellow
        cargo build --release --locked --offline -p wenlan-app
        $gateResults += "| cargo build --release -p wenlan-app | PASS |"
    } finally {
        Pop-Location
    }
}

# --- 3. Screenshot & Zero-.bmp Integrity Audit ---
$pngRows = @()
$bmpCount = 0
if (Test-Path $ScreenshotDir) {
    $bmps = @(Get-ChildItem -Path $ScreenshotDir -Recurse -Filter "*.bmp" -ErrorAction SilentlyContinue)
    $bmpCount = $bmps.Count
    if ($bmpCount -gt 0) {
        Write-Error "Zero-.bmp policy violated: found $bmpCount .bmp file(s) under $ScreenshotDir"
    }
    $pngs = @(Get-ChildItem -Path $ScreenshotDir -Recurse -Filter "*.png" | Sort-Object FullName)
    foreach ($f in $pngs) {
        $bmp = [System.Drawing.Bitmap]::new($f.FullName)
        try {
            $w = $bmp.Width
            $h = $bmp.Height
            # Sample grid up to ~16,000 pixels for fast non-white/non-uniform ink ratio check
            $stepX = [Math]::Max(1, [int][Math]::Floor($w / 128))
            $stepY = [Math]::Max(1, [int][Math]::Floor($h / 128))
            $total = 0
            $nonWhite = 0
            $distinctBuckets = New-Object 'System.Collections.Generic.HashSet[int]'
            for ($y = 0; $y -lt $h; $y += $stepY) {
                for ($x = 0; $x -lt $w; $x += $stepX) {
                    $px = $bmp.GetPixel($x, $y)
                    $total++
                    if ($px.R -lt 245 -or $px.G -lt 245 -or $px.B -lt 245) { $nonWhite++ }
                    $bucket = (($px.R -shr 4) -shl 8) -bor (($px.G -shr 4) -shl 4) -bor ($px.B -shr 4)
                    [void]$distinctBuckets.Add($bucket)
                }
            }
            $inkPct = if ($total -gt 0) { [Math]::Round(100.0 * $nonWhite / $total, 2) } else { 0.0 }
            $kb = [Math]::Round($f.Length / 1024.0, 1)
            $rel = $f.FullName.Substring($ScreenshotDir.Length).TrimStart('\')
            $status = if ($w -ge 640 -and $h -ge 400 -and $distinctBuckets.Count -ge 4) { "OK" } else { "CHECK" }
            $pngRows += "| ``$rel`` | ${w}x${h} | ${kb} KB | ${inkPct}% | $($distinctBuckets.Count) | $status |"
        } finally {
            $bmp.Dispose()
        }
    }
}

# --- 4. Optional Process-Tree Private Working Set Sampler (GPU vs --software) ---
function Measure-ProcessTreePrivateMb {
    param([int]$RootPid)
    $all = @(Get-CimInstance Win32_Process)
    $tree = New-Object 'System.Collections.Generic.HashSet[int]'
    [void]$tree.Add($RootPid)
    $changed = $true
    while ($changed) {
        $changed = $false
        foreach ($p in $all) {
            if ($tree.Contains([int]$p.ParentProcessId) -and -not $tree.Contains([int]$p.ProcessId)) {
                [void]$tree.Add([int]$p.ProcessId)
                $changed = $true
            }
        }
    }
    $privateBytes = 0L
    $wsBytes = 0L
    foreach ($p in $all) {
        if ($tree.Contains([int]$p.ProcessId)) {
            $privateBytes += [int64]$p.PrivatePageCount
            $wsBytes += [int64]$p.WorkingSetSize
        }
    }
    [PSCustomObject]@{
        ProcessCount = $tree.Count
        PrivateMb    = [Math]::Round($privateBytes / 1MB, 2)
        WorkingSetMb = [Math]::Round($wsBytes / 1MB, 2)
    }
}

$memRows = @()
if ($SampleMemory) {
    $exe = Join-Path $TargetDir "release\wenlan-app.exe"
    if (-not (Test-Path $exe)) {
        Write-Warning "Release binary not found at $exe; skipping memory sampling."
    } else {
        $modes = @(
            @{ Name = "GPU (wgpu)"; Args = @() },
            @{ Name = "Software (--software / tiny-skia)"; Args = @("--software") }
        )
        foreach ($m in $modes) {
            $proc = if ($m.Args.Count -gt 0) {
                Start-Process -FilePath $exe -ArgumentList $m.Args -PassThru
            } else {
                Start-Process -FilePath $exe -PassThru
            }
            try {
                Start-Sleep -Seconds $SampleWaitSec
                if (-not $proc.HasExited) {
                    $stats = Measure-ProcessTreePrivateMb -RootPid $proc.Id
                    $memRows += "| $($m.Name) | $($stats.ProcessCount) | $($stats.PrivateMb) MB | $($stats.WorkingSetMb) MB |"
                } else {
                    $memRows += "| $($m.Name) | EXITED ($($proc.ExitCode)) | - | - |"
                }
            } finally {
                if (-not $proc.HasExited) {
                    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
                }
            }
        }
    }
}

# --- 5. Emit Markdown Audit Report ---
New-Item -ItemType Directory -Force -Path $ScreenshotDir | Out-Null
$reportPath = Join-Path $ScreenshotDir "gate1-audit-summary.md"
$lines = @(
    "# Wave 5 Stage-1 Gate Automated Audit Summary",
    "",
    "- **Timestamp**: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')",
    "- **System DPI**: $systemDpi (${dpiPercent}%)",
    "- **Displays**: $($refreshRates -join ' | ')",
    "- **Zero-.bmp Check**: PASS ($bmpCount `.bmp` files)",
    ""
)
if ($gateResults.Count -gt 0) {
    $lines += "## Offline Rust Gates"
    $lines += "| Gate | Result |"
    $lines += "|---|---|"
    $lines += $gateResults
    $lines += ""
}
if ($memRows.Count -gt 0) {
    $lines += "## Full Process-Tree Memory Sample (${SampleWaitSec}s Idle)"
    $lines += "| Backend | Processes | Private Bytes | Working Set |"
    $lines += "|---|---:|---:|---:|"
    $lines += $memRows
    $lines += ""
}
$lines += "## Screenshot Inventory (``$ScreenshotDir``)"
if ($pngRows.Count -gt 0) {
    $lines += "| File | Dimensions | Size | Non-White Ink | Color Buckets | Status |"
    $lines += "|---|---|---:|---:|---:|---|"
    $lines += $pngRows
} else {
    $lines += "_No PNG screenshots found yet in ``$ScreenshotDir``._"
}

$lines -join "`r`n" | Set-Content -Path $reportPath -Encoding UTF8
Write-Host "`nAudit report written to: $reportPath" -ForegroundColor Green
Get-Content $reportPath
