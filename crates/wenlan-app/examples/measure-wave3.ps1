# Build the Release app and wave3_recalc example, then collect the nine window captures.
param([ValidateRange(1, 100)][int]$Runs = 10)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
$target = (Resolve-Path (Join-Path $repo 'target')).Path
$proof = Join-Path $target 'acceptance/step8b-wave3/verified'
$exe = Join-Path $target 'release/wenlan-app.exe'
$bench = Join-Path $target 'release/examples/wave3_recalc.exe'

function Get-PrivateWorkingSet([int]$ProcessId) {
    foreach ($instance in $category.GetInstanceNames()) {
        if ($instance -notlike 'wenlan-app*') { continue }
        $idCounter = [Diagnostics.PerformanceCounter]::new('Process', 'ID Process', $instance)
        try {
            if ($idCounter.RawValue -ne $ProcessId) { continue }
            $counter = [Diagnostics.PerformanceCounter]::new('Process', 'Working Set - Private', $instance)
            try { return $counter.RawValue } finally { $counter.Dispose() }
        } finally { $idCounter.Dispose() }
    }
    throw "Could not identify the Private Working Set counter for PID $ProcessId"
}

function Get-Quantile($Samples, [double]$Fraction) {
    $sorted = @($Samples | Sort-Object)
    return $sorted[[int][Math]::Ceiling($Fraction * $sorted.Count) - 1]
}

function Measure-Launch([string]$Directory, [string]$Profile) {
    $null = [IO.Directory]::CreateDirectory($Directory)
    $marker = Join-Path $Directory '01-file-center.json'
    $arguments = '--measure-step6 "{0}" --profile "{1}" --capture-hold-ms 3500' -f $Directory, $Profile
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process -FilePath $exe -ArgumentList $arguments -WindowStyle Hidden -PassThru
    try {
        while (![IO.File]::Exists($marker)) {
            if ($process.HasExited -or $clock.Elapsed.TotalSeconds -gt 60) {
                throw "Release launch did not return a window frame ($Directory)"
            }
            Start-Sleep -Milliseconds 5
        }
        $ms = $clock.Elapsed.TotalMilliseconds
        $frame = Get-Content -Encoding UTF8 -Raw $marker | ConvertFrom-Json
        if ($frame.pid -ne $process.Id -or $frame.renderer -ne 'wgpu') { throw 'Frame PID or backend mismatch' }
        Start-Sleep -Milliseconds 1000
        $private = Get-PrivateWorkingSet $process.Id
        if (!$process.WaitForExit(30000) -or $process.ExitCode -ne 0) { throw "Release launch failed ($Directory)" }
        return [pscustomobject]@{
            pid = $frame.pid
            external_ms = $ms
            internal_frame_ms = $frame.observed_frame_ms
            private_working_set_bytes = $private
        }
    } finally {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
}

function Get-LaunchSummary($Samples) {
    return [ordered]@{
        samples = $Samples
        median_ms = Get-Quantile $Samples.external_ms 0.5
        p95_ms = Get-Quantile $Samples.external_ms 0.95
    }
}

$scratch = Join-Path $target ('perf-wave3-' + [Guid]::NewGuid().ToString('N'))
$null = [IO.Directory]::CreateDirectory($scratch)
$previous = @($env:TEMP, $env:TMP, $env:TMPDIR, $env:ICED_BACKEND)
try {
    $env:TEMP = $scratch
    $env:TMP = $scratch
    $env:TMPDIR = $scratch
    $env:ICED_BACKEND = 'wgpu'
    $category = [Diagnostics.PerformanceCounterCategory]::new('Process')
    $null = $category.GetInstanceNames()
    $cold = @(for ($i = 1; $i -le $Runs; $i++) {
        $profile = Join-Path $scratch ("profile-{0:D2}" -f $i)
        Measure-Launch (Join-Path $scratch ("cold-{0:D2}" -f $i)) $profile
    })
    # Every warm process reopens the profile initialized by the last cold process.
    $warm = @(for ($i = 1; $i -le $Runs; $i++) {
        Measure-Launch (Join-Path $scratch ("warm-{0:D2}" -f $i)) $profile
    })
    $memory = @($cold + $warm | ForEach-Object { $_.private_working_set_bytes })
    $recalc = & $bench | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $recalc.rows -ne 100000) { throw 'Sparse benchmark failed' }
    $switch = @(foreach ($name in '02-home-dark-gpu', '03-home-warm-gpu', '04-home-dark-software') {
        $frame = Get-Content -Encoding UTF8 -Raw (Join-Path $proof "$name.json") | ConvertFrom-Json
        if (!($frame.theme_switch_to_captured_frame_ms -gt 0)) { throw "Missing switch timing for $name" }
        [ordered]@{
            screen = $name
            backend = $frame.renderer
            dispatch_ms = $frame.theme_dispatch_ms
            to_observed_frame_ms = $frame.theme_switch_to_captured_frame_ms
        }
    })
    $info = [ordered]@{
        measured_at = (Get-Date).ToUniversalTime().ToString('o')
        executable_sha256 = (Get-FileHash $exe -Algorithm SHA256).Hash
        launch = [ordered]@{
            method = 'GPU; new process per run. Cold initializes an empty profile; warm reopens the last profile. OS file cache retained. Stopwatch from before CreateProcess to the first real window-frame marker. Nearest-rank quantiles.'
            cold = Get-LaunchSummary $cold
            warm = Get-LaunchSummary $warm
        }
        idle_memory = [ordered]@{
            method = 'Windows Process / Working Set - Private matched by PID, one second after first rendered home frame. Includes all cold and warm samples.'
            median_bytes = Get-Quantile $memory 0.5
            p95_bytes = Get-Quantile $memory 0.95
        }
        sparse_recalc = [ordered]@{
            method = 'Release; 100,000 nonempty inputs and four formulas. Full excludes population; incremental includes a single-cell edit and recalc. SUM verified in every run.'
            samples = $recalc
            median_full_ms = Get-Quantile $recalc.full_ms 0.5
            median_incremental_ms = Get-Quantile $recalc.incremental_ms 0.5
        }
        theme_switch = [ordered]@{
            method = 'Dispatch includes preference persistence, titlebar and UI state update; the second timer ends at readback of a real window frame containing the new background.'
            samples = $switch
        }
    }
    $out = Join-Path $proof 'perf.json'
    [IO.File]::WriteAllText($out, ($info | ConvertTo-Json -Depth 8), [Text.UTF8Encoding]::new($false))
    Get-Content -Raw -Encoding UTF8 $out
} finally {
    $env:TEMP, $env:TMP, $env:TMPDIR, $env:ICED_BACKEND = $previous
    $resolved = (Resolve-Path -LiteralPath $scratch).Path
    if ([IO.Path]::GetDirectoryName($resolved) -ne $target -or [IO.Path]::GetFileName($resolved) -notmatch '^perf-wave3-[0-9a-f]{32}$') {
        throw "Unexpected measurement directory: $resolved"
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
