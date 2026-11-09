# Measures how close each quality's lighting is to the truth.
#
#   powershell -ExecutionPolicy Bypass -File tests\reference_check.ps1 [path\to\eza.exe] [-Remake]
#
# For each scene it makes a reference picture: light traced the slow, thorough way and added up
# over thousands of frames (EZA_QUALITY=reference), kept in tests\render\local since graphics cards
# differ. Then it takes the ray-traced and high quality pictures of the same scene and says how
# close each is to the reference: PSNR (higher is closer; 30 and up is hard to tell apart) and
# SSIM (1 is the same). The scores are kept too, and a later run that comes out clearly worse than
# the kept scores fails, so a change that makes lighting less correct is caught. -Remake makes the
# references again and keeps the new scores.
#
# Needs a card that can trace rays.

param([string]$Eza = "target\debug\eza.exe", [switch]$Remake)

$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
if (-not [System.IO.Path]::IsPathRooted($Eza)) { $Eza = Join-Path $root $Eza }
if (-not (Test-Path $Eza)) {
    Write-Host "No $Eza - build it first: cargo build --features engine"
    exit 2
}
# scenes that hold still: the reference keeps adding up only while nothing moves
$scenes = @("room", "dusk", "sunset", "window")
$qualities = @("raytraced", "high")
# frames to add up for a reference, and to wait before the others' pictures, for the traced light
# to settle and the brightness to adapt
$ReferenceFrames = 4000
$Frames = 1000
# a score this much worse than the kept one fails
$WorsePsnr = 1.0
$WorseSsim = 0.02

$keep = Join-Path $PSScriptRoot "render\local"
New-Item -ItemType Directory -Force $keep | Out-Null
$scoresFile = Join-Path $keep "reference_scores.txt"
$work = Join-Path ([System.IO.Path]::GetTempPath()) ("eza_reference_check_" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $work | Out-Null
$failed = $false

function Clear-Env {
    foreach ($v in "EZA_SCREENSHOT", "EZA_SCREENSHOT_EXPECT", "EZA_SCREENSHOT_REFERENCE", "EZA_SCREENSHOT_FRAME", "EZA_QUALITY", "EZA_BENCH", "EZA_EFFECTS_OFF") {
        Remove-Item "Env:$v" -ErrorAction SilentlyContinue
    }
}

# the scores kept from last time: "scene quality psnr ssim" a line
$kept = @{}
if ((Test-Path $scoresFile) -and -not $Remake) {
    foreach ($line in Get-Content $scoresFile) {
        $p = $line -split " "
        if ($p.Count -eq 4) { $kept["$($p[0]) $($p[1])"] = @([double]$p[2], [double]$p[3]) }
    }
}
$scores = @()

try {
    $env:EZA_NO_RELOAD = "1"
    Clear-Env
    $env:EZA_BENCH = "1"
    $traces = [bool](& $Eza (Join-Path $PSScriptRoot "render\room.eza") 2>$null | Where-Object { $_ -match "^card: .*ray tracing yes" })
    if (-not $traces) {
        Write-Host "This card can't trace rays, so it can't make reference pictures."
        exit 0
    }
    foreach ($name in $scenes) {
        $scene = Join-Path $PSScriptRoot "render\$name.eza"
        $reference = Join-Path $keep "$name-reference.png"
        if ($Remake -or -not (Test-Path $reference)) {
            Clear-Env
            $env:EZA_QUALITY = "reference"
            $env:EZA_SCREENSHOT_FRAME = "$ReferenceFrames"
            $env:EZA_SCREENSHOT = $reference
            & $Eza $scene 2>$null | Out-Null
            if (-not (Test-Path $reference)) {
                $failed = $true
                Write-Host "$name - no reference picture was made" -ForegroundColor Red
                continue
            }
            Write-Host "$name - reference made ($ReferenceFrames frames)"
        }
        foreach ($quality in $qualities) {
            Clear-Env
            $env:EZA_QUALITY = $quality
            $env:EZA_SCREENSHOT_FRAME = "$Frames"
            $env:EZA_SCREENSHOT = Join-Path $work "$name-$quality.png"
            $env:EZA_SCREENSHOT_REFERENCE = $reference
            $said = & $Eza $scene 2>$null | Where-Object { $_ -match "^against the reference: PSNR" }
            if (-not ($said -match "PSNR ([\d.]+) dB, SSIM ([\d.]+)")) {
                $failed = $true
                Write-Host "$name at $quality - not measured" -ForegroundColor Red
                continue
            }
            $psnr = [double]$Matches[1]
            $ssim = [double]$Matches[2]
            $scores += "$name $quality $psnr $ssim"
            $line = "{0,-7} {1,-10} PSNR {2,6:N2} dB   SSIM {3:N4}" -f $name, $quality, $psnr, $ssim
            $was = $kept["$name $quality"]
            if ($was -and (($psnr -lt $was[0] - $WorsePsnr) -or ($ssim -lt $was[1] - $WorseSsim))) {
                $failed = $true
                Write-Host ("$line   WORSE than {0:N2} dB, {1:N4}" -f $was[0], $was[1]) -ForegroundColor Red
            } elseif ($was) {
                Write-Host ("$line   (kept: {0:N2} dB, {1:N4})" -f $was[0], $was[1])
            } else {
                Write-Host $line
            }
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
# scores are only kept the first time and with -Remake, so a slow slide is still measured from
# where it started
if ($Remake -or -not (Test-Path $scoresFile)) {
    $scores | Set-Content -Encoding UTF8 $scoresFile
    Write-Host "Scores kept to compare with next time."
}
Write-Host ""
Write-Host "Reference check passed."
