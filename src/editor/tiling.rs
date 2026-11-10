//! The Tiles tool: painting rooms and hallways onto the level from a tileset, and opening a
//! tileset in the editor's place to change its pieces with the usual tools.
use super::*;
use crate::level::tiles::{self, At, Cell, Kind, Piece, Tileset};

/// What the Tiles tool is set to, and the tilesets it has read.
pub(super) struct Tiling {
    /// what painting puts down: a room, a hallway, or nothing, which rubs tiles out
    pub paint: Option<Kind>,
    /// the tileset painting uses, by name
    pub set: String,
    /// the tilesets beside the level, the starter one first
    pub names: Vec<String>,
    /// tilesets read so far, by name
    pub sets: BTreeMap<String, Tileset>,
    /// the square under the pointer
    pub hover: Option<At>,
    /// the level, put aside while a tileset is open in its place
    pub away: Option<Away>,
}

impl Tiling {
    pub fn new(level: &Path) -> Tiling {
        Tiling { paint: Some(Kind::Room), set: tiles::BASIC.to_string(), names: names(level), sets: BTreeMap::new(), hover: None, away: None }
    }

    /// The name of the tileset open in the level's place.
    pub fn editing(&self) -> Option<&str> {
        self.away.as_ref().map(|a| a.name.as_str())
    }
}

/// Everything about the level that a tileset takes the place of while it's open.
pub(super) struct Away {
    name: String,
    doc: Level,
    saved: Level,
    undo: Vec<Level>,
    redo: Vec<Level>,
    path: PathBuf,
    disk: Option<Option<SystemTime>>,
    top_center: Vec2,
    top_zoom: f32,
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    eye_placed: bool,
}

impl Away {
    /// The level's unsaved work, to keep if the window closes with the tileset open.
    pub fn unsaved(&self) -> Option<(&Level, &Path)> {
        (self.doc != self.saved).then_some((&self.doc, self.path.as_path()))
    }
}

fn folder(level: &Path) -> PathBuf {
    level.parent().unwrap_or(Path::new("")).join(tiles::FOLDER)
}

fn file(level: &Path, name: &str) -> PathBuf {
    let name = if tiles::plain_name(name) { name } else { tiles::BASIC };
    folder(level).join(format!("{}.level", name))
}

/// The tilesets a level can use: the starter one, and every one in its tilesets folder.
fn names(level: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(folder(level))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let stem = name.strip_suffix(".level")?;
            (!stem.ends_with(".unsaved") && stem != tiles::BASIC).then(|| stem.to_string())
        })
        .collect();
    found.sort_by_key(|n| n.to_lowercase());
    std::iter::once(tiles::BASIC.to_string()).chain(found).collect()
}

/// A tileset from its file, or the starter one when it hasn't been changed.
fn read(level: &Path, name: &str) -> Result<Tileset, String> {
    let path = file(level, name);
    if !path.exists() && name == tiles::BASIC {
        return Ok(Tileset::basic());
    }
    let doc = Level::load(&path)?;
    if !doc.tiles.tileset {
        return Err(format!("{} isn't a tileset", path.display()));
    }
    Ok(Tileset::from_level(&doc))
}

impl Ed {
    /// Reads every tileset the level's tiles and the tool use that hasn't been read yet.
    fn ready_tilesets(&mut self) {
        let wanted: BTreeSet<String> = self.doc.tiles.cells.values().map(|c| c.set.clone()).chain([self.tiling.set.clone()]).collect();
        for name in wanted {
            if self.tiling.sets.contains_key(&name) {
                continue;
            }
            match read(&self.path, &name) {
                Ok(set) => {
                    self.tiling.sets.insert(name, set);
                }
                Err(e) => self.message = format!("Tileset {} can't be used, its tiles are built from {}: {}", name, tiles::BASIC, e),
            }
        }
    }

    /// The meters across a square of the tileset painting uses.
    fn tile_size(&self) -> f64 {
        self.tiling.sets.get(&self.tiling.set).map_or(tiles::DEFAULT_SIZE, |s| s.size)
    }

