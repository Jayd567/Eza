//! What's kept beside a level file: its undo history, and work that hasn't been saved yet.
//! The level file is always the truth. These files only ever add to it, so if one is missing,
//! damaged or out of date the level still opens exactly as it was saved.
#![cfg_attr(not(feature = "engine"), allow(dead_code))]
use crate::level::{write_safely, Level};
use crate::value::{Obj, Value};
use std::path::{Path, PathBuf};

/// Bumped when the history file's format changes.
pub const FORMAT: f64 = 1.0;
/// The most a history file may grow to. The oldest steps are left out to stay under it.
const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default, PartialEq, Debug)]
pub struct History {
    pub undo: Vec<Level>,
    pub redo: Vec<Level>,
}

/// What came of looking for a level's history.
#[derive(PartialEq, Debug)]
pub enum Found {
    /// there never was any
    Nothing,
    Steps(History),
    /// there should be some, and this is why it can't be used
    Unavailable(String),
}

/// What came of looking for work that wasn't saved.
#[derive(PartialEq, Debug)]
pub enum Rescue {
    Nothing,
    Recovered(Level),
    /// it's left where it is, for someone to look at
    Left(String),
}

pub fn history_path(level: &Path) -> PathBuf {
    level.with_extension("history")
}

/// Where unsaved work goes: written every so often, and when the window closes.
pub fn rescue_path(level: &Path) -> PathBuf {
    level.with_extension("unsaved.level")
}

fn file_name(level: &Path) -> String {
    level.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string())
}

/// A short code that changes if the level's content does (FNV-1a).
fn fingerprint(level: &Level) -> Result<String, String> {
    let text = level.to_text()?;
    let hash = text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    Ok(format!("{:016x}", hash))
}

/// Takes the newest steps that fit in `room`, and says how much room is left.
fn newest(steps: &[Level], room: &mut usize) -> Result<Vec<Value>, String> {
    let mut kept = vec![];
    for step in steps.iter().rev() {
        let size = step.to_text()?.len();
        if size > *room {
            break;
        }
        *room -= size;
        kept.push(step.to_value());
    }
    kept.reverse();
    Ok(kept)
}

/// Writes the history of a level that has just been saved, and gives how many undo steps it kept.
pub fn save(path: &Path, level: &Level, undo: &[Level], redo: &[Level]) -> Result<usize, String> {
    let mut room = MAX_BYTES;
    let (redo, undo) = (newest(redo, &mut room)?, newest(undo, &mut room)?);
    let kept = undo.len();
    let mut o = Obj::new("dict");
    o.set("eza_history", Value::Num(FORMAT));
    o.set("level", Value::Str(file_name(path)));
    o.set("revision", Value::Num(level.revision as f64));
    o.set("fingerprint", Value::Str(fingerprint(level)?));
    o.set("undo", Value::list(undo));
    o.set("redo", Value::list(redo));
    write_safely(&history_path(path), &crate::json::to_json(&Value::obj(o))?)?;
    Ok(kept)
}

fn read(text: &str, path: &Path, level: &Level) -> Result<History, String> {
    let Value::Obj(o) = crate::json::from_json(text).map_err(|_| "its file is damaged".to_string())? else { return Err("its file is damaged".to_string()) };
    match o.get("eza_history") {
        Some(Value::Num(x)) if *x <= FORMAT => {}
        Some(Value::Num(_)) => return Err("it was made by a newer Eza".to_string()),
        _ => return Err("its file is damaged".to_string()),
    }
    if !matches!(o.get("level"), Some(Value::Str(name)) if *name == file_name(path)) {
        return Err("it belongs to a different level".to_string());
    }
    let same_revision = matches!(o.get("revision"), Some(Value::Num(x)) if *x == level.revision as f64);
    let same_level = matches!(o.get("fingerprint"), Some(Value::Str(f)) if *f == fingerprint(level)?);
    if !same_revision || !same_level {
        return Err("the level has changed since".to_string());
    }
    let steps = |key: &str| match o.get(key) {
        Some(Value::List(list)) => list.iter().map(Level::from_value).collect::<Result<Vec<_>, _>>().map_err(|_| "its file is damaged".to_string()),
        _ => Err("its file is damaged".to_string()),
    };
    Ok(History { undo: steps("undo")?, redo: steps("redo")? })
}

