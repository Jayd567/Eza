# Checks the level editor in a real window, in both the 2D and the 3D view.
#
#   powershell -ExecutionPolicy Bypass -File tests\editor_check.ps1 [path\to\eza.exe]
#
# It draws walls, drags them, uses the gizmos, textures walls by dragging, presses every
# toolbar button, undoes and redoes, in both views, works the hierarchy, and compares what
# happened with tests\editor\drive.expected, tree.expected, lamp.expected, floor.expected,
# opening.expected and the rest beside them. Keep the mouse off the editor
# window while it runs: a real mouse over the window takes over from the pretend one.
#
# When the editor changes on purpose, look over the new output it prints and copy it into
# the .expected files.

param([string]$Eza = "target\debug\eza.exe")

# the engine logs to stderr; Windows PowerShell would take that for an error and stop
$ErrorActionPreference = "Continue"
# but a missing file of the check's own is a failure, not a quiet pass
$PSDefaultParameterValues["Get-Content:ErrorAction"] = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not [System.IO.Path]::IsPathRooted($Eza)) { $Eza = Join-Path $root $Eza }
if (-not (Test-Path $Eza)) {
    Write-Host "No $Eza - build it first: cargo build --features engine"
    exit 2
}
$work = Join-Path ([System.IO.Path]::GetTempPath()) ("eza_editor_check_" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $work | Out-Null
$failed = $false

try {
    # 1. the clicking test, in both views
    $env:EZA_EDIT_DRIVE = "1"
    $env:EZA_EDIT_SETTINGS = Join-Path $work "settings.json"
    $out = & $Eza edit (Join-Path $work "check.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\drive.expected")
    $diff = Compare-Object $expected $out
    if ($diff) {
        $failed = $true
        Write-Host "Clicking in both views: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Clicking in both views: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 2. the level the clicking left behind opens again the same (undo history and unsaved work)
    $env:EZA_EDIT_DRIVE = "report"
    $report = & $Eza edit (Join-Path $work "check.level") 2>$null | Where-Object { $_ -match "^(opened|after one undo)" }
    Remove-Item Env:EZA_EDIT_DRIVE
    if (($report -join "`n") -match "opened: walls 4 undo \d+ redo 0 unsaved true") {
        Write-Host "Reopening with unsaved work: ok" -ForegroundColor Green
    } else {
        $failed = $true
        Write-Host "Reopening with unsaved work: DIFFERENT" -ForegroundColor Red
        $report | ForEach-Object { Write-Host "  $_" }
    }

    # 3. the hierarchy: picking a wall in it, closing a folder, following a wall picked in the
    #    view, and double-clicking a wall to bring it into view
    Copy-Item (Join-Path $root "examples\maps\house.level") (Join-Path $work "house.level")
    $env:EZA_EDIT_DRIVE = "tree"
    $tree = & $Eza edit (Join-Path $work "house.level") 2>$null | Where-Object { $_ }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\tree.expected")
    $diff = Compare-Object $expected $tree
    if ($diff) {
        $failed = $true
        Write-Host "Hierarchy: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Hierarchy: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 4. lamps: placing one, changing it in the panel, dragging it, undoing, deleting it
    New-Item -ItemType Directory -Force (Join-Path $work "lamp") | Out-Null
    Copy-Item (Join-Path $root "examples\maps\house.level") (Join-Path $work "lamp\house.level")
    $env:EZA_EDIT_DRIVE = "lamp"
    $lamp = & $Eza edit (Join-Path $work "lamp\house.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\lamp.expected")
    $diff = Compare-Object $expected $lamp
    if ($diff) {
        $failed = $true
        Write-Host "Lamps: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Lamps: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 5. floors and ceilings: filling a room, changing a ceiling, drawing one, undoing, deleting
    New-Item -ItemType Directory -Force (Join-Path $work "floor") | Out-Null
    Copy-Item (Join-Path $root "examples\maps\house.level") (Join-Path $work "floor\house.level")
    $env:EZA_EDIT_DRIVE = "floor"
    $floor = & $Eza edit (Join-Path $work "floor\house.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\floor.expected")
    $diff = Compare-Object $expected $floor
    if ($diff) {
        $failed = $true
        Write-Host "Floors: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Floors: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 6. doors and windows: cutting them into walls, changing one, sliding it, undoing, deleting
    New-Item -ItemType Directory -Force (Join-Path $work "opening") | Out-Null
    Copy-Item (Join-Path $root "examples\maps\house.level") (Join-Path $work "opening\house.level")
    $env:EZA_EDIT_DRIVE = "opening"
    $opening = & $Eza edit (Join-Path $work "opening\house.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\opening.expected")
    $diff = Compare-Object $expected $opening
    if ($diff) {
        $failed = $true
        Write-Host "Doors and windows: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Doors and windows: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 7. hotspots: marking them on a texture in its panel, picking one and taking it away
    Copy-Item -Recurse (Join-Path $PSScriptRoot "editor\trim") (Join-Path $work "trim")
    $env:EZA_EDIT_DRIVE = "hotspot"
    $hotspot = & $Eza edit (Join-Path $work "trim\trim.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\hotspot.expected")
    $diff = Compare-Object $expected $hotspot
    if ($diff) {
        $failed = $true
        Write-Host "Hotspots: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Hotspots: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 8. the knife: cutting shapes through walls with lines, a lasso round a corner and presets
    Copy-Item -Recurse (Join-Path $PSScriptRoot "editor\knife") (Join-Path $work "knife")
    $env:EZA_EDIT_DRIVE = "knife"
    $knife = & $Eza edit (Join-Path $work "knife\knife.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\knife.expected")
    $diff = Compare-Object $expected $knife
    if ($diff) {
        $failed = $true
        Write-Host "Knife: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Knife: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 9. the texture drawer: a new drawing drawn with strokes, rigid lines, a mirror, fill and the
    #    color picker, layers named and undone, kept as a texture and opened again with its layers
    New-Item -ItemType Directory -Force (Join-Path $work "drawer") | Out-Null
    $env:EZA_EDIT_DRIVE = "drawer"
    $drawer = & $Eza edit (Join-Path $work "drawer\draw.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\drawer.expected")
    $diff = Compare-Object $expected $drawer
    if ($diff) {
        $failed = $true
        Write-Host "Texture drawer: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Texture drawer: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 10. tiles: rooms and a hallway painted and rubbed out, the starter tileset opened, changed
    #     and its tiles built again, a new tileset made and painted with, all saved
    New-Item -ItemType Directory -Force (Join-Path $work "tiles") | Out-Null
    $env:EZA_EDIT_DRIVE = "tiles"
    $tiles = & $Eza edit (Join-Path $work "tiles\map.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\tiles.expected")
    $diff = Compare-Object $expected $tiles
    if ($diff) {
        $failed = $true
        Write-Host "Tiles: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Tiles: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 11. terrain: a size and shape picked from their lists, a hill raised holding the button,
    #     lowered with Ctrl and smoothed with Shift, undone and redone, shown both ways, saved
    New-Item -ItemType Directory -Force (Join-Path $work "terrain") | Out-Null
    $env:EZA_EDIT_DRIVE = "terrain"
    $terrain = & $Eza edit (Join-Path $work "terrain\map.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" } | ForEach-Object { $_ -replace "Saved .*map\.level", "Saved map.level" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\terrain.expected")
    $diff = Compare-Object $expected $terrain
    if ($diff) {
        $failed = $true
        Write-Host "Terrain: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Terrain: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 12. the modeler: clay built up mirrored, dug with Ctrl, a spike pulled out with new
    #     triangles, a mask holding clay still, undo and redo, color, depth and roughness painted
    #     on, a material saved and picked again, paint picked off the model with Alt, a second
    #     model, kept on Done
    New-Item -ItemType Directory -Force (Join-Path $work "model") | Out-Null
    $env:EZA_EDIT_DRIVE = "model"
    $model = & $Eza edit (Join-Path $work "model\map.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\model.expected")
    $diff = Compare-Object $expected $model
    if ($diff) {
        $failed = $true
        Write-Host "Modeler: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Modeler: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 13. the hair tool: a head of fine hairs that hangs, swings when the head is shaken or
    #     dragged, coily hair with its own rows, undo, wind, a color preset, melanin and redness,
    #     a dye picked with the picker, oiliness and wear, tubes for the hair in focus close up
    #     and none far off, a second hair, kept on Done
    New-Item -ItemType Directory -Force (Join-Path $work "hair") | Out-Null
    $env:EZA_EDIT_DRIVE = "hair"
    $hair = & $Eza edit (Join-Path $work "hair\map.level") 2>$null | Where-Object { $_ -and $_ -notmatch "^You had unsaved" }
    Remove-Item Env:EZA_EDIT_DRIVE
    $expected = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "editor\hair.expected")
    $diff = Compare-Object $expected $hair
    if ($diff) {
        $failed = $true
        Write-Host "Hair: DIFFERENT" -ForegroundColor Red
        $diff | ForEach-Object {
            $side = if ($_.SideIndicator -eq "<=") { "expected" } else { "got     " }
            Write-Host "  $side  $($_.InputObject)"
        }
    } else {
        Write-Host "Hair: same as expected ($($expected.Count) checks)" -ForegroundColor Green
    }

    # 14. flipping between the views over and over doesn't stall
    $env:EZA_EDIT_SHOTS = $work
    $shots = & $Eza edit (Join-Path $root "examples\maps\house.level") 2>$null | Where-Object { $_ -match "^frames in ms" }
    Remove-Item Env:EZA_EDIT_SHOTS
    if ($shots -match "worst after a flip ([\d.]+)" -and [double]$Matches[1] -lt 250) {
        Write-Host "Flipping between views: $shots" -ForegroundColor Green
    } else {
        $failed = $true
        Write-Host "Flipping between views: TOO SLOW or didn't finish: $shots" -ForegroundColor Red
    }
} catch {
    $failed = $true
    Write-Host "The check itself went wrong: $_" -ForegroundColor Red
} finally {
    Remove-Item Env:EZA_EDIT_SETTINGS -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}

if ($failed) { exit 1 }
Write-Host "The editor works in both views."
exit 0
