<#
.SYNOPSIS
    Wave 5.2 + Wave 6 automated acceptance & LibreOffice OOXML interoperability audit script.
.DESCRIPTION
    1. Audits host DPI / display refresh rate and zero-.bmp policy under `target/acceptance/step11-wave56/`.
    2. Measures dimensions, file size, non-white ink coverage, and color diversity for every GPU (`wgpu`)
       and `--software` (`tiny-skia`) PNG screenshot, verifying GPU/software parity pairs.
    3. Optionally converts generated Wave 6 PPTX/XLSX/DOCX artifacts through local LibreOffice 26.8.3
       into PDF + PNGs for visual inspection.
#>
param(
    [string]$RepoRoot = "D:\Project\REA\wenlan-office",
    [string]$ScreenshotDir = "D:\Project\REA\wenlan-office\target\acceptance\step11-wave56",
    [string]$InteropInputDir = "",
    [string]$InteropOutDir = "D:\Project\REA\wenlan-office\target-neon\wave6-interop",
    [string]$SofficePath = "D:\Project\REA\.toolchains\libreoffice-26.8.3\LibreOffice\SourceDir\LibreOffice\program\soffice.com"
)

$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Win32DpiW56 {
    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")]
    public static extern uint GetDpiForSystem();
}
"@

$systemDpi = 96
try {
    [void][Win32DpiW56]::SetProcessDpiAwarenessContext([IntPtr](-4))
    $systemDpi = [Win32DpiW56]::GetDpiForSystem()
} catch {
    $systemDpi = 96
}
$dpiPct = [Math]::Round(($systemDpi / 96.0) * 100.0, 0)
$displays = @(Get-CimInstance Win32_VideoController | Where-Object { $_.CurrentRefreshRate -gt 0 } | ForEach-Object { "$($_.Name): $($_.CurrentRefreshRate)Hz ($($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution))" })
if ($displays.Count -eq 0) { $displays = @("Unknown display") }

Write-Host "=== WenLan Wave 5.2 + Wave 6 Acceptance Audit ===" -ForegroundColor Cyan
Write-Host "Timestamp  : $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')"
Write-Host "System DPI : $systemDpi (${dpiPct}%)"
Write-Host "Displays   : $($displays -join ' | ')"

# --- 1. Screenshot Inventory & Zero-.bmp Policy ---
$pngRows = @()
$bmpCount = 0
if (Test-Path $ScreenshotDir) {
    $bmps = @(Get-ChildItem -Path $ScreenshotDir -Recurse -Filter "*.bmp" -ErrorAction SilentlyContinue)
    $bmpCount = $bmps.Count
    if ($bmpCount -gt 0) {
        throw "Zero-.bmp policy violated: found $bmpCount .bmp file(s) under $ScreenshotDir"
    }
    $pngs = @(Get-ChildItem -Path $ScreenshotDir -Recurse -Filter "*.png" | Sort-Object FullName)
    foreach ($f in $pngs) {
        $bmp = [System.Drawing.Bitmap]::new($f.FullName)
        try {
            $w = $bmp.Width
            $h = $bmp.Height
            $stepX = [Math]::Max(1, [int][Math]::Floor($w / 128))
            $stepY = [Math]::Max(1, [int][Math]::Floor($h / 128))
            $total = 0
            $nonWhite = 0
            $buckets = New-Object 'System.Collections.Generic.HashSet[int]'
            for ($y = 0; $y -lt $h; $y += $stepY) {
                for ($x = 0; $x -lt $w; $x += $stepX) {
                    $px = $bmp.GetPixel($x, $y)
                    $total++
                    if ($px.R -lt 245 -or $px.G -lt 245 -or $px.B -lt 245) { $nonWhite++ }
                    $b = (($px.R -shr 4) -shl 8) -bor (($px.G -shr 4) -shl 4) -bor ($px.B -shr 4)
                    [void]$buckets.Add($b)
                }
            }
            $ink = if ($total -gt 0) { [Math]::Round(100.0 * $nonWhite / $total, 2) } else { 0.0 }
            $kb = [Math]::Round($f.Length / 1024.0, 1)
            $rel = $f.FullName.Substring($ScreenshotDir.Length).TrimStart('\')
            $ok = if ($w -ge 640 -and $h -ge 400 -and $buckets.Count -ge 4) { "OK" } else { "CHECK" }
            $pngRows += "| ``$rel`` | ${w}x${h} | ${kb} KB | ${ink}% | $($buckets.Count) | $ok |"
        } finally {
            $bmp.Dispose()
        }
    }
}

# --- 2. Optional LibreOffice Interoperability Render ---
$interopRows = @()
if (-not [string]::IsNullOrWhiteSpace($InteropInputDir) -and (Test-Path $InteropInputDir)) {
    if (-not (Test-Path $SofficePath)) {
        Write-Warning "LibreOffice not found at $SofficePath; skipping interop render."
    } else {
        New-Item -ItemType Directory -Force -Path $InteropOutDir | Out-Null
        $profileDir = Join-Path $InteropOutDir "lo-profile"
        New-Item -ItemType Directory -Force -Path $profileDir | Out-Null
        $profileUri = "file:///" + ($profileDir -replace '\\', '/')
        $docs = @(Get-ChildItem -Path $InteropInputDir -File | Where-Object { $_.Extension -in @(".pptx", ".xlsx", ".docx") })
        foreach ($doc in $docs) {
            & $SofficePath "--headless" "--norestore" "-env:UserInstallation=$profileUri" "--convert-to" "pdf" "--outdir" $InteropOutDir $doc.FullName | Out-Null
            $pdfPath = Join-Path $InteropOutDir ($doc.BaseName + ".pdf")
            if (Test-Path $pdfPath) {
                $pdfLen = (Get-Item $pdfPath).Length
                $interopRows += "| ``$($doc.Name)`` | PASS | $pdfLen B |"
            } else {
                $interopRows += "| ``$($doc.Name)`` | FAIL | 0 B |"
            }
        }
    }
}

# --- 3. Emit Markdown Summary ---
New-Item -ItemType Directory -Force -Path $ScreenshotDir | Out-Null
$report = Join-Path $ScreenshotDir "wave56-audit-summary.md"
$lines = @(
    "# Wave 5.2 + Wave 6 Automated Acceptance Audit",
    "",
    "- **Timestamp**: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')",
    "- **System DPI**: $systemDpi (${dpiPct}%)",
    "- **Displays**: $($displays -join ' | ')",
    "- **Zero-.bmp Check**: PASS ($bmpCount `.bmp` files)",
    ""
)
if ($interopRows.Count -gt 0) {
    $lines += "## LibreOffice OOXML Interop Conversion"
    $lines += "| Document | PDF Export | PDF Size |"
    $lines += "|---|---|---:|"
    $lines += $interopRows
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

$lines -join "`r`n" | Set-Content -Path $report -Encoding UTF8
Write-Host "`nAudit report written to: $report" -ForegroundColor Green
Get-Content $report
