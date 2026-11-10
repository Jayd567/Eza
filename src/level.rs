//! The level document: what `eza edit` draws and `level "castle.level"` in a `scene` loads.
//! Walls share vertices, so a corner stays joined however it's moved. Everything the editor
//! shows (2D lines, 3D walls) is worked out from this; nothing else holds a copy of the geometry.
//! Plain data with no engine in it, so the rules here are tested without opening a window.
use crate::value::{Obj, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path};

pub mod shape;
pub mod terrain;
pub mod tiles;

/// Bumped when the file format changes.
pub const FORMAT: f64 = 5.0;
pub const DEFAULT_HEIGHT: f64 = 3.0;
pub const DEFAULT_THICKNESS: f64 = 0.2;
/// How many meters one repeat of a texture covers, to match the one meter grid.
pub const DEFAULT_TILE: f64 = 1.0;
/// How near (in meters, whatever the zoom) a vertex or midpoint must be to offer a connection.
pub const CONNECT_RANGE: f64 = 0.5;
/// Walls shorter than this aren't walls, they're slips of the mouse.
pub const MIN_LENGTH: f64 = 0.05;
const SAME_POINT: f64 = 1e-6;
/// How far from a wall (in meters) it still counts as nearby for parallel and 90 degree guides.
const GUIDE_NEAR: f64 = 10.0;
/// A wall being drawn has no direction worth lining up until it's this long.
const GUIDE_MIN_LENGTH: f64 = 0.5;
/// Walls this close to parallel (as the sine of the angle) are treated as parallel.
const NEARLY_PARALLEL: f64 = 1e-3;

/// A point on the ground: x, z in meters.
pub type P = [f64; 2];

/// A texture on a wall.
#[derive(Clone, PartialEq, Debug)]
pub struct Surface {
    /// where the picture is, from the level's own folder
    pub file: String,
    /// how many meters one repeat covers
    pub tile: f64,
    /// one copy across each face instead of repeating
    pub fit: bool,
}

/// How a wall's surface takes the light: what any renderer needs besides its shape and texture.
#[derive(Clone, PartialEq, Debug)]
pub struct Finish {
    /// a tint for the texture, or the wall's own color without one, 0 to 1. `None` is the usual.
    pub color: Option<[f64; 3]>,
    /// 0 is a mirror, 1 is chalk
    pub roughness: f64,
    /// 0 is paint, stone or wood, 1 is bare metal
    pub metallic: f64,
    /// a normal map from the level's folder, for bumps the light can catch
    pub normal_map: Option<String>,
}

pub const DEFAULT_ROUGHNESS: f64 = 0.85;

impl Default for Finish {
    fn default() -> Self {
        Finish { color: None, roughness: DEFAULT_ROUGHNESS, metallic: 0.0, normal_map: None }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Wall {
    pub a: u64,
    pub b: u64,
    pub height: f64,
    pub thickness: f64,
    pub surface: Option<Surface>,
    pub finish: Finish,
}

/// A lamp in the level: light shining every way from one point.
#[derive(Clone, PartialEq, Debug)]
pub struct Lamp {
    /// x, height, z
    pub at: [f64; 3],
    /// 0 to 1
    pub color: [f64; 3],
    /// how bright, in lumens (the camera is set for daylight, so indoor lamps need big numbers)
    pub brightness: f64,
    /// how far it reaches, in meters
    pub range: f64,
}

/// What an opening in a wall is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpeningKind {
    /// down to the ground, to walk through
    Door,
    /// up off the ground, usually with glass in it
    Window,
}

impl OpeningKind {
    pub fn name(self) -> &'static str {
        match self {
            OpeningKind::Door => "door",
            OpeningKind::Window => "window",
        }
    }
}

/// A door or window: a hole cut through a wall. It stays where it is along its wall when the wall
/// is moved, and goes with whichever half it's in when the wall is cut in two.
#[derive(Clone, PartialEq, Debug)]
pub struct Opening {
    pub wall: u64,
    pub kind: OpeningKind,
    /// where its middle is, in meters along the wall from the wall's first corner
    pub along: f64,
    pub width: f64,
    pub height: f64,
    /// how high its bottom is off the ground: 0 for a door
    pub sill: f64,
    /// a pane of glass fills it, which light goes through and nothing walks through
    pub glass: bool,
}

impl Opening {
    /// A new door or window of the usual size, its middle `along` the wall.
    pub fn new(wall: u64, kind: OpeningKind, along: f64) -> Opening {
        match kind {
            OpeningKind::Door => Opening { wall, kind, along, width: DOOR_WIDTH, height: DOOR_HEIGHT, sill: 0.0, glass: false },
            OpeningKind::Window => Opening { wall, kind, along, width: WINDOW_WIDTH, height: WINDOW_HEIGHT, sill: WINDOW_SILL, glass: true },
        }
    }
}

/// A shape cut right through a wall with the knife: any outline at all. Like a door, it stays
/// where it is along its wall when the wall is moved.
#[derive(Clone, PartialEq, Debug)]
pub struct Cut {
    pub wall: u64,
    /// its outline: meters along the wall from the wall's first corner, and meters up
    pub points: Vec<P>,
}

pub const DOOR_WIDTH: f64 = 0.9;
pub const DOOR_HEIGHT: f64 = 2.1;
pub const WINDOW_WIDTH: f64 = 1.2;
pub const WINDOW_HEIGHT: f64 = 1.2;
pub const WINDOW_SILL: f64 = 0.9;
/// how thick a window's glass is
pub const GLASS: f64 = 0.02;
/// the least wall kept beside an opening, and the smallest opening there can be
const MIN_PIECE: f64 = 0.01;

/// A wall once its doors and windows are cut out: the solid pieces left, and the panes of glass.
/// A wall with no openings is one piece, its whole box.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Pieces {
    pub solid: Vec<WallBox>,
    pub glass: Vec<WallBox>,
    /// a wall with shapes cut in it is drawn as these strips of its face, and `solid` is only
    /// boxes inside it for things to bump into
    pub strips: Option<shape::Strips>,
}

/// A floor or a ceiling: a flat slab filling the outline its corners make. Its corners are
/// corners like the walls' ones, so moving a wall's corner reshapes the floors that share it.
#[derive(Clone, PartialEq, Debug)]
pub struct Floor {
    /// the outline, in order round it
    pub corners: Vec<u64>,
    /// how high its underside is
    pub bottom: f64,
    pub thickness: f64,
    /// a ceiling: left out of the 2D view, which looks down from above, and can be hidden in 3D
    pub ceiling: bool,
    pub surface: Option<Surface>,
    pub finish: Finish,
}

pub const FLOOR_THICKNESS: f64 = 0.1;
/// A gap between two wall ends up to this wide is a doorway: the room carries on across it.
pub const DOORWAY: f64 = 3.0;
pub const CEILING_THICKNESS: f64 = 0.2;

pub const DEFAULT_BRIGHTNESS: f64 = 300_000.0;
pub const DEFAULT_RANGE: f64 = 12.0;
pub const LAMP_HEIGHT: f64 = 2.5;

/// Whether a file named in a level stays inside the level's folder: no drive or server, nothing
/// starting from the top, and no `..`. A level from someone else must not reach anywhere else.
pub fn stays_inside(name: &str) -> bool {
    !name.is_empty() && !name.starts_with(['/', '\\']) && Path::new(name).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Where a point landed after snapping.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Snap {
    Free(P),
    Vertex(u64),
    /// on an existing wall, which gets split there when the edit is finished
    OnWall(u64, P),
}

/// What snapping may use. `grid` and `connect` switch independently.
#[derive(Clone, Copy)]
pub struct SnapRules {
    pub grid: bool,
    pub connect: bool,
    pub range: f64,
}

/// A wall as a box: what both the editor's 3D view and a running game draw.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WallBox {
    pub center: [f64; 3],
    /// length, height, thickness
    pub size: [f64; 3],
    /// turn around the up axis, in degrees
    pub yaw: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GuideKind {
    Parallel,
    Right,
    /// level with a corner or a wall's midpoint
    Line,
}

/// A line to show while something is being lined up.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Guide {
    pub from: P,
    pub to: P,
    pub kind: GuideKind,
    /// the wall it's lined up with
    pub wall: Option<u64>,
}

/// Where a point landed after lining it up, and why.
#[derive(Clone, PartialEq, Debug)]
pub struct Aligned {
    pub point: P,
    pub guides: Vec<Guide>,
}

/// How to put a problem right. Nothing happens until someone asks for it.
#[derive(Clone, PartialEq, Debug)]
pub enum Fix {
    Attach(Vec<(u64, Snap)>),
    Collapse(u64),
    /// joins two crossing walls where they cross
    Cut(u64, u64, P),
    /// takes a texture that can't be shown off the walls using it
    ClearTexture(String),
    /// moves and shrinks a door or window to fit its wall
    FitOpening(u64),
    /// moves a door or window along its wall to just past the one it overlaps, then fits it
    Separate(u64, u64),
}

/// Something in the level that's probably a mistake.
#[derive(Clone, PartialEq, Debug)]
pub struct Issue {
    pub what: String,
    /// how big it is, in meters
    pub size: Option<f64>,
    pub at: P,
    /// where the fix would move `at` to
    pub to: Option<P>,
    pub fix: Fix,
}

/// The editor's choices that outlast one level.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub grid_snap: bool,
    pub connect: bool,
    pub guides: bool,
    pub show_grid: bool,
    pub join_range: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { grid_snap: true, connect: true, guides: true, show_grid: true, join_range: CONNECT_RANGE }
    }
}

impl Settings {
    pub fn to_text(self) -> Result<String, String> {
        let mut o = Obj::new("dict");
        o.set("grid_snap", Value::Bool(self.grid_snap));
        o.set("connect", Value::Bool(self.connect));
        o.set("guides", Value::Bool(self.guides));
        o.set("show_grid", Value::Bool(self.show_grid));
        o.set("join_range", Value::Num(self.join_range));
        crate::json::to_json(&Value::obj(o))
    }

    /// Anything missing or unreadable keeps its default: settings are never worth refusing to start.
    pub fn from_text(text: &str) -> Settings {
        let mut s = Settings::default();
        let Ok(Value::Obj(o)) = crate::json::from_json(text) else { return s };
        let flag = |k: &str, d: bool| if let Some(Value::Bool(b)) = o.get(k) { *b } else { d };
        s.grid_snap = flag("grid_snap", s.grid_snap);
        s.connect = flag("connect", s.connect);
        s.guides = flag("guides", s.guides);
        s.show_grid = flag("show_grid", s.show_grid);
        if let Some(Value::Num(x)) = o.get("join_range") {
            if *x > 0.0 {
                s.join_range = *x;
            }
        }
        s
    }
}

/// The kinds of thing in a level, as the editor sorts them into groups to show, hide or lock.
/// Only the editor looks at these: a game shows everything.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Group {
    Walls,
    Floors,
    Ceilings,
    /// doors and windows
    Openings,
    Lamps,
    Terrain,
}

impl Group {
    pub const ALL: [Group; 6] = [Group::Walls, Group::Floors, Group::Ceilings, Group::Openings, Group::Lamps, Group::Terrain];