    /// The grid squares are measured in: the level's own once it has tiles, else the tileset's.
    pub(super) fn grid(&self) -> tiles::Tiles {
        let mut t = tiles::Tiles { size: self.doc.tiles.size, ..tiles::Tiles::default() };
        if self.doc.tiles.cells.is_empty() {
            t.size = self.tile_size();
        }
        t
    }

    /// Paints squares with the tool, or rubs them out. Nothing happens with a tileset whose
    /// squares are a different size from the ones already painted.
    fn paint_squares(&mut self, squares: &[At], erase: bool) -> usize {
        self.ready_tilesets();
        let size = self.tile_size();
        if self.doc.tiles.cells.is_empty() {
            self.doc.tiles.size = size;
        } else if (size - self.doc.tiles.size).abs() > 1e-9 && !erase {
            self.message = format!("{} is {} m a square, the tiles here are {} m", self.tiling.set, size, self.doc.tiles.size);
            return 0;
        }
        let cell = self.tiling.paint.filter(|_| !erase).map(|kind| Cell { kind, set: self.tiling.set.clone() });
        let changed = self.doc.paint_tiles(squares, cell.as_ref(), &self.tiling.sets);
        if changed > 0 {
            self.touch();
        }
        changed
    }

    /// Opens the tileset painting uses in the level's place, making its file first if it's the
    /// starter one and hasn't been changed before.
    pub(super) fn open_tileset(&mut self) {
        if self.tiling.away.is_some() || self.dragging() {
            return;
        }
        let name = self.tiling.set.clone();
        let path = file(&self.path, &name);
        if !path.exists() {
            if name != tiles::BASIC {
                self.message = format!("{} isn't there any more", path.display());
                return;
            }
            let made = std::fs::create_dir_all(folder(&self.path)).map_err(|e| e.to_string()).and_then(|_| tiles::basic().save(&path));
            if let Err(e) = made {
                self.message = format!("Couldn't make {}: {}", path.display(), e);
                return;
            }
        }
        let doc = match Level::load(&path) {
            Ok(doc) if doc.tiles.tileset => doc,
            Ok(_) => {
                self.message = format!("{} isn't a tileset", path.display());
                return;
            }
            Err(e) => {
                self.message = format!("Couldn't open {}: {}", path.display(), e);
                return;
            }
        };
        let size = doc.tiles.size as f32;
        let away = Away {
            name: name.clone(),
            doc: std::mem::replace(&mut self.doc, doc.clone()),
            saved: std::mem::replace(&mut self.saved, doc),
            undo: std::mem::take(&mut self.undo),
            redo: std::mem::take(&mut self.redo),
            path: std::mem::replace(&mut self.path, path),
            disk: self.disk.take(),
            top_center: self.top_center,
            top_zoom: self.top_zoom,
            eye: self.eye,
            yaw: self.yaw,
            pitch: self.pitch,
            eye_placed: self.eye_placed,
        };
        self.tiling.away = Some(away);
        // the pieces, all in view
        let wide = 3.0 * size + 2.0 * tiles::GAP as f32;
        let deep = 2.0 * size + tiles::GAP as f32;
        self.top_center = Vec2::new(wide / 2.0, deep / 2.0);
        self.top_zoom = deep * 1.8;
        self.eye_placed = false;
        if self.view == View::Walk {
            self.place_eye();
        }
        self.after_swap();
        self.message = format!("Editing {}: change its pieces, then press Done", name);
    }

    /// Saves the open tileset and puts the level back, with every square painted from the
    /// tileset built again from its new pieces as one undo step.
    pub(super) fn close_tileset(&mut self) {
        if self.dragging() {
            self.cancel_drag();
        }
        let Some(away) = self.tiling.away.take() else { return };
        let mut doc = self.doc.clone();
        doc.tiles.tileset = true;
        doc.revision = self.saved.revision + 1;
        if let Err(e) = doc.save(&self.path) {
            self.message = format!("Couldn't save the tileset, it's still open: {}", e);
            self.tiling.away = Some(away);
            return;
        }
        let _ = std::fs::remove_file(history::rescue_path(&self.path));
        let set = Tileset::from_level(&doc);
        self.doc = away.doc;
        self.saved = away.saved;
        self.undo = away.undo;
        self.redo = away.redo;
        self.path = away.path;
        self.disk = away.disk;
        self.top_center = away.top_center;
        self.top_zoom = away.top_zoom;
        self.eye = away.eye;
        self.yaw = away.yaw;
        self.pitch = away.pitch;
        self.eye_placed = away.eye_placed;
        self.after_swap();
        self.tiling.sets.insert(away.name.clone(), set);
        self.tiling.names = names(&self.path);
        let before = self.doc.clone();
        let rebuilt = self.doc.rebuild_tiles(Some(&away.name), &self.tiling.sets);
        self.finish(before);
        self.message = match rebuilt {
            0 => format!("Saved {}", away.name),
            1 => format!("Saved {}: 1 tile built again", away.name),
            n => format!("Saved {}: {} tiles built again", away.name, n),
        };
    }

