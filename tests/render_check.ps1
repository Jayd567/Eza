# Checks how games look and how fast they draw, at each quality.
#
#   powershell -ExecutionPolicy Bypass -File tests\render_check.ps1 [path\to\eza.exe] [-Seconds 5] [-Remake]
#
# For each scene it takes a picture at low, medium and high quality (and ray-traced, on a card that
# can trace light) and compares it with the one taken
# last time on this computer, in tests\render\local (graphics cards draw a little differently,
# so pictures aren't shared). The first run, or -Remake after a change on purpose, keeps the new
# pictures as the ones to match. Then each scene is played as fast as it'll go for a few seconds
# and its frame times are printed, to compare by hand with earlier runs.

param([string]$Eza = "target\debug\eza.exe", [int]$Seconds = 5, [switch]$Remake)

# the engine logs to stderr; Windows PowerShell would take that for an error and stop
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
if (-not [System.IO.Path]::IsPathRooted($Eza)) { $Eza = Join-Path $root $Eza }
if (-not (Test-Path $Eza)) {
    Write-Host "No $Eza - build it first: cargo build --features engine"
    exit 2
}
$scenes = @(
    (Join-Path $PSScriptRoot "render\room.eza"),
    (Join-Path $PSScriptRoot "render\dusk.eza"),
    (Join-Path $PSScriptRoot "render\sunset.eza"),
    (Join-Path $PSScriptRoot "render\window.eza"),
    (Join-Path $root "examples\walk_level.eza")
)
$keep = Join-Path $PSScriptRoot "render\local"
New-Item -ItemType Directory -Force $keep | Out-Null
$work = Join-Path ([System.IO.Path]::GetTempPath()) ("eza_render_check_" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $work | Out-Null
$failed = $false

function Clear-Env {
    foreach ($v in "EZA_SCREENSHOT", "EZA_SCREENSHOT_EXPECT", "EZA_SCREENSHOT_FRAME", "EZA_QUALITY", "EZA_BENCH", "EZA_EFFECTS_OFF") {
        Remove-Item "Env:$v" -ErrorAction SilentlyContinue
    }
}

try {
    $env:EZA_NO_RELOAD = "1"
    # whether this card can trace light, from what a game says about it
    Clear-Env
    $env:EZA_BENCH = "1"
    $traces = [bool](& $Eza $scenes[0] 2>$null | Where-Object { $_ -match "^card: .*ray tracing yes" })
    $qualities = @("low", "medium", "high")
    if ($traces) { $qualities += "raytraced" } else { Write-Host "This card can't trace light: ray-traced pictures skipped" }
    foreach ($scene in $scenes) {
        $name = [System.IO.Path]::GetFileNameWithoutExtension($scene)
        foreach ($quality in $qualities) {
            Clear-Env
            # traced light settles over a few frames and the picture's brightness adapts to it,
            # which takes a second or two
            if ($quality -eq "raytraced") { $env:EZA_SCREENSHOT_FRAME = "1000" }
            $shot = Join-Path $work "$name-$quality.png"
            $match = Join-Path $keep "$name-$quality.png"
            $env:EZA_SCREENSHOT = $shot
            $env:EZA_QUALITY = $quality
            if ((Test-Path $match) -and -not $Remake) { $env:EZA_SCREENSHOT_EXPECT = $match }
            $out = & $Eza $scene 2>$null
            $code = $LASTEXITCODE
            $said = $out | Where-Object { $_ -match "^looks " }
            if (-not (Test-Path $shot)) {
                $failed = $true
                Write-Host "$name at $quality quality: no picture was taken (exit $code)" -ForegroundColor Red
            } elseif (-not $env:EZA_SCREENSHOT_EXPECT) {
                Copy-Item $shot $match -Force
                Write-Host "$name at $quality quality: kept as the picture to match"
            } elseif ($code -ne 0) {
                $failed = $true
                Copy-Item $shot (Join-Path $keep "$name-$quality.new.png") -Force
                Write-Host "$name at $quality quality: $said" -ForegroundColor Red
                Write-Host "  the new picture is $name-$quality.new.png next to the old one; -Remake keeps it"
            } else {
                Write-Host "$name at $quality quality: $said"
            }
        }
    }
    Write-Host ""
    $benched = @("")
    if ($traces) { $benched += "raytraced" }
    foreach ($scene in $scenes) {
        $name = [System.IO.Path]::GetFileNameWithoutExtension($scene)
        foreach ($quality in $benched) {
            Clear-Env
            # the quality the card gets by itself, then traced light
            if ($quality) { $env:EZA_QUALITY = $quality }
            $env:EZA_BENCH = "$Seconds"
            $out = & $Eza $scene 2>$null
            Write-Host "$name" -ForegroundColor Cyan
            $out | Where-Object { $_ -match "^(card|quality|scene|\d+ frames)" } | ForEach-Object { Write-Host "  $_" }
        }
    }
} catch {
    $failed = $true
    Write-Host "The check itself went wrong: $_" -ForegroundColor Red
} finally {
    Clear-Env
    Remove-Item Env:EZA_NO_RELOAD -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
if ($failed) { exit 1 }
Write-Host ""
Write-Host "Render check passed."