    pub fn name(self) -> &'static str {
        match self {
            Group::Walls => "walls",
            Group::Floors => "floors",
            Group::Ceilings => "ceilings",
            Group::Openings => "openings",
            Group::Lamps => "lamps",
            Group::Terrain => "terrain",
        }
    }

    pub fn from_name(name: &str) -> Option<Group> {
        Group::ALL.into_iter().find(|g| g.name() == name)
    }

    /// The group a floor or ceiling is in.
    pub fn of_floor(f: &Floor) -> Group {
        if f.ceiling { Group::Ceilings } else { Group::Floors }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Level {
    pub verts: BTreeMap<u64, P>,
    pub walls: BTreeMap<u64, Wall>,
    pub lamps: BTreeMap<u64, Lamp>,
    pub floors: BTreeMap<u64, Floor>,
    /// doors and windows, each in a wall
    pub openings: BTreeMap<u64, Opening>,
    /// shapes cut through walls with the knife
    pub cuts: BTreeMap<u64, Cut>,
    /// the time of day (0 to 24) and the weather a game shows the level in, if it says
    pub time: Option<f64>,
    pub weather: Option<crate::sky::Weather>,
    /// the groups the editor has out of sight, and the ones it won't let be picked or changed
    pub hidden: BTreeSet<Group>,
    pub locked: BTreeSet<Group>,
    /// rooms and hallways painted on a grid, and what they built
    pub tiles: tiles::Tiles,
    /// ground sculpted with the terrain brush
    pub terrain: terrain::Terrain,
    next_id: u64,
    /// how many times the level has been saved. Not part of what the level is, so two levels
    /// with the same walls are the same level whatever this says.
    pub revision: u64,
}

/// Which walls meet at each corner, worked out once for a job that needs to ask many times.
type Links = HashMap<u64, Vec<u64>>;

/// Things on the ground sorted into squares, so what's near a spot can be found without looking
/// at everything in the level.
struct Cells {
    size: f64,
    squares: HashMap<(i64, i64), Vec<u64>>,
}

impl Cells {
    fn new(size: f64) -> Cells {
        Cells { size, squares: HashMap::new() }
    }

    fn square(&self, p: P) -> (i64, i64) {
        ((p[0] / self.size).floor() as i64, (p[1] / self.size).floor() as i64)
    }

    /// Every square between two corners of a box.
    fn squares_in(&self, lo: P, hi: P) -> impl Iterator<Item = (i64, i64)> {
        let (from, to) = (self.square(lo), self.square(hi));
        (from.0..=to.0).flat_map(move |x| (from.1..=to.1).map(move |z| (x, z)))
    }

    fn add(&mut self, id: u64, a: P, b: P) {
        let (lo, hi) = box_around(a, b, 0.0);
        for square in self.squares_in(lo, hi).collect::<Vec<_>>() {
            self.squares.entry(square).or_default().push(id);
        }
    }

    /// What's in the squares touching a box, each once, in order.
    fn near(&self, lo: P, hi: P) -> Vec<u64> {
        let mut found: Vec<u64> = self.squares_in(lo, hi).filter_map(|s| self.squares.get(&s)).flatten().copied().collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}

/// The smallest box around two points, with room to spare on every side.
fn box_around(a: P, b: P, spare: f64) -> (P, P) {
    ([a[0].min(b[0]) - spare, a[1].min(b[1]) - spare], [a[0].max(b[0]) + spare, a[1].max(b[1]) + spare])
}

/// A hole to cut in a wall, measured from the wall's first corner.
struct Hole {
    along: f64,
    width: f64,
    sill: f64,
    height: f64,
    glass: bool,
}

/// Which way along a wall its box runs, on the ground (length 1).
pub fn wall_direction(b: &WallBox) -> P {
    let (sin, cos) = b.yaw.to_radians().sin_cos();
    [cos, -sin]
}

/// A wall's box with holes cut through it. `a` is the wall's first corner, which the holes are
/// measured from. Holes are clipped to the box; one overlapping the hole before it is left out.
fn cut_holes(b: &WallBox, a: P, holes: &[Hole]) -> Pieces {
    if holes.is_empty() {
        return Pieces { solid: vec![*b], glass: vec![], strips: None };
    }
    let d = wall_direction(b);
    let (half, top) = (b.size[0] / 2.0, b.size[1]);
    let bottom = b.center[1] - top / 2.0;
    // where the first corner is along the box: the box may reach past it into a corner
    let start = (a[0] - b.center[0]) * d[0] + (a[1] - b.center[2]) * d[1];
    let piece = |x0: f64, x1: f64, y0: f64, y1: f64, thick: f64| {
        let mid = (x0 + x1) / 2.0;
        WallBox { center: [b.center[0] + d[0] * mid, bottom + (y0 + y1) / 2.0, b.center[2] + d[1] * mid], size: [x1 - x0, y1 - y0, thick], yaw: b.yaw }
    };
    let mut out = Pieces::default();
    let mut cursor = -half;
    for h in holes {
        let x0 = (start + h.along - h.width / 2.0).max(-half);
        let x1 = (start + h.along + h.width / 2.0).min(half);
        let y0 = h.sill.clamp(0.0, top);
        let y1 = (h.sill + h.height).min(top);
        if x1 - x0 < MIN_PIECE || y1 - y0 < MIN_PIECE || x0 < cursor - 1e-9 {
            continue;
        }
        if x0 - cursor > 1e-9 {
            out.solid.push(piece(cursor, x0, 0.0, top, b.size[2]));
        }
        if y0 > 1e-9 {
            out.solid.push(piece(x0, x1, 0.0, y0, b.size[2]));
        }
        if top - y1 > 1e-9 {
            out.solid.push(piece(x0, x1, y1, top, b.size[2]));
        }
        if h.glass {
            out.glass.push(piece(x0, x1, y0, y1, GLASS.min(b.size[2])));
        }
        cursor = x1;
    }
    if half - cursor > 1e-9 {
        out.solid.push(piece(cursor, half, 0.0, top, b.size[2]));
    }
    out
}

/// Boxes inside what's left of a wall with shapes cut in it, for things to bump into: each strip's
/// solid parts cut square, joined across strips where they line up.
fn solid_boxes(b: &WallBox, strips: &shape::Strips) -> Vec<WallBox> {
    let d = wall_direction(b);
    let bottom = b.center[1] - b.size[1] / 2.0;
    let mut parts: Vec<[f64; 4]> = strips
        .iter()
        .flat_map(|s| &s.2)
        .map(|sp| [sp.x0, sp.x1, sp.bottom[0].max(sp.bottom[1]), sp.top[0].min(sp.top[1])])
        .filter(|p| p[3] - p[2] > MIN_PIECE && p[1] - p[0] > 1e-6)
        .collect();
    parts.sort_by(|p, q| p[2].total_cmp(&q[2]).then(p[3].total_cmp(&q[3])).then(p[0].total_cmp(&q[0])));
    let mut joined: Vec<[f64; 4]> = vec![];
    for p in parts {
        match joined.last_mut() {
            Some(l) if (l[2] - p[2]).abs() < 1e-6 && (l[3] - p[3]).abs() < 1e-6 && (l[1] - p[0]).abs() < 1e-6 => l[1] = p[1],
            _ => joined.push(p),
        }
    }
    joined
        .iter()
        .map(|p| {
            let mid = (p[0] + p[1]) / 2.0;
            WallBox { center: [b.center[0] + d[0] * mid, bottom + (p[2] + p[3]) / 2.0, b.center[2] + d[1] * mid], size: [p[1] - p[0], p[3] - p[2], b.size[2]], yaw: b.yaw }
        })
        .collect()
}

impl PartialEq for Level {
    fn eq(&self, other: &Level) -> bool {
        self.verts == other.verts && self.walls == other.walls && self.lamps == other.lamps && self.floors == other.floors && self.openings == other.openings && self.cuts == other.cuts && self.time == other.time && self.weather == other.weather && self.hidden == other.hidden && self.locked == other.locked && self.tiles == other.tiles && self.terrain == other.terrain && self.next_id == other.next_id
    }
}

/// Writes a file so that a failure at any point leaves the old one whole: everything goes to a
/// temporary file, reaches the disk, and only then takes the old one's place.
pub fn write_safely(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn dist(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The nearest point to `p` on the line from `a` to `b`.
fn closest_on(p: P, a: P, b: P) -> P {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    if len2 == 0.0 {
        return a;
    }
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0);
    [a[0] + d[0] * t, a[1] + d[1] * t]
}

/// `p` turned around `about`.
pub fn turned(p: P, about: P, degrees: f64) -> P {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let d = [p[0] - about[0], p[1] - about[1]];
    [about[0] + d[0] * cos - d[1] * sin, about[1] + d[0] * sin + d[1] * cos]
}

/// Whether `p` lies on the wall from `a` to `b`, away from both ends.
fn inside(p: P, a: P, b: P) -> bool {
    dist(p, closest_on(p, a, b)) < SAME_POINT && dist(p, a) > SAME_POINT && dist(p, b) > SAME_POINT
}

/// The nearest point to `p` on the endless line through `a` and `b`.
fn closest_on_line(p: P, a: P, b: P) -> P {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len2 = (d[0] * d[0] + d[1] * d[1]).max(1e-12);
    let t = ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2;
    [a[0] + d[0] * t, a[1] + d[1] * t]
}

impl Level {
    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn add_vertex(&mut self, p: P) -> u64 {
        let id = self.new_id();
        self.verts.insert(id, p);
        id
    }

    pub fn ends(&self, wall: u64) -> Option<(P, P)> {
        let w = self.walls.get(&wall)?;
        Some((*self.verts.get(&w.a)?, *self.verts.get(&w.b)?))
    }

    pub fn length(&self, wall: u64) -> f64 {
        self.ends(wall).map_or(0.0, |(a, b)| dist(a, b))
    }

    pub fn point_of(&self, s: Snap) -> P {
        match s {
            Snap::Free(p) | Snap::OnWall(_, p) => p,
            Snap::Vertex(v) => self.verts.get(&v).copied().unwrap_or([0.0, 0.0]),
        }
    }

    fn vertex_at(&self, p: P) -> Option<u64> {
        self.verts.iter().find(|(_, q)| dist(p, **q) < SAME_POINT).map(|(id, _)| *id)
    }

    /// The wall running through `p`, ignoring walls that touch vertex `skip`.
    fn wall_through(&self, p: P, skip: Option<u64>) -> Option<u64> {
        self.walls.iter().find_map(|(id, w)| {
            if skip == Some(w.a) || skip == Some(w.b) {
                return None;
            }
            let (a, b) = self.ends(*id)?;
            (dist(p, closest_on(p, a, b)) < SAME_POINT).then_some(*id)
        })
    }

    /// Resolves a cursor position against the level. Vertices win; after those comes the
    /// nearest wall midpoint or grid point lying on a wall; then the plain grid.
    /// Vertices in `skip`, and walls touching them, are ignored (they're the ones being dragged).
    pub fn snap(&self, p: P, rules: SnapRules, skip: &[u64]) -> Snap {
        let grid = if rules.grid { [p[0].round(), p[1].round()] } else { p };
        if !rules.connect {
            return Snap::Free(grid);
        }
        let near_vertex = self
            .verts
            .iter()
            .filter(|(id, _)| !skip.contains(id))
            .map(|(id, q)| (*id, dist(p, *q)))
            .filter(|(_, d)| *d <= rules.range)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((v, _)) = near_vertex {
            return Snap::Vertex(v);
        }
        let mut best: Option<(f64, u64, P)> = None;
        for (id, w) in &self.walls {
            if skip.contains(&w.a) || skip.contains(&w.b) {
                continue;
            }
            let Some((a, b)) = self.ends(*id) else { continue };
            let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let mut offer = |q: P| {
                let d = dist(p, q);
                if d <= rules.range && best.is_none_or(|x| d < x.0) {
                    best = Some((d, *id, q));
                }
            };
            offer(mid);
            if rules.grid && dist(grid, closest_on(grid, a, b)) < SAME_POINT {
                offer(grid);
            }
        }
        match best {
            Some((_, wall, q)) => Snap::OnWall(wall, q),
            None => Snap::Free(grid),
        }
    }

    /// Lines `p` up with what's around it, if it's close to something useful. A wall from one of
    /// the `anchors` can run parallel or at 90 degrees to a nearby wall; failing that the point can
    /// sit level with a corner or a wall's midpoint. It only ever nudges by up to `reach`, so
    /// anything further off stays exactly where it was put.
    pub fn align(&self, p: P, anchors: &[P], skip: &[u64], rules: SnapRules, reach: f64) -> Option<Aligned> {
        let moving = |w: &Wall| skip.contains(&w.a) || skip.contains(&w.b);
        let mut best: Option<((bool, f64), Guide)> = None;
        for (id, _) in self.walls.iter().filter(|(_, w)| !moving(w)) {
            let Some((a, b)) = self.ends(*id) else { continue };
            let len = dist(a, b);
            if len < MIN_LENGTH {
                continue;
            }
            let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
            let near = |q: P| dist(q, closest_on(q, a, b)) <= GUIDE_NEAR;
            for &from in anchors.iter().filter(|q| near(**q) || near(p)) {
                // a wall meeting the anchor is the likeliest thing to line up with
                let joined = dist(from, a) < SAME_POINT || dist(from, b) < SAME_POINT;
                let v = [p[0] - from[0], p[1] - from[1]];
                for (dir, kind) in [(d, GuideKind::Parallel), ([-d[1], d[0]], GuideKind::Right)] {
                    let along = v[0] * dir[0] + v[1] * dir[1];
                    let off = (v[0] * dir[1] - v[1] * dir[0]).abs();
                    let rank = (!joined, off);
                    if along.abs() < GUIDE_MIN_LENGTH || off > reach || best.is_some_and(|x| x.0 <= rank) {
                        continue;
                    }
                    let length = if rules.grid && along.round() != 0.0 { along.round() } else { along };
                    let to = [from[0] + dir[0] * length, from[1] + dir[1] * length];
                    best = Some((rank, Guide { from, to, kind, wall: Some(*id) }));
                }
            }
        }
        if let Some((_, g)) = best {
            return Some(Aligned { point: g.to, guides: vec![g] });
        }

        let base = if rules.grid { [p[0].round(), p[1].round()] } else { p };
        let mut points: Vec<P> = self.verts.iter().filter(|(id, _)| !skip.contains(id)).map(|(_, q)| *q).collect();
        points.extend(self.walls.iter().filter(|(_, w)| !moving(w)).filter_map(|(id, _)| {
            let (a, b) = self.ends(*id)?;
            Some([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])
        }));
        points.extend(anchors);
        let level_with = |axis: usize| {
            points
                .iter()
                .filter(|q| (q[axis] - base[axis]).abs() <= reach && dist(**q, base) > MIN_LENGTH)
                .min_by(|x, y| dist(**x, base).total_cmp(&dist(**y, base)))
                .copied()
        };
        let (x, z) = (level_with(0), level_with(1));
        if x.is_none() && z.is_none() {
            return None;
        }
        let point = [x.map_or(base[0], |q| q[0]), z.map_or(base[1], |q| q[1])];
        let guides = [x, z].into_iter().flatten().map(|from| Guide { from, to: point, kind: GuideKind::Line, wall: None }).collect();
        Some(Aligned { point, guides })
    }

    /// Puts a lamp in the level and gives its id.
    pub fn add_lamp(&mut self, at: [f64; 3]) -> u64 {
        let id = self.new_id();
        self.lamps.insert(id, Lamp { at, color: [1.0, 1.0, 1.0], brightness: DEFAULT_BRIGHTNESS, range: DEFAULT_RANGE });
        id
    }

    /// Cuts a wall in two at `p`. The first half keeps the wall's id, the second is a new wall
    /// with the same properties. Gives the vertex at the cut.
    pub fn split_wall(&mut self, wall: u64, p: P) -> Option<u64> {
        let old = self.walls.get(&wall)?.clone();
        let cut = dist(*self.verts.get(&old.a)?, p);
        let v = self.add_vertex(p);
        self.walls.get_mut(&wall)?.b = v;
        let id = self.new_id();
        self.walls.insert(id, Wall { a: v, ..old });
        // doors and windows past the cut go with the second half
        for o in self.openings.values_mut().filter(|o| o.wall == wall && o.along > cut) {
            o.wall = id;
            o.along -= cut;
        }
        // shapes cut in it go with the half they're in, and one across the cut is in both
        let shapes: Vec<(u64, Cut)> = self.cuts.iter().filter(|(_, c)| c.wall == wall).map(|(k, c)| (*k, c.clone())).collect();
        for (k, c) in shapes {
            let (lo, hi) = c.points.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
            let second = Cut { wall: id, points: c.points.iter().map(|p| [p[0] - cut, p[1]]).collect() };
            if lo >= cut {
                self.cuts.insert(k, second);
            } else if hi > cut {
                let k = self.new_id();
                self.cuts.insert(k, second);
            }
        }
        Some(v)
    }

    /// The vertex for a snap result, making it (and splitting a wall) if needed.
    fn vertex_for(&mut self, s: Snap) -> Option<u64> {
        match s {
            Snap::Vertex(v) => self.verts.contains_key(&v).then_some(v),
            Snap::Free(p) | Snap::OnWall(_, p) => {
                if let Some(v) = self.vertex_at(p) {
                    return Some(v);
                }
                match self.wall_through(p, None) {
                    Some(w) => self.split_wall(w, p),
                    None => Some(self.add_vertex(p)),
                }
            }
        }
    }

    /// Adds a wall between two snap results. If it would be too short, or a copy of a wall
    /// that's already there, nothing changes and it gives `None`.
    pub fn add_wall(&mut self, a: Snap, b: Snap, height: f64, thickness: f64) -> Option<u64> {
        if dist(self.point_of(a), self.point_of(b)) < MIN_LENGTH {
            return None;
        }
        let before = self.clone();
        let added = (|| {
            let (va, vb) = (self.vertex_for(a)?, self.vertex_for(b)?);
            let copy = self.walls.values().any(|w| (w.a == va && w.b == vb) || (w.a == vb && w.b == va));
            if va == vb || copy {
                return None;
            }
            let id = self.new_id();
            self.walls.insert(id, Wall { a: va, b: vb, height, thickness, surface: None, finish: Finish::default() });
            Some(id)
        })();
        if added.is_none() {
            *self = before;
        }
        added
    }

    pub fn move_vertex(&mut self, v: u64, p: P) {
        if let Some(q) = self.verts.get_mut(&v) {
            *q = p;
        }
    }

    /// Replaces vertex `from` with `to`. Walls this collapses or duplicates are removed.
    fn merge(&mut self, from: u64, to: u64) {
        if from == to {
            return;
        }
        for w in self.walls.values_mut() {
            if w.a == from {
                w.a = to;
            }
            if w.b == from {
                w.b = to;
            }
        }
        self.verts.remove(&from);
        for f in self.floors.values_mut() {
            for c in f.corners.iter_mut().filter(|c| **c == from) {
                *c = to;
            }
            f.corners.dedup();
            while f.corners.len() > 1 && f.corners.first() == f.corners.last() {
                f.corners.pop();
            }
        }
        self.floors.retain(|_, f| f.corners.len() >= 3);
        let mut seen = vec![];
        self.walls.retain(|_, w| {
            let pair = (w.a.min(w.b), w.a.max(w.b));
            let keep = w.a != w.b && !seen.contains(&pair);
            seen.push(pair);
            keep
        });
    }

    /// Finishes dragging vertex `v`: joins it to whatever it was dropped on.
    pub fn attach(&mut self, v: u64, s: Snap) {
        match s {
            Snap::Free(_) => {}
            Snap::Vertex(t) => self.merge(v, t),
            Snap::OnWall(_, p) => {
                self.move_vertex(v, p);
                if let Some(cut) = self.wall_through(p, Some(v)).and_then(|w| self.split_wall(w, p)) {
                    self.merge(v, cut);
                }
            }
        }
        // a wall dragged down to nothing is gone, not a speck left in the level
        for id in self.walls_at(v) {
            if self.length(id) < MIN_LENGTH {
                self.repair(&Fix::Collapse(id));
            }
        }
        self.prune();
    }

    pub fn walls_at(&self, v: u64) -> Vec<u64> {
        self.walls.iter().filter(|(_, w)| w.a == v || w.b == v).map(|(id, _)| *id).collect()
    }

    /// How far a wall runs from the line through `a` and `b`, if it's parallel to it.
    fn parallel_offset(&self, wall: u64, a: P, b: P) -> Option<f64> {
        let (c, d) = self.ends(wall)?;
        let (u, v) = ([d[0] - c[0], d[1] - c[1]], [b[0] - a[0], b[1] - a[1]]);
        let lengths = (u[0].hypot(u[1]) * v[0].hypot(v[1])).max(1e-12);
        ((u[0] * v[1] - u[1] * v[0]).abs() / lengths < NEARLY_PARALLEL).then(|| dist(c, closest_on_line(c, a, b)))
    }

    fn links(&self) -> Links {
        let mut links = Links::new();
        for (id, w) in &self.walls {
            links.entry(w.a).or_default().push(*id);
            links.entry(w.b).or_default().push(*id);
        }
        links
    }

    /// What vertex `v` looks like it was meant to join: a loose end looks up to `range` away,
    /// anything else only counts if it's in exactly the same place.
    fn meant_to_join(&self, v: u64, range: f64, links: &Links, corners: &Cells, spans: &Cells) -> Option<(Snap, P)> {
        let p = *self.verts.get(&v)?;
        let own = links.get(&v).cloned().unwrap_or_default();
        let mut close = vec![v];
        for w in own.iter().filter_map(|id| self.walls.get(id)) {
            close.extend([w.a, w.b]);
        }
        let loose = own.len() == 1;
        let reach = if loose { range } else { SAME_POINT };
        // walls side by side are deliberate however close they are, so that's never a gap
        let beside = |a: P, b: P| loose && self.parallel_offset(own[0], a, b).is_some_and(|d| d > NEARLY_PARALLEL);
        // and a wall running along another is an overlap, which `check` reports as one problem
        let along = |a: P, b: P| own.iter().any(|w| self.parallel_offset(*w, a, b).is_some_and(|d| d <= NEARLY_PARALLEL));
        let (lo, hi) = box_around(p, p, reach + SAME_POINT);
        let corner = corners
            .near(lo, hi)
            .into_iter()
            .filter_map(|t| Some((t, *self.verts.get(&t)?)))
            .filter(|(t, q)| {
                !close.contains(t)
                    && dist(p, *q) <= reach
                    && !links.get(t).is_some_and(|walls| walls.iter().any(|w| self.ends(*w).is_some_and(|(a, b)| beside(a, b))))
            })
            .min_by(|x, y| dist(p, x.1).total_cmp(&dist(p, y.1)))
            .map(|(t, q)| (Snap::Vertex(t), q));
        if corner.is_some() {
            return corner;
        }
        spans
            .near(lo, hi)
            .into_iter()
            .filter(|id| self.walls.get(id).is_some_and(|w| !close.contains(&w.a) && !close.contains(&w.b)))
            .filter_map(|id| {
                let (a, b) = self.ends(id)?;
                let q = closest_on(p, a, b);
                (dist(p, q) <= reach && inside(q, a, b) && !beside(a, b) && !along(a, b)).then_some((Snap::OnWall(id, q), q))
            })
            .min_by(|x, y| dist(p, x.1).total_cmp(&dist(p, y.1)))
    }

    /// Things in the level that are probably mistakes, each with a way to put it right. Nothing
    /// here changes the level: openings wider than `range` and deliberate layouts are left alone,
    /// and a fix only happens when someone asks for it.
    pub fn check(&self, range: f64) -> Vec<Issue> {
        // squares about one wall across, whatever the size of the level
        let size = self.bounds().map_or(1.0, |(lo, hi)| (hi[0] - lo[0]).max(hi[1] - lo[1]) / (self.walls.len().max(1) as f64).sqrt());
        let mut out = self.check_in_squares(range, size.max(range * 2.0).max(1.0));
        out.extend(self.check_openings());
        out
    }

    /// Doors and windows that don't fit their wall, or overlap the one before them.
    fn check_openings(&self) -> Vec<Issue> {
        let mut out = vec![];
        let name = |o: &Opening| if o.kind == OpeningKind::Door { "Door" } else { "Window" };
        for wall in self.walls.keys() {
            let ids = self.openings_in(*wall);
            for (i, id) in ids.iter().enumerate() {
                let (o, Some((at, _))) = (&self.openings[id], self.opening_at(*id)) else { continue };
                if !self.opening_fits(*id) {
                    out.push(Issue { what: format!("{} doesn't fit", name(o)), size: None, at, to: None, fix: Fix::FitOpening(*id) });
                } else if let Some(before) = i.checked_sub(1).map(|j| &self.openings[&ids[j]]) {
                    let gap = (o.along - o.width / 2.0) - (before.along + before.width / 2.0);
                    if gap < 0.0 {
                        out.push(Issue { what: format!("{} overlaps", name(o)), size: Some(-gap), at, to: None, fix: Fix::Separate(ids[i - 1], *id) });
                    }
                }
            }
        }
        out
    }

    fn check_in_squares(&self, range: f64, size: f64) -> Vec<Issue> {
        let mut out = vec![];
        let walls: Vec<(u64, P, P)> = self.walls.keys().filter_map(|id| self.ends(*id).map(|(a, b)| (*id, a, b))).collect();
        for (id, a, b) in &walls {
            if dist(*a, *b) < MIN_LENGTH {
                out.push(Issue { what: "Wall too short".to_string(), size: Some(dist(*a, *b)), at: *a, to: Some(*b), fix: Fix::Collapse(*id) });
            }
        }
        let links = self.links();
        let (mut corners, mut spans) = (Cells::new(size), Cells::new(size));
        for (v, p) in &self.verts {
            corners.add(*v, *p, *p);
        }
        for (id, a, b) in &walls {
            spans.add(*id, *a, *b);
        }
        let mut pairs = BTreeSet::new();
        for (v, p) in &self.verts {
            let Some((target, q)) = self.meant_to_join(*v, range, &links, &corners, &spans) else { continue };
            if let Snap::Vertex(t) = target {
                if !pairs.insert((*v.min(&t), *v.max(&t))) {
                    continue;
                }
            }
            let gap = dist(*p, q);
            let (what, size) = if gap < SAME_POINT { ("Corner not joined", None) } else { ("Gap", Some(gap)) };
            out.push(Issue { what: what.to_string(), size, at: *p, to: Some(q), fix: Fix::Attach(vec![(*v, target)]) });
        }
        for (one, a, b) in &walls {
            let (lo, hi) = box_around(*a, *b, SAME_POINT);
            for two in spans.near(lo, hi).iter().filter(|two| *two > one) {
                let Some((c, d)) = self.ends(*two) else { continue };
                let (c, d) = (&c, &d);
                if dist(*a, *b) < MIN_LENGTH || dist(*c, *d) < MIN_LENGTH {
                    continue;
                }
                let (u, w) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
                let cross = u[0] * w[1] - u[1] * w[0];
                let to_c = [c[0] - a[0], c[1] - a[1]];
                if cross.abs() / (dist(*a, *b) * dist(*c, *d)) < SAME_POINT {
                    let (Some(wall_one), Some(wall_two)) = (self.walls.get(one), self.walls.get(two)) else { continue };
                    let ends = [(wall_two.a, *c, *one, *a, *b), (wall_two.b, *d, *one, *a, *b), (wall_one.a, *a, *two, *c, *d), (wall_one.b, *b, *two, *c, *d)];
                    let cuts: Vec<(u64, Snap)> =
                        ends.iter().filter(|e| inside(e.1, e.3, e.4)).map(|e| (e.0, Snap::OnWall(e.2, e.1))).collect();
                    if let Some(first) = cuts.first() {
                        out.push(Issue { what: "Walls overlap".to_string(), size: None, at: self.point_of(first.1), to: None, fix: Fix::Attach(cuts) });
                    }
                } else {
                    let t = (to_c[0] * w[1] - to_c[1] * w[0]) / cross;
                    let s = (to_c[0] * u[1] - to_c[1] * u[0]) / cross;
                    let at = [a[0] + u[0] * t, a[1] + u[1] * t];
                    if t > 0.0 && t < 1.0 && s > 0.0 && s < 1.0 && inside(at, *a, *b) && inside(at, *c, *d) {
                        out.push(Issue { what: "Walls cross".to_string(), size: None, at, to: None, fix: Fix::Cut(*one, *two, at) });
                    }
                }
            }
        }
        out
    }

    /// Carries out a fix from `check`.
    pub fn repair(&mut self, fix: &Fix) {
        match fix {
            Fix::Attach(joins) => {
                for (v, target) in joins {
                    self.attach(*v, *target);
                }
            }
            Fix::Collapse(wall) => {
                if let Some(w) = self.walls.get(wall).cloned() {
                    self.merge(w.b, w.a);
                }
            }
            Fix::Cut(one, two, at) => {
                if let (Some(v), Some(cut)) = (self.split_wall(*one, *at), self.split_wall(*two, *at)) {
                    self.merge(cut, v);
                }
            }
            Fix::FitOpening(id) => {
                if let Some(mut o) = self.openings.get(id).cloned() {
                    self.fit_opening(&mut o);
                    self.openings.insert(*id, o);
                }
            }
            Fix::Separate(first, id) => {
                let past = self.openings.get(first).map(|f| f.along + f.width / 2.0);
                if let (Some(past), Some(mut o)) = (past, self.openings.get(id).cloned()) {
                    o.along = past + o.width / 2.0 + 0.1;
                    self.fit_opening(&mut o);
                    self.openings.insert(*id, o);
                }
            }
            Fix::ClearTexture(file) => {
                for w in self.walls.values_mut() {
                    if w.surface.as_ref().is_some_and(|s| s.file == *file) {
                        w.surface = None;
                    }
                }
            }
        }
        self.prune();
    }

    /// How many separate groups of connected walls there are.
    pub fn parts(&self) -> usize {
        self.groups().len()
    }

    /// The walls of each separate part, in order of their lowest wall, each part's walls in order.
    /// What the editor's hierarchy shows as folders.
    pub fn groups(&self) -> Vec<Vec<u64>> {
        let mut group: HashMap<u64, u64> = self.verts.keys().map(|v| (*v, *v)).collect();
        // every look-up shortens the way to the top, so long chains of walls stay quick
        fn root(group: &mut HashMap<u64, u64>, v: u64) -> u64 {
            let mut top = v;
            while let Some(up) = group.get(&top).copied().filter(|up| *up != top) {
                top = up;
            }
            let mut at = v;
            while at != top {
                at = group.insert(at, top).unwrap_or(top);
            }
            top
        }
        for w in self.walls.values() {
            let (a, b) = (root(&mut group, w.a), root(&mut group, w.b));
            group.insert(a, b);
        }
        // walls come in id order, so each part's first wall is its lowest
        let mut order: HashMap<u64, usize> = HashMap::new();
        let mut out: Vec<Vec<u64>> = vec![];
        for (id, w) in &self.walls {
            let top = root(&mut group, w.a);
            let n = *order.entry(top).or_insert_with(|| {
                out.push(vec![]);
                out.len() - 1
            });
            out[n].push(*id);
        }
        out
    }

    /// How many wall ends aren't joined to anything.
    pub fn open_ends(&self) -> usize {
        let links = self.links();
        self.verts.keys().filter(|v| links.get(v).is_some_and(|walls| walls.len() == 1)).count()
    }

    /// Puts a texture on some walls. A wall that already has one keeps its tiling.
    pub fn paint(&mut self, walls: &[u64], file: &str) {
        for id in walls {
            if let Some(w) = self.walls.get_mut(id) {
                let (tile, fit) = w.surface.as_ref().map_or((DEFAULT_TILE, false), |s| (s.tile, s.fit));
                w.surface = Some(Surface { file: file.to_string(), tile, fit });
            }
        }
    }

    /// The walls a flood from `wall` reaches: joined to it corner by corner, and looking the same
    /// as it does now. A different texture is where the flood stops, like a fill in a paint program.
    pub fn region(&self, wall: u64) -> Vec<u64> {
        let Some(start) = self.walls.get(&wall) else { return vec![] };
        let look = |w: &Wall| w.surface.as_ref().map(|s| s.file.clone());
        let mut at: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for (id, w) in self.walls.iter().filter(|(_, w)| look(w) == look(start)) {
            at.entry(w.a).or_default().push(*id);
            at.entry(w.b).or_default().push(*id);
        }
        let (mut found, mut next) = (BTreeSet::from([wall]), vec![wall]);
        while let Some(id) = next.pop() {
            let w = &self.walls[&id];
            for neighbour in [w.a, w.b].iter().filter_map(|v| at.get(v)).flatten() {
                if found.insert(*neighbour) {
                    next.push(*neighbour);
                }
            }
        }
        found.into_iter().collect()
    }

    /// Every texture the level uses.
    pub fn textures(&self) -> Vec<String> {
        let files: BTreeSet<&String> = self.walls.values().filter_map(|w| w.surface.as_ref()).chain(self.floors.values().filter_map(|f| f.surface.as_ref())).map(|s| &s.file).collect();
        files.into_iter().cloned().collect()
    }

    pub fn delete_wall(&mut self, wall: u64) {
        self.walls.remove(&wall);
        self.prune();
    }

    /// Removes vertices no wall or floor uses, and doors and windows whose wall has gone.
    fn prune(&mut self) {
        let used: BTreeSet<u64> = self.walls.values().flat_map(|w| [w.a, w.b]).chain(self.floors.values().flat_map(|f| f.corners.iter().copied())).collect();
        self.verts.retain(|id, _| used.contains(id));
        let walls = &self.walls;
        self.openings.retain(|_, o| walls.contains_key(&o.wall));
        self.cuts.retain(|_, c| walls.contains_key(&c.wall));
    }

    /// Cuts a door or window into a wall, its middle as near `p` as fits. `None` if there's no
    /// such wall.
    pub fn add_opening(&mut self, wall: u64, kind: OpeningKind, p: P) -> Option<u64> {
        let (a, b) = self.ends(wall)?;
        let along = dist(a, closest_on(p, a, b));
        let mut o = Opening::new(wall, kind, along);
        self.fit_opening(&mut o);
        let id = self.new_id();
        self.openings.insert(id, o);
        Some(id)
    }

    /// Moves and shrinks an opening as little as needed to fit inside its wall.
    pub fn fit_opening(&self, o: &mut Opening) {
        let (Some(w), Some(len)) = (self.walls.get(&o.wall), self.ends(o.wall).map(|(a, b)| dist(a, b))) else { return };
        o.width = o.width.clamp(MIN_PIECE, (len - 2.0 * MIN_PIECE).max(MIN_PIECE));
        o.along = o.along.clamp(o.width / 2.0 + MIN_PIECE, (len - o.width / 2.0 - MIN_PIECE).max(o.width / 2.0 + MIN_PIECE));
        o.sill = o.sill.clamp(0.0, (w.height - MIN_PIECE * 2.0).max(0.0));
        o.height = o.height.clamp(MIN_PIECE, (w.height - o.sill - MIN_PIECE).max(MIN_PIECE));
    }

    /// Whether an opening is as it would be after `fit_opening`: inside its wall, clear of its
    /// ends and top.
    pub fn opening_fits(&self, id: u64) -> bool {
        let Some(o) = self.openings.get(&id) else { return true };
        let mut fitted = o.clone();
        self.fit_opening(&mut fitted);
        let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
        near(fitted.along, o.along) && near(fitted.width, o.width) && near(fitted.sill, o.sill) && near(fitted.height, o.height)
    }

    /// The openings in a wall, in order along it.
    pub fn openings_in(&self, wall: u64) -> Vec<u64> {
        let mut ids: Vec<u64> = self.openings.iter().filter(|(_, o)| o.wall == wall).map(|(id, _)| *id).collect();
        ids.sort_by(|x, y| self.openings[x].along.total_cmp(&self.openings[y].along).then(x.cmp(y)));
        ids
    }

    /// Where an opening's middle is on the ground, and which way its wall runs (length 1).
    pub fn opening_at(&self, id: u64) -> Option<(P, P)> {
        let o = self.openings.get(&id)?;
        let (a, b) = self.ends(o.wall)?;
        let len = dist(a, b).max(1e-12);
        let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        Some(([a[0] + d[0] * o.along, a[1] + d[1] * o.along], d))
    }

    /// The pieces a wall is drawn and made solid as, with its doors, windows and cut shapes cut
    /// out.
    pub fn pieces(&self, wall: u64, b: &WallBox) -> Pieces {
        let Some((a, _)) = self.ends(wall) else { return Pieces { solid: vec![*b], glass: vec![], strips: None } };
        let holes: Vec<Hole> = self
            .openings_in(wall)
            .iter()
            .map(|id| {
                let o = &self.openings[id];
                Hole { along: o.along, width: o.width, sill: o.sill, height: o.height, glass: o.glass }
            })
            .collect();
        let cuts = self.cuts_in(wall);
        if cuts.is_empty() {
            return cut_holes(b, a, &holes);
        }
        // with shapes cut in it, the wall is the strips of its face left round them all, doors and
        // windows included
        let d = wall_direction(b);
        let start = (a[0] - b.center[0]) * d[0] + (a[1] - b.center[2]) * d[1];
        let outlines: Vec<Vec<P>> = holes
            .iter()
            .map(|h| {
                let (x0, x1, y0, y1) = (start + h.along - h.width / 2.0, start + h.along + h.width / 2.0, h.sill, h.sill + h.height);
                vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
            })
            .chain(cuts.iter().map(|id| self.cuts[id].points.iter().map(|p| [start + p[0], p[1]]).collect()))
            .collect();
        let strips = shape::cut_face(b.size[0], b.size[1], &outlines);
        Pieces { solid: solid_boxes(b, &strips), glass: cut_holes(b, a, &holes).glass, strips: Some(strips) }
    }

    /// The door or window at a point on the face of a wall, if there's one there: how a click
    /// picks an opening in 3D.
    pub fn opening_hit(&self, wall: u64, b: &WallBox, at: [f64; 3]) -> Option<u64> {
        let (a, _) = self.ends(wall)?;
        let d = wall_direction(b);
        let along = (at[0] - a[0]) * d[0] + (at[2] - a[1]) * d[1];
        self.openings_in(wall).into_iter().find(|id| {
            let o = &self.openings[id];
            (along - o.along).abs() <= o.width / 2.0 + 0.05 && at[1] >= o.sill - 0.05 && at[1] <= o.sill + o.height + 0.05
        })
    }

    pub fn delete_opening(&mut self, id: u64) {
        self.openings.remove(&id);
    }

    /// Cuts a shape right through a wall: `points` are its outline, in meters along the wall from
    /// its first corner and up. `None` if there's no such wall, or the shape has no area or misses
    /// the wall.
    pub fn add_cut(&mut self, wall: u64, points: Vec<P>) -> Option<u64> {
        let (w, len) = (self.walls.get(&wall)?, self.length(wall));
        if points.len() < 3 || points.iter().flatten().any(|x| !x.is_finite()) || shape::signed_area(&points).abs() < 2e-4 {
            return None;
        }
        let (lo, hi) = points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
        if hi[0] <= 0.0 || lo[0] >= len || hi[1] <= 0.0 || lo[1] >= w.height {
            return None;
        }
        let id = self.new_id();
        self.cuts.insert(id, Cut { wall, points });
        Some(id)
    }

    /// The shapes cut in a wall, oldest first.
    pub fn cuts_in(&self, wall: u64) -> Vec<u64> {
        self.cuts.iter().filter(|(_, c)| c.wall == wall).map(|(id, _)| *id).collect()
    }

    /// The cut shape at a point on the face of a wall, if there's one there: the newest, if they
    /// overlap.
    pub fn cut_hit(&self, wall: u64, b: &WallBox, at: [f64; 3]) -> Option<u64> {
        let (a, _) = self.ends(wall)?;
        let d = wall_direction(b);
        let along = (at[0] - a[0]) * d[0] + (at[2] - a[1]) * d[1];
        self.cuts_in(wall).into_iter().rev().find(|id| shape::contains(&self.cuts[id].points, [along, at[1] - (b.center[1] - b.size[1] / 2.0)]))
    }

    pub fn delete_cut(&mut self, id: u64) {
        self.cuts.remove(&id);
    }

    /// Where a floor's corners are, in order round it.
    pub fn outline(&self, floor: u64) -> Option<Vec<P>> {
        self.floors.get(&floor)?.corners.iter().map(|c| self.verts.get(c).copied()).collect()
    }

    /// The smallest room the walls close in around `p`, as its corners in order round it.
    pub fn room_at(&self, p: P) -> Option<Vec<u64>> {
        let mut links: HashMap<u64, Vec<u64>> = HashMap::new();
        for w in self.walls.values() {
            links.entry(w.a).or_default().push(w.b);
            links.entry(w.b).or_default().push(w.a);
        }
        // a doorway left as a gap still closes the room: wall ends facing each other across a
        // small gap are joined for this, nearest first
        let ends: Vec<(u64, P)> = links.iter().filter(|(_, n)| n.len() == 1).filter_map(|(v, _)| Some((*v, *self.verts.get(v)?))).collect();
        let mut pairs: Vec<(f64, u64, u64)> = vec![];
        for (i, (a, pa)) in ends.iter().enumerate() {
            for (b, pb) in &ends[i + 1..] {
                let d = dist(*pa, *pb);
                if d <= DOORWAY {
                    pairs.push((d, *a, *b));
                }
            }
        }
        pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
        let mut joined: BTreeSet<u64> = BTreeSet::new();
        for (_, a, b) in pairs {
            if !joined.contains(&a) && !joined.contains(&b) {
                joined.extend([a, b]);
                links.entry(a).or_default().push(b);
                links.entry(b).or_default().push(a);
            }
        }
        let at = |v: u64| self.verts.get(&v).copied();
        shape::rooms(&links, &at)
            .into_iter()
            .filter_map(|r| {
                let pts: Vec<P> = r.iter().filter_map(|v| at(*v)).collect();
                shape::contains(&pts, p).then(|| (shape::signed_area(&pts).abs(), r))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    }

    /// Fills the room around `p` with a floor, or a ceiling resting on top of its walls. Gives
    /// the new one's id, or `None` if there's no closed room there or it already has one.
    pub fn fill_room(&mut self, p: P, ceiling: bool) -> Option<u64> {
        let corners = self.room_at(p)?;
        let mut sorted = corners.clone();
        sorted.sort_unstable();
        let taken = self.floors.values().any(|f| {
            let mut c = f.corners.clone();
            c.sort_unstable();
            f.ceiling == ceiling && c == sorted
        });
        if taken {
            return None;
        }
        // a ceiling sits on the lowest wall round the room
        let n = corners.len();
        let height = (0..n)
            .filter_map(|i| self.walls.values().find(|w| (w.a == corners[i] && w.b == corners[(i + 1) % n]) || (w.b == corners[i] && w.a == corners[(i + 1) % n])))
            .map(|w| w.height)
            .fold(f64::MAX, f64::min);
        let height = if height == f64::MAX { DEFAULT_HEIGHT } else { height };
        let (bottom, thickness) = if ceiling { (height, CEILING_THICKNESS) } else { (0.0, FLOOR_THICKNESS) };
        let id = self.new_id();
        self.floors.insert(id, Floor { corners, bottom, thickness, ceiling, surface: None, finish: Finish::default() });
        Some(id)
    }

    /// A floor of its own corners covering a box on the ground, for floors without walls round them.
    pub fn add_floor_box(&mut self, a: P, b: P, ceiling: bool) -> Option<u64> {
        let (lo, hi) = box_around(a, b, 0.0);
        if hi[0] - lo[0] < MIN_LENGTH || hi[1] - lo[1] < MIN_LENGTH {
            return None;
        }
        let corners = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]].map(|p| self.vertex_at(p).unwrap_or_else(|| self.add_vertex(p)));
        let (bottom, thickness) = if ceiling { (DEFAULT_HEIGHT, CEILING_THICKNESS) } else { (0.0, FLOOR_THICKNESS) };
        let id = self.new_id();
        self.floors.insert(id, Floor { corners: corners.to_vec(), bottom, thickness, ceiling, surface: None, finish: Finish::default() });
        Some(id)
    }

    pub fn delete_floor(&mut self, floor: u64) {
        self.floors.remove(&floor);
        self.prune();
    }

    /// The floor under a point on the ground: the highest one there of the ones `keep` says.
    #[cfg_attr(not(feature = "engine"), allow(dead_code))]
    pub fn pick_floor_where(&self, p: P, keep: impl Fn(&Floor) -> bool) -> Option<u64> {
        self.floors
            .iter()
            .filter(|(_, f)| keep(f))
            .filter(|(id, _)| self.outline(**id).is_some_and(|o| shape::contains(&o, p)))
            .max_by(|a, b| a.1.bottom.total_cmp(&b.1.bottom))
            .map(|(id, _)| *id)
    }

    /// The first floor a ray hits, on its top or underside, with how far along the ray, of the
    /// ones `keep` says.
    #[cfg_attr(not(feature = "engine"), allow(dead_code))]
    pub fn pick_floor_ray_where(&self, from: [f64; 3], dir: [f64; 3], keep: impl Fn(&Floor) -> bool) -> Option<(u64, f64)> {
        let mut best: Option<(u64, f64)> = None;
        for (id, f) in self.floors.iter().filter(|(_, f)| keep(f)) {
            let Some(o) = self.outline(*id) else { continue };
            for y in [f.bottom + f.thickness, f.bottom] {
                if dir[1].abs() < 1e-12 {
                    continue;
                }
                let t = (y - from[1]) / dir[1];
                if t > 0.0 && shape::contains(&o, [from[0] + dir[0] * t, from[2] + dir[2] * t]) && best.is_none_or(|b| t < b.1) {
                    best = Some((*id, t));
                }
            }
        }
        best
    }

    /// The slab a floor makes, ready to draw.
    pub fn floor_slab(&self, floor: u64) -> Option<shape::Slab> {
        let f = self.floors.get(&floor)?;
        let (tile, fit) = f.surface.as_ref().map_or((DEFAULT_TILE, false), |s| (s.tile, s.fit));
        shape::slab(&self.outline(floor)?, f.bottom, f.thickness, tile, fit)
    }

    /// Whether wall `id` should reach past vertex `v` to fill a corner: yes if another wall
    /// meets it there, unless a wall carries straight on (they'd overlap and flicker).
    fn fills_corner(&self, id: u64, around: &[u64], dir: P) -> bool {
        let mut others = around.iter().filter(|o| **o != id).peekable();
        others.peek().is_some()
            && !others.any(|o| {
                self.ends(*o).is_some_and(|(a, b)| {
                    let len = dist(a, b).max(1e-12);
                    ((b[0] - a[0]) * dir[1] - (b[1] - a[1]) * dir[0]).abs() / len < 1e-6
                })
            })
    }

    /// The box for a wall. An end joined to another wall reaches half a thickness further,
    /// so corners are filled in instead of showing a notch.
    pub fn wall_box(&self, wall: u64) -> Option<WallBox> {
        let w = self.walls.get(&wall)?;
        self.box_between(wall, &self.walls_at(w.a), &self.walls_at(w.b))
    }

    /// The walls whose boxes change when these corners move and these walls change size: the
    /// walls at the corners, and the walls at their far ends, whose ends may now fill the
    /// corner or not. Each once, in order.
    pub fn reshaped_by(&self, corners: &[u64], walls: &[u64]) -> Vec<u64> {
        let mut near: Vec<u64> = walls.to_vec();
        for v in corners {
            for w in self.walls_at(*v) {
                if let Some(wall) = self.walls.get(&w) {
                    near.extend(self.walls_at(if wall.a == *v { wall.b } else { wall.a }));
                }
                near.push(w);
            }
        }
        near.sort_unstable();
        near.dedup();
        near
    }

    /// Every wall's box. Far quicker than asking for them one at a time.
    pub fn boxes(&self) -> BTreeMap<u64, WallBox> {
        let links = self.links();
        let none = vec![];
        let around = |v: u64| links.get(&v).unwrap_or(&none);
        self.walls.iter().filter_map(|(id, w)| Some((*id, self.box_between(*id, around(w.a), around(w.b))?))).collect()
    }

    /// A wall's box, given the walls at each of its ends.
    fn box_between(&self, wall: u64, at_a: &[u64], at_b: &[u64]) -> Option<WallBox> {
        let w = self.walls.get(&wall)?;
        let (a, b) = self.ends(wall)?;
        let len = dist(a, b);
        if len == 0.0 {
            return None;
        }
        let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        let ext = |around: &[u64]| if self.fills_corner(wall, around, d) { w.thickness / 2.0 } else { 0.0 };
        let (ea, eb) = (ext(at_a), ext(at_b));
        let mid = |i: usize| (a[i] + b[i]) / 2.0 + d[i] * (eb - ea) / 2.0;
        Some(WallBox {
            center: [mid(0), w.height / 2.0, mid(1)],
            size: [len + ea + eb, w.height, w.thickness],
            yaw: (-d[1]).atan2(d[0]).to_degrees(),
        })
    }

    /// The wall nearest to a point on the ground, within `reach` of its surface.
    #[cfg_attr(not(feature = "engine"), allow(dead_code))]
    pub fn pick_ground(&self, p: P, reach: f64) -> Option<u64> {
        self.walls
            .iter()
            .filter_map(|(id, w)| {
                let (a, b) = self.ends(*id)?;
                let d = dist(p, closest_on(p, a, b));
                (d <= w.thickness / 2.0 + reach).then_some((*id, d))
            })
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|x| x.0)
    }

    /// The first wall a ray hits (the ray in x, y, z), with how far along the ray it is.
    pub fn pick_ray(&self, from: [f64; 3], dir: [f64; 3]) -> Option<(u64, f64)> {
        Level::ray_into(&self.boxes(), from, dir)
    }

    /// The same, for someone who's already holding the boxes.
    pub fn ray_into(boxes: &BTreeMap<u64, WallBox>, from: [f64; 3], dir: [f64; 3]) -> Option<(u64, f64)> {
        let mut best: Option<(u64, f64)> = None;
        for (id, b) in boxes {
            let (sin, cos) = b.yaw.to_radians().sin_cos();
            // into the wall's own axes, where it's a plain box
            let o = [from[0] - b.center[0], from[1] - b.center[1], from[2] - b.center[2]];
            let local = |v: [f64; 3]| [v[0] * cos - v[2] * sin, v[1], v[0] * sin + v[2] * cos];
            let (lo, ld) = (local(o), local(dir));
            let (mut near, mut far) = (0.0f64, f64::MAX);
            let mut hit = true;
            for i in 0..3 {
                let half = b.size[i] / 2.0;
                if ld[i].abs() < 1e-12 {
                    hit &= lo[i].abs() <= half;
                } else {
                    let (t1, t2) = ((-half - lo[i]) / ld[i], (half - lo[i]) / ld[i]);
                    near = near.max(t1.min(t2));
                    far = far.min(t1.max(t2));
                }
            }
            if hit && near <= far && best.is_none_or(|x| near < x.1) {
                best = Some((*id, near));
            }
        }
        best
    }

    /// The smallest and largest ground point used, if there are any walls.
    pub fn bounds(&self) -> Option<(P, P)> {
        let mut pts = self.verts.values();
        let first = *pts.next()?;
        Some(pts.fold((first, first), |(lo, hi), p| {
            ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
        }))
    }

    /// Everything wrong with the document, in words. Empty for a good one.
    pub fn problems(&self) -> Vec<String> {
        let mut out = vec![];
        let mut pairs = BTreeSet::new();
        for (id, w) in &self.walls {
            match self.ends(*id) {
                None => out.push(format!("wall {} uses a corner that doesn't exist", id)),
                Some((a, b)) if dist(a, b) < SAME_POINT => out.push(format!("wall {} has no length", id)),
                _ => {}
            }
            if !(w.height > 0.0 && w.thickness > 0.0) {
                out.push(format!("wall {} has no height or thickness", id));
            }
            if !pairs.insert((w.a.min(w.b), w.a.max(w.b))) {
                out.push(format!("wall {} is a copy of another wall", id));
            }
            let f = &w.finish;
            if !((0.0..=1.0).contains(&f.roughness) && (0.0..=1.0).contains(&f.metallic) && f.color.is_none_or(|c| c.iter().all(|x| (0.0..=1.0).contains(x)))) {
                out.push(format!("wall {} has a color, roughness or metal outside 0 to 1", id));
            }
            for file in w.surface.iter().map(|s| &s.file).chain(&f.normal_map) {
                if !stays_inside(file) {
                    out.push(format!("wall {} uses a picture outside the level's folder ({})", id, file));
                }
            }
        }
        for (id, f) in &self.floors {
            if f.corners.len() < 3 || f.corners.iter().any(|c| !self.verts.contains_key(c)) {
                out.push(format!("floor {} uses a corner that doesn't exist, or has fewer than three", id));
            } else if self.floor_slab(*id).is_none() {
                out.push(format!("floor {} has no area, or an outline that crosses itself", id));
            }
            if !(f.thickness > 0.0 && f.bottom.is_finite() && f.thickness.is_finite()) {
                out.push(format!("floor {} has no thickness or a height that can't be", id));
            }
            let fin = &f.finish;
            if !((0.0..=1.0).contains(&fin.roughness) && (0.0..=1.0).contains(&fin.metallic) && fin.color.is_none_or(|c| c.iter().all(|x| (0.0..=1.0).contains(x)))) {
                out.push(format!("floor {} has a color, roughness or metal outside 0 to 1", id));
            }
            for file in f.surface.iter().map(|s| &s.file).chain(&fin.normal_map) {
                if !stays_inside(file) {
                    out.push(format!("floor {} uses a picture outside the level's folder ({})", id, file));
                }
            }
        }
        for (id, o) in &self.openings {
            if !self.walls.contains_key(&o.wall) {
                out.push(format!("opening {} is in a wall that isn't there", id));
            }
            if [o.along, o.width, o.height, o.sill].iter().any(|x| !x.is_finite()) || o.width <= 0.0 || o.height <= 0.0 || o.sill < 0.0 {
                out.push(format!("opening {} has a size or place that can't be", id));
            }
        }
        for (id, c) in &self.cuts {
            if !self.walls.contains_key(&c.wall) {
                out.push(format!("cut {} is in a wall that isn't there", id));
            }
            if c.points.len() < 3 || c.points.iter().flatten().any(|x| !x.is_finite()) {
                out.push(format!("cut {} has an outline that can't be", id));
            }
        }
        if self.time.is_some_and(|t| !(0.0..24.0).contains(&t)) {
            out.push("the level's time of day isn't between 0 and 24".to_string());
        }
        for (id, l) in &self.lamps {
            let numbers = l.at.iter().chain(&l.color).chain([&l.brightness, &l.range]);
            if numbers.clone().any(|x| !x.is_finite()) || l.brightness < 0.0 || l.range <= 0.0 || l.color.iter().any(|x| !(0.0..=1.0).contains(x)) {
                out.push(format!("lamp {} has a brightness, range or color that can't be", id));
            }
        }
        out
    }

    pub fn to_text(&self) -> Result<String, String> {
        crate::json::to_json(&self.to_value())
    }

    pub fn to_value(&self) -> Value {
        let n = |x: f64| Value::Num(x);
        let verts = self.verts.iter().map(|(id, p)| {
            let mut o = Obj::new("dict");
            o.set("id", n(*id as f64));
            o.set("x", n(p[0]));
            o.set("z", n(p[1]));
            Value::obj(o)
        });
        let walls = self.walls.iter().map(|(id, w)| {
            let mut o = Obj::new("dict");
            o.set("id", n(*id as f64));
            o.set("a", n(w.a as f64));
            o.set("b", n(w.b as f64));
            o.set("height", n(w.height));
            o.set("thickness", n(w.thickness));
            write_look(&mut o, &w.surface, &w.finish);
            Value::obj(o)
        });
        let floors = self.floors.iter().map(|(id, f)| {
            let mut o = Obj::new("dict");
            o.set("id", n(*id as f64));
            o.set("corners", Value::list(f.corners.iter().map(|c| n(*c as f64)).collect()));
            o.set("bottom", n(f.bottom));
            o.set("thickness", n(f.thickness));
            if f.ceiling {
                o.set("ceiling", Value::Bool(true));
            }
            write_look(&mut o, &f.surface, &f.finish);
            Value::obj(o)
        });
        let lamps = self.lamps.iter().map(|(id, l)| {
            let three = |v: [f64; 3]| Value::list(v.iter().map(|x| n(*x)).collect());
            let mut o = Obj::new("dict");
            o.set("id", n(*id as f64));
            o.set("position", three(l.at));
            o.set("color", three(l.color));
            o.set("brightness", n(l.brightness));
            o.set("range", n(l.range));
            Value::obj(o)
        });
        let openings = self.openings.iter().map(|(id, op)| {
            let mut o = Obj::new("dict");
            o.set("id", n(*id as f64));
            o.set("wall", n(op.wall as f64));
            o.set("kind", Value::Str(op.kind.name().to_string()));
            o.set("along", n(op.along));
            o.set("width", n(op.width));
            o.set("height", n(op.height));
            o.set("sill", n(op.sill));
            o.set("glass", Value::Bool(op.glass));
            Value::obj(o)
        });
        let cuts = self.cuts.iter().map(|(id, c)| {
            let mut o = Obj::new("dict");
            o.set("id", n(*id as f64));
            o.set("wall", n(c.wall as f64));
            o.set("points", Value::list(c.points.iter().map(|p| Value::list(vec![n(p[0]), n(p[1])])).collect()));
            Value::obj(o)
        });
        let mut doc = Obj::new("dict");
        doc.set("eza_level", n(FORMAT));
        doc.set("revision", n(self.revision as f64));
        doc.set("next_id", n(self.next_id as f64));
        doc.set("vertices", Value::list(verts.collect()));
        doc.set("walls", Value::list(walls.collect()));
        if !self.lamps.is_empty() {
            doc.set("lamps", Value::list(lamps.collect()));
        }
        if !self.floors.is_empty() {
            doc.set("floors", Value::list(floors.collect()));
        }
        if !self.openings.is_empty() {
            doc.set("openings", Value::list(openings.collect()));
        }
        if !self.cuts.is_empty() {
            doc.set("cuts", Value::list(cuts.collect()));
        }
        if let Some(t) = self.time {
            doc.set("time", n(t));
        }
        if let Some(w) = self.weather {
            doc.set("weather", Value::Str(w.name().to_string()));
        }
        let names = |set: &BTreeSet<Group>| Value::list(set.iter().map(|g| Value::Str(g.name().to_string())).collect());
        if !self.hidden.is_empty() {
            doc.set("hidden", names(&self.hidden));
        }
        if !self.locked.is_empty() {
            doc.set("locked", names(&self.locked));
        }
        if !self.tiles.is_empty() {
            doc.set("tiles", self.tiles.to_value());
        }
        if !self.terrain.is_empty() {
            doc.set("terrain", self.terrain.to_value());
        }
        Value::obj(doc)
    }

    pub fn from_text(text: &str) -> Result<Level, String> {
        Level::from_value(&crate::json::from_json(text)?)
    }

    pub fn from_value(doc: &Value) -> Result<Level, String> {
        let Value::Obj(doc) = doc else { return Err("this isn't an Eza level".into()) };
        let Some(Value::Num(format)) = doc.get("eza_level") else { return Err("this isn't an Eza level".into()) };
        if *format > FORMAT {
            return Err(format!("this level was made by a newer Eza (format {}); update Eza to open it", format));
        }
        let num = |o: &Obj, k: &str| match o.get(k) {
            Some(Value::Num(x)) => Ok(*x),
            _ => Err(format!("a part of the level is missing its '{}'", k)),
        };
        // three numbers, like a position or a color
        let three = |o: &Obj, k: &str| -> Result<Option<[f64; 3]>, String> {
            match o.get(k) {
                None => Ok(None),
                Some(Value::List(l)) if l.len() == 3 => {
                    let mut out = [0.0; 3];
                    for (i, x) in l.iter().enumerate() {
                        let Value::Num(x) = x else { return Err(format!("a part of the level has a damaged '{}'", k)) };
                        out[i] = *x;
                    }
                    Ok(Some(out))
                }
                Some(_) => Err(format!("a part of the level has a damaged '{}'", k)),
            }
        };
        let items = |k: &str| match doc.get(k) {
            Some(Value::List(l)) => Ok(l.clone()),
            _ => Err(format!("the level has no '{}' list", k)),
        };
        // levels from before revisions count as never having been saved
        let revision = num(doc, "revision").unwrap_or(0.0) as u64;
        let mut level = Level { next_id: num(doc, "next_id")? as u64, revision, ..Level::default() };
        for v in items("vertices")?.iter() {
            let Value::Obj(o) = v else { return Err("a corner in the level is damaged".into()) };
            level.verts.insert(num(o, "id")? as u64, [num(o, "x")?, num(o, "z")?]);
        }
        for v in items("walls")?.iter() {
            let Value::Obj(o) = v else { return Err("a wall in the level is damaged".into()) };
            let (surface, finish) = read_look(o)?;
            let wall = Wall { a: num(o, "a")? as u64, b: num(o, "b")? as u64, height: num(o, "height")?, thickness: num(o, "thickness")?, surface, finish };
            level.walls.insert(num(o, "id")? as u64, wall);
        }
        // levels from before lamps have none
        if let Some(Value::List(lamps)) = doc.get("lamps") {
            for v in lamps.iter() {
                let Value::Obj(o) = v else { return Err("a lamp in the level is damaged".into()) };
                let needed = |k: &str| three(o, k)?.ok_or_else(|| format!("a lamp in the level is missing its '{}'", k));
                let lamp = Lamp { at: needed("position")?, color: needed("color")?, brightness: num(o, "brightness")?, range: num(o, "range")? };
                level.lamps.insert(num(o, "id")? as u64, lamp);
            }
        }
        level.time = num(doc, "time").ok();
        level.weather = match doc.get("weather") {
            None => None,
            Some(Value::Str(w)) => Some(crate::sky::Weather::from_name(w).ok_or_else(|| format!("the level's weather \"{}\" isn't one Eza knows", w))?),
            Some(_) => return Err("the level's weather is damaged".to_string()),
        };
        // groups only the editor cares about: one it doesn't know is left out, not refused
        let groups = |k: &str| match doc.get(k) {
            Some(Value::List(l)) => l.iter().filter_map(|g| if let Value::Str(g) = g { Group::from_name(g) } else { None }).collect(),
            _ => BTreeSet::new(),
        };
        level.hidden = groups("hidden");
        level.locked = groups("locked");
        // levels from before floors have none
        if let Some(Value::List(floors)) = doc.get("floors") {
            for v in floors.iter() {
                let Value::Obj(o) = v else { return Err("a floor in the level is damaged".into()) };
                let Some(Value::List(cs)) = o.get("corners") else { return Err("a floor in the level is missing its corners".into()) };
                let corners = cs.iter().map(|c| match c {
                    Value::Num(x) => Ok(*x as u64),
                    _ => Err("a floor in the level has a damaged corner".to_string()),
                }).collect::<Result<Vec<u64>, String>>()?;
                let (surface, finish) = read_look(o)?;
                let floor = Floor { corners, bottom: num(o, "bottom")?, thickness: num(o, "thickness")?, ceiling: matches!(o.get("ceiling"), Some(Value::Bool(true))), surface, finish };
                level.floors.insert(num(o, "id")? as u64, floor);
            }
        }
        // levels from before doors and windows have none
        if let Some(Value::List(openings)) = doc.get("openings") {
            for v in openings.iter() {
                let Value::Obj(o) = v else { return Err("a door or window in the level is damaged".into()) };
                let kind = match o.get("kind") {
                    Some(Value::Str(k)) if k == "door" => OpeningKind::Door,
                    Some(Value::Str(k)) if k == "window" => OpeningKind::Window,
                    _ => return Err("a door or window in the level is neither".into()),
                };
                let opening = Opening {
                    wall: num(o, "wall")? as u64,
                    kind,
                    along: num(o, "along")?,
                    width: num(o, "width")?,
                    height: num(o, "height")?,
                    sill: num(o, "sill")?,
                    glass: matches!(o.get("glass"), Some(Value::Bool(true))),
                };
                level.openings.insert(num(o, "id")? as u64, opening);
            }
        }
        // levels from before the knife have no cut shapes
        if let Some(Value::List(cuts)) = doc.get("cuts") {
            let damaged = || "a shape cut in a wall is damaged".to_string();
            for v in cuts.iter() {
                let Value::Obj(o) = v else { return Err(damaged()) };
                let Some(Value::List(pts)) = o.get("points") else { return Err(damaged()) };
                let points = pts
                    .iter()
                    .map(|p| match p {
                        Value::List(xy) => match (xy.first(), xy.get(1)) {
                            (Some(Value::Num(x)), Some(Value::Num(y))) => Some([*x, *y]),
                            _ => None,
                        },
                        _ => None,
                    })
                    .collect::<Option<Vec<P>>>()
                    .ok_or_else(damaged)?;
                level.cuts.insert(num(o, "id")? as u64, Cut { wall: num(o, "wall")? as u64, points });
            }
        }
        // levels from before tiles have none painted
        if let Some(t) = doc.get("tiles") {
            level.tiles = tiles::Tiles::from_value(t)?;
        }
        if let Some(t) = doc.get("terrain") {
            level.terrain = terrain::Terrain::from_value(t)?;
        }
        let highest = level.verts.keys().chain(level.walls.keys()).chain(level.lamps.keys()).chain(level.floors.keys()).chain(level.openings.keys()).chain(level.cuts.keys()).max().copied().unwrap_or(0);
        level.next_id = level.next_id.max(highest);
        match level.problems().first() {
            Some(p) => Err(format!("the level is damaged: {}", p)),
            None => Ok(level),
        }
    }

    pub fn load(path: &Path) -> Result<Level, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        Level::from_text(&text)
    }

    /// Saves the level, but only if what's written could be opened again and means the same.
    /// A damaged level is refused here, not discovered the next time someone opens it.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = self.to_text()?;
        if Level::from_text(&text)? != *self {
            return Err("the level wouldn't read back the same".to_string());
        }
        write_safely(path, &text)
    }

    /// Writes the level as it is, for keeping work that may not be fit to save.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        write_safely(path, &self.to_text()?)
    }
}

