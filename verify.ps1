$ErrorActionPreference = 'Stop'

# ---------------------------------------------------------------------------
# Resolve the two external tools the desktop tests need.
#
# Both are resolved by capability, not by name on PATH. Doing it by name is how
# "the tests cannot run here" gets said wrongly: Playwright ships an
# ffmpeg-win64.exe that has no libx264, and a machine can have a dozen other
# ffmpeg builds that do.
# ---------------------------------------------------------------------------

function Test-Libx264([string] $exe) {
    # -encoders exits 0 even when the codec is absent, so the exit code proves
    # nothing. The only signal is whether libx264 shows up in the list.
    $out = & $exe -hide_banner -encoders 2>$null
    return [bool]($out | Select-String -SimpleMatch 'libx264' -Quiet)
}

function Resolve-Python {
    # Needs playwright, numpy, opencv-python, cryptography. `python` on PATH is
    # not necessarily the one that has them.
    $candidates = @()
    if ($env:UZ_PYTHON) { $candidates += $env:UZ_PYTHON }
    $candidates += (Get-Command python -ErrorAction SilentlyContinue).Source
    $candidates += "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
    $candidates += "$env:LOCALAPPDATA\Programs\Python\Python312\python.exe"
    foreach ($p in ($candidates | Where-Object { $_ })) {
        if (-not (Test-Path -LiteralPath $p)) { continue }
        & $p -c 'import playwright, numpy, cv2, cryptography' 2>$null
        if ($LASTEXITCODE -eq 0) { return $p }
    }
    throw 'No python with playwright/numpy/opencv-python/cryptography. Set UZ_PYTHON.'
}

function Resolve-Ffmpeg {
    # Needs libx264: the fixtures are fMP4/H.264 built with -c:v libx264.
    if ($env:UZ_FFMPEG) {
        if (-not (Test-Path -LiteralPath $env:UZ_FFMPEG)) {
            throw "UZ_FFMPEG=$env:UZ_FFMPEG does not exist."
        }
        if (-not (Test-Libx264 $env:UZ_FFMPEG)) {
            throw "UZ_FFMPEG=$env:UZ_FFMPEG has no libx264."
        }
        return $env:UZ_FFMPEG
    }
    $candidates = @(
        'D:\Program Files\loomy\resources\ffmpeg-static\ffmpeg.exe'
        'F:\AI\workbuddy\M73\_ui_test\package\ffmpeg.exe'
        (Get-Command ffmpeg -ErrorAction SilentlyContinue).Source
    )
    foreach ($f in ($candidates | Where-Object { $_ })) {
        if (-not (Test-Path -LiteralPath $f)) { continue }
        if (Test-Libx264 $f) { return $f }
    }
    throw 'No ffmpeg with libx264. Set UZ_FFMPEG.'
}

function Check([string] $program, [string[]] $options) {
    # Windows PowerShell 5.1 turns a native command's stderr into a terminating
    # error while $ErrorActionPreference is 'Stop'. cargo writes its build
    # progress to stderr, so every compile would abort the script even on a
    # successful build. Drop to 'Continue' for the call and judge by exit code.
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $program @options 2>&1 | ForEach-Object { Write-Host $_ }
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prev
    }
    if ($code -ne 0) {
        throw "$program $($options -join ' ') failed ($code)"
    }
}

Push-Location $PSScriptRoot
try {
    $python = Resolve-Python
    $ffmpeg = Resolve-Ffmpeg
    $env:UZ_FFMPEG = $ffmpeg
    Write-Host "python: $python"
    Write-Host "ffmpeg: $ffmpeg"

    $jsFiles = Get-ChildItem -LiteralPath 'frontend/js' -Filter '*.js' |
        Where-Object { $_.Name -ne 'hls.min.js' } | Sort-Object Name
    foreach ($file in $jsFiles) {
        Check 'node' @('--check', "frontend/js/$($file.Name)")
    }
    Check 'cargo' @('test','--offline','--locked')
    Check $python @('-B','tests/ux_flow.py')
    Check 'cargo' @('build','--release','--offline','--locked','--bin','uzlite')
    Check $python @('-B','tests/desktop_smoke.py')
    Check $python @('-B','tests/preload_smoke.py')
    Check $python @('-B','tests/seg_e2e.py')
    # cat_e2e.py is deliberately not here: it hits live source sites and will
    # 429 or change shape independently of this code. Run it by hand.
    Get-FileHash -LiteralPath './target/release/uzlite.exe'
} finally {
    Pop-Location
}
