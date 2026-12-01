<#
.SYNOPSIS
    LibreOffice Dirty-Corpus Reference PDF & Visual-Parity QA Harness for WenLan Office (Wave 4).
.DESCRIPTION
    Converts one or more real-world / dirty .docx, .xlsx, .pptx files into reference PDFs using
    the local LibreOffice installation with an isolated temporary user profile on D:, verifies
    clean conversion without errors, and writes a machine-readable JSON manifest for side-by-side
    visual parity inspection alongside WenLan Office exports/screenshots.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string[]]$InputFiles,

    [string]$OutDir = "D:\Project\REA\wenlan-office\target\acceptance\step9-wave4\libreoffice-ref",

    [string]$SofficePath = "D:\Project\REA\.toolchains\libreoffice-26.8.3\LibreOffice\SourceDir\LibreOffice\program\soffice.com",

    [string]$ProfileDir = "D:\Project\REA\.tmp-lo-profile"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if (-not (Test-Path $SofficePath)) {
    throw "LibreOffice binary not found at: $SofficePath"
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path $ProfileDir | Out-Null

$profileUri = "file:///" + ($ProfileDir -replace "\\", "/")
$results = @()

$expandedFiles = @()
foreach ($entry in $InputFiles) {
    foreach ($part in ($entry -split ",")) {
        $trimmed = $part.Trim()
        if ($trimmed) {
            $expandedFiles += $trimmed
        }
    }
}

try {
    foreach ($file in $expandedFiles) {
        $resolved = (Resolve-Path $file).Path
        $leaf = [System.IO.Path]::GetFileNameWithoutExtension($resolved)
        $ext = [System.IO.Path]::GetExtension($resolved).ToLowerInvariant()
        $expectedPdf = Join-Path $OutDir "$leaf.pdf"
        if (Test-Path $expectedPdf) {
            Remove-Item -Force $expectedPdf
        }

        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $loArgs = @(
            "-env:UserInstallation=$profileUri",
            "--headless",
            "--nologo",
            "--nodefault",
            "--nofirststartwizard",
            "--convert-to", "pdf",
            "--outdir", $OutDir,
            $resolved
        )
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        $outputText = (& $SofficePath @loArgs 2>&1 | Out-String).Trim()
        $exitCode = $LASTEXITCODE
        $ErrorActionPreference = $prevEap
        $sw.Stop()

        $ok = ($exitCode -eq 0) -and (Test-Path $expectedPdf)
        $pdfBytes = if ($ok) { (Get-Item $expectedPdf).Length } else { 0 }

        $entry = [ordered]@{
            input      = $resolved
            format     = $ext.TrimStart(".")
            pdf        = $expectedPdf
            exit_code  = $exitCode
            ok         = $ok
            pdf_bytes  = $pdfBytes
            elapsed_ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
        }
        $results += $entry

        if ($ok) {
            Write-Host ("[OK] {0} -> {1} ({2} bytes, {3} ms)" -f $leaf, $expectedPdf, $pdfBytes, $entry.elapsed_ms)
        } else {
            Write-Warning ("[FAIL] {0} (exit={1})" -f $leaf, $exitCode)
        }
    }
}
finally {
    if (Test-Path $ProfileDir) {
        Remove-Item -Recurse -Force $ProfileDir -ErrorAction SilentlyContinue
    }
}

$manifestPath = Join-Path $OutDir "libreoffice-ref-manifest.json"
$results | ConvertTo-Json -Depth 4 | Set-Content -Encoding UTF8 -Path $manifestPath
Write-Host "Manifest written to $manifestPath"

if ($results | Where-Object { -not $_.ok }) {
    exit 1
}
