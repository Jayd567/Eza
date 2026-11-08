//! Checks that a level will work in a game, and in the folder `eza build` makes from it.
//! The editor can show things the game can't, so this is where the two are held to the same rules.

use crate::level::{Level, Settings};
use crate::texture;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a level would go wrong with in a game. Errors stop `eza build`; warnings don't.
#[derive(Default, Debug)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// Files only the editor uses. They stay out of built games.
pub fn editor_only(name: &str) -> bool {
    name.ends_with(".history") || name.ends_with(".unsaved.level")
}

/// Whether `path` is inside `dir`, going by where they really are on disk.
fn inside(path: &Path, dir: &Path) -> bool {
    match (path.canonicalize(), dir.canonicalize()) {
        (Ok(p), Ok(d)) => p.starts_with(d),
        _ => false,
    }
}

/// Checks the level at `path`. With `game_dir`, also that everything it needs is inside the
/// folder `eza build` copies.
pub fn check_level(path: &Path, game_dir: Option<&Path>) -> Report {
    let mut report = Report::default();
    let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string());
    if let Some(dir) = game_dir {
        if path.exists() && !inside(path, dir) {
            report.errors.push(format!("{} is outside the game's folder, so it won't be in the built game", path.display()));
        }
    }
    let level = match Level::load(path) {
        Ok(l) => l,
        Err(why) => {
            report.errors.push(format!("can't open {}: {}", name, why));
            return report;
        }
    };
    if level.walls.is_empty() {
        report.warnings.push(format!("{} has no walls yet", name));
    }
    // each texture once, with how many walls use it
    let mut used: BTreeMap<&str, usize> = BTreeMap::new();
    for w in level.walls.values() {
        if let Some(s) = &w.surface {
            *used.entry(s.file.as_str()).or_default() += 1;
        }
    }
    for (file, walls) in used {
        let full = texture::full_path(path, file);
        let on = if walls == 1 { "1 wall".to_string() } else { format!("{} walls", walls) };
        let readable = image::ImageReader::open(&full).and_then(|r| r.with_guessed_format()).map_err(|_| "the file isn't there".to_string()).and_then(|r| {
            r.into_dimensions().map_err(|_| "it isn't a picture Eza can read".to_string())
        });
        match readable {
            Err(why) => report.errors.push(format!("{}: the texture {} on {} can't be shown: {}", name, file, on, why)),
            Ok(_) => {
                if let Some(dir) = game_dir.filter(|d| !inside(&full, d)) {
                    report.errors.push(format!("{}: the texture {} on {} is outside {}, so it won't be in the built game", name, file, on, dir.display()));
                }
            }
        }
    }
    // the same problems the editor marks, counted
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for issue in level.check(Settings::default().join_range) {
        *kinds.entry(issue.what).or_default() += 1;
    }
    for (what, count) in kinds {
        report.warnings.push(format!("{}: {} ({} place{}) - `eza edit {}` shows where", name, what, count, if count == 1 { "" } else { "s" }, name));
    }
    report
}

/// The level files a script names, like `level "maps/castle.level"`, found next to the script.
pub fn levels_in_script(script: &Path, source: &str) -> Vec<PathBuf> {
    let dir = script.parent().unwrap_or(Path::new("."));
    let pattern = regex::Regex::new(r#"\blevel\s+"([^"]+\.level)""#).expect("pattern");
    let mut out: Vec<PathBuf> = pattern.captures_iter(source).map(|c| dir.join(&c[1])).collect();
    out.dedup();
    out
}

/// Every level file in a folder and the folders inside it, apart from the editor's own copies.
pub fn levels_in_folder(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !["dist", "target", ".git", "node_modules", ".vscode"].contains(&name.as_str()) {
                levels_in_folder(&p, out);
            }
        } else if name.ends_with(".level") && !editor_only(&name) {
            out.push(p);
        }
    }
}