/// Writes a texture and finish, only what differs from the usual so plain walls stay short.
/// The strips of a cut wall's face, as a level gives them to a game: each strip is its two ends
/// and then four numbers for each solid part of it.
pub fn strips_value(strips: &shape::Strips) -> Value {
    Value::list(
        strips
            .iter()
            .map(|(x0, x1, spans)| Value::list([*x0, *x1].into_iter().chain(spans.iter().flat_map(|sp| [sp.bottom[0], sp.bottom[1], sp.top[0], sp.top[1]])).map(Value::Num).collect()))
            .collect(),
    )
}

fn write_look(o: &mut Obj, surface: &Option<Surface>, f: &Finish) {
    let n = |x: f64| Value::Num(x);
    if let Some(s) = surface {
        o.set("texture", Value::Str(s.file.clone()));
        o.set("tile", n(s.tile));
        o.set("fit", Value::Bool(s.fit));
    }
    if let Some(c) = f.color {
        o.set("color", Value::list(c.iter().map(|x| n(*x)).collect()));
    }
    if f.roughness != DEFAULT_ROUGHNESS {
        o.set("roughness", n(f.roughness));
    }
    if f.metallic != 0.0 {
        o.set("metallic", n(f.metallic));
    }
    if let Some(m) = &f.normal_map {
        o.set("normal_map", Value::Str(m.clone()));
    }
}

