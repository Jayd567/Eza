# Eza

**A programming language that reads like plain English, for games, apps and everyday tools.**
2D and 3D games, menus, charts, files, the web and small databases are all built in, and so is something most languages don't have: **time travel**. Every change is remembered, so you can rewind your program, or press F1 in a running game and step backwards frame by frame.

## ⬇ Download

### [**Download Eza for Windows**](https://github.com/Jayd567/Eza-Easy-A/releases/latest/download/Eza-Windows.zip)

1. **Unzip** the file anywhere.
2. **Double-click `install.bat`.** (If Windows says "Windows protected your PC", click *More info* → *Run anyway*. That appears because the program isn't signed.)
3. **Open a new terminal** in the unzipped folder and try:
   ```
   eza examples\menu.eza
   ```

That's it: nothing to compile, no other software needed. Works on 64-bit Windows 10 and 11. If you use VS Code, the installer also adds Eza support (colors, hints and error squiggles).

All versions are on the [Releases page](https://github.com/Jayd567/Eza-Easy-A/releases).

## A taste

```eza
data Enemy
    name = ""
    hp = 100

    define take_damage, amount
        change self.hp by -amount

goblin = Enemy(name="Goblin")
goblin.take_damage(30)
print("{goblin.name} has {goblin.hp} hp left")     # Goblin has 70 hp left

scores = [12, 5, 30, 8]
print(scores.filter(s -> s > 10))                  # [12, 30]

rewind goblin by 1 step
print(goblin.hp)                                   # 100 - back in time
```

A coin that disappears when the hero touches it, in a 2D game:

```eza
on hero touches Coin as h, coin
    destroy coin
    change score by 1
```

A window with a working button takes four lines. The text keeps itself up to date:

```eza
clicks = 0
gui window "counter" centered=true gap=12
    text "Clicks: {clicks}" font_size=24
    button "Click me" then change clicks by 1
```

## Learn it

**[EZA_GUIDE.md](EZA_GUIDE.md)** explains the whole language step by step, from your first `print` to 3D worlds. Every feature has a working example in [`examples/`](examples).

| | |
|---|---|
| **Games** | 3D `scene`s and 2D `stage`s with sprites, sprite animations, tilemaps, physics, particles, sound, smooth `tween`s, `spawn`/`destroy` (with `Enemy.all` and `spawn ... into list`), `on hero touches coin`, your own events (`trigger "won"`), and pathfinding around walls |
| **Menus and apps** | `gui` windows with buttons, text boxes, sliders, checkboxes, dropdowns, `style`s and charts |
| **Everyday tools** | files and folders, CSV, JSON, `fetch` from the web, `database`, dates, running other programs, command-line `args` |
| **Terminal tools** | colored `print`, `table(...)`, progress bars, arrow-key menus, and full terminal apps: any `gui` with `terminal=true` |
| **Websites** | `serve` + `page "/hello/{name}" then return ...` for web pages and JSON services |
| **Bigger programs** | functions with default values, classes (`data` with methods, `from`, `super`), `match`, ranges (`1 to 10`), `in`, `x, y = position`, modules (`use "file.eza"`), tests (`eza test`) |
| **Time travel** | `rewind`, `persist` (changes that undo themselves), `mimic` (predict the future), and the F1 debugger |
| **Help with mistakes** | Errors underline the exact spot, show the values involved and **how they got that way** (from the change history), and suggest a fix. Games pause on the frame it went wrong, so you can step back and watch. `eza check` finds mistakes before running, including the wrong kind of value (`score - "5"`, `name.uper()`, `goblin.nmae`) without you ever writing types, and VS Code shows them while you type; `eza explain E003` explains any error |
| **Level editor** | `eza edit` draws walls on a grid and flips instantly to the same level in 3D, where you drag walls taller, thicker or into place. One `level "castle.level"` line puts it in your game. Drag textures onto walls, or Shift-drag to fill a whole room. |
| **Sharing** | `eza build game.eza` makes a `.exe` your friends can run without installing anything |

## Commands

```
eza game.eza          run a script (opens a window if it has a scene, stage or gui)
eza run tool.eza a b  run in the terminal only; a and b reach the script as `args`
eza check game.eza    find mistakes without running
eza test              run the tests in every .eza file in this folder
eza build game.eza    make dist/game/game.exe to share
eza edit castle.level draw a level in the level editor
eza                   type code line by line
```

## Building from source

Only needed if you want to change Eza itself. You need [Rust](https://rustup.rs) (the `x86_64-pc-windows-gnu` toolchain) and [WinLibs MinGW](https://winlibs.com) on your PATH.

```
cargo build --release --features engine
```

While working on Eza itself, leave out `--release`: after the first build, a change rebuilds in about 15 seconds instead of a minute. `cargo test` runs the tests, and `powershell -ExecutionPolicy Bypass -File tests\editor_check.ps1` works the level editor in a real window, in both views, and compares what happens with `tests\editor\drive.expected`. `tests\render_check.ps1` takes pictures of games at low, medium and high quality, compares them with the last ones taken on that computer (kept in `tests\render\local`), and prints how fast each game draws. `EZA_BENCH=10 eza game.eza` plays a game as fast as it'll go for ten seconds and prints the frame times. `EZA_QUALITY=raytraced` lights games and the editor by tracing rays, on a card that can (the render check takes ray-traced pictures too when it can). `testseference_check.ps1` measures how correct the lighting is: it makes a reference picture of each test scene by tracing light the slow, thorough way (`EZA_QUALITY=reference`, thousands of frames added up), scores the ray-traced and high quality pictures against it (PSNR and SSIM, also printed by `EZA_SCREENSHOT_REFERENCE=reference.png`), and fails if a score drops clearly below the one kept from before. Jumps in time (time travel, `rewind`, the editor's undo) throw away what the picture carries over from earlier frames; `EZA_BENCH` says how many times. `EZA_EFFECTS_OFF=ssr,soft,ssao,taa,sky,bloom,restir` turns lighting effects off one by one, to tell which one a problem comes from. F3 in a game or the editor steps through views of what makes up the picture (lighting only, base color, normals, roughness, metal, depth, direct light only, sky light only; Shift+F3 goes back), and `EZA_VIEW=normals` starts in one.

`powershell -ExecutionPolicy Bypass -File package\make-release.ps1` builds Eza and packs `target\Eza-Windows.zip`, the file that goes on the Releases page.

Eza is written in Rust and uses [Bevy](https://bevyengine.org) for windows, graphics and sound. The level editor's icons are from Microsoft's [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons) (MIT licence, see `assets/icons`), and its fonts are [Inter](https://rsms.me/inter/) and [JetBrains Mono](https://www.jetbrains.com/lp/mono/) (SIL Open Font Licence, see `assets/fonts`).

## License

[AGPL](LICENSE)