    /// Nothing picked or half done carries over from one document to the other.
    fn after_swap(&mut self) {
        self.drag = Drag::Idle;
        self.before = None;
        self.select(None, None, None);
        self.opening = None;
        self.cut = None;
        self.knife.points.clear();
        self.knife.drawing = false;
        self.marking = None;
        self.tiling.hover = None;
        self.jumps += 1;
        self.touch();
    }

    /// A new tileset, starting as a copy of the starter one, opened to be changed.
    pub(super) fn new_tileset(&mut self) {
        if self.tiling.away.is_some() {
            return;
        }
        let taken = names(&self.path);
        let Some(name) = (1..).map(|n| format!("Tileset {}", n)).find(|n| !taken.contains(n)) else { return };
        let path = file(&self.path, &name);
        let made = std::fs::create_dir_all(folder(&self.path)).map_err(|e| e.to_string()).and_then(|_| tiles::basic().save(&path));
        if let Err(e) = made {
            self.message = format!("Couldn't make {}: {}", path.display(), e);
            return;
        }
        self.tiling.names = names(&self.path);
        self.tiling.set = name;
        self.open_tileset();
    }

    /// The next or previous tileset to paint with.
    pub(super) fn step_tileset(&mut self, by: i8) {
        if self.tiling.away.is_some() {
            return;
        }
        self.tiling.names = names(&self.path);
        let n = self.tiling.names.len() as i64;
        let at = self.tiling.names.iter().position(|s| *s == self.tiling.set).unwrap_or(0) as i64;
        self.tiling.set = self.tiling.names[(at + by as i64).rem_euclid(n) as usize].clone();
        self.ready_tilesets();
    }
}

/// A press with the Tiles tool: paints the square under the pointer and starts a stroke, or
/// with Shift starts a rectangle. Ctrl rubs out whatever the tool is set to.
pub(super) fn press(ed: &mut Ed, ground: P, shift: bool, ctrl: bool) {
    if let Some(name) = ed.tiling.editing() {
        ed.message = format!("{} is open: press Done to paint with it", name);
        return;
    }
    let erase = ctrl || ed.tiling.paint.is_none();
    let at = ed.grid().at(ground);
    ed.before = Some(ed.doc.clone());
    ed.select(None, None, None);
    ed.message.clear();
    if !shift {
        ed.paint_squares(&[at], erase);
    }
    ed.drag = Drag::Tiles { from: at, last: at, rect: shift, erase };
}

/// The pointer moving with the button held: a stroke paints every square it crosses.
pub(super) fn drag(ed: &mut Ed, ground: Option<P>) {
    let Drag::Tiles { from, last, rect, erase } = ed.drag else { return };
    let Some(g) = ground else { return };
    let now = ed.grid().at(g);
    if now == last {
        return;
    }
    if !rect {
        ed.paint_squares(&tiles::steps_between(last, now), erase);
    } else {
        ed.relight();
    }
    ed.drag = Drag::Tiles { from, last: now, rect, erase };
}

/// Letting go: a rectangle is painted all at once.
pub(super) fn release(ed: &mut Ed, from: At, last: At, rect: bool, erase: bool) {
    if rect {
        ed.paint_squares(&tiles::squares_between(from, last), erase);
    }
}