/// Finds the history for a level that has just been opened. All of it is used or none of it.
pub fn load(path: &Path, level: &Level) -> Found {
    let Ok(text) = std::fs::read_to_string(history_path(path)) else {
        // a level this editor has saved before should have had one
        return if level.revision > 0 { Found::Unavailable("its file is missing".to_string()) } else { Found::Nothing };
    };
    match read(&text, path, level) {
        Ok(history) => Found::Steps(history),
        Err(why) => Found::Unavailable(why),
    }
}

/// Looks for work on `saved` that never got saved. A leftover from before a later save isn't
/// brought back, because that would undo the save.
pub fn recover(path: &Path, saved: &Level) -> Rescue {
    let file = rescue_path(path);
    if !file.exists() {
        return Rescue::Nothing;
    }
    let name = file_name(&file);
    match Level::load(&file) {
        Err(_) => Rescue::Left(format!("{} couldn't be read, so it wasn't opened", name)),
        Ok(work) if work.revision != saved.revision => Rescue::Left(format!("{} is older than this level, so it wasn't opened", name)),
        Ok(work) if work == *saved => {
            let _ = std::fs::remove_file(&file);
            Rescue::Nothing
        }
        Ok(work) => Rescue::Recovered(work),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::Snap;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eza_history_test_{}_{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("castle.level")
    }

    fn with_walls(n: usize) -> Level {
        let mut l = Level::default();
        for i in 0..n {
            let z = i as f64 * 5.0;
            l.add_wall(Snap::Free([0.0, z]), Snap::Free([4.0, z]), 3.0, 0.2).unwrap();
        }
        l
    }

    /// A level saved the way the editor saves it, with two steps to undo and one to redo.
    fn saved(path: &Path) -> Level {
        let mut level = with_walls(2);
        level.revision = 4;
        level.save(path).unwrap();
        save(path, &level, &[with_walls(0), with_walls(1)], &[with_walls(3)]).unwrap();
        level
    }

    #[test]
    fn undo_and_redo_come_back_after_reopening() {
        let path = scratch("back");
        saved(&path);
        let level = Level::load(&path).unwrap();
        assert_eq!(level.revision, 4);
        let Found::Steps(h) = load(&path, &level) else { panic!("no history") };
        assert_eq!(h.undo, vec![with_walls(0), with_walls(1)]);
        assert_eq!(h.redo, vec![with_walls(3)]);
    }

    #[test]
    fn a_level_with_no_history_just_opens() {
        let path = scratch("none");
        assert_eq!(load(&path, &with_walls(1)), Found::Nothing);
    }

    #[test]
    fn a_saved_level_that_lost_its_history_says_so() {
        let path = scratch("lost");
        saved(&path);
        std::fs::remove_file(history_path(&path)).unwrap();
        assert!(matches!(load(&path, &Level::load(&path).unwrap()), Found::Unavailable(_)));
    }

    #[test]
    fn a_damaged_history_is_refused_and_the_level_is_left_alone() {
        let path = scratch("damaged");
        saved(&path);
        let before = std::fs::read(&path).unwrap();
        std::fs::write(history_path(&path), "{ not finished").unwrap();
        assert!(matches!(load(&path, &Level::load(&path).unwrap()), Found::Unavailable(_)));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn history_from_before_a_change_to_the_level_isnt_used() {
        let path = scratch("stale");
        let mut level = saved(&path);
        // the same revision, changed by something other than the editor
        level.add_wall(Snap::Free([9.0, 9.0]), Snap::Free([12.0, 9.0]), 3.0, 0.2);
        level.save(&path).unwrap();
        assert_eq!(load(&path, &level), Found::Unavailable("the level has changed since".to_string()));
        // and an older revision of it
        level.revision = 3;
        assert!(matches!(load(&path, &level), Found::Unavailable(_)));
    }

    #[test]
    fn history_from_a_newer_eza_isnt_used() {
        let path = scratch("newer");
        let level = saved(&path);
        let text = std::fs::read_to_string(history_path(&path)).unwrap().replace("\"eza_history\": 1", "\"eza_history\": 99");
        std::fs::write(history_path(&path), text).unwrap();
        assert_eq!(load(&path, &level), Found::Unavailable("it was made by a newer Eza".to_string()));
    }

    #[test]
    fn a_copied_history_doesnt_fit_another_level() {
        let path = scratch("copied");
        let level = saved(&path);
        let other = path.with_file_name("keep.level");
        std::fs::copy(history_path(&path), history_path(&other)).unwrap();
        assert_eq!(load(&other, &level), Found::Unavailable("it belongs to a different level".to_string()));
    }

    #[test]
    fn one_bad_step_loses_the_history_not_the_level() {
        let path = scratch("bad step");
        let level = saved(&path);
        let text = std::fs::read_to_string(history_path(&path)).unwrap().replacen("\"height\": 3", "\"height\": -1", 1);
        std::fs::write(history_path(&path), text).unwrap();
        assert!(matches!(load(&path, &level), Found::Unavailable(_)));
    }

    #[test]
    fn the_oldest_steps_go_first_when_theres_no_room() {
        let steps = [with_walls(1), with_walls(2), with_walls(3)];
        let size = |l: &Level| l.to_text().unwrap().len();
        let mut room = size(&steps[1]) + size(&steps[2]);
        assert_eq!(newest(&steps, &mut room).unwrap().len(), 2);
        assert_eq!(room, 0);
    }

    #[test]
    fn unsaved_work_comes_back() {
        let path = scratch("rescue");
        let level = saved(&path);
        let mut work = level.clone();
        work.add_wall(Snap::Free([9.0, 9.0]), Snap::Free([12.0, 9.0]), 3.0, 0.2);
        work.write(&rescue_path(&path)).unwrap();
        assert_eq!(recover(&path, &level), Rescue::Recovered(work));
    }

    #[test]
    fn work_older_than_the_last_save_isnt_brought_back() {
        let path = scratch("old rescue");
        let level = saved(&path);
        let mut work = with_walls(1);
        work.revision = 3;
        work.write(&rescue_path(&path)).unwrap();
        assert!(matches!(recover(&path, &level), Rescue::Left(_)));
        assert!(rescue_path(&path).exists());
    }

    #[test]
    fn a_damaged_rescue_file_is_left_alone() {
        let path = scratch("bad rescue");
        let level = saved(&path);
        std::fs::write(rescue_path(&path), "half a fi").unwrap();
        assert!(matches!(recover(&path, &level), Rescue::Left(_)));
        assert!(rescue_path(&path).exists());
    }

    #[test]
    fn a_rescue_file_with_nothing_new_is_tidied_away() {
        let path = scratch("same rescue");
        let level = saved(&path);
        level.write(&rescue_path(&path)).unwrap();
        assert_eq!(recover(&path, &level), Rescue::Nothing);
        assert!(!rescue_path(&path).exists());
    }

    #[test]
    fn a_damaged_level_is_never_saved_over_a_good_one() {
        let path = scratch("refused");
        let good = saved(&path);
        let before = std::fs::read(&path).unwrap();
        let mut bad = good.clone();
        bad.walls.values_mut().next().unwrap().height = -1.0;
        assert!(bad.save(&path).unwrap_err().contains("damaged"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // but rescuing it still works: losing work is worse than keeping a strange file
        bad.write(&rescue_path(&path)).unwrap();
    }

    #[test]
    fn the_revision_doesnt_count_as_a_change() {
        let (mut a, b) = (with_walls(1), with_walls(1));
        a.revision = 9;
        assert_eq!(a, b);
    }
}