/// Everything a game made from `script` would go wrong with in its levels: the ones it names,
/// and with `whole_folder` any others in its folder (which `eza build` copies too).
pub fn check_game(script: &Path, source: &str, whole_folder: bool) -> Report {
    let dir = match script.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut levels = levels_in_script(script, source);
    let mut found = vec![];
    if whole_folder {
        levels_in_folder(&dir, &mut found);
    }
    for p in found {
        if !levels.iter().any(|l| same_file(l, &p)) {
            levels.push(p);
        }
    }
    let mut report = Report::default();
    for level in levels {
        if !level.exists() {
            report.errors.push(format!("the script uses {}, which isn't there", level.display()));
            continue;
        }
        let one = check_level(&level, Some(&dir));
        report.errors.extend(one.errors);
        report.warnings.extend(one.warnings);
    }
    report
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{Snap, Surface};

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("eza_export_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn room() -> Level {
        let rules = crate::level::SnapRules { grid: true, connect: true, range: 0.5 };
        let mut l = Level::default();
        let c = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        for i in 0..4 {
            let (a, b) = (l.snap(c[i], rules, &[]), l.snap(c[(i + 1) % 4], rules, &[]));
            l.add_wall(a, b, 3.0, 0.2).unwrap();
        }
        l
    }

    #[test]
    fn a_good_level_passes() {
        let d = folder("good");
        let p = d.join("room.level");
        room().save(&p).unwrap();
        let r = check_level(&p, Some(&d));
        assert!(r.errors.is_empty() && r.warnings.is_empty(), "{:?}", r);
    }

    #[test]
    fn missing_and_broken_textures_are_errors() {
        let d = folder("tex");
        let p = d.join("room.level");
        let mut l = room();
        let ids: Vec<u64> = l.walls.keys().copied().collect();
        l.walls.get_mut(&ids[0]).unwrap().surface = Some(Surface { file: "textures/gone.png".into(), tile: 1.0, fit: false });
        l.walls.get_mut(&ids[1]).unwrap().surface = Some(Surface { file: "textures/bad.png".into(), tile: 1.0, fit: false });
        std::fs::create_dir_all(d.join("textures")).unwrap();
        std::fs::write(d.join("textures/bad.png"), b"not a picture").unwrap();
        l.save(&p).unwrap();
        let r = check_level(&p, Some(&d));
        assert_eq!(r.errors.len(), 2, "{:?}", r);
        assert!(r.errors.iter().any(|e| e.contains("gone.png") && e.contains("isn't there")));
        assert!(r.errors.iter().any(|e| e.contains("bad.png") && e.contains("isn't a picture")));
    }

    #[test]
    fn things_outside_the_game_folder_are_errors() {
        let d = folder("outside");
        let game = d.join("game");
        std::fs::create_dir_all(game.join("maps")).unwrap();
        std::fs::create_dir_all(d.join("textures")).unwrap();
        std::fs::write(d.join("textures/wood.png"), texture::plain_png([120, 80, 40])).unwrap();
        let mut l = room();
        let id = *l.walls.keys().next().unwrap();
        l.walls.get_mut(&id).unwrap().surface = Some(Surface { file: "../../textures/wood.png".into(), tile: 1.0, fit: false });
        // write, not save: save refuses a level like this, but one could still come from elsewhere
        l.write(&game.join("maps/room.level")).unwrap();
        room().save(&d.join("far.level")).unwrap();
        let src = "scene\n    level \"maps/room.level\"\n    level \"../far.level\"\n";
        let r = check_game(&game.join("main.eza"), src, true);
        assert_eq!(r.errors.len(), 2, "{:?}", r);
        assert!(r.errors.iter().any(|e| e.contains("wood.png") && e.contains("outside")));
        assert!(r.errors.iter().any(|e| e.contains("far.level") && e.contains("outside")));
    }

    #[test]
    fn mistakes_are_warnings_and_damage_is_an_error() {
        let d = folder("warn");
        let p = d.join("gap.level");
        let mut l = room();
        let id = *l.walls.keys().next().unwrap();
        l.delete_wall(id);
        l.add_wall(Snap::Free([0.0, 0.1]), Snap::Free([3.8, 0.1]), 3.0, 0.2);
        l.save(&p).unwrap();
        let r = check_level(&p, None);
        assert!(r.errors.is_empty(), "{:?}", r);
        assert!(!r.warnings.is_empty());
        std::fs::write(&p, "{\"eza_level\": 2, \"next_id\": 3, \"vertices\": [], \"walls\": [{\"id\": 1, \"a\": 7, \"b\": 8, \"height\": 3, \"thickness\": 0.2}]}").unwrap();
        let r = check_level(&p, None);
        assert_eq!(r.errors.len(), 1, "{:?}", r);
    }

    #[test]
    fn scripts_name_their_levels_and_editor_files_stay_out() {
        let found = levels_in_script(Path::new("g/main.eza"), "scene\n  level \"a.level\" position=[0,0,0]\n  level \"maps/b.level\"\n  cube\n");
        assert_eq!(found, vec![PathBuf::from("g/a.level"), PathBuf::from("g/maps/b.level")]);
        assert!(editor_only("my.unsaved.level") && editor_only("my.history") && !editor_only("my.level"));
    }
}