/// Reads a texture and finish. Levels from before textures or finishes have the usual ones.
fn read_look(o: &Obj) -> Result<(Option<Surface>, Finish), String> {
    let num = |k: &str| match o.get(k) {
        Some(Value::Num(x)) => Some(*x),
        _ => None,
    };
    let surface = match o.get("texture") {
        Some(Value::Str(file)) => Some(Surface {
            file: file.clone(),
            tile: num("tile").filter(|t| *t > 0.0).unwrap_or(DEFAULT_TILE),
            fit: matches!(o.get("fit"), Some(Value::Bool(true))),
        }),
        _ => None,
    };
    let color = match o.get("color") {
        None => None,
        Some(Value::List(l)) if l.len() == 3 && l.iter().all(|x| matches!(x, Value::Num(_))) => {
            let c: Vec<f64> = l.iter().map(|x| if let Value::Num(x) = x { *x } else { 0.0 }).collect();
            Some([c[0], c[1], c[2]])
        }
        Some(_) => return Err("a part of the level has a damaged 'color'".to_string()),
    };
    let finish = Finish {
        color,
        roughness: num("roughness").unwrap_or(DEFAULT_ROUGHNESS),
        metallic: num("metallic").unwrap_or(0.0),
        normal_map: match o.get("normal_map") {
            Some(Value::Str(m)) => Some(m.clone()),
            _ => None,
        },
    };
    Ok((surface, finish))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: SnapRules = SnapRules { grid: true, connect: true, range: CONNECT_RANGE };

    fn wall(l: &mut Level, a: P, b: P) -> u64 {
        let (sa, sb) = (l.snap(a, RULES, &[]), l.snap(b, RULES, &[]));
        l.add_wall(sa, sb, DEFAULT_HEIGHT, DEFAULT_THICKNESS).unwrap()
    }

    fn room() -> Level {
        let mut l = Level::default();
        wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        wall(&mut l, [4.0, 0.0], [4.0, 4.0]);
        wall(&mut l, [4.0, 4.0], [0.0, 4.0]);
        wall(&mut l, [0.0, 4.0], [0.0, 0.0]);
        l
    }

    #[test]
    fn a_room_closes_with_shared_corners() {
        let l = room();
        assert_eq!((l.walls.len(), l.verts.len()), (4, 4));
    }

    #[test]
    fn sloppy_clicks_still_join_the_corner() {
        let mut l = Level::default();
        wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        wall(&mut l, [4.3, 0.3], [4.0, 4.0]);
        assert_eq!(l.verts.len(), 3);
    }

    #[test]
    fn moving_a_corner_moves_both_walls() {
        let mut l = room();
        let v = l.snap([4.0, 0.0], RULES, &[]);
        let Snap::Vertex(v) = v else { panic!() };
        l.move_vertex(v, [6.0, 0.0]);
        assert_eq!(l.walls.values().filter(|w| w.a == v || w.b == v).count(), 2);
        assert_eq!(l.verts[&v], [6.0, 0.0]);
    }

    #[test]
    fn joining_the_middle_of_a_wall_splits_it_and_keeps_its_properties() {
        let mut l = Level::default();
        let w = wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        l.walls.get_mut(&w).unwrap().height = 5.0;
        wall(&mut l, [2.0, 0.0], [2.0, 3.0]);
        assert_eq!(l.walls.len(), 3);
        assert_eq!(l.walls.values().filter(|x| x.height == 5.0).count(), 2);
        assert!(l.problems().is_empty());
    }

    #[test]
    fn walls_in_the_wrong_place_are_refused_whole() {
        let mut l = Level::default();
        wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        let before = l.clone();
        assert_eq!(l.add_wall(Snap::Free([1.0, 1.0]), Snap::Free([1.0, 1.0]), 3.0, 0.2), None);
        assert_eq!(l.add_wall(Snap::Free([0.0, 0.0]), Snap::Free([4.0, 0.0]), 3.0, 0.2), None);
        assert_eq!(l, before);
    }

    #[test]
    fn nothing_connects_when_connections_are_off() {
        let mut l = Level::default();
        wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        let rules = SnapRules { connect: false, ..RULES };
        assert_eq!(l.snap([4.2, 0.1], rules, &[]), Snap::Free([4.0, 0.0]));
        let free = SnapRules { grid: false, connect: false, range: 0.5 };
        assert_eq!(l.snap([4.2, 0.1], free, &[]), Snap::Free([4.2, 0.1]));
    }

    #[test]
    fn range_is_in_meters() {
        let mut l = Level::default();
        wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        assert_eq!(l.snap([4.6, 0.0], RULES, &[]), Snap::Free([5.0, 0.0]));
    }

    #[test]
    fn dropping_a_corner_on_another_merges_them() {
        let mut l = Level::default();
        wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        wall(&mut l, [0.0, 2.0], [4.0, 2.0]);
        let Snap::Vertex(from) = l.snap([4.0, 2.0], RULES, &[]) else { panic!() };
        let Snap::Vertex(to) = l.snap([4.0, 0.0], RULES, &[]) else { panic!() };
        l.attach(from, Snap::Vertex(to));
        assert_eq!(l.verts.len(), 3);
        assert!(l.problems().is_empty());
    }

    #[test]
    fn collapsing_a_wall_removes_it() {
        let mut l = Level::default();
        wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        let Snap::Vertex(from) = l.snap([4.0, 0.0], RULES, &[]) else { panic!() };
        let Snap::Vertex(to) = l.snap([0.0, 0.0], RULES, &[]) else { panic!() };
        l.attach(from, Snap::Vertex(to));
        assert!(l.walls.is_empty() && l.verts.is_empty());
    }

    #[test]
    fn dropping_a_corner_on_a_wall_makes_a_junction() {
        let mut l = Level::default();
        wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        wall(&mut l, [2.0, 3.0], [2.0, 1.0]);
        let Snap::Vertex(v) = l.snap([2.0, 1.0], RULES, &[]) else { panic!() };
        l.attach(v, Snap::OnWall(0, [2.0, 0.0]));
        assert_eq!((l.walls.len(), l.verts.len()), (3, 4));
        assert!(l.problems().is_empty());
    }

    #[test]
    fn deleting_a_wall_leaves_its_neighbours_alone() {
        let mut l = room();
        let first = *l.walls.keys().next().unwrap();
        l.delete_wall(first);
        assert_eq!((l.walls.len(), l.verts.len()), (3, 4));
    }

    #[test]
    fn a_wall_box_points_along_the_wall() {
        let mut l = Level::default();
        let w = wall(&mut l, [0.0, 0.0], [0.0, 4.0]);
        let b = l.wall_box(w).unwrap();
        assert_eq!(b.center, [0.0, 1.5, 2.0]);
        assert_eq!(b.size, [4.0, 3.0, 0.2]);
        assert!((b.yaw + 90.0).abs() < 1e-9);
    }

    #[test]
    fn joined_ends_reach_into_the_corner() {
        let l = room();
        let first = *l.walls.keys().next().unwrap();
        assert!((l.wall_box(first).unwrap().size[0] - 4.2).abs() < 1e-9);
    }

    #[test]
    fn walls_carrying_straight_on_dont_overlap() {
        let mut l = Level::default();
        let w = wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        wall(&mut l, [2.0, 0.0], [2.0, 3.0]);
        assert!((l.wall_box(w).unwrap().size[0] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn rays_hit_the_nearest_wall_even_on_a_diagonal() {
        let mut l = Level::default();
        let near = wall(&mut l, [-2.0, 2.0], [2.0, -2.0]);
        wall(&mut l, [-4.0, -8.0], [4.0, -8.0]);
        assert!(l.pick_ray([-5.0, 1.0, -5.0], [0.0, 0.0, 1.0]).is_none());
        let (hit, _) = l.pick_ray([0.0, 1.0, 5.0], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(hit, near);
        assert!(l.pick_ray([0.0, 9.0, 5.0], [0.0, 0.0, -1.0]).is_none());
    }

    const FREE_HAND: SnapRules = SnapRules { grid: false, connect: true, range: CONNECT_RANGE };

    fn free_wall(l: &mut Level, a: P, b: P) -> u64 {
        l.add_wall(Snap::Free(a), Snap::Free(b), DEFAULT_HEIGHT, DEFAULT_THICKNESS).unwrap()
    }

    #[test]
    fn a_new_wall_lines_up_parallel_with_a_diagonal() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 4.0]);
        let a = l.align([3.05, 5.0], &[[0.0, 2.0]], &[], FREE_HAND, 0.2).unwrap();
        assert_eq!(a.guides[0].kind, GuideKind::Parallel);
        assert!((a.point[0] - (a.point[1] - 2.0)).abs() < 1e-9);
    }

    #[test]
    fn a_new_wall_lines_up_at_right_angles() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 4.0]);
        let a = l.align([2.1, 6.1], &[[4.0, 4.0]], &[], FREE_HAND, 0.3).unwrap();
        assert_eq!(a.guides[0].kind, GuideKind::Right);
    }

    #[test]
    fn guides_never_pull_from_further_than_their_reach() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 4.0]);
        assert_eq!(l.align([3.7, 1.3], &[[10.0, 0.0]], &[], FREE_HAND, 0.1), None);
    }

    #[test]
    fn a_point_lines_up_with_a_corner_and_a_midpoint_at_once() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 3.0]);
        let a = l.align([2.1, 10.05], &[], &[], FREE_HAND, 0.2).unwrap();
        assert_eq!(a.point, [2.0, 10.05]);
        free_wall(&mut l, [7.0, 10.0], [8.0, 11.0]);
        let a = l.align([2.1, 10.05], &[], &[], FREE_HAND, 0.2).unwrap();
        assert_eq!(a.point, [2.0, 10.0]);
        assert_eq!(a.guides.len(), 2);
    }

    #[test]
    fn a_dragged_corner_doesnt_line_up_with_itself() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 3.0]);
        let Snap::Vertex(v) = l.snap([4.0, 3.0], RULES, &[]) else { panic!() };
        assert_eq!(l.align([4.1, 9.0], &[[0.0, 0.0]], &[v], FREE_HAND, 0.2), None);
    }

    #[test]
    fn a_good_room_has_no_issues() {
        assert_eq!(room().check(CONNECT_RANGE), vec![]);
    }

    fn fixed(mut l: Level) -> Level {
        for _ in 0..8 {
            let Some(i) = l.check(CONNECT_RANGE).into_iter().next() else { break };
            l.repair(&i.fix);
        }
        assert_eq!(l.check(CONNECT_RANGE), vec![]);
        assert!(l.problems().is_empty());
        l
    }

    #[test]
    fn a_small_gap_is_found_and_closed() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        free_wall(&mut l, [4.3, 0.0], [4.3, 4.0]);
        let issue = &l.check(CONNECT_RANGE)[0];
        assert_eq!(issue.what, "Gap");
        assert!((issue.size.unwrap() - 0.3).abs() < 1e-9);
        assert_eq!(l.parts(), 2);
        let l = fixed(l);
        assert_eq!((l.verts.len(), l.parts()), (3, 1));
    }

    #[test]
    fn a_gap_to_the_side_of_a_wall_makes_a_junction() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        free_wall(&mut l, [2.0, 0.3], [2.0, 4.0]);
        let l = fixed(l);
        assert_eq!((l.walls.len(), l.parts()), (3, 1));
    }

    #[test]
    fn a_doorway_and_walls_side_by_side_are_left_alone() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        free_wall(&mut l, [4.9, 0.0], [9.0, 0.0]);
        free_wall(&mut l, [0.0, 0.3], [4.0, 0.3]);
        assert_eq!(l.check(CONNECT_RANGE), vec![]);
    }

    #[test]
    fn crossing_walls_are_found_and_joined() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 4.0]);
        free_wall(&mut l, [0.0, 4.0], [4.0, 0.0]);
        assert_eq!(l.check(CONNECT_RANGE)[0].what, "Walls cross");
        let l = fixed(l);
        assert_eq!((l.walls.len(), l.verts.len()), (4, 5));
    }

    #[test]
    fn walls_that_only_touch_at_a_corner_dont_cross() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        free_wall(&mut l, [4.0, 0.0], [4.0, 4.0]);
        assert_eq!(l.check(CONNECT_RANGE), vec![]);
    }

    #[test]
    fn overlapping_walls_are_found_and_merged_into_one_run() {
        let mut l = Level::default();
        l.add_wall(Snap::Free([0.0, 0.0]), Snap::Free([4.0, 0.0]), 3.0, 0.2);
        let (a, b) = (l.add_vertex([2.0, 0.0]), l.add_vertex([6.0, 0.0]));
        let id = l.new_id();
        l.walls.insert(id, Wall { a, b, height: 3.0, thickness: 0.2, surface: None, finish: Finish::default() });
        assert_eq!(l.check(CONNECT_RANGE)[0].what, "Walls overlap");
        let l = fixed(l);
        assert_eq!((l.walls.len(), l.verts.len()), (3, 4));
    }

    #[test]
    fn two_corners_in_the_same_place_get_joined() {
        let mut l = Level::default();
        free_wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        free_wall(&mut l, [0.0, 2.0], [4.0, 2.0]);
        let (a, b) = (l.add_vertex([4.0, 0.0]), l.add_vertex([9.0, 0.0]));
        let id = l.new_id();
        l.walls.insert(id, Wall { a, b, height: 3.0, thickness: 0.2, surface: None, finish: Finish::default() });
        assert_eq!(l.check(CONNECT_RANGE)[0].what, "Corner not joined");
        let l = fixed(l);
        assert_eq!(l.parts(), 2);
    }

    #[test]
    fn a_corner_dragged_onto_its_neighbour_leaves_no_speck() {
        let mut l = room();
        let Snap::Vertex(v) = l.snap([4.0, 0.0], RULES, &[]) else { panic!() };
        l.move_vertex(v, [4.0, 3.99]);
        l.attach(v, Snap::Free([4.0, 3.99]));
        assert_eq!(l.walls.len(), 3);
        assert_eq!(l.check(CONNECT_RANGE), vec![]);
    }

    #[test]
    fn counting_parts_and_open_ends() {
        let mut l = room();
        assert_eq!((l.parts(), l.open_ends()), (1, 0));
        free_wall(&mut l, [9.0, 0.0], [12.0, 0.0]);
        assert_eq!((l.parts(), l.open_ends()), (2, 2));
        assert_eq!(Level::default().parts(), 0);
    }

    #[test]
    fn turning_a_point() {
        let p = turned([2.0, 0.0], [1.0, 0.0], 90.0);
        assert!((p[0] - 1.0).abs() < 1e-9 && (p[1] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn settings_survive_and_bad_ones_fall_back() {
        let s = Settings { grid_snap: false, guides: false, join_range: 0.8, ..Settings::default() };
        assert_eq!(Settings::from_text(&s.to_text().unwrap()), s);
        assert_eq!(Settings::from_text("not json"), Settings::default());
        assert_eq!(Settings::from_text(r#"{"join_range": -1}"#), Settings::default());
    }

    /// A messy level: lines on a coarse grid so walls overlap, touch and cross, with some ends
    /// pulled slightly off so there are gaps. The same every time.
    fn messy(seed: u64, walls: usize) -> Level {
        let mut state = seed;
        let mut next = move |n: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        let mut l = Level::default();
        for _ in 0..walls {
            let at = |x: u64, wobble: u64| x as f64 * 0.5 + wobble as f64 * 0.07;
            let a = [at(next(60), next(4) / 3), at(next(60), next(4) / 3)];
            let (dx, dz) = (next(13) as f64 - 6.0, next(13) as f64 - 6.0);
            let b = if next(3) == 0 { [a[0] + dx, a[1]] } else { [a[0] + dx, a[1] + dz] };
            l.add_wall(Snap::Free(a), Snap::Free(b), 3.0, 0.2);
        }
        l
    }

    // ---- the 2D and 3D views agree ----
    // Both views show the same document: the top view draws walls from their corners, the 3D
    // view and games from their boxes. These keep the two from drifting apart.

    /// Rooms in a grid, sharing walls, so no walls overlap.
    fn rooms(n: usize) -> Level {
        let mut l = Level::default();
        for i in 0..=n {
            for j in 0..n {
                let (x, a, b) = (i as f64 * 4.0, j as f64 * 4.0, j as f64 * 4.0 + 4.0);
                wall(&mut l, [x, a], [x, b]);
                wall(&mut l, [a, x], [b, x]);
            }
        }
        l
    }

    /// Where a point on the ground is in a box's own axes: along it, across it.
    fn in_box(b: &WallBox, p: P) -> (f64, f64) {
        let (sin, cos) = b.yaw.to_radians().sin_cos();
        let o = [p[0] - b.center[0], p[1] - b.center[2]];
        (o[0] * cos - o[1] * sin, o[0] * sin + o[1] * cos)
    }

    #[test]
    fn every_box_covers_the_wall_drawn_on_the_ground() {
        for l in [rooms(3), messy(7, 80), messy(11, 150)] {
            let boxes = l.boxes();
            assert_eq!(boxes.len(), l.walls.len());
            for (id, w) in &l.walls {
                let (a, b) = l.ends(*id).unwrap();
                let bx = &boxes[id];
                assert_eq!(bx.size[1], w.height);
                assert_eq!(bx.size[2], w.thickness);
                assert!((bx.center[1] - w.height / 2.0).abs() < 1e-9);
                for end in [a, b] {
                    let (along, across) = in_box(bx, end);
                    assert!(along.abs() <= bx.size[0] / 2.0 + 1e-9 && across.abs() < 1e-9, "wall {} end {:?} is outside its box", id, end);
                }
                // never longer than the wall plus half a thickness at each end
                assert!(bx.size[0] <= dist(a, b) + w.thickness + 1e-9);
            }
        }
    }

    #[test]
    fn picking_on_the_ground_and_from_above_choose_the_same_wall() {
        let l = rooms(4);
        let boxes = l.boxes();
        for id in l.walls.keys() {
            let (a, b) = l.ends(*id).unwrap();
            for t in [0.25, 0.5, 0.75] {
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                assert_eq!(l.pick_ground(p, 0.0), Some(*id));
                let hit = Level::ray_into(&boxes, [p[0], 50.0, p[1]], [0.0, -1.0, 0.0]);
                assert_eq!(hit.map(|h| h.0), Some(*id));
                // the top of the wall, seen from above
                assert!((hit.unwrap().1 - (50.0 - DEFAULT_HEIGHT)).abs() < 1e-9);
            }
        }
        // the middle of a room is floor in both
        assert_eq!(l.pick_ground([2.0, 2.0], 0.0), None);
        assert_eq!(Level::ray_into(&boxes, [2.0, 50.0, 2.0], [0.0, -1.0, 0.0]), None);
    }

    #[test]
    fn dragging_corners_reshapes_the_same_walls_as_starting_over() {
        // what the editor does while dragging: only the walls near what moved get new boxes
        for seed in 1..25u64 {
            let mut l = if seed % 2 == 0 { rooms(3) } else { messy(seed, 60) };
            let mut boxes = l.boxes();
            let mut state = seed;
            let mut next = move |n: u64| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (state >> 33) % n
            };
            for step in 0..40 {
                let corners: Vec<u64> = l.verts.keys().copied().collect();
                let walls: Vec<u64> = l.walls.keys().copied().collect();
                let (mut moved, mut sized) = (vec![], vec![]);
                if step % 3 == 2 {
                    let id = walls[next(walls.len() as u64) as usize];
                    let w = l.walls.get_mut(&id).unwrap();
                    w.height = 1.0 + next(5) as f64;
                    w.thickness = 0.1 + next(4) as f64 * 0.1;
                    sized.push(id);
                } else {
                    let v = corners[next(corners.len() as u64) as usize];
                    let p = l.verts[&v];
                    // sometimes straight in line with a neighbour, where corners stop being filled
                    let to = match next(3) {
                        0 => l.walls_at(v).first().and_then(|w| l.ends(*w)).map_or(p, |(a, b)| if a == p { [b[0], p[1] + 1.0] } else { [a[0], p[1] - 1.0] }),
                        _ => [p[0] + next(9) as f64 * 0.25 - 1.0, p[1] + next(9) as f64 * 0.25 - 1.0],
                    };
                    l.move_vertex(v, to);
                    moved.push(v);
                }
                for id in l.reshaped_by(&moved, &sized) {
                    match l.wall_box(id) {
                        Some(b) => boxes.insert(id, b),
                        None => boxes.remove(&id),
                    };
                }
                assert_eq!(boxes, l.boxes(), "seed {} step {}", seed, step);
            }
        }
    }

    #[test]
    fn a_saved_level_shows_the_same_in_both_views_when_opened() {
        let mut l = messy(5, 100);
        let ids: Vec<u64> = l.walls.keys().copied().collect();
        l.paint(&ids[..10], "textures/brick.png");
        let fix = l.check(0.5)[0].fix.clone();
        l.repair(&fix);
        let back = Level::from_text(&l.to_text().unwrap()).unwrap();
        assert_eq!(back.boxes(), l.boxes());
        assert_eq!(back.check(0.5), l.check(0.5));
        assert_eq!(back.textures(), l.textures());
    }

    #[test]
    fn floors_fill_rooms_and_follow_their_corners() {
        // three rooms in a row, and the middle one's wall split by a junction
        let mut l = rooms(1);
        wall(&mut l, [4.0, 0.0], [8.0, 0.0]);
        wall(&mut l, [8.0, 0.0], [8.0, 4.0]);
        wall(&mut l, [8.0, 4.0], [4.0, 4.0]);
        assert_eq!(l.fill_room([9.0, 2.0], false), None, "outside every room");
        let f = l.fill_room([6.0, 1.0], false).unwrap();
        assert_eq!(l.fill_room([6.0, 3.0], false), None, "a room has one floor");
        let c = l.fill_room([6.0, 3.0], true).unwrap();
        assert_eq!(l.floors[&f].corners.len(), 4);
        assert_eq!((l.floors[&f].bottom, l.floors[&c].bottom), (0.0, DEFAULT_HEIGHT));
        let slab = l.floor_slab(f).unwrap();
        assert!(slab.positions.iter().all(|p| (4.0..=8.0).contains(&(p[0] as f64)) && (0.0..=4.0).contains(&(p[2] as f64))));
        // picking: the floor from above, the ceiling only when asked for
        assert_eq!(l.pick_floor_where([6.0, 2.0], |f| !f.ceiling), Some(f));
        assert_eq!(l.pick_floor_where([6.0, 2.0], |_| true), Some(c));
        assert_eq!(l.pick_floor_ray_where([6.0, 10.0, 2.0], [0.0, -1.0, 0.0], |f| !f.ceiling).map(|x| x.0), Some(f));
        // moving a corner reshapes the floor
        let corner = l.vertex_at([8.0, 4.0]).unwrap();
        l.move_vertex(corner, [9.0, 5.0]);
        assert!(l.outline(f).unwrap().contains(&[9.0, 5.0]));
        // taking a wall away keeps the floor's corners
        let w = *l.walls.iter().find(|(_, w)| w.a == corner || w.b == corner).unwrap().0;
        l.delete_wall(w);
        assert!(l.problems().is_empty(), "{:?}", l.problems());
        // and it's all saved
        let back = Level::from_text(&l.to_text().unwrap()).unwrap();
        assert_eq!(back, l);
        assert!(back.floors[&c].ceiling);
        // a floor of its own on open ground
        let own = l.add_floor_box([20.0, 20.0], [22.0, 23.0], false).unwrap();
        assert_eq!(l.outline(own).unwrap().len(), 4);
        l.delete_floor(own);
        assert!(l.vertex_at([20.0, 20.0]).is_none());
    }

    #[test]
    fn a_doorway_left_as_a_gap_still_makes_a_room() {
        // a room whose left wall has a 2 m gap in it, and a wall sticking in from the bottom
        let mut l = Level::default();
        wall(&mut l, [0.0, 0.0], [6.0, 0.0]);
        wall(&mut l, [6.0, 0.0], [6.0, 6.0]);
        wall(&mut l, [6.0, 6.0], [0.0, 6.0]);
        wall(&mut l, [0.0, 6.0], [0.0, 4.0]);
        wall(&mut l, [0.0, 2.0], [0.0, 0.0]);
        wall(&mut l, [3.0, 0.0], [3.0, 2.0]);
        let f = l.fill_room([1.0, 3.0], false).unwrap();
        assert_eq!(l.outline(f).unwrap().len(), 7, "{:?}", l.outline(f));
        let area = shape::signed_area(&l.outline(f).unwrap()).abs() / 2.0;
        assert!((area - 36.0).abs() < 1e-9, "{}", area);
        // a gap too wide to be a doorway isn't closed
        let mut open = Level::default();
        wall(&mut open, [0.0, 0.0], [6.0, 0.0]);
        wall(&mut open, [6.0, 0.0], [6.0, 6.0]);
        wall(&mut open, [6.0, 6.0], [0.0, 6.0]);
        assert_eq!(open.fill_room([3.0, 3.0], false), None);
    }

    #[test]
    fn time_and_weather_are_saved_with_the_level() {
        let mut l = room();
        assert!(!l.to_text().unwrap().contains("weather"));
        l.time = Some(18.5);
        l.weather = Some(crate::sky::Weather::Snow);
        let back = Level::from_text(&l.to_text().unwrap()).unwrap();
        assert_eq!((back.time, back.weather), (Some(18.5), Some(crate::sky::Weather::Snow)));
        let odd = l.to_text().unwrap().replace("\"snow\"", "\"hail\"");
        assert!(Level::from_text(&odd).unwrap_err().contains("hail"));
        l.time = Some(25.0);
        assert!(!l.problems().is_empty());
    }

    #[test]
    fn joining_corners_keeps_floors_whole() {
        let mut l = room();
        let f = l.fill_room([2.0, 2.0], false).unwrap();
        // drag one corner onto its neighbour: the floor is a triangle now
        let (a, b) = (l.vertex_at([4.0, 4.0]).unwrap(), l.vertex_at([4.0, 0.0]).unwrap());
        l.move_vertex(a, [4.0, 0.0]);
        l.attach(a, Snap::Vertex(b));
        assert_eq!(l.floors[&f].corners.len(), 3);
        assert!(l.problems().is_empty(), "{:?}", l.problems());
    }

    #[test]
    fn finishes_and_lamps_are_saved_and_read_back() {
        let mut l = room();
        let id = *l.walls.keys().next().unwrap();
        l.walls.get_mut(&id).unwrap().finish = Finish { color: Some([0.5, 0.25, 1.0]), roughness: 0.2, metallic: 1.0, normal_map: Some("textures/bumps.png".into()) };
        let lamp = l.add_lamp([2.0, LAMP_HEIGHT, 2.0]);
        l.lamps.get_mut(&lamp).unwrap().brightness = 1500.0;
        let text = l.to_text().unwrap();
        let back = Level::from_text(&text).unwrap();
        assert_eq!(back, l);
        assert_eq!(back.lamps[&lamp].brightness, 1500.0);
        // plain walls write nothing extra, and a level with no lamps has no lamp list
        let plain = room().to_text().unwrap();
        assert!(!plain.contains("roughness") && !plain.contains("lamps"));
        // ids stay unique after reading
        let mut back = back;
        let next = back.add_lamp([0.0; 3]);
        assert!(!back.walls.contains_key(&next) && !back.verts.contains_key(&next) && next != lamp);
    }

    #[test]
    fn levels_from_before_finishes_and_lamps_still_open() {
        let old = r#"{"eza_level": 2, "next_id": 3, "vertices": [{"id": 1, "x": 0, "z": 0}, {"id": 2, "x": 4, "z": 0}],
            "walls": [{"id": 3, "a": 1, "b": 2, "height": 3, "thickness": 0.2, "texture": "textures/a.png", "tile": 1, "fit": false}]}"#;
        let l = Level::from_text(old).unwrap();
        assert_eq!(l.walls[&3].finish, Finish::default());
        assert!(l.lamps.is_empty());
    }

    #[test]
    fn pictures_must_stay_in_the_levels_folder() {
        for good in ["textures/brick.png", "brick.png", "textures/sub/brick.png"] {
            assert!(stays_inside(good), "{}", good);
        }
        for bad in ["", "../brick.png", "textures/../../x.png", "/etc/x.png", "\\\\server\\share\\x.png", "\\x.png", "C:\\x.png", "C:x.png", "//server/share/x.png"] {
            assert!(!stays_inside(bad), "{}", bad);
        }
        // a level naming one is refused as damaged, for the texture and the normal map alike
        for key in ["texture", "normal_map"] {
            let text = format!(r#"{{"eza_level": 3, "next_id": 3, "vertices": [{{"id": 1, "x": 0, "z": 0}}, {{"id": 2, "x": 4, "z": 0}}],
                "walls": [{{"id": 3, "a": 1, "b": 2, "height": 3, "thickness": 0.2, "{}": "\\\\\\\\evil\\\\share\\\\x.png"}}]}}"#, key);
            let why = Level::from_text(&text).unwrap_err();
            assert!(why.contains("outside the level's folder"), "{}", why);
        }
    }

    #[test]
    fn lamps_with_impossible_numbers_are_damage() {
        let mut l = room();
        let lamp = l.add_lamp([1.0, 2.0, 1.0]);
        assert!(l.problems().is_empty());
        l.lamps.get_mut(&lamp).unwrap().range = 0.0;
        assert_eq!(l.problems().len(), 1);
        assert!(l.save(&std::env::temp_dir().join("eza_bad_lamp.level")).is_err());
    }

    #[test]
    fn groups_are_the_parts_with_their_walls() {
        let mut l = room();
        let far = wall(&mut l, [20.0, 0.0], [24.0, 0.0]);
        let groups = l.groups();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups.len(), l.parts());
        assert_eq!(groups[0].len(), 4);
        assert_eq!(groups[1], vec![far]);
        // every wall once, each part in order
        let mut all: Vec<u64> = groups.concat();
        all.sort_unstable();
        assert_eq!(all, l.walls.keys().copied().collect::<Vec<_>>());
        assert!(groups.iter().all(|g| g.windows(2).all(|p| p[0] < p[1])));
        assert!(groups[0][0] < groups[1][0]);
    }

    #[test]
    fn looking_in_squares_finds_exactly_what_looking_everywhere_finds() {
        for seed in 1..40 {
            let l = messy(seed, 20 + seed as usize * 6);
            for range in [0.1, 0.5, 2.0] {
                // one enormous square holds everything, so it looks at every pair
                let everywhere = l.check_in_squares(range, 1e9);
                assert!(!everywhere.is_empty());
                assert_eq!(l.check(range), everywhere);
                assert_eq!(l.check_in_squares(range, 1.0), everywhere);
            }
        }
    }

    #[test]
    fn all_the_boxes_at_once_match_one_at_a_time() {
        let l = messy(5, 200);
        let boxes = l.boxes();
        assert_eq!(boxes.len(), l.walls.len());
        for (id, b) in &boxes {
            assert_eq!(l.wall_box(*id).as_ref(), Some(b));
        }
    }

    #[test]
    fn counting_parts_and_ends_on_a_messy_level() {
        for seed in 1..10 {
            let l = messy(seed, 80);
            // the slow way: spread out from each wall in turn
            let mut seen = BTreeSet::new();
            let mut parts = 0;
            for id in l.walls.keys() {
                if seen.insert(*id) {
                    parts += 1;
                    let mut next = vec![*id];
                    while let Some(w) = next.pop() {
                        for v in [l.walls[&w].a, l.walls[&w].b] {
                            next.extend(l.walls_at(v).into_iter().filter(|o| seen.insert(*o)));
                        }
                    }
                }
            }
            assert_eq!(l.parts(), parts);
            assert_eq!(l.open_ends(), l.verts.keys().filter(|v| l.walls_at(**v).len() == 1).count());
        }
    }

    const BRICK: &str = "textures/brick.png";
    const WOOD: &str = "textures/wood.png";

    fn file_on(l: &Level, wall: u64) -> Option<&str> {
        l.walls[&wall].surface.as_ref().map(|s| s.file.as_str())
    }

    #[test]
    fn a_new_texture_tiles_by_the_meter() {
        let mut l = room();
        let id = *l.walls.keys().next().unwrap();
        l.paint(&[id], BRICK);
        assert_eq!(l.walls[&id].surface, Some(Surface { file: BRICK.to_string(), tile: 1.0, fit: false }));
    }

    #[test]
    fn changing_a_texture_keeps_its_tiling() {
        let mut l = room();
        let id = *l.walls.keys().next().unwrap();
        l.paint(&[id], BRICK);
        l.walls.get_mut(&id).unwrap().surface.as_mut().unwrap().tile = 2.5;
        l.paint(&[id], WOOD);
        assert_eq!(l.walls[&id].surface, Some(Surface { file: WOOD.to_string(), tile: 2.5, fit: false }));
    }

    #[test]
    fn both_halves_of_a_split_wall_keep_the_texture() {
        let mut l = Level::default();
        let id = wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        l.paint(&[id], BRICK);
        l.split_wall(id, [2.0, 0.0]);
        assert_eq!(l.walls.len(), 2);
        assert!(l.walls.values().all(|w| w.surface.as_ref().is_some_and(|s| s.file == BRICK)));
    }

    #[test]
    fn a_flood_covers_a_whole_room() {
        let l = room();
        let id = *l.walls.keys().next().unwrap();
        assert_eq!(l.region(id).len(), l.walls.len());
    }

    #[test]
    fn a_flood_leaves_walls_that_arent_joined_alone() {
        let mut l = room();
        let id = *l.walls.keys().next().unwrap();
        let far = wall(&mut l, [20.0, 0.0], [24.0, 0.0]);
        // right next to the room, but only near it
        let near = free_wall(&mut l, [4.1, 1.0], [4.1, 3.0]);
        let region = l.region(id);
        assert!(!region.contains(&far) && !region.contains(&near));
    }

    #[test]
    fn a_flood_stops_at_a_different_texture() {
        let mut l = Level::default();
        let a = wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        let b = wall(&mut l, [4.0, 0.0], [8.0, 0.0]);
        let c = wall(&mut l, [8.0, 0.0], [12.0, 0.0]);
        l.paint(&[b], WOOD);
        assert_eq!(l.region(a), vec![a]);
        assert_eq!(l.region(b), vec![b]);
        assert_eq!(l.region(c), vec![c]);
    }

    #[test]
    fn a_missing_texture_can_be_taken_off_its_walls() {
        let mut l = room();
        let ids: Vec<u64> = l.walls.keys().copied().collect();
        l.paint(&ids[..2], BRICK);
        l.paint(&ids[2..3], WOOD);
        assert_eq!(l.textures(), vec![BRICK, WOOD]);
        l.repair(&Fix::ClearTexture(BRICK.to_string()));
        assert_eq!(l.textures(), vec![WOOD]);
        assert_eq!(file_on(&l, ids[2]), Some(WOOD));
    }

    #[test]
    fn textures_survive_saving_and_loading() {
        let mut l = room();
        let id = *l.walls.keys().next().unwrap();
        l.paint(&[id], BRICK);
        let s = l.walls.get_mut(&id).unwrap().surface.as_mut().unwrap();
        s.tile = 0.5;
        s.fit = true;
        assert_eq!(Level::from_text(&l.to_text().unwrap()).unwrap(), l);
    }

    #[test]
    fn hidden_and_locked_groups_survive_saving_and_loading() {
        let mut l = room();
        l.hidden.insert(Group::Lamps);
        l.locked.extend([Group::Walls, Group::Ceilings]);
        let text = l.to_text().unwrap();
        assert_eq!(Level::from_text(&text).unwrap(), l);
        // a group from a newer editor is left out, not a reason to refuse the level
        let newer = text.replace("\"lamps\"", "\"lamps\", \"fog\"");
        assert_eq!(Level::from_text(&newer).unwrap().hidden, BTreeSet::from([Group::Lamps]));
    }

    #[test]
    fn levels_from_before_textures_still_open() {
        let old = r#"{"eza_level": 1, "next_id": 3, "vertices": [{"id": 1, "x": 0, "z": 0}, {"id": 2, "x": 4, "z": 0}],
            "walls": [{"id": 3, "a": 1, "b": 2, "height": 3, "thickness": 0.2}]}"#;
        assert_eq!(Level::from_text(old).unwrap().walls[&3].surface, None);
    }

    #[test]
    fn levels_survive_saving_and_loading() {
        let mut l = room();
        let first = *l.walls.keys().next().unwrap();
        l.split_wall(first, [1.5, 0.0]);
        let back = Level::from_text(&l.to_text().unwrap()).unwrap();
        assert_eq!(back, l);
    }

    #[test]
    fn saving_replaces_the_file_whole() {
        let path = std::env::temp_dir().join(format!("eza-level-test-{}.level", std::process::id()));
        room().save(&path).unwrap();
        assert_eq!(Level::load(&path).unwrap(), room());
        assert!(!path.with_extension("level.tmp").exists());
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().filter(|e| e.path().to_string_lossy().ends_with(".level.tmp")).count(), 0);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn bad_files_are_refused_with_a_reason() {
        assert!(Level::from_text("{}").unwrap_err().contains("isn't an Eza level"));
        let newer = r#"{"eza_level": 99, "next_id": 0, "vertices": [], "walls": []}"#;
        assert!(Level::from_text(newer).unwrap_err().contains("newer"));
        let dangling = r#"{"eza_level": 1, "next_id": 9, "vertices": [],
            "walls": [{"id": 1, "a": 2, "b": 3, "height": 3, "thickness": 0.2}]}"#;
        assert!(Level::from_text(dangling).unwrap_err().contains("damaged"));
    }

    fn volume(b: &WallBox) -> f64 {
        b.size[0] * b.size[1] * b.size[2]
    }

    #[test]
    fn a_door_cuts_a_gap_to_the_ground() {
        let mut l = Level::default();
        let w = wall(&mut l, [0.0, 0.0], [4.0, 0.0]);
        let door = l.add_opening(w, OpeningKind::Door, [2.0, 0.3]).unwrap();
        let o = &l.openings[&door];
        assert_eq!((o.along, o.sill, o.glass), (2.0, 0.0, false));
        let b = l.wall_box(w).unwrap();
        let p = l.pieces(w, &b);
        // beside it on both sides, and over it
        assert_eq!((p.solid.len(), p.glass.len()), (3, 0));
        let cut = volume(&b) - p.solid.iter().map(volume).sum::<f64>();
        assert!((cut - DOOR_WIDTH * DOOR_HEIGHT * DEFAULT_THICKNESS).abs() < 1e-9);
        // nothing stands in the doorway
        let gap = [2.0, 1.0, 0.0];
        assert!(p.solid.iter().all(|s| in_box(s, [gap[0], gap[2]]).0.abs() > s.size[0] / 2.0 - 1e-9 || (s.center[1] - gap[1]).abs() > s.size[1] / 2.0));
    }

    #[test]
    fn a_window_has_wall_under_and_over_it_and_glass_in_it() {
        let mut l = room();
        let w = *l.walls.keys().next().unwrap();
        let win = l.add_opening(w, OpeningKind::Window, [1.0, 0.0]).unwrap();
        let b = l.wall_box(w).unwrap();
        let p = l.pieces(w, &b);
        assert_eq!((p.solid.len(), p.glass.len()), (4, 1));
        // the glass is where the window is, even though the box reaches into the corners
        let ((at, _), g) = (l.opening_at(win).unwrap(), p.glass[0]);
        assert!((g.center[0] - at[0]).abs() < 1e-9 && (g.center[2] - at[1]).abs() < 1e-9);
        assert!((g.center[1] - (WINDOW_SILL + WINDOW_HEIGHT / 2.0)).abs() < 1e-9 && g.size[2] == GLASS);
        // the pieces and the hole make up the whole wall
        let o = &l.openings[&win];
        let total: f64 = p.solid.iter().map(volume).sum::<f64>() + o.width * o.height * b.size[2];
        assert!((total - volume(&b)).abs() < 1e-9);
        // a click on the glass picks the window, one beside it doesn't
        assert_eq!(l.opening_hit(w, &b, [at[0], 1.5, at[1]]), Some(win));
        assert_eq!(l.opening_hit(w, &b, [at[0], 0.3, at[1]]), None);
        // with no openings a wall is its box
        let other = *l.walls.keys().nth(1).unwrap();
        let ob = l.wall_box(other).unwrap();
        assert_eq!(l.pieces(other, &ob), Pieces { solid: vec![ob], glass: vec![], strips: None });
    }

    #[test]
    fn openings_are_kept_inside_their_wall() {
        let mut l = Level::default();
        let w = wall(&mut l, [0.0, 0.0], [2.0, 0.0]);
        // dropped at the very end, it moves in until it fits
        let id = l.add_opening(w, OpeningKind::Window, [2.0, 0.0]).unwrap();
        let o = l.openings[&id].clone();
        assert!(o.along + o.width / 2.0 < 2.0 && l.opening_fits(id));
        // made too big by hand, it's reported, and fitting it shrinks it
        l.openings.get_mut(&id).unwrap().width = 5.0;
        assert!(!l.opening_fits(id));
        let mut big = l.openings[&id].clone();
        l.fit_opening(&mut big);
        assert!(big.width < 2.0);
        assert_eq!(l.check(CONNECT_RANGE).iter().filter(|i| i.fix == Fix::FitOpening(id)).count(), 1);
        l.repair(&Fix::FitOpening(id));
        assert!(l.opening_fits(id) && l.check(CONNECT_RANGE).is_empty());
        l.openings.get_mut(&id).unwrap().width = 5.0;
        // even too big, the wall still cuts cleanly
        let b = l.wall_box(w).unwrap();
        let p = l.pieces(w, &b);
        assert!(p.solid.iter().chain(&p.glass).all(|x| x.size.iter().all(|s| *s > 0.0)));
    }

    #[test]
    fn openings_go_with_their_half_of_a_cut_wall_and_go_with_their_wall() {
        let mut l = Level::default();
        let w = wall(&mut l, [0.0, 0.0], [8.0, 0.0]);
        let near = l.add_opening(w, OpeningKind::Door, [2.0, 0.0]).unwrap();
        let far = l.add_opening(w, OpeningKind::Window, [6.0, 0.0]).unwrap();
        // two in the same place overlap, and separating them puts them side by side
        let extra = l.add_opening(w, OpeningKind::Window, [2.2, 0.0]).unwrap();
        let issue = l.check(CONNECT_RANGE).into_iter().find(|i| i.what.contains("overlaps")).unwrap();
        l.repair(&issue.fix);
        assert!(l.check(CONNECT_RANGE).is_empty(), "{:?}", l.check(CONNECT_RANGE));
        l.delete_opening(extra);
        l.split_wall(w, [4.0, 0.0]).unwrap();
        assert_eq!(l.openings[&near].wall, w);
        let second = l.openings[&far].wall;
        assert_ne!(second, w);
        // it hasn't moved on the ground
        let (at, _) = l.opening_at(far).unwrap();
        assert!((at[0] - 6.0).abs() < 1e-9);
        // saved and opened again, the same
        let back = Level::from_text(&l.to_text().unwrap()).unwrap();
        assert_eq!(back, l);
        assert!(l.to_text().unwrap().contains("\"window\""));
        l.delete_wall(second);
        assert_eq!(l.openings.keys().copied().collect::<Vec<_>>(), vec![near]);
        // a level without any doesn't mention them
        l.delete_opening(near);
        assert!(!l.to_text().unwrap().contains("openings"));
        let lost = r#"{"eza_level": 5, "next_id": 9, "vertices": [{"id": 1, "x": 0, "z": 0}, {"id": 2, "x": 4, "z": 0}],
            "walls": [{"id": 3, "a": 1, "b": 2, "height": 3, "thickness": 0.2}],
            "openings": [{"id": 4, "wall": 7, "kind": "door", "along": 1, "width": 0.9, "height": 2.1, "sill": 0}]}"#;
        assert!(Level::from_text(lost).unwrap_err().contains("isn't there"));
    }

    #[test]
    fn cut_shapes_go_through_the_wall_and_with_their_half_of_it() {
        let mut l = Level::default();
        let w = wall(&mut l, [0.0, 0.0], [8.0, 0.0]);
        let wh = l.walls[&w].height;
        // a triangle near the start, and a diamond right across the middle
        let tri = l.add_cut(w, vec![[1.0, 1.0], [2.0, 1.0], [1.5, 2.0]]).unwrap();
        let mid = l.add_cut(w, vec![[4.0, 0.5], [4.5, 1.0], [4.0, 1.5], [3.5, 1.0]]).unwrap();
        assert!(l.add_cut(w, vec![[1.0, 1.0], [2.0, 1.0], [3.0, 1.0]]).is_none());
        assert!(l.add_cut(w, vec![[9.0, 1.0], [10.0, 1.0], [9.5, 2.0]]).is_none());
        let b = l.wall_box(w).unwrap();
        let p = l.pieces(w, &b);
        let strips = p.strips.clone().unwrap();
        let left: f64 = strips.iter().flat_map(|s| &s.2).map(|sp| (sp.x1 - sp.x0) * ((sp.top[0] - sp.bottom[0]) + (sp.top[1] - sp.bottom[1])) / 2.0).sum();
        assert!((left - (b.size[0] * wh - 0.5 - 0.5)).abs() < 1e-9, "{}", left);
        // the boxes for bumping into stay inside the wall and out of the holes
        assert!(p.solid.iter().map(volume).sum::<f64>() < volume(&b) - 1.0 * b.size[2]);
        assert!(p.solid.iter().all(|x| x.size.iter().all(|s| *s > 0.0)));
        // a click in a hole finds it
        assert_eq!(l.cut_hit(w, &b, [1.5, 1.3, 0.0]), Some(tri));
        assert_eq!(l.cut_hit(w, &b, [3.0, 1.3, 0.0]), None);
        // cut in two at 4: the triangle stays, the diamond is in both halves
        l.split_wall(w, [4.0, 0.0]).unwrap();
        let second = l.walls.keys().copied().find(|k| *k != w).unwrap();
        assert_eq!(l.cuts[&tri].wall, w);
        assert_eq!(l.cuts[&mid].wall, w);
        let copy: Vec<&Cut> = l.cuts.values().filter(|c| c.wall == second).collect();
        assert_eq!(copy.len(), 1);
        assert_eq!(copy[0].points[0], [0.0, 0.5]);
        // saved and opened again, the same
        let back = Level::from_text(&l.to_text().unwrap()).unwrap();
        assert_eq!(back, l);
        l.delete_wall(second);
        assert_eq!(l.cuts.len(), 2);
        // without any the file doesn't mention them, and a wall without any is one box again
        for id in l.cuts.keys().copied().collect::<Vec<_>>() {
            l.delete_cut(id);
        }
        assert!(!l.to_text().unwrap().contains("cuts"));
        let b = l.wall_box(w).unwrap();
        assert_eq!(l.pieces(w, &b), Pieces { solid: vec![b], glass: vec![], strips: None });
    }

    #[test]
    fn a_cut_wall_keeps_its_windows_glass() {
        let mut l = Level::default();
        let w = wall(&mut l, [0.0, 0.0], [8.0, 0.0]);
        l.add_opening(w, OpeningKind::Window, [2.0, 0.0]).unwrap();
        l.add_cut(w, vec![[5.0, 1.0], [6.0, 1.0], [5.5, 2.0]]).unwrap();
        let b = l.wall_box(w).unwrap();
        let p = l.pieces(w, &b);
        assert_eq!(p.glass.len(), 1);
        let left: f64 = p.strips.unwrap().iter().flat_map(|s| &s.2).map(|sp| (sp.x1 - sp.x0) * ((sp.top[0] - sp.bottom[0]) + (sp.top[1] - sp.bottom[1])) / 2.0).sum();
        assert!((left - (b.size[0] * l.walls[&w].height - WINDOW_WIDTH * WINDOW_HEIGHT - 0.5)).abs() < 1e-9, "{}", left);
    }
}