pub(super) fn status(ed: &Ed) -> Option<String> {
    if let Drag::Tiles { erase, .. } = ed.drag {
        return Some(match (erase, ed.tiling.paint) {
            (true, _) | (_, None) => "Rubbing out tiles".to_string(),
            (false, Some(Kind::Room)) => "Painting rooms".to_string(),
            (false, Some(Kind::Hall)) => "Painting hallways".to_string(),
        });
    }
    if ed.tool != Tool::Tiles {
        return None;
    }
    Some(match (ed.tiling.editing(), ed.tiling.paint) {
        (Some(name), _) => format!("Editing {}", name),
        (None, Some(Kind::Room)) => format!("Tiles - Room - {}", ed.tiling.set),
        (None, Some(Kind::Hall)) => format!("Tiles - Hallway - {}", ed.tiling.set),
        (None, None) => "Tiles - Erase".to_string(),
    })
}

pub(super) fn measure(ed: &Ed) -> Option<String> {
    if ed.tool != Tool::Tiles || ed.tiling.editing().is_some() {
        return None;
    }
    let size = ed.grid().size;
    if let Drag::Tiles { from, last, rect: true, .. } = ed.drag {
        let (w, d) = ((from.0 - last.0).abs() + 1, (from.1 - last.1).abs() + 1);
        return Some(format!("{} x {} tiles - {} x {} m", w, d, w as f64 * size, d as f64 * size));
    }
    let at = ed.tiling.hover?;
    Some(format!("tile {}, {} - {} m", at.0, at.1, size))
}

/// The outlines the tool shows: the square or rectangle it would paint, and while a tileset is
/// open, each piece's slot with the side it's made for picked out.
pub(super) fn draw(ed: &Ed, top: &mut Gizmos<Overlay>, thin: &mut Gizmos<Thin>) {
    let lift = |p: P| Vec3::new(p[0] as f32, 0.03, p[1] as f32);
    let square = |g: &mut Gizmos<Overlay>, lo: P, hi: P, color: Color| {
        let c = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
        for i in 0..4 {
            g.line(lift(c[i]), lift(c[(i + 1) % 4]), color);
        }
    };
    if ed.tiling.editing().is_some() {
        let size = ed.doc.tiles.size;
        for piece in Piece::ALL {
            let (lo, hi) = piece.slot(size);
            let c = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
            for i in 0..4 {
                thin.line(lift(c[i]), lift(c[(i + 1) % 4]), TEXT_DIM);
            }
            if piece.faces_a_side() {
                top.line(lift(lo), lift([hi[0], lo[1]]), ACCENT_HOVER);
            }
        }
        return;
    }
    if ed.tool != Tool::Tiles {
        return;
    }
    let grid = ed.grid();
    let color = |erase: bool| if erase || ed.tiling.paint.is_none() { PROBLEM } else { ACTIVE };
    match ed.drag {
        Drag::Tiles { from, last, rect: true, erase } => {
            let (lo, hi) = ((from.0.min(last.0), from.1.min(last.1)), (from.0.max(last.0), from.1.max(last.1)));
            let far = grid.corner((hi.0 + 1, hi.1 + 1));
            square(top, grid.corner(lo), far, color(erase));
        }
        Drag::Tiles { erase, last, .. } => square(top, grid.corner(last), grid.corner((last.0 + 1, last.1 + 1)), color(erase)),
        _ => {
            if let Some(at) = ed.tiling.hover {
                square(top, grid.corner(at), grid.corner((at.0 + 1, at.1 + 1)), color(false));
            }
        }
    }
}

/// A piece's name under its slot while a tileset is open.
#[derive(Component)]
pub(super) struct SlotLabel(usize);

pub(super) fn setup(mut commands: Commands, fonts: Res<Fonts>) {
    for (i, piece) in Piece::ALL.into_iter().enumerate() {
        commands.spawn((
            Text::new(piece.name()),
            fonts.inter(),
            TextColor(TEXT_DIM),
            Node { position_type: PositionType::Absolute, display: Display::None, ..default() },
            SlotLabel(i),
        ));
    }
}

/// Keeps the slot names under their slots as the view moves.
pub(super) fn labels(ed: Res<Ed>, cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>, windows: Query<&Window, With<PrimaryWindow>>, mut nodes: Query<(&SlotLabel, &mut Node)>) {
    let (Ok((cam, cam_at)), Ok(window)) = (cams.single(), windows.single()) else { return };
    let view = view_rect(window);
    let size = ed.doc.tiles.size;
    for (label, mut node) in &mut nodes {
        let piece = Piece::ALL[label.0];
        let (lo, hi) = piece.slot(size);
        let spot = Vec3::new(lo[0] as f32, 0.0, (hi[1] + 0.3) as f32);
        let on_screen = ed.tiling.editing().filter(|_| !ed.drawing && ed.marking.is_none()).and_then(|_| cam.world_to_viewport(cam_at, spot).ok()).filter(|p| view.contains(*p) && view.contains(*p + Vec2::new(80.0, 16.0)));
        match on_screen {
            Some(p) => {
                node.display = Display::Flex;
                node.left = Val::Px(p.x);
                node.top = Val::Px(p.y);
            }
            None => node.display = Display::None,
        }
    }
}

/// `EZA_EDIT_DRIVE=tiles`: paints rooms and a hallway, rubs a square out, undoes and redoes,
/// opens the starter tileset and changes it, makes a new one and paints with it, then saves.
/// Prints what happened after each step.
#[allow(clippy::too_many_arguments)]
pub(super) fn drive(
    mut commands: Commands,
    mut ed: ResMut<Ed>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut keyboard: ResMut<ButtonInput<KeyCode>>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut press: Query<(&Btn, &mut Interaction)>,
    shown: Query<&Node, With<SlotLabel>>,
    mut closing: MessageWriter<WindowCloseRequested>,
    time: Res<Time>,
    mut frame: Local<u32>,
    mut waiting: Local<f32>,
) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    if std::env::var("EZA_EDIT_DRIVE").as_deref() != Ok("tiles") {
        return;
    }
    let (Ok((cam, cam_at)), Ok((window_entity, mut window))) = (cams.single(), windows.single_mut()) else { return };
    if window.physical_cursor_position().is_some() {
        window.set_physical_cursor_position(None);
    }
    // the 3D picture waits for Bevy to ready the shaders it needs
    if *frame == 100 && *waiting < 5.0 {
        *waiting += time.delta_secs();
        return;
    }
    *frame += 1;
    let ed = &mut *ed;
    let to = |ed: &mut Ed, at: Vec3| ed.fake_pointer = cam.world_to_viewport(cam_at, at).ok();
    // the middle of a square
    let square = |x: i64, z: i64| Vec3::new((x as f32 + 0.5) * 4.0, 0.0, (z as f32 + 0.5) * 4.0);
    let shot = |commands: &mut Commands, name: &str| {
        if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
        }
    };
    let mut press_btn = |btn: Btn| {
        if let Some((_, mut interaction)) = press.iter_mut().find(|(b, _)| **b == btn) {
            *interaction = Interaction::Pressed;
        }
    };
    let counts = |ed: &Ed| {
        let d = &ed.doc;
        format!("tiles {} walls {} floors {} doors {} open ends {} undo {}", d.tiles.cells.len(), d.walls.len(), d.floors.len(), d.openings.len(), d.open_ends(), ed.undo.len())
    };
    let heights = |ed: &Ed| {
        let mut h: Vec<String> = ed.doc.walls.values().map(|w| format!("{}", w.height)).collect();
        h.sort();
        h.dedup();
        h.join(",")
    };
    let left = MouseButton::Left;
    match *frame {
        5 => {
            ed.top_center = Vec2::new(8.0, 4.0);
            ed.top_zoom = 32.0;
            ed.relight();
        }
        10 => keyboard.press(KeyCode::KeyT),
        12 => keyboard.release(KeyCode::KeyT),
        14 => println!("tool: {} / {}", super::status(ed), ed.tool == Tool::Tiles),
        // a room two squares by two, as a rectangle
        20 => to(ed, square(0, 0)),
        22 => keyboard.press(KeyCode::ShiftLeft),
        24 => buttons.press(left),
        26 => to(ed, square(1, 1)),
        28 => println!("rectangle: {} / {} / painted so far {}", super::status(ed), super::measure(ed), ed.doc.tiles.cells.len()),
        30 => buttons.release(left),
        32 => keyboard.release(KeyCode::ShiftLeft),
        34 => println!("room: {}", counts(ed)),
        // a hallway out of it, round a bend, the pointer jumping two squares at a time
        36 => press_btn(Btn::TilePaint(1)),
        40 => to(ed, square(2, 0)),
        42 => buttons.press(left),
        44 => to(ed, square(4, 0)),
        46 => to(ed, square(4, 2)),
        47 => println!("painting: {}", super::status(ed)),
        48 => buttons.release(left),
        50 => println!("hallway: {} / {}", counts(ed), ed.doc.tiles.cells.iter().filter(|(_, c)| c.kind == Kind::Hall).map(|(at, _)| format!("{},{}", at.0, at.1)).collect::<Vec<_>>().join(" ")),
        // Ctrl rubs out the end of it
        52 => to(ed, square(4, 2)),
        54 => keyboard.press(KeyCode::ControlLeft),
        56 => buttons.press(left),
        58 => buttons.release(left),
        60 => keyboard.release(KeyCode::ControlLeft),
        62 => println!("rubbed out: {}", counts(ed)),
        64 => press_btn(Btn::Undo),
        66 => println!("undone: {}", counts(ed)),
        68 => press_btn(Btn::Redo),
        70 => {
            println!("redone: {}", counts(ed));
            ed.fake_pointer = None;
            ed.tool = Tool::Select;
            ed.relight();
        }
        80 => shot(&mut commands, "tiles_2d.png"),
        90 => {
            ed.flip();
            (ed.eye, ed.yaw, ed.pitch) = (Vec3::new(7.0, 13.0, 21.0), 0.0, -0.75);
            ed.relight();
        }
        104 => shot(&mut commands, "tiles_3d.png"),
        108 => ed.flip(),
        // the starter tileset, opened in the level's place
        110 => {
            ed.tool = Tool::Tiles;
            press_btn(Btn::EditTileset);
        }
        116 => {
            let file = ed.path.file_name().map_or(String::new(), |f| f.to_string_lossy().to_string());
            let labels = shown.iter().filter(|n| n.display != Display::None).count();
            println!("tileset open: {} / {} / {} / labels {} / undo {}", super::status(ed), file, counts(ed), labels, ed.undo.len());
        }
        120 => shot(&mut commands, "tileset_open.png"),
        // taller walls, and a lamp in the middle of every room square
        124 => {
            ed.edit(|d| {
                for w in d.walls.values_mut() {
                    w.height = 4.0;
                }
                d.add_lamp([2.0, 2.5, 2.0]);
            });
            println!("changed: walls {} lamps {}", heights(ed), ed.doc.lamps.len());
        }
        126 => press_btn(Btn::TilesetDone),
        130 => {
            let kept = ed.path.parent().is_some_and(|p| p.join("tilesets").join("Basic.level").exists());
            println!("done: {} / walls {} lamps {} / {} / kept {}", super::status(ed), heights(ed), ed.doc.lamps.len(), counts(ed), kept);
        }
        132 => press_btn(Btn::Undo),
        134 => println!("undone: walls {} lamps {}", heights(ed), ed.doc.lamps.len()),
        136 => press_btn(Btn::Redo),
        // a tileset of its own, painted with
        140 => press_btn(Btn::NewTileset),
        144 => println!("new: {}", super::status(ed)),
        146 => press_btn(Btn::TilesetDone),
        150 => {
            println!("painting with: {} / {}", ed.tiling.set, ed.tiling.names.join(", "));
            press_btn(Btn::TilePaint(0));
        }
        152 => to(ed, square(-1, 0)),
        154 => buttons.press(left),
        156 => buttons.release(left),
        158 => {
            let sets: BTreeSet<&str> = ed.doc.tiles.cells.values().map(|c| c.set.as_str()).collect();
            println!("painted: {} / tilesets {:?}", counts(ed), sets);
            press_btn(Btn::Tileset(1));
        }
        160 => println!("next tileset: {}", ed.tiling.set),
        162 => press_btn(Btn::Save),
        166 => {
            let back = Level::load(&ed.path).map(|l| format!("tiles {} same {}", l.tiles.cells.len(), l == ed.doc)).unwrap_or_else(|e| e);
            println!("saved: {}", back);
        }
        170 => {
            closing.write(WindowCloseRequested { window: window_entity });
        }
        _ => {}
    }
}
