//! `eza edit`: the level editor. There is one level document, one set of walls and one camera:
//! the 2D view is that camera looking straight down, so flipping to 3D only moves the camera.
//! Nothing is rebuilt. Walls are unit cubes, so moving a wall only changes its transform; plain
//! walls share one, and a wall with a texture has its own copy that differs only in how the
//! texture lies on it.
use crate::engine::{clickable, cut_wall_mesh, missing_image, set_box_uvs, surface_image};
use crate::history::{self, Found, Rescue};
use crate::level::*;
use crate::texture::{self, Decoded};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::input::touch::TouchPhase;
use bevy::prelude::*;
use bevy::camera::{ScalingMode, SubCameraView};
use bevy::camera::visibility::RenderLayers;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::window::{FileDragAndDrop, PrimaryWindow, SystemCursorIcon, WindowCloseRequested};
use bevy::window::CursorIcon;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::SystemTime;

mod drawer;
mod hairdo;
mod modeler;
mod sculpt;
mod tiling;

const UNDO_LIMIT: usize = 200;
/// How often unsaved work is written out, in seconds.
const AUTOSAVE: f32 = 30.0;
/// How close to a handle the pointer must be, in pixels.
const GRIP_REACH: f32 = 14.0;
/// How far in pixels a click in 2D may miss a wall and still pick it.
const PICK_REACH: f32 = 8.0;
/// How far the thickness handle sits from the wall's face.
const SIDE_GAP: f64 = 0.35;
const HEIGHT_STEP: f64 = 0.25;
const THICKNESS_STEP: f64 = 0.05;
const MIN_HEIGHT: f64 = 0.25;
const MIN_THICKNESS: f64 = 0.05;
const JOIN_STEP: f64 = 0.1;
const MIN_JOIN: f64 = 0.1;
const MAX_JOIN: f64 = 2.0;
/// How far guides may nudge a point: this many pixels in 2D, but never more than `GUIDE_MAX` meters.
const GUIDE_PIXELS: f32 = 8.0;
const GUIDE_MAX: f64 = 0.25;
const GUIDE_3D: f64 = 0.15;
/// How far past the point a guide line is drawn, in meters.
const GUIDE_TAIL: f32 = 3.0;
/// With snapping on, the gizmo's ring turns a wall in steps of this many degrees.
const TURN_STEP: f64 = 15.0;
/// How close the pointer must be to a lamp to pick it, in pixels.
const LAMP_REACH: f32 = 12.0;
/// Lamps snap to half meters on the ground.
const LAMP_STEP: f64 = 0.5;
const LAMP_HEIGHT_STEP: f64 = 0.25;
const RANGE_STEP: f64 = 1.0;
/// Each step of brightness is this many times brighter or dimmer.
const BRIGHTNESS_STEP: f64 = 1.25;
const ROUGHNESS_STEP: f64 = 0.05;
/// Floors go up and down a quarter meter at a time, and thicken by a few centimeters.
const FLOOR_HEIGHT_STEP: f64 = 0.25;
const FLOOR_THICKNESS_STEP: f64 = 0.05;
const MIN_FLOOR_THICKNESS: f64 = 0.02;
const METAL_STEP: f64 = 0.25;
const LAMP_COLOR: Color = Color::srgb(1.0, 0.86, 0.45);
/// how far a door or window moves or grows a step at a time, in meters
const OPENING_STEP: f64 = 0.05;
/// doors in the 2D plan, and windows
const DOOR_COLOR: Color = Color::srgb(0.95, 0.6, 0.35);
const WINDOW_COLOR: Color = Color::srgb(0.45, 0.8, 1.0);
/// How close in pixels to the knife's first corner a click must be to close its outline.
const KNIFE_CLOSE: f32 = 10.0;
/// How far the pointer moves, in pixels, before the lasso takes another point.
const LASSO_STEP: f32 = 5.0;
/// With snapping on, the knife's corners and shapes go in steps of this many meters on the wall.
const KNIFE_STEP: f64 = 0.05;
/// Shapes cut with the knife, in the 2D plan, and the knife's outline as it's drawn.
const CUT_COLOR: Color = Color::srgb(0.78, 0.55, 1.0);
/// How many shapes the knife's panel can list.
const MAX_PRESETS: usize = 16;
/// How many problems the panel lists at once.
const ISSUE_ROWS: usize = 8;
const TILE_STEP: f64 = 0.25;
const MIN_TILE: f64 = 0.25;
const MAX_TILE: f64 = 16.0;
/// How often the textures folder is looked at again, in seconds.
const RESCAN: f32 = 2.0;
const THE_FILE_IS_GONE: &str = "the file isn't there";

// The gizmo's proportions. Sizes are in units of `GIZMO_SCALE` times the distance from the
// camera, so it's the same size on screen however far away the wall is.
const GIZMO_SCALE: f32 = 0.17;
const ARROW_LENGTH: f32 = 1.2;
const CONE_LENGTH: f32 = 0.26;
const CONE_RADIUS: f32 = 0.075;
const RING_RADIUS: f32 = 0.85;
const PLANE_AT: f32 = 0.36;
const PLANE_HALF: f32 = 0.08;
/// How close to a piece of the gizmo the pointer must be, in pixels.
const PART_REACH: f32 = 8.0;

// The look of the editor, in one place so every panel added later matches.
// Inter is for names and buttons, JetBrains Mono for numbers, coordinates and measurements.
const INTER_SIZE: f32 = 12.0;
const MONO_SIZE: f32 = 11.0;
const PAD_Y: f32 = 4.0;
const PAD_X: f32 = 6.0;
/// Every property (and later tree) row is exactly this tall.
const ROW: f32 = 22.0;
/// Only buttons and dropdowns are rounded. Everything else is square.
const BUTTON_RADIUS: f32 = 2.0;
/// Fluent icons are drawn for 20 px and shown a little smaller, to sit in a 22 px row.
const ICON_SIZE: f32 = 16.0;
/// How far each level of the hierarchy is pushed in.
const INDENT: f32 = 14.0;
/// Rows the hierarchy can show at once; only the ones on screen exist, however big the level.
const TREE_ROWS: usize = 80;
/// Two clicks closer together than this, in seconds, are a double-click.
const DOUBLE_CLICK: f32 = 0.4;
const TOOLBAR_HEIGHT: f32 = 30.0;
const STATUS_HEIGHT: f32 = 22.0;
const PANEL_WIDTH: f32 = 264.0;
const LABEL_WIDTH: f32 = 72.0;
const THUMB: f32 = 64.0;
const THUMB_WIDTH: f32 = THUMB + 8.0;
const GHOST: f32 = 48.0;
const BROWSER_HEIGHT: f32 = ROW + THUMB + ROW + PAD_Y * 2.0;

const BAR: Color = Color::srgb(0.176, 0.176, 0.188);
const PANEL: Color = Color::srgb(0.145, 0.145, 0.150);
const EDGE: Color = Color::srgb(0.075, 0.075, 0.085);
const DIVIDER: Color = Color::srgb(0.27, 0.27, 0.29);
const CONTROL: Color = Color::srgb(0.235, 0.235, 0.25);
const HOVER: Color = Color::srgb(0.30, 0.30, 0.32);
const ACCENT: Color = Color::srgb(0.0, 0.478, 0.800);
const ACCENT_HOVER: Color = Color::srgb(0.11, 0.56, 0.87);
const SECTION: Color = Color::srgb(0.17, 0.44, 0.65);
const TEXT: Color = Color::srgb(0.87, 0.87, 0.87);
const TEXT_DIM: Color = Color::srgb(0.50, 0.50, 0.53);
const WALL_LINE: Color = Color::srgb(0.95, 0.96, 1.0);
const PICKED: Color = Color::srgb(1.0, 0.65, 0.2);
const SNAP_VERTEX: Color = Color::srgb(0.3, 1.0, 0.45);
const SNAP_WALL: Color = Color::srgb(1.0, 0.9, 0.3);
const GUIDE: Color = Color::srgb(0.35, 0.75, 1.0);
const PROBLEM: Color = Color::srgb(1.0, 0.32, 0.27);
const HOVERED_LINE: Color = Color::srgb(1.0, 0.82, 0.55);
const AXIS_X: Color = Color::srgb(0.96, 0.22, 0.36);
const AXIS_Y: Color = Color::srgb(0.55, 0.85, 0.05);
const AXIS_Z: Color = Color::srgb(0.17, 0.57, 0.97);
const ACTIVE: Color = Color::srgb(1.0, 0.86, 0.25);

#[derive(Clone, Copy, PartialEq)]
enum View {
    Top,
    Walk,
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Draw,
    Door,
    Window,
    Knife,
    Lamp,
    Floor,
    Ceiling,
    Select,
    Tiles,
    Terrain,
}

/// How the knife draws a shape: round it freehand, or a straight line from corner to corner.
#[derive(Clone, Copy, PartialEq, Debug)]
enum KnifeMode {
    Lasso,
    Line,
}

/// A shape the knife cuts with one click: its outline in meters across from its middle, and up
/// from the ground.
#[derive(Clone, PartialEq, Debug)]
struct Preset {
    name: String,
    points: Vec<P>,
    /// one of the editor's own, which can't be deleted
    built_in: bool,
}

/// The knife: cuts shapes right through walls, in 3D.
struct Knife {
    mode: KnifeMode,
    /// the outline being drawn: points on the faces of walls, and the wall each is on
    points: Vec<(Vec3, u64)>,
    /// the lasso is being dragged round
    drawing: bool,
    /// the shape a click cuts, if one's picked, by its place in `presets`
    preset: Option<usize>,
    presets: Vec<Preset>,
    /// where the pointer is on a wall, and which wall
    aim: Option<(Vec3, u64)>,
}

/// The shapes the knife always has.
fn built_in_presets() -> Vec<Preset> {
    use std::f64::consts::PI;
    let rect = |w: f64, y0: f64, y1: f64| vec![[-w / 2.0, y0], [w / 2.0, y0], [w / 2.0, y1], [-w / 2.0, y1]];
    // part of a circle, from one angle to another
    let arc = |n: usize, r: f64, middle: f64, from: f64, to: f64| -> Vec<P> {
        (0..=n).map(|i| {
            let a = from + (to - from) * i as f64 / n as f64;
            [r * a.cos(), middle + r * a.sin()]
        }).collect()
    };
    let arched = |w: f64, sill: f64, top: f64| {
        let r = w / 2.0;
        let mut out = vec![[-r, sill], [r, sill]];
        out.extend(arc(16, r, top - r, 0.0, PI));
        out
    };
    let mut round = arc(32, 0.45, 1.5, 0.0, 2.0 * PI);
    round.pop();
    let shape = |name: &str, points: Vec<P>| Preset { name: name.to_string(), points, built_in: true };
    vec![
        shape("Doorway", rect(DOOR_WIDTH, 0.0, DOOR_HEIGHT)),
        shape("Arched Doorway", arched(DOOR_WIDTH, 0.0, DOOR_HEIGHT + 0.1)),
        shape("Window", rect(WINDOW_WIDTH, WINDOW_SILL, WINDOW_SILL + WINDOW_HEIGHT)),
        shape("Arched Window", arched(1.0, WINDOW_SILL, WINDOW_SILL + 1.3)),
        shape("Round Window", round),
    ]
}

/// Where the shapes kept with the knife are: beside the level, for every level in its folder.
fn presets_path(level: &Path) -> PathBuf {
    level.parent().unwrap_or(Path::new("")).join("knife.presets")
}

/// The shapes kept with the knife. A missing or damaged file is none.
fn read_presets(level: &Path) -> Vec<Preset> {
    let Ok(text) = std::fs::read_to_string(presets_path(level)) else { return vec![] };
    let Ok(crate::value::Value::Obj(doc)) = crate::json::from_json(&text) else { return vec![] };
    let Some(crate::value::Value::List(list)) = doc.get("shapes") else { return vec![] };
    let num = |v: &crate::value::Value| if let crate::value::Value::Num(n) = v { Some(*n) } else { None };
    list.iter()
        .filter_map(|v| {
            let crate::value::Value::Obj(o) = v else { return None };
            let Some(crate::value::Value::Str(name)) = o.get("name") else { return None };
            let Some(crate::value::Value::List(pts)) = o.get("points") else { return None };
            let points = pts
                .iter()
                .map(|p| match p {
                    crate::value::Value::List(xy) if xy.len() == 2 => Some([num(&xy[0])?, num(&xy[1])?]),
                    _ => None,
                })
                .collect::<Option<Vec<P>>>()?;
            (points.len() >= 3).then(|| Preset { name: name.clone(), points, built_in: false })
        })
        .collect()
}

/// Keeps the shapes saved with the knife beside the level.
fn write_presets(level: &Path, presets: &[Preset]) -> Result<(), String> {
    use crate::value::{Obj, Value};
    let shapes = presets.iter().filter(|p| !p.built_in).map(|p| {
        let mut o = Obj::new("dict");
        o.set("name", Value::Str(p.name.clone()));
        o.set("points", Value::list(p.points.iter().map(|q| Value::list(vec![Value::Num(q[0]), Value::Num(q[1])])).collect()));
        Value::obj(o)
    });
    let mut doc = Obj::new("dict");
    doc.set("eza_knife", Value::Num(1.0));
    doc.set("shapes", Value::list(shapes.collect()));
    write_safely(&presets_path(level), &crate::json::to_json(&Value::obj(doc))?)
}

/// The smallest box round an outline: its lowest corner, then its highest.
fn bounds_of(points: &[P]) -> (P, P) {
    points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]))
}

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    EndA,
    EndB,
    Side,
    /// a corner of the selected floor
    Corner(u64),
}

/// A piece of the gizmo on a selected wall in 3D. The only ring is the one around the up axis:
/// walls stand straight, so there's nothing for rings that tilt them to do.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    X,
    /// walls stand on the ground, so going up makes a wall taller
    Y,
    Z,
    PlaneXZ,
    PlaneXY,
    PlaneZY,
    Turn,
}

impl Part {
    /// Which directions this piece moves in.
    fn mask(self) -> Vec3 {
        match self {
            Part::X => Vec3::X,
            Part::Y => Vec3::Y,
            Part::Z => Vec3::Z,
            Part::PlaneXZ | Part::Turn => Vec3::new(1.0, 0.0, 1.0),
            Part::PlaneXY => Vec3::new(1.0, 1.0, 0.0),
            Part::PlaneZY => Vec3::new(0.0, 1.0, 1.0),
        }
    }

    fn color(self) -> Color {
        match self {
            Part::X | Part::PlaneZY => AXIS_X,
            Part::Y | Part::PlaneXZ | Part::Turn => AXIS_Y,
            Part::Z | Part::PlaneXY => AXIS_Z,
        }
    }
}

#[derive(Clone, Copy)]
enum Drag {
    Idle,
    Draw { start: Snap },
    Vertex { v: u64, snap: Snap },
    /// where the wall was grabbed on the ground, and where its ends were then
    Wall { id: u64, grab: P, a: P, b: P },
    /// `center` is where the gizmo was, `grab` the world point it was grabbed at
    Part { id: u64, part: Part, center: Vec3, grab: Vec3, a: P, b: P, height: f64 },
    /// `grab` is the angle the ring was grabbed at, `degrees` how far it's turned since
    Turn { id: u64, center: Vec3, grab: f32, a: P, b: P, degrees: f64 },
    Thickness { id: u64 },
    /// a texture from the browser, by its place in the list
    Texture { index: usize },
    /// a lamp, grabbed at a point on the ground, and where it was then
    Lamp { id: u64, grab: P, at: [f64; 3] },
    /// a floor or ceiling drawn as a box, from one corner
    FloorBox { start: P, ceiling: bool },
    /// a door or window slid along its wall: where along the wall it was grabbed, and where its
    /// middle was then
    Opening { id: u64, grab: f64, along: f64 },
    /// painting tiles: the square the stroke or rectangle started on, the one the pointer is on,
    /// and whether it rubs out
    Tiles { from: crate::level::tiles::At, last: crate::level::tiles::At, rect: bool, erase: bool },
    /// the terrain brush held down, working on the ground each frame; `flat` is the height
    /// flattening brings it to, the ground's where the stroke started
    Sculpt { flat: f64 },
}

#[derive(Resource)]
struct Ed {
    doc: Level,
    /// undos and redos so far: jumps in time, after which the picture drops what it carried over
    /// from frames before
    jumps: u64,
    /// the document as it was saved, to tell if there's anything to lose
    saved: Level,
    /// when the level file was last changed, as far as the editor knows (`None`: not looked yet)
    disk: Option<Option<SystemTime>>,
    /// the document before the drag in progress
    before: Option<Level>,
    undo: Vec<Level>,
    redo: Vec<Level>,
    path: PathBuf,
    view: View,
    tool: Tool,
    set: Settings,
    selected: Option<u64>,
    /// the wall under the pointer
    hover: Option<u64>,
    /// the selected lamp, and the one under the pointer. A lamp and a wall are never both selected.
    lamp: Option<u64>,
    lamp_hover: Option<u64>,
    /// the selected floor or ceiling, and the one under the pointer. Only one thing is selected.
    floor: Option<u64>,
    floor_hover: Option<u64>,
    /// the selected door or window, and the one under the pointer
    opening: Option<u64>,
    opening_hover: Option<u64>,
    /// the hierarchy: its lines, the walls of each part, what's closed, the folder picked in it,
    /// the first line showing, where it is on screen, the wheel turned over it, the walls it lights
    tree: Vec<TreeLine>,
    groups: Vec<Vec<u64>>,
    tree_closed: HashSet<Item>,
    tree_pick: Option<Item>,
    tree_scroll: usize,
    tree_area: Rect,
    tree_wheel: f32,
    tree_lit: Vec<u64>,
    part_hover: Option<Part>,
    grip_hover: Option<Grip>,
    /// the pointer, level, camera position and zoom the hover was last worked out for
    hover_for: Option<(Vec2, u64, Vec3, f32)>,
    icon: SystemCursorIcon,
    drag: Drag,
    /// what the pointer would snap to right now
    target: Option<Snap>,
    /// what the point being placed is lined up with right now
    guides: Vec<Guide>,
    cursor: Option<P>,
    message: String,
    issues: Vec<Issue>,
    /// the problem whose Fix button is under the pointer
    previewing: Option<usize>,
    parts: usize,
    open_ends: usize,
    /// what the texture browser lists
    library: Vec<String>,
    /// the walls the texture being dragged would land on, in order
    preview: Vec<u64>,
    /// each texture's overall color, for the wall lines in 2D
    average: HashMap<String, [f32; 3]>,
    /// textures that can't be shown, and why
    broken: BTreeMap<String, String>,
    /// bumped by anything that changes how the walls look
    rev: u64,
    /// bumped when the level itself may have changed, not just what's lit up
    shape_rev: u64,
    /// every wall's box as of the last change, so hovering doesn't work them out again
    boxes: BTreeMap<u64, WallBox>,
    /// what a drag has moved since the walls were last brought up to date: corners, then walls.
    /// `None` means anything may have changed.
    moved: Option<(Vec<u64>, Vec<u64>)>,
    top_center: Vec2,
    /// how many meters tall the 2D view is
    top_zoom: f32,
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    speed: f32,
    eye_placed: bool,
    /// `EZA_EDIT_DRIVE`: where the pretend mouse is
    fake_pointer: Option<Vec2>,
    /// the hotspots being marked on a texture, while their panel is open
    marking: Option<Marking>,
    knife: Knife,
    /// the selected cut shape, and the one under the pointer
    cut: Option<u64>,
    cut_hover: Option<u64>,
    /// the texture drawer is open, and has the keys and the mouse
    drawing: bool,
    /// the drawer should open: on a new drawing, or on this texture
    draw_request: Option<Option<String>>,
    /// where the drawer's ball is on screen, for the camera to show it there
    ball_rect: Option<Rect>,
    /// what the drawer has for the status line
    draw_status: String,
    draw_measure: String,
    /// the modeler is open, and has the keys and the mouse; the model in it; and where its
    /// camera is
    modeling: bool,
    model: Option<modeler::Session>,
    clay_cam: Option<Transform>,
    /// the hair open in the hair tool, which takes the window the way the modeler does
    hair: Option<hairdo::Session>,
    /// the last press on a thumbnail, to tell a double click: when, and which
    thumb_click: (f32, usize),
    /// the Tiles tool, and the level while a tileset is open in its place
    tiling: tiling::Tiling,
    /// the Terrain tool's brush, and where it's aimed
    sculpt: sculpt::Sculpt,
}

/// Marking hotspots on a texture: rectangles on its picture that faces snap to.
struct Marking {
    file: String,
    spots: texture::Hotspots,
    /// the one picked, to take away
    picked: Option<usize>,
    /// a rectangle being dragged out: where it started and where the pointer is, in pixels
    start: Option<[u32; 2]>,
    now: [u32; 2],
    /// changed since they were last written beside the picture
    unsaved: bool,
}

impl Ed {
    fn touch(&mut self) {
        self.rev += 1;
        self.shape_rev += 1;
        self.moved = None;
    }

    /// A drag moved these corners or reshaped these walls and nothing else, so only the walls
    /// around them need working out again.
    fn moved(&mut self, corners: &[u64], walls: &[u64]) {
        self.rev += 1;
        self.shape_rev += 1;
        if let Some((c, w)) = &mut self.moved {
            c.extend(corners);
            w.extend(walls);
        }
    }

    /// Only what's lit up has changed, so the level doesn't need looking through again.
    fn relight(&mut self) {
        self.rev += 1;
    }

    /// Brings a wall into the middle of the view, the way F does in game engines.
    fn frame(&mut self, id: u64) {
        let (Some(w), Some((a, b))) = (self.doc.walls.get(&id), self.doc.ends(id)) else { return };
        let middle = Vec3::new((a[0] + b[0]) as f32 / 2.0, w.height as f32 / 2.0, (a[1] + b[1]) as f32 / 2.0);
        let size = (self.doc.length(id).max(w.height) as f32).max(1.0);
        match self.view {
            View::Top => {
                self.top_center = Vec2::new(middle.x, middle.z);
                self.top_zoom = (size * 3.0).clamp(4.0, 400.0);
            }
            View::Walk => {
                let ahead = Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0) * Vec3::NEG_Z;
                self.eye = middle - ahead * (size * 1.5 + 2.0);
            }
        }
        self.relight();
    }

    fn dragging(&self) -> bool {
        !matches!(self.drag, Drag::Idle)
    }

    /// Records a finished operation as one undo step.
    fn finish(&mut self, before: Level) {
        if before != self.doc {
            self.undo.push(before);
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.message.clear();
        }
        self.keep_selection_valid();
        self.touch();
    }

    fn edit(&mut self, f: impl FnOnce(&mut Level)) {
        let before = self.doc.clone();
        f(&mut self.doc);
        self.finish(before);
    }

    /// Nothing stays selected that's gone, out of sight or locked.
    fn keep_selection_valid(&mut self) {
        if self.selected.is_some_and(|id| !self.doc.walls.contains_key(&id) || !self.picks(Group::Walls)) {
            self.selected = None;
        }
        if self.lamp.is_some_and(|id| !self.doc.lamps.contains_key(&id) || !self.picks(Group::Lamps)) {
            self.lamp = None;
        }
        if self.floor.is_some_and(|id| !self.doc.floors.get(&id).is_some_and(|f| self.picks(Group::of_floor(f)))) {
            self.floor = None;
        }
        if self.opening.is_some_and(|id| !self.doc.openings.contains_key(&id) || !self.picks(Group::Openings) || !self.picks(Group::Walls)) {
            self.opening = None;
        }
        if self.cut.is_some_and(|id| !self.doc.cuts.contains_key(&id) || !self.picks(Group::Openings) || !self.picks(Group::Walls)) {
            self.cut = None;
        }
    }

    /// Whether a group is in sight.
    fn shows(&self, g: Group) -> bool {
        !self.doc.hidden.contains(&g)
    }

    /// Whether what's in a group can be picked and changed: it's in sight and not locked.
    fn picks(&self, g: Group) -> bool {
        self.shows(g) && !self.doc.locked.contains(&g)
    }

    /// Shows or hides a group, or locks or unlocks it. Not an undo step: it's how the level is
    /// looked at, not what's in it, though it's kept with the level when it's saved.
    fn toggle_group(&mut self, g: Group, lock: bool) {
        let set = if lock { &mut self.doc.locked } else { &mut self.doc.hidden };
        let now = !set.remove(&g);
        if now {
            set.insert(g);
        }
        let what = match (lock, now) {
            (false, true) => "hidden",
            (false, false) => "shown",
            (true, true) => "locked",
            (true, false) => "unlocked",
        };
        self.message = format!("{} {}", group_title(g), what);
        self.keep_selection_valid();
        self.touch();
    }

    /// Opens the hotspot panel on the selected wall's texture, or closes it.
    fn toggle_marking(&mut self) {
        if self.marking.take().is_some() {
            return;
        }
        let Some(file) = self.selected.and_then(|id| self.doc.walls.get(&id)).and_then(|w| w.surface.as_ref()).map(|s| s.file.clone()) else { return };
        match texture::read_hotspots(&texture::full_path(&self.path, &file)) {
            Ok(spots) => self.marking = Some(Marking { file, spots, picked: None, start: None, now: [0, 0], unsaved: false }),
            Err(why) => self.message = format!("Couldn't open the hotspots of {}: {}", texture::short_name(&file), why),
        }
    }

    /// Puts back which groups were hidden and locked, after the document was swapped for another
    /// version of itself: undo doesn't show or hide anything.
    fn keep_groups(&mut self, groups: (BTreeSet<Group>, BTreeSet<Group>)) {
        (self.doc.hidden, self.doc.locked) = groups;
    }

    /// Selects one thing, or nothing: a wall, a lamp or a floor.
    fn select(&mut self, wall: Option<u64>, lamp: Option<u64>, floor: Option<u64>) {
        (self.selected, self.lamp, self.floor, self.opening, self.cut) = (wall, lamp, floor, None, None);
    }

    /// Selects a shape cut with the knife, and nothing else.
    fn select_cut(&mut self, id: Option<u64>) {
        self.select(None, None, None);
        self.cut = id;
    }

    /// Brings a cut shape into the middle of the view.
    fn frame_cut(&mut self, id: u64) {
        let Some(c) = self.doc.cuts.get(&id) else { return };
        let (lo, hi) = bounds_of(&c.points);
        let Some(middle) = wall_spot(self, c.wall, (lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, 0.0) else { return };
        match self.view {
            View::Top => self.top_center = Vec2::new(middle.x, middle.z),
            View::Walk => {
                let ahead = Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0) * Vec3::NEG_Z;
                self.eye = middle - ahead * 5.0;
            }
        }
        self.relight();
    }

    /// Lets go of the knife's outline without cutting anything.
    fn drop_knife(&mut self) {
        if !self.knife.points.is_empty() || self.knife.drawing {
            self.knife.points.clear();
            self.knife.drawing = false;
            self.relight();
        }
    }

    /// Cuts the knife's outline right through the walls it was drawn on, as one undo step. Each
    /// wall gets the whole outline as it lies on that wall, so a shape drawn round a corner cuts
    /// both walls.
    fn finish_knife(&mut self) {
        let points = std::mem::take(&mut self.knife.points);
        self.knife.drawing = false;
        self.relight();
        if points.len() < 3 {
            self.message = "A cut needs at least three corners".to_string();
            return;
        }
        // a lasso cuts the walls a fair share of it was drawn on, so slipping onto the wall
        // behind for a moment doesn't cut that one too
        let mut count: BTreeMap<u64, usize> = BTreeMap::new();
        for (_, w) in &points {
            *count.entry(*w).or_default() += 1;
        }
        let need = if self.knife.mode == KnifeMode::Lasso { (points.len() / 7).clamp(1, 3) } else { 1 };
        let walls: Vec<u64> = count.iter().filter(|(_, n)| **n >= need).map(|(w, _)| *w).collect();
        let mut made = vec![];
        let boxes = self.boxes.clone();
        self.edit(|doc| {
            for w in &walls {
                let (Some(b), Some((a, _))) = (boxes.get(w), doc.ends(*w)) else { continue };
                let d = wall_direction(b);
                let bottom = b.center[1] - b.size[1] / 2.0;
                let mut outline: Vec<P> = points.iter().map(|(p, _)| [(p.x as f64 - a[0]) * d[0] + (p.z as f64 - a[1]) * d[1], p.y as f64 - bottom]).collect();
                outline.dedup_by(|x, y| (x[0] - y[0]).hypot(x[1] - y[1]) < 0.005);
                if let Some(id) = doc.add_cut(*w, outline) {
                    made.push(id);
                }
            }
        });
        self.select_cut(made.last().copied());
        self.message = match made.len() {
            0 => "That shape doesn't cut any wall".to_string(),
            1 => "Cut through 1 wall".to_string(),
            n => format!("Cut through {} walls", n),
        };
    }

    /// Cuts the knife's picked shape through a wall, its middle where the pointer is on it.
    fn stamp(&mut self, wall: u64, at: Vec3, snap: bool) {
        let Some(shape) = self.knife.preset.and_then(|i| self.knife.presets.get(i)).cloned() else { return };
        let (Some(b), Some((a, _))) = (self.boxes.get(&wall).copied(), self.doc.ends(wall)) else { return };
        let d = wall_direction(&b);
        let along = (at.x as f64 - a[0]) * d[0] + (at.z as f64 - a[1]) * d[1];
        let along = if snap { step(along, KNIFE_STEP) } else { along };
        let outline: Vec<P> = shape.points.iter().map(|q| [along + q[0], q[1]]).collect();
        let mut made = None;
        self.edit(|doc| made = doc.add_cut(wall, outline));
        self.select_cut(made);
        self.message = match made {
            Some(_) => format!("{} cut", shape.name),
            None => format!("{} doesn't fit on this wall", shape.name),
        };
    }

    /// Keeps the selected cut's shape with the knife, to cut again with a click.
    fn save_preset(&mut self) {
        let Some(c) = self.cut.and_then(|id| self.doc.cuts.get(&id)) else { return };
        if self.knife.presets.len() >= MAX_PRESETS {
            self.message = format!("The knife keeps up to {} shapes: delete one first", MAX_PRESETS);
            return;
        }
        let (lo, hi) = bounds_of(&c.points);
        let middle = (lo[0] + hi[0]) / 2.0;
        let points = c.points.iter().map(|p| [p[0] - middle, p[1]]).collect();
        let name = (1..).map(|n| format!("Shape {}", n)).find(|n| !self.knife.presets.iter().any(|p| p.name == *n)).unwrap_or_default();
        self.knife.presets.push(Preset { name: name.clone(), points, built_in: false });
        self.message = match write_presets(&self.path, &self.knife.presets) {
            Ok(()) => format!("Saved the shape as {}", name),
            Err(why) => format!("{} is kept until the editor closes, but couldn't be saved: {}", name, why),
        };
    }

    /// Takes the picked shape away from the knife.
    fn delete_preset(&mut self) {
        let Some(i) = self.knife.preset.filter(|i| *i < self.knife.presets.len()) else { return };
        if self.knife.presets[i].built_in {
            self.message = format!("{} is one of the editor's own shapes", self.knife.presets[i].name);
            return;
        }
        let gone = self.knife.presets.remove(i);
        self.knife.preset = None;
        self.message = match write_presets(&self.path, &self.knife.presets) {
            Ok(()) => format!("Deleted {}", gone.name),
            Err(why) => format!("Couldn't save the shapes: {}", why),
        };
    }

    /// Selects a door or window, and nothing else.
    fn select_opening(&mut self, id: Option<u64>) {
        self.select(None, None, None);
        self.opening = id;
    }

    /// Changes the selected door or window as one undo step, keeping it inside its wall.
    fn change_opening(&mut self, f: impl FnOnce(&mut Opening)) {
        let Some(id) = self.opening else { return };
        self.edit(|doc| {
            let Some(mut o) = doc.openings.get(&id).cloned() else { return };
            f(&mut o);
            doc.fit_opening(&mut o);
            doc.openings.insert(id, o);
        });
    }

    /// Brings a door or window into the middle of the view.
    fn frame_opening(&mut self, id: u64) {
        let (Some(o), Some((at, _))) = (self.doc.openings.get(&id), self.doc.opening_at(id)) else { return };
        let middle = Vec3::new(at[0] as f32, (o.sill + o.height / 2.0) as f32, at[1] as f32);
        match self.view {
            View::Top => self.top_center = Vec2::new(middle.x, middle.z),
            View::Walk => {
                let ahead = Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0) * Vec3::NEG_Z;
                self.eye = middle - ahead * 5.0;
            }
        }
        self.relight();
    }

    /// Changes the selected floor as one undo step.
    fn change_floor(&mut self, f: impl FnOnce(&mut Floor)) {
        let Some(id) = self.floor else { return };
        self.edit(|doc| {
            if let Some(x) = doc.floors.get_mut(&id) {
                f(x);
            }
        });
    }

    /// Brings a floor into the middle of the view.
    fn frame_floor(&mut self, id: u64) {
        let (Some(f), Some(o)) = (self.doc.floors.get(&id), self.doc.outline(id)) else { return };
        let (lo, hi) = o.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
        let middle = Vec3::new((lo[0] + hi[0]) as f32 / 2.0, f.bottom as f32, (lo[1] + hi[1]) as f32 / 2.0);
        let size = ((hi[0] - lo[0]).max(hi[1] - lo[1]) as f32).max(1.0);
        match self.view {
            View::Top => {
                self.top_center = Vec2::new(middle.x, middle.z);
                self.top_zoom = (size * 2.0).clamp(4.0, 400.0);
            }
            View::Walk => {
                let ahead = Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0) * Vec3::NEG_Z;
                self.eye = middle - ahead * (size * 1.2 + 2.0);
            }
        }
        self.relight();
    }

    /// Changes the selected lamp as one undo step.
    fn change_lamp(&mut self, f: impl FnOnce(&mut Lamp)) {
        let Some(id) = self.lamp else { return };
        self.edit(|doc| {
            if let Some(l) = doc.lamps.get_mut(&id) {
                f(l);
            }
        });
    }

    /// Brings a lamp into the middle of the view.
    fn frame_lamp(&mut self, id: u64) {
        let Some(l) = self.doc.lamps.get(&id) else { return };
        let at = Vec3::new(l.at[0] as f32, l.at[1] as f32, l.at[2] as f32);
        match self.view {
            View::Top => self.top_center = Vec2::new(at.x, at.z),
            View::Walk => {
                let ahead = Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0) * Vec3::NEG_Z;
                self.eye = at - ahead * 6.0;
            }
        }
        self.relight();
    }

    fn undo(&mut self) {
        if self.dragging() {
            return;
        }
        if let Some(doc) = self.undo.pop() {
            self.jumps += 1;
            let groups = (self.doc.hidden.clone(), self.doc.locked.clone());
            self.redo.push(std::mem::replace(&mut self.doc, doc));
            self.keep_groups(groups);
            self.keep_selection_valid();
            self.touch();
        }
    }

    fn redo(&mut self) {
        if self.dragging() {
            return;
        }
        if let Some(doc) = self.redo.pop() {
            self.jumps += 1;
            let groups = (self.doc.hidden.clone(), self.doc.locked.clone());
            self.undo.push(std::mem::replace(&mut self.doc, doc));
            self.keep_groups(groups);
            self.keep_selection_valid();
            self.touch();
        }
    }

    /// Esc: puts everything back as it was before the drag.
    fn cancel_drag(&mut self) {
        if let Some(doc) = self.before.take() {
            let groups = (self.doc.hidden.clone(), self.doc.locked.clone());
            self.doc = doc;
            self.keep_groups(groups);
        }
        self.drag = Drag::Idle;
        self.keep_selection_valid();
        self.touch();
    }

    fn save(&mut self) {
        if self.dragging() {
            return;
        }
        let mut doc = self.doc.clone();
        doc.revision = self.saved.revision + 1;
        self.message = match doc.save(&self.path) {
            Ok(()) => {
                let _ = std::fs::remove_file(history::rescue_path(&self.path));
                let done = format!("Saved {}", self.path.display());
                let message = match history::save(&self.path, &doc, &self.undo, &self.redo) {
                    Ok(kept) if kept < self.undo.len() => format!("{} (undo goes back {} steps)", done, kept),
                    Ok(_) => done,
                    Err(e) => format!("{}, but its undo history couldn't be kept: {}", done, e),
                };
                self.doc = doc.clone();
                self.saved = doc;
                self.disk = Some(changed_at(&self.path));
                message
            }
            Err(e) => format!("Couldn't save, nothing was lost: {}", e),
        };
    }

    /// Hot reload: when something else saves the level file, the editor shows the new version
    /// (as a step that can be undone). Work that isn't saved yet is never thrown away for it.
    fn look_at_disk(&mut self) {
        let now = changed_at(&self.path);
        let Some(known) = self.disk else {
            self.disk = Some(now);
            return;
        };
        if known == now || self.dragging() {
            return;
        }
        self.disk = Some(now);
        let name = self.path.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string());
        if self.doc != self.saved {
            self.message = format!("{} was changed outside the editor. Saving replaces it with yours", name);
            return;
        }
        match Level::load(&self.path) {
            Ok(level) if level == self.doc => {}
            Ok(level) => {
                self.edit(|doc| *doc = level.clone());
                self.saved = level;
                self.message = format!("Reloaded {}: it was changed outside the editor", name);
            }
            Err(why) => self.message = format!("{} was changed outside the editor and can't be opened ({}). Saving puts yours back", name, why),
        }
    }

    /// Writes unsaved work next to the level, marked as being based on the last save.
    fn rescue(&self) -> Result<PathBuf, String> {
        let mut work = self.doc.clone();
        work.revision = self.saved.revision;
        let file = history::rescue_path(&self.path);
        work.write(&file)?;
        Ok(file)
    }

    fn flip(&mut self) {
        if self.dragging() {
            self.cancel_drag();
        }
        self.target = None;
        self.view = match self.view {
            View::Top => View::Walk,
            View::Walk => View::Top,
        };
        if self.view == View::Walk && !self.eye_placed {
            self.place_eye();
        }
    }

    /// The first look at a level: from the front and above, so all of it is in view.
    fn place_eye(&mut self) {
        let (center, size) = match self.doc.bounds() {
            Some((lo, hi)) => (
                Vec2::new((lo[0] + hi[0]) as f32 / 2.0, (lo[1] + hi[1]) as f32 / 2.0),
                (hi[0] - lo[0]).max(hi[1] - lo[1]) as f32,
            ),
            None => (self.top_center, 8.0),
        };
        let (up, back) = (4.0 + size * 0.7, 5.0 + size);
        self.eye = Vec3::new(center.x, up, center.y + back);
        self.yaw = 0.0;
        self.pitch = -(up / back).atan();
        self.eye_placed = true;
    }

    fn rules(&self, free: bool) -> SnapRules {
        SnapRules { grid: self.set.grid_snap && !free, connect: self.set.connect && !free, range: self.set.join_range }
    }

    /// Where a point being placed lands: connections first, then guides, then the grid.
    fn place(&mut self, g: P, rules: SnapRules, skip: &[u64], anchors: &[P], reach: Option<f64>) -> Snap {
        let snap = self.doc.snap(g, rules, skip);
        if let (Snap::Free(_), Some(reach)) = (snap, reach) {
            if let Some(a) = self.doc.align(g, anchors, skip, rules, reach) {
                self.guides = a.guides;
                return Snap::Free(a.point);
            }
        }
        snap
    }

    /// How far a whole wall moves, after lining up either of its ends with what's around.
    fn line_up_move(&mut self, w: &Wall, ends: [P; 2], d: P, rules: SnapRules, reach: Option<f64>) -> P {
        let Some(reach) = reach else { return d };
        for end in ends {
            let moved = [end[0] + d[0], end[1] + d[1]];
            if let Some(a) = self.doc.align(moved, &[], &[w.a, w.b], rules, reach) {
                self.guides = a.guides;
                return [a.point[0] - end[0], a.point[1] - end[1]];
            }
        }
        d
    }

    /// The walls that are moving along with the one being dragged.
    fn following(&self) -> Vec<u64> {
        let around = |id: u64| {
            let Some(w) = self.doc.walls.get(&id) else { return vec![] };
            let mut list = self.doc.walls_at(w.a);
            list.extend(self.doc.walls_at(w.b));
            list.retain(|x| *x != id);
            list.dedup();
            list
        };
        match self.drag {
            Drag::Vertex { v, .. } => self.doc.walls_at(v),
            Drag::Part { part: Part::Y, .. } => vec![],
            Drag::Wall { id, .. } | Drag::Part { id, .. } | Drag::Turn { id, .. } => around(id),
            _ => vec![],
        }
    }

    fn save_settings(&mut self) {
        let Some(path) = settings_path() else { return };
        let done = self.set.to_text().and_then(|text| {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, text).map_err(|e| e.to_string())
        });
        if let Err(e) = done {
            self.message = format!("Couldn't keep the settings: {}", e);
        }
    }

    /// Letting go of a texture: on a wall it's applied, with Shift across the whole region.
    fn drop_texture(&mut self, index: usize, in_view: bool, flood: bool) {
        let Some(file) = self.library.get(index).cloned().filter(|_| in_view) else { return };
        // a click on the thumbnail after it's been dropped somewhere isn't a double click
        self.thumb_click = (-1.0, usize::MAX);
        let name = texture::short_name(&file);
        if let (None, Some(floor)) = (self.hover, self.floor_hover) {
            if let Some(why) = self.broken.get(&file) {
                self.message = format!("Can't use {}: {}", name, why);
                return;
            }
            if let Err(e) = texture::ensure(&self.path, &file) {
                self.message = format!("Can't use {}: {}", name, e);
                return;
            }
            self.edit(|doc| {
                if let Some(f) = doc.floors.get_mut(&floor) {
                    let (tile, fit) = f.surface.as_ref().map_or((DEFAULT_TILE, false), |s| (s.tile, s.fit));
                    f.surface = Some(Surface { file: file.clone(), tile, fit });
                }
            });
            self.message = format!("{} on the floor", name);
            return;
        }
        let Some(id) = self.hover else {
            self.message = format!("{} wasn't used: there's no wall there", name);
            return;
        };
        if let Some(why) = self.broken.get(&file) {
            self.message = format!("Can't use {}: {}", name, why);
            return;
        }
        if let Err(e) = texture::ensure(&self.path, &file) {
            self.message = format!("Can't use {}: {}", name, e);
            return;
        }
        let walls = if flood { self.doc.region(id) } else { vec![id] };
        self.edit(|doc| doc.paint(&walls, &file));
        self.message = match walls.len() {
            1 => format!("{} on 1 wall", name),
            n => format!("{} on {} walls", name, n),
        };
    }

    /// Shows the textures folder, so pictures can be added or changed there.
    fn open_textures(&mut self) {
        let dir = texture::folder(&self.path);
        let opened = std::fs::create_dir_all(&dir).and_then(|_| {
            let program = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
            std::process::Command::new(program).arg(std::path::absolute(&dir)?).spawn().map(|_| ())
        });
        if let Err(e) = opened {
            self.message = format!("Couldn't open the textures folder: {}", e);
        }
    }

    fn file_name(&self) -> String {
        self.path.file_name().map_or("level".to_string(), |n| n.to_string_lossy().to_string())
    }
}

/// Where the editor's own settings live, so they're the same for every level.
/// When a file was last changed (`None` if it isn't there).
fn changed_at(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn settings_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("EZA_EDIT_SETTINGS") {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os("APPDATA").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join("Eza").join("editor-settings.json"))
}

#[derive(Component)]
struct WallMark;

/// Lines that stay visible through walls: the wall plan, handles and snap marks.
#[derive(Default, Reflect, GizmoConfigGroup)]
struct Overlay;

/// Like `Overlay`, in hairlines: guides and the faint parts of the gizmo.
#[derive(Default, Reflect, GizmoConfigGroup)]
struct Thin;

#[derive(Resource)]
struct Look {
    wall: Handle<StandardMaterial>,
    floor: Handle<StandardMaterial>,
    ceiling: Handle<StandardMaterial>,
    picked: Handle<StandardMaterial>,
    /// under the pointer, or moving along with the wall being dragged
    lit: Handle<StandardMaterial>,
    /// windows' panes
    glass: Handle<StandardMaterial>,
    cube: Handle<Mesh>,
}

/// Where a texture has got to.
enum Picture {
    Waiting,
    Ready { tiled: Handle<Image>, fitted: Option<Handle<Image>> },
    Broken,
}

/// The textures that have been read, and the materials made from them. Pictures are read on a
/// thread of their own, so a big one never holds up the window.
#[derive(Resource)]
struct Library {
    pictures: HashMap<String, Picture>,
    /// by file, whether it's fitted, and how the wall is lit
    materials: HashMap<(String, bool, u8), Handle<StandardMaterial>>,
    missing: Handle<Image>,
    /// bumped when a picture arrives
    version: u64,
    ask: Sender<String>,
    /// when each picture's file was last changed, as it was read
    stamps: HashMap<String, Option<SystemTime>>,
    /// each picture's hotspots, and when their file was last changed as they were read
    spots: HashMap<String, (Option<SystemTime>, Vec<texture::Hotspot>)>,
    answers: Mutex<Receiver<(String, Result<Decoded, String>)>>,
}

impl Library {
    /// A texture's hotspots, read when first asked for. A damaged file counts as none.
    fn hotspots(&mut self, level: &Path, file: &str) -> Vec<texture::Hotspot> {
        let picture = texture::full_path(level, file);
        self.spots
            .entry(file.to_string())
            .or_insert_with(|| (changed_at(&texture::hotspots_path(&picture)), texture::read_hotspots(&picture).map(|h| h.spots()).unwrap_or_default()))
            .1
            .clone()
    }

    /// The material for a surface, once there's something to show.
    fn material(&mut self, images: &mut Assets<Image>, mats: &mut Assets<StandardMaterial>, level: &Path, s: &Surface, look: u8) -> Option<Handle<StandardMaterial>> {
        let key = (s.file.clone(), s.fit, look);
        if let Some(m) = self.materials.get(&key) {
            return Some(m.clone());
        }
        let image = match self.pictures.get_mut(&s.file)? {
            Picture::Waiting => return None,
            Picture::Broken => self.missing.clone(),
            Picture::Ready { tiled, .. } if !s.fit => tiled.clone(),
            Picture::Ready { fitted: Some(fitted), .. } => fitted.clone(),
            Picture::Ready { tiled, fitted } => {
                // walls hardly ever need a picture that stops at its edges, so it's only made if asked for
                let mut once = images.get(tiled)?.clone();
                if let bevy::image::ImageSampler::Descriptor(d) = &mut once.sampler {
                    d.address_mode_u = bevy::image::ImageAddressMode::ClampToEdge;
                    d.address_mode_v = bevy::image::ImageAddressMode::ClampToEdge;
                }
                fitted.insert(images.add(once)).clone()
            }
        };
        let base_color = [Color::WHITE, Color::srgb(1.0, 0.93, 0.72), Color::srgb(1.0, 0.66, 0.35)][look as usize];
        // a texture drawn in the drawer is lit by the maps its depth and roughness made
        let [normal, depth, rough] = texture::drawn_maps(&texture::full_path(level, &s.file)).map(|p| p.and_then(|p| texture::read(&p).ok()).map(|d| images.add(crate::engine::surface_data(&d, s.fit, true))));
        let m = mats.add(StandardMaterial {
            base_color,
            base_color_texture: Some(image),
            perceptual_roughness: if rough.is_some() { 1.0 } else { 0.9 },
            normal_map_texture: normal,
            metallic_roughness_texture: rough,
            parallax_depth_scale: crate::drawing::PARALLAX,
            max_parallax_layer_count: 16.0,
            depth_map: depth,
            ..default()
        });
        self.materials.insert(key, m.clone());
        Some(m)
    }
}

/// The row of thumbnails.
#[derive(Component)]
struct BrowserList;
/// The whole texture browser, which the modeler puts out of sight while it's open.
#[derive(Component)]
struct BrowserRoot;

/// The picture in the browser for the texture at this place in the list.
#[derive(Component)]
struct Thumb(usize);

/// The hotspot panel, its title, the texture in it, and a hotspot drawn on the texture (`None`:
/// the one being dragged out).
#[derive(Component)]
struct HotspotPanel;
#[derive(Component)]
struct HotspotTitle;
#[derive(Component)]
struct HotspotPicture;
#[derive(Component, Clone, Copy)]
struct HotspotBox(Option<usize>);

/// The most hotspots a texture can have.
const MAX_HOTSPOTS: usize = 64;
/// Around the texture in the hotspot panel, and between the panel and the edge of the view.
const MARK_PAD: f32 = 8.0;
/// With snapping on, hotspots snap to this many steps across the picture each way.
const MARK_STEPS: u32 = 32;

/// The small picture that follows the pointer while a texture is dragged.
#[derive(Component)]
struct Ghost;

#[derive(Component, Clone, Copy, PartialEq)]
enum Btn {
    Draw,
    Select,
    Snap,
    Connect,
    Guides,
    Grid,
    Undo,
    Redo,
    Save,
    Flip,
    Height(i8),
    Thickness(i8),
    JoinRange(i8),
    Fix(usize),
    Delete,
    Texture(usize),
    Tile(i8),
    Fit,
    ClearTexture,
    OpenTextures,
    /// opens the texture drawer on a new drawing
    NewTexture,
    /// opens the texture drawer on the selected wall's or floor's texture
    EditTexture,
    /// opens and closes the panel for marking the selected wall's texture's hotspots
    Hotspots,
    Roughness(i8),
    Metal(i8),
    Lamp,
    LampHeight(i8),
    Brightness(i8),
    Range(i8),
    DeleteLamp,
    Floor,
    Ceiling,
    /// show ceilings in 3D
    Ceilings,
    FloorHeight(i8),
    FloorThickness(i8),
    FloorRoughness(i8),
    FloorMetal(i8),
    FloorTile(i8),
    FloorClearTexture,
    DeleteFloor,
    /// the level's time of day, an hour at a time, and its weather, one kind at a time
    Time(i8),
    Weather(i8),
    Door,
    Window,
    Knife,
    /// the knife draws with a lasso (false) or straight lines (true)
    KnifeMode(bool),
    /// one of the knife's shapes, by its place in the list
    Preset(usize),
    SavePreset,
    DeletePreset,
    DeleteCut,
    OpeningWidth(i8),
    OpeningHeight(i8),
    OpeningSill(i8),
    OpeningAlong(i8),
    Glass,
    DeleteOpening,
    Tiles,
    /// what tiles paint: 0 rooms, 1 hallways, 2 rubs out
    TilePaint(u8),
    /// the next or previous tileset
    Tileset(i8),
    NewTileset,
    EditTileset,
    /// saves the open tileset and goes back to the level
    TilesetDone,
    Terrain,
    /// opens or closes a list that drops down
    Menu(sculpt::Menu),
    /// the brush a size bigger or smaller, a size from the list, a shape from the list
    BrushSize(i8),
    BrushSizeTo(u8),
    BrushShape(u8),
    /// what the brush does: raise, lower, smooth, flatten
    BrushMode(u8),
    BrushStrength(i8),
    /// opens the modeler
    Model,
    /// one of the modeler's own buttons
    Clay(modeler::CBtn),
    /// opens the hair tool
    Hair,
    /// one of the hair tool's own buttons
    Strand(hairdo::HBtn),
}

/// A piece of text worked out from the editor's state.
#[derive(Component, Clone, Copy)]
enum Field {
    Length,
    Height,
    Thickness,
    Start,
    End,
    Texture,
    Tile,
    Roughness,
    Metal,
    LampAt,
    LampHeight,
    Brightness,
    Range,
    FloorKind,
    FloorHeight,
    FloorThickness,
    FloorArea,
    FloorRoughness,
    FloorMetal,
    FloorTexture,
    FloorTile,
    OpeningKind,
    OpeningWidth,
    OpeningHeight,
    OpeningSill,
    OpeningAlong,
    CutWall,
    CutSize,
    CutCorners,
    PresetName(usize),
    Tileset,
    TileSize,
    BrushSize,
    BrushShape,
    BrushStrength,
    Clay(modeler::CField),
    Hair(hairdo::HField),
    Time,
    Weather,
    FlipLabel,
    Status,
    Measure,
    Cursor,
    Walls,
    Parts,
    OpenEnds,
    JoinRange,
    Issue(usize),
    IssueSize(usize),
    MoreIssues,
}

/// Part of the panel that comes and goes.
#[derive(Component, Clone, Copy)]
enum Show {
    Selected,
    LampSelected,
    FloorSelected,
    FloorTextured,
    OpeningSelected,
    CutSelected,
    KnifeTool,
    Preset(usize),
    /// the Tiles tool, painting the level
    TilesTool,
    /// a tileset open in the level's place
    TilesetOpen,
    TerrainTool,
    /// a list dropped down
    Menu(sculpt::Menu),
    NothingSelected,
    Textured,
    Problems,
    Issue(usize),
    MoreIssues,
}

/// Icons from Microsoft's Fluent System Icons (MIT licence, assets/icons), as characters of its
/// two icon fonts: (regular, filled). Regular is an icon at rest, filled is a selected one.
mod icon {
    pub const FOLDER: (char, char) = ('\u{f418}', '\u{f41c}');
    pub const FOLDER_OPEN: (char, char) = ('\u{f42e}', '\u{f432}');
    pub const CUBE: (char, char) = ('\u{f335}', '\u{f335}');
    pub const DOCUMENT: (char, char) = ('\u{f378}', '\u{f378}');
    pub const LIGHTBULB: (char, char) = ('\u{f4d6}', '\u{f4e0}');
    pub const LAYER: (char, char) = ('\u{f4cb}', '\u{f4d5}');
    pub const CHEVRON_RIGHT: char = '\u{f2b0}';
    pub const EYE: char = '\u{e5f2}';
    pub const EYE_OFF: char = '\u{e5f5}';
    pub const LOCK_CLOSED: char = '\u{e78f}';
    pub const LOCK_OPEN: char = '\u{e795}';
    pub const CHEVRON_DOWN: char = '\u{f2a3}';
}

/// The fonts, built into the program so it needs nothing installed.
#[derive(Resource, Clone)]
struct Fonts {
    inter: Handle<Font>,
    mono: Handle<Font>,
    icons: Handle<Font>,
    icons_filled: Handle<Font>,
}

impl Fonts {
    fn inter(&self) -> TextFont {
        TextFont { font: self.inter.clone().into(), font_size: FontSize::Px(INTER_SIZE), ..default() }
    }
    fn mono(&self) -> TextFont {
        TextFont { font: self.mono.clone().into(), font_size: FontSize::Px(MONO_SIZE), ..default() }
    }
    fn icon(&self, filled: bool) -> TextFont {
        TextFont { font: if filled { self.icons_filled.clone() } else { self.icons.clone() }.into(), font_size: FontSize::Px(ICON_SIZE), ..default() }
    }
}

/// Something the hierarchy lists.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Item {
    Level,
    /// the groups, each a folder: walls, floors, ceilings, doors and windows, lamps
    Walls,
    Lamps,
    Lamp(u64),
    Floors,
    Ceilings,
    Floor(u64),
    Openings,
    Opening(u64),
    /// a shape cut with the knife
    Cut(u64),
    /// a group of joined walls, known by its lowest wall
    Part(u64),
    Wall(u64),
    Terrain,
}

/// One line of the hierarchy.
#[derive(Clone, PartialEq, Debug)]
struct TreeLine {
    depth: u8,
    item: Item,
    label: String,
    detail: String,
    /// whether it's open, for the ones with something inside
    open: Option<bool>,
}

/// The hierarchy's rows, and the parts of each.
#[derive(Component)]
struct TreeArea;
#[derive(Component, Clone, Copy)]
struct TreeRow(usize);
#[derive(Component, Clone, Copy)]
enum TreeText {
    Chevron(usize),
    Icon(usize),
    Label(usize),
    Detail(usize),
    /// a group's buttons: show or hide it, lock or unlock it
    Eye(usize),
    Lock(usize),
}

/// A group's show or lock button on a row of the hierarchy, by row.
#[derive(Component, Clone, Copy)]
struct TreeToggle {
    row: usize,
    lock: bool,
}

/// The group a line of the hierarchy is the folder of.
fn group_of(item: Item) -> Option<Group> {
    match item {
        Item::Walls => Some(Group::Walls),
        Item::Floors => Some(Group::Floors),
        Item::Ceilings => Some(Group::Ceilings),
        Item::Openings => Some(Group::Openings),
        Item::Lamps => Some(Group::Lamps),
        Item::Terrain => Some(Group::Terrain),
        _ => None,
    }
}

/// The group a line of the hierarchy is in, folder or not.
fn group_in(ed: &Ed, item: Item) -> Option<Group> {
    match item {
        Item::Part(_) | Item::Wall(_) => Some(Group::Walls),
        Item::Lamp(_) => Some(Group::Lamps),
        Item::Opening(_) | Item::Cut(_) => Some(Group::Openings),
        Item::Floor(id) => ed.doc.floors.get(&id).map(Group::of_floor),
        other => group_of(other),
    }
}

/// The part of the window the level is shown in, in logical pixels.
fn view_rect(window: &Window) -> Rect {
    let max = Vec2::new(window.width() - PANEL_WIDTH, window.height() - STATUS_HEIGHT - BROWSER_HEIGHT);
    let min = Vec2::new(0.0, TOOLBAR_HEIGHT);
    Rect::from_corners(min, max.max(min + Vec2::ONE))
}

pub fn run(file: &str) -> i32 {
    let mut path = PathBuf::from(file);
    if path.extension().is_none() {
        path.set_extension("level");
    }
    let doc = if path.exists() {
        match Level::load(&path) {
            Ok(doc) => doc,
            Err(e) => {
                // never start over on top of a file that couldn't be read
                eprintln!("can't open {}: {}", path.display(), e);
                return 1;
            }
        }
    } else {
        Level::default()
    };
    // the level is opened as it was saved, whatever turns up beside it
    let (mut steps, mut message) = (history::History::default(), String::new());
    match history::load(&path, &doc) {
        Found::Nothing => {}
        Found::Steps(found) => steps = found,
        Found::Unavailable(why) => message = format!("Undo history from last time isn't available: {}", why),
    }
    let saved = doc.clone();
    let doc = match history::recover(&path, &saved) {
        Rescue::Nothing => doc,
        Rescue::Left(why) => {
            message = why;
            doc
        }
        // one undo goes back to the last save, so nothing is forced on anyone
        Rescue::Recovered(work) => {
            steps.undo.push(saved.clone());
            steps.redo.clear();
            message = "Recovered unsaved work. Undo goes back to the last save".to_string();
            work
        }
    };
    let set = settings_path().and_then(|p| std::fs::read_to_string(p).ok()).map_or_else(Settings::default, |t| Settings::from_text(&t));
    let knife = Knife { mode: KnifeMode::Lasso, points: vec![], drawing: false, preset: None, presets: built_in_presets().into_iter().chain(read_presets(&path)).collect(), aim: None };
    let tiling = tiling::Tiling::new(&path);
    let ed = Ed {
        saved,
        disk: None,
        doc,
        before: None,
        undo: steps.undo,
        redo: steps.redo,
        path,
        view: View::Top,
        tool: Tool::Draw,
        set,
        selected: None,
        hover: None,
        lamp: None,
        lamp_hover: None,
        floor: None,
        floor_hover: None,
        opening: None,
        opening_hover: None,
        jumps: 0,
        tree: vec![],
        groups: vec![],
        tree_closed: HashSet::new(),
        tree_pick: None,
        tree_scroll: 0,
        tree_area: Rect::default(),
        tree_wheel: 0.0,
        tree_lit: vec![],
        part_hover: None,
        grip_hover: None,
        hover_for: None,
        icon: SystemCursorIcon::Default,
        drag: Drag::Idle,
        target: None,
        guides: vec![],
        cursor: None,
        message,
        issues: vec![],
        previewing: None,
        parts: 0,
        open_ends: 0,
        library: vec![],
        preview: vec![],
        average: HashMap::new(),
        broken: BTreeMap::new(),
        rev: 1,
        shape_rev: 1,
        boxes: BTreeMap::new(),
        moved: None,
        top_center: Vec2::ZERO,
        top_zoom: 24.0,
        eye: Vec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        speed: 8.0,
        eye_placed: false,
        fake_pointer: None,
        marking: None,
        knife,
        cut: None,
        cut_hover: None,
        drawing: false,
        draw_request: None,
        ball_rect: None,
        draw_status: String::new(),
        draw_measure: String::new(),
        modeling: false,
        model: None,
        clay_cam: None,
        hair: None,
        thumb_click: (-1.0, usize::MAX),
        tiling,
        sculpt: sculpt::Sculpt::new(),
    };
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            // `EZA_BENCH`, as for the engine: frames as fast as they can be drawn, to time them
            primary_window: Some(Window {
                title: "Eza Level Editor".to_string(),
                present_mode: if std::env::var_os("EZA_BENCH").is_some() { bevy::window::PresentMode::AutoNoVsync } else { default() },
                ..default()
            }),
            ..default()
        }))
        .add_plugins((crate::render::QualityPlugin, crate::views::ViewsPlugin, hairdo::plugin, modeler::plugin))
        .init_gizmo_group::<Overlay>()
        .init_gizmo_group::<Thin>()
        .init_gizmo_group::<modeler::ClayLines>()
        .insert_resource(ed)
        .init_resource::<drawer::Drawer>()
        .insert_resource(ClearColor(Color::srgb(0.055, 0.058, 0.066)))
        .insert_resource(GlobalAmbientLight { color: Color::WHITE, brightness: 350.0, ..default() })
        .add_systems(Startup, (setup, drawer::setup, tiling::setup, modeler::setup, hairdo::setup).chain())
        .add_systems(
            Update,
            (
                (crate::engine::window_logo, drive, (drawer::drive, tiling::drive, sculpt::drive, modeler::drive, hairdo::drive), bench, load_textures, buttons, modeler::input, hairdo::input, drawer::input, hierarchy, mark_hotspots, keys, navigate, mouse, sculpt::work).chain(),
                (check_level, sync_walls, show_walls, sync_lamps, sync_floors, sculpt::show, editor_sky, drawer::show, drawer::style, drawer::ball, tiling::labels, (modeler::show, hairdo::show).chain(), apply_view, draw, show_text, browser, autosave, keep_unsaved_work, shots, note_jumps).chain(),
            )
                .chain(),
        )
        .run();
    0
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut gizmos: ResMut<GizmoConfigStore>,
    mut font_assets: ResMut<Assets<Font>>,
    mut images: ResMut<Assets<Image>>,
    mut ed: ResMut<Ed>,
) {
    let mut font = |bytes: &[u8]| font_assets.add(Font::from_bytes(bytes.to_vec()));
    let fonts = Fonts {
        inter: font(include_bytes!("../assets/fonts/Inter-Regular.ttf")),
        mono: font(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")),
        icons: font(include_bytes!("../assets/icons/FluentSystemIcons-Regular.ttf")),
        icons_filled: font(include_bytes!("../assets/icons/FluentSystemIcons-Filled.ttf")),
    };
    gizmos.config_mut::<Overlay>().0.depth_bias = -1.0;
    gizmos.config_mut::<Overlay>().0.line.width = 2.5;
    gizmos.config_mut::<Thin>().0.depth_bias = -1.0;
    gizmos.config_mut::<Thin>().0.line.width = 1.0;
    gizmos.config_mut::<DefaultGizmoConfigGroup>().0.line.width = 1.0;
    let wall = mats.add(StandardMaterial { base_color: Color::srgb(0.78, 0.76, 0.72), perceptual_roughness: 0.9, ..default() });
    let picked = mats.add(StandardMaterial { base_color: Color::srgb(0.95, 0.62, 0.25), perceptual_roughness: 0.9, ..default() });
    let lit = mats.add(StandardMaterial { base_color: Color::srgb(0.90, 0.84, 0.70), perceptual_roughness: 0.9, ..default() });
    let floor = mats.add(StandardMaterial { base_color: Color::srgb(0.56, 0.54, 0.51), perceptual_roughness: 0.9, ..default() });
    let ceiling = mats.add(StandardMaterial { base_color: Color::srgb(0.92, 0.91, 0.89), perceptual_roughness: 0.9, ..default() });
    let glass = mats.add(crate::engine::glass_material(None));
    commands.insert_resource(Look { wall, floor, ceiling, picked, lit, glass, cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)) });
    let (ask, asked) = channel::<String>();
    let (tell, answers) = channel();
    let level = ed.path.clone();
    std::thread::spawn(move || {
        for file in asked {
            let picture = texture::load(&level, &file);
            if tell.send((file, picture)).is_err() {
                break;
            }
        }
    });
    commands.insert_resource(Library {
        pictures: HashMap::new(),
        materials: HashMap::new(),
        spots: HashMap::new(),
        missing: images.add(missing_image()),
        version: 1,
        stamps: HashMap::new(),
        ask,
        answers: Mutex::new(answers),
    });
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(2000.0, 2000.0))),
        MeshMaterial3d(mats.add(StandardMaterial { base_color: Color::srgb(0.075, 0.08, 0.09), perceptual_roughness: 1.0, ..default() })),
        Transform::from_xyz(0.0, -0.02, 0.0),
    ));
    commands.spawn((
        DirectionalLight { illuminance: 8000.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(8.0, 14.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    // the camera draws the whole window and the panels cover its edges; `apply_view` centers the
    // level in the gap they leave. (Bevy 0.20 lights a camera with a viewport, or one drawing into
    // a picture, wrongly, so neither is used.)
    commands.spawn(Camera3d::default());
    // the level's camera only covers the viewport, so the panels need a camera of their own.
    // It's on another layer so it doesn't draw the viewport's lines over them.
    commands.spawn((Camera2d, Camera { order: 1, clear_color: ClearColorConfig::None, ..default() }, IsDefaultUiCamera, RenderLayers::layer(1)));
    // open on the level, not on an empty corner of the world
    if let Some((lo, hi)) = ed.doc.bounds() {
        ed.top_center = Vec2::new((lo[0] + hi[0]) as f32 / 2.0, (lo[1] + hi[1]) as f32 / 2.0);
        ed.top_zoom = (((hi[1] - lo[1]).max((hi[0] - lo[0]) * 9.0 / 16.0)) as f32 * 1.4).max(24.0);
    }

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(0.0),
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                height: Val::Px(TOOLBAR_HEIGHT),
                padding: UiRect::horizontal(Val::Px(PAD_X)),
                border: UiRect::bottom(Val::Px(1.0)),
                column_gap: Val::Px(2.0),
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(BAR),
            BorderColor::all(EDGE),
        ))
        .with_children(|p| {
            button(p, &fonts, Btn::Draw, "Draw Wall", None);
            button(p, &fonts, Btn::Door, "Door", None);
            button(p, &fonts, Btn::Window, "Window", None);
            button(p, &fonts, Btn::Knife, "Knife", None);
            button(p, &fonts, Btn::Lamp, "Lamp", None);
            button(p, &fonts, Btn::Floor, "Floor", None);
            button(p, &fonts, Btn::Ceiling, "Ceiling", None);
            button(p, &fonts, Btn::Tiles, "Tiles", None);
            button(p, &fonts, Btn::Terrain, "Terrain", None);
            button(p, &fonts, Btn::Select, "Select", None);
            divider(p);
            button(p, &fonts, Btn::Snap, "Snap", None);
            button(p, &fonts, Btn::Connect, "Join", None);
            button(p, &fonts, Btn::Guides, "Guides", None);
            button(p, &fonts, Btn::Grid, "Grid", None);
            button(p, &fonts, Btn::Ceilings, "Ceilings", None);
            divider(p);
            button(p, &fonts, Btn::Undo, "Undo", None);
            button(p, &fonts, Btn::Redo, "Redo", None);
            divider(p);
            button(p, &fonts, Btn::Save, "Save", None);
            p.spawn(Node { flex_grow: 1.0, ..default() });
            button(p, &fonts, Btn::Flip, "3D View", Some(Field::FlipLabel));
        });

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(TOOLBAR_HEIGHT),
                right: Val::Px(0.0),
                bottom: Val::Px(STATUS_HEIGHT),
                width: Val::Px(PANEL_WIDTH),
                border: UiRect::left(Val::Px(1.0)),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            BackgroundColor(PANEL),
            BorderColor::all(EDGE),
        ))
        .with_children(|p| {
            p.spawn((
                Node { height: Val::Px(ROW), flex_shrink: 0.0, padding: UiRect::horizontal(Val::Px(PAD_X)), align_items: AlignItems::Center, ..default() },
                BackgroundColor(BAR),
            ))
            .with_children(|h| {
                h.spawn((Text::new("Hierarchy"), fonts.inter(), TextColor(TEXT)));
            });
            p.spawn((
                Node {
                    flex_grow: 1.0,
                    min_height: Val::Px(ROW * 4.0),
                    padding: UiRect::vertical(Val::Px(PAD_Y)),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::clip(),
                    ..default()
                },
                TreeArea,
            ))
            .with_children(|t| {
                for i in 0..TREE_ROWS {
                    t.spawn((
                        clickable(),
                        Node { height: Val::Px(ROW), flex_shrink: 0.0, align_items: AlignItems::Center, padding: UiRect::horizontal(Val::Px(PAD_X)), display: Display::None, ..default() },
                        BackgroundColor(Color::NONE),
                        TreeRow(i),
                    ))
                    .with_children(|r| {
                        r.spawn(Node { width: Val::Px(ICON_SIZE), flex_shrink: 0.0, justify_content: JustifyContent::Center, ..default() }).with_children(|c| {
                            c.spawn((Text::new(""), fonts.icon(false), TextColor(TEXT_DIM), TreeText::Chevron(i)));
                        });
                        r.spawn(Node { width: Val::Px(ICON_SIZE + 6.0), flex_shrink: 0.0, justify_content: JustifyContent::Center, ..default() }).with_children(|c| {
                            c.spawn((Text::new(""), fonts.icon(false), TextColor(TEXT), TreeText::Icon(i)));
                        });
                        r.spawn(Node { flex_grow: 1.0, margin: UiRect::left(Val::Px(4.0)), overflow: Overflow::clip(), ..default() }).with_children(|c| {
                            c.spawn((Text::new(""), fonts.inter(), TextColor(TEXT), TextLayout::no_wrap(), TreeText::Label(i)));
                        });
                        r.spawn((Text::new(""), fonts.mono(), TextColor(TEXT_DIM), TextLayout::no_wrap(), TreeText::Detail(i)));
                        for lock in [false, true] {
                            let node = Node { width: Val::Px(ICON_SIZE + 4.0), height: Val::Px(ROW), flex_shrink: 0.0, justify_content: JustifyContent::Center, align_items: AlignItems::Center, margin: UiRect::left(Val::Px(if lock { 0.0 } else { 6.0 })), ..default() };
                            r.spawn((clickable(), node, TreeToggle { row: i, lock })).with_children(|c| {
                                c.spawn((Text::new(""), fonts.icon(false), TextColor(TEXT_DIM), if lock { TreeText::Lock(i) } else { TreeText::Eye(i) }));
                            });
                        }
                    });
                }
            });
            p.spawn((
                Node { height: Val::Px(ROW), flex_shrink: 0.0, padding: UiRect::horizontal(Val::Px(PAD_X)), border: UiRect::top(Val::Px(1.0)), align_items: AlignItems::Center, ..default() },
                BackgroundColor(BAR),
                BorderColor::all(EDGE),
            ))
            .with_children(|h| {
                h.spawn((Text::new("Properties"), fonts.inter(), TextColor(TEXT)));
            });
            p.spawn(Node { flex_shrink: 0.0, padding: UiRect::axes(Val::Px(PAD_X), Val::Px(PAD_Y)), flex_direction: FlexDirection::Column, ..default() })
                .with_children(|c| {
                    c.spawn((Node { height: Val::Px(ROW), align_items: AlignItems::Center, ..default() }, Show::NothingSelected))
                        .with_children(|r| {
                            r.spawn((Text::new("Nothing selected"), fonts.inter(), TextColor(TEXT_DIM)));
                        });
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::Selected))
                        .with_children(|w| {
                            section(w, &fonts, "Wall");
                            property(w, &fonts, "Length", Field::Length, None);
                            property(w, &fonts, "Height", Field::Height, Some((Btn::Height(-1), Btn::Height(1))));
                            property(w, &fonts, "Thickness", Field::Thickness, Some((Btn::Thickness(-1), Btn::Thickness(1))));
                            property(w, &fonts, "Start", Field::Start, None);
                            property(w, &fonts, "End", Field::End, None);
                            property(w, &fonts, "Roughness", Field::Roughness, Some((Btn::Roughness(-1), Btn::Roughness(1))));
                            property(w, &fonts, "Metal", Field::Metal, Some((Btn::Metal(-1), Btn::Metal(1))));
                            property(w, &fonts, "Texture", Field::Texture, None);
                            w.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::Textured)).with_children(|t| {
                                property(t, &fonts, "Tile Size", Field::Tile, Some((Btn::Tile(-1), Btn::Tile(1))));
                                t.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), ..default() }).with_children(|r| {
                                    button(r, &fonts, Btn::Fit, "Fit to Wall", None);
                                    button(r, &fonts, Btn::Hotspots, "Hotspots", None);
                                    button(r, &fonts, Btn::EditTexture, "Edit", None);
                                });
                                t.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), ..default() }).with_children(|r| {
                                    button(r, &fonts, Btn::ClearTexture, "Remove Texture", None);
                                });
                            });
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                                button(r, &fonts, Btn::Delete, "Delete Wall", None);
                            });
                        });
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::LampSelected))
                        .with_children(|w| {
                            section(w, &fonts, "Lamp");
                            property(w, &fonts, "Position", Field::LampAt, None);
                            property(w, &fonts, "Height", Field::LampHeight, Some((Btn::LampHeight(-1), Btn::LampHeight(1))));
                            property(w, &fonts, "Brightness", Field::Brightness, Some((Btn::Brightness(-1), Btn::Brightness(1))));
                            property(w, &fonts, "Range", Field::Range, Some((Btn::Range(-1), Btn::Range(1))));
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                                button(r, &fonts, Btn::DeleteLamp, "Delete Lamp", None);
                            });
                        });
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::FloorSelected))
                        .with_children(|w| {
                            section(w, &fonts, "Floor");
                            property(w, &fonts, "Type", Field::FloorKind, None);
                            property(w, &fonts, "Area", Field::FloorArea, None);
                            property(w, &fonts, "Height", Field::FloorHeight, Some((Btn::FloorHeight(-1), Btn::FloorHeight(1))));
                            property(w, &fonts, "Thickness", Field::FloorThickness, Some((Btn::FloorThickness(-1), Btn::FloorThickness(1))));
                            property(w, &fonts, "Roughness", Field::FloorRoughness, Some((Btn::FloorRoughness(-1), Btn::FloorRoughness(1))));
                            property(w, &fonts, "Metal", Field::FloorMetal, Some((Btn::FloorMetal(-1), Btn::FloorMetal(1))));
                            property(w, &fonts, "Texture", Field::FloorTexture, None);
                            w.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::FloorTextured)).with_children(|t| {
                                property(t, &fonts, "Tile Size", Field::FloorTile, Some((Btn::FloorTile(-1), Btn::FloorTile(1))));
                                t.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                                    button(r, &fonts, Btn::FloorClearTexture, "Remove Texture", None);
                                    button(r, &fonts, Btn::EditTexture, "Edit", None);
                                });
                            });
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                                button(r, &fonts, Btn::DeleteFloor, "Delete Floor", None);
                            });
                        });
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::OpeningSelected))
                        .with_children(|w| {
                            section(w, &fonts, "Opening");
                            property(w, &fonts, "Type", Field::OpeningKind, None);
                            property(w, &fonts, "Width", Field::OpeningWidth, Some((Btn::OpeningWidth(-1), Btn::OpeningWidth(1))));
                            property(w, &fonts, "Height", Field::OpeningHeight, Some((Btn::OpeningHeight(-1), Btn::OpeningHeight(1))));
                            property(w, &fonts, "Sill", Field::OpeningSill, Some((Btn::OpeningSill(-1), Btn::OpeningSill(1))));
                            property(w, &fonts, "Along", Field::OpeningAlong, Some((Btn::OpeningAlong(-1), Btn::OpeningAlong(1))));
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), ..default() }).with_children(|r| {
                                button(r, &fonts, Btn::Glass, "Glass", None);
                                button(r, &fonts, Btn::DeleteOpening, "Delete Opening", None);
                            });
                        });
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::CutSelected))
                        .with_children(|w| {
                            section(w, &fonts, "Cut");
                            property(w, &fonts, "Wall", Field::CutWall, None);
                            property(w, &fonts, "Size", Field::CutSize, None);
                            property(w, &fonts, "Corners", Field::CutCorners, None);
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), ..default() }).with_children(|r| {
                                button(r, &fonts, Btn::SavePreset, "Save as Preset", None);
                                button(r, &fonts, Btn::DeleteCut, "Delete Cut", None);
                            });
                        });
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::KnifeTool))
                        .with_children(|w| {
                            section(w, &fonts, "Knife");
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), padding: UiRect::left(Val::Px(PAD_X)), ..default() }).with_children(|r| {
                                r.spawn(Node { width: Val::Px(LABEL_WIDTH - PAD_X), ..default() }).with_children(|l| {
                                    l.spawn((Text::new("Draw"), fonts.inter(), TextColor(TEXT)));
                                });
                                button(r, &fonts, Btn::KnifeMode(false), "Lasso", None);
                                button(r, &fonts, Btn::KnifeMode(true), "Line", None);
                            });
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, padding: UiRect::left(Val::Px(PAD_X)), ..default() }).with_children(|r| {
                                r.spawn((Text::new("Presets"), fonts.inter(), TextColor(TEXT)));
                            });
                            for i in 0..MAX_PRESETS {
                                w.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::Preset(i))).with_children(|r| {
                                    button(r, &fonts, Btn::Preset(i), "", Some(Field::PresetName(i)));
                                });
                            }
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                                button(r, &fonts, Btn::DeletePreset, "Delete Preset", None);
                            });
                        });
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::TilesTool))
                        .with_children(|w| {
                            section(w, &fonts, "Tiles");
                            property(w, &fonts, "Tileset", Field::Tileset, Some((Btn::Tileset(-1), Btn::Tileset(1))));
                            property(w, &fonts, "Square", Field::TileSize, None);
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), padding: UiRect::left(Val::Px(PAD_X)), ..default() }).with_children(|r| {
                                r.spawn(Node { width: Val::Px(LABEL_WIDTH - PAD_X), ..default() }).with_children(|l| {
                                    l.spawn((Text::new("Paint"), fonts.inter(), TextColor(TEXT)));
                                });
                                button(r, &fonts, Btn::TilePaint(0), "Room", None);
                                button(r, &fonts, Btn::TilePaint(1), "Hallway", None);
                                button(r, &fonts, Btn::TilePaint(2), "Erase", None);
                            });
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), ..default() }).with_children(|r| {
                                button(r, &fonts, Btn::EditTileset, "Edit Tileset", None);
                                button(r, &fonts, Btn::NewTileset, "New Tileset", None);
                            });
                        });
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::TerrainTool))
                        .with_children(|w| {
                            section(w, &fonts, "Terrain");
                            let sizes: Vec<(Btn, String)> = sculpt::SIZES.iter().enumerate().map(|(i, s)| (Btn::BrushSizeTo(i as u8), format!("{} m", s))).collect();
                            dropdown(w, &fonts, "Size", sculpt::Menu::Size, Field::BrushSize, &sizes, Some((Btn::BrushSize(-1), Btn::BrushSize(1))));
                            let shapes: Vec<(Btn, String)> = crate::level::terrain::Shape::ALL.iter().enumerate().map(|(i, s)| (Btn::BrushShape(i as u8), s.name().to_string())).collect();
                            dropdown(w, &fonts, "Shape", sculpt::Menu::Shape, Field::BrushShape, &shapes, None);
                            property(w, &fonts, "Strength", Field::BrushStrength, Some((Btn::BrushStrength(-1), Btn::BrushStrength(1))));
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), padding: UiRect::left(Val::Px(PAD_X)), ..default() }).with_children(|r| {
                                for (i, m) in crate::level::terrain::Mode::ALL.iter().enumerate() {
                                    button(r, &fonts, Btn::BrushMode(i as u8), m.name(), None);
                                }
                            });
                        });
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::TilesetOpen))
                        .with_children(|w| {
                            section(w, &fonts, "Tileset");
                            property(w, &fonts, "Name", Field::Tileset, None);
                            property(w, &fonts, "Square", Field::TileSize, None);
                            w.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                                button(r, &fonts, Btn::TilesetDone, "Done", None);
                            });
                        });
                    section(c, &fonts, "Level");
                    property(c, &fonts, "Walls", Field::Walls, None);
                    property(c, &fonts, "Parts", Field::Parts, None);
                    property(c, &fonts, "Open Ends", Field::OpenEnds, None);
                    property(c, &fonts, "Join Range", Field::JoinRange, Some((Btn::JoinRange(-1), Btn::JoinRange(1))));
                    property(c, &fonts, "Time", Field::Time, Some((Btn::Time(-1), Btn::Time(1))));
                    property(c, &fonts, "Weather", Field::Weather, Some((Btn::Weather(-1), Btn::Weather(1))));
                    c.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, Show::Problems))
                        .with_children(|w| {
                            section(w, &fonts, "Problems");
                            for i in 0..ISSUE_ROWS {
                                w.spawn((
                                    Node { height: Val::Px(ROW), align_items: AlignItems::Center, padding: UiRect::left(Val::Px(PAD_X)), display: Display::None, ..default() },
                                    Show::Issue(i),
                                ))
                                .with_children(|r| {
                                    r.spawn(Node { width: Val::Px(LABEL_WIDTH * 2.0 - 8.0), ..default() }).with_children(|l| {
                                        l.spawn((Text::new(""), fonts.inter(), TextColor(TEXT), Field::Issue(i)));
                                    });
                                    r.spawn(Node { flex_grow: 1.0, ..default() }).with_children(|v| {
                                        v.spawn((Text::new(""), fonts.mono(), TextColor(TEXT), Field::IssueSize(i)));
                                    });
                                    button(r, &fonts, Btn::Fix(i), "Fix", None);
                                });
                            }
                            w.spawn((
                                Node { height: Val::Px(ROW), align_items: AlignItems::Center, padding: UiRect::left(Val::Px(PAD_X)), display: Display::None, ..default() },
                                Show::MoreIssues,
                            ))
                            .with_children(|r| {
                                r.spawn((Text::new(""), fonts.inter(), TextColor(TEXT_DIM), Field::MoreIssues));
                            });
                        });
                });
        });

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(STATUS_HEIGHT),
                left: Val::Px(0.0),
                right: Val::Px(PANEL_WIDTH),
                height: Val::Px(BROWSER_HEIGHT),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            BackgroundColor(PANEL),
            BrowserRoot,
        ))
        .with_children(|p| {
            p.spawn((
                Node { height: Val::Px(ROW), padding: UiRect::horizontal(Val::Px(PAD_X)), align_items: AlignItems::Center, ..default() },
                BackgroundColor(BAR),
            ))
            .with_children(|h| {
                h.spawn((Text::new("Textures"), fonts.inter(), TextColor(TEXT)));
                h.spawn(Node { flex_grow: 1.0, ..default() });
                icon_button(h, &fonts, Btn::Model, icon::CUBE.0, "Model");
                icon_button(h, &fonts, Btn::Hair, icon::LAYER.0, "Hair");
                icon_button(h, &fonts, Btn::NewTexture, icon::DOCUMENT.0, "New Texture");
                icon_button(h, &fonts, Btn::OpenTextures, icon::FOLDER_OPEN.0, "Open Folder");
            });
            p.spawn((
                Node {
                    flex_grow: 1.0,
                    padding: UiRect::axes(Val::Px(PAD_X), Val::Px(PAD_Y)),
                    column_gap: Val::Px(2.0),
                    overflow: Overflow::scroll_x(),
                    ..default()
                },
                ScrollPosition::default(),
                BrowserList,
            ));
        });

    commands.spawn((
        ImageNode { color: Color::srgba(1.0, 1.0, 1.0, 0.85), ..default() },
        Node { position_type: PositionType::Absolute, width: Val::Px(GHOST), height: Val::Px(GHOST), display: Display::None, ..default() },
        GlobalZIndex(10),
        Ghost,
    ));

    // the hotspot panel: the texture, big, with its hotspots drawn on it
    commands
        .spawn((
            clickable(),
            Node {
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Column,
                display: Display::None,
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(PANEL),
            BorderColor::all(EDGE),
            GlobalZIndex(5),
            HotspotPanel,
        ))
        .with_children(|p| {
            p.spawn((Node { height: Val::Px(ROW), align_items: AlignItems::Center, padding: UiRect::horizontal(Val::Px(PAD_X)), ..default() }, BackgroundColor(BAR))).with_children(|r| {
                r.spawn((Node { flex_grow: 1.0, ..default() },)).with_children(|t| {
                    t.spawn((Text::new(""), fonts.inter(), TextColor(TEXT), TextLayout::no_wrap(), HotspotTitle));
                });
                button(r, &fonts, Btn::Hotspots, "Done", None);
            });
            p.spawn(Node { padding: UiRect::all(Val::Px(MARK_PAD)), ..default() }).with_children(|a| {
                a.spawn((ImageNode::default(), Node { ..default() }, HotspotPicture)).with_children(|pic| {
                    for i in 0..MAX_HOTSPOTS {
                        pic.spawn((Node { position_type: PositionType::Absolute, border: UiRect::all(Val::Px(1.0)), display: Display::None, ..default() }, BorderColor::all(SNAP_WALL), BackgroundColor(Color::NONE), HotspotBox(Some(i))));
                    }
                    pic.spawn((Node { position_type: PositionType::Absolute, border: UiRect::all(Val::Px(1.0)), display: Display::None, ..default() }, BorderColor::all(PICKED), BackgroundColor(PICKED.with_alpha(0.15)), HotspotBox(None)));
                });
            });
        });

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(0.0),
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                height: Val::Px(STATUS_HEIGHT),
                padding: UiRect::horizontal(Val::Px(PAD_X)),
                column_gap: Val::Px(16.0),
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(ACCENT),
        ))
        .with_children(|p| {
            p.spawn((Text::new("Ready"), fonts.inter(), TextColor(Color::WHITE), Field::Status));
            p.spawn(Node { flex_grow: 1.0, ..default() });
            p.spawn((Text::new(""), fonts.mono(), TextColor(Color::WHITE), Field::Measure));
            p.spawn((Text::new(""), fonts.mono(), TextColor(Color::WHITE), Field::Cursor));
        });
    commands.insert_resource(fonts);
}

/// The heading of a group of rows in the panel.
fn section(p: &mut ChildSpawnerCommands, fonts: &Fonts, name: &str) {
    p.spawn((
        Node { height: Val::Px(ROW), margin: UiRect::top(Val::Px(PAD_Y)), padding: UiRect::horizontal(Val::Px(PAD_X)), align_items: AlignItems::Center, ..default() },
        BackgroundColor(SECTION),
    ))
    .with_children(|h| {
        h.spawn((Text::new(name), fonts.inter(), TextColor(Color::WHITE)));
    });
}

/// The thin line between groups of toolbar buttons.
fn divider(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node { width: Val::Px(1.0), height: Val::Px(16.0), margin: UiRect::horizontal(Val::Px(5.0)), ..default() },
        BackgroundColor(DIVIDER),
    ));
}

/// A flat button: no outline, and no background until it's on or under the pointer.
fn button(p: &mut ChildSpawnerCommands, fonts: &Fonts, btn: Btn, label: &str, field: Option<Field>) {
    p.spawn((
        clickable(),
        Node { height: Val::Px(ROW), padding: UiRect::horizontal(Val::Px(8.0)), align_items: AlignItems::Center, border_radius: BorderRadius::all(Val::Px(BUTTON_RADIUS)), ..default() },
        BackgroundColor(Color::NONE),
        btn,
    ))
    .with_children(|b| {
        let mut text = b.spawn((Text::new(label), fonts.inter(), TextColor(TEXT)));
        if let Some(field) = field {
            text.insert(field);
        }
    });
}

/// A button with an icon before its words.
fn icon_button(p: &mut ChildSpawnerCommands, fonts: &Fonts, btn: Btn, glyph: char, label: &str) {
    p.spawn((
        clickable(),
        Node { height: Val::Px(ROW), padding: UiRect::horizontal(Val::Px(8.0)), column_gap: Val::Px(5.0), align_items: AlignItems::Center, border_radius: BorderRadius::all(Val::Px(BUTTON_RADIUS)), ..default() },
        BackgroundColor(Color::NONE),
        btn,
    ))
    .with_children(|b| {
        b.spawn((Text::new(glyph.to_string()), fonts.icon(false), TextColor(TEXT)));
        b.spawn((Text::new(label), fonts.inter(), TextColor(TEXT)));
    });
}

/// One row of the property grid: a name, a value, and optionally - and + buttons.
fn property(p: &mut ChildSpawnerCommands, fonts: &Fonts, name: &str, field: Field, steps: Option<(Btn, Btn)>) {
    p.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, padding: UiRect::left(Val::Px(PAD_X)), ..default() })
        .with_children(|r| {
            r.spawn(Node { width: Val::Px(LABEL_WIDTH), ..default() }).with_children(|l| {
                l.spawn((Text::new(name), fonts.inter(), TextColor(TEXT)));
            });
            r.spawn(Node { flex_grow: 1.0, ..default() }).with_children(|v| {
                v.spawn((Text::new(""), fonts.mono(), TextColor(TEXT), field));
            });
            if let Some((less, more)) = steps {
                stepper(r, fonts, less, "\u{2212}");
                stepper(r, fonts, more, "+");
            }
        });
}

/// A property picked from a list: its name, and a box with the value in it that drops the list
/// down over what's below when pressed. Optionally - and + buttons after it.
fn dropdown(p: &mut ChildSpawnerCommands, fonts: &Fonts, name: &str, menu: sculpt::Menu, field: Field, options: &[(Btn, String)], steps: Option<(Btn, Btn)>) {
    p.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, padding: UiRect::left(Val::Px(PAD_X)), ..default() })
        .with_children(|r| {
            r.spawn(Node { width: Val::Px(LABEL_WIDTH), ..default() }).with_children(|l| {
                l.spawn((Text::new(name), fonts.inter(), TextColor(TEXT)));
            });
            r.spawn(Node { flex_grow: 1.0, height: Val::Px(ROW), ..default() }).with_children(|v| {
                v.spawn((
                    clickable(),
                    Node { height: Val::Px(ROW - 2.0), width: Val::Percent(100.0), padding: UiRect::horizontal(Val::Px(PAD_X)), margin: UiRect::vertical(Val::Px(1.0)), justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center, border_radius: BorderRadius::all(Val::Px(BUTTON_RADIUS)), ..default() },
                    BackgroundColor(CONTROL),
                    Btn::Menu(menu),
                ))
                .with_children(|b| {
                    b.spawn((Text::new(""), fonts.mono(), TextColor(TEXT), field));
                    b.spawn((Text::new(icon::CHEVRON_DOWN.to_string()), fonts.icon(false), TextColor(TEXT_DIM)));
                });
                // the list, over whatever is under it
                v.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        top: Val::Px(ROW),
                        width: Val::Percent(100.0),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::vertical(Val::Px(2.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        display: Display::None,
                        ..default()
                    },
                    BackgroundColor(PANEL),
                    BorderColor::all(EDGE),
                    GlobalZIndex(10),
                    Show::Menu(menu),
                ))
                .with_children(|list| {
                    for (btn, label) in options {
                        button(list, fonts, *btn, label, None);
                    }
                });
            });
            if let Some((less, more)) = steps {
                stepper(r, fonts, less, "\u{2212}");
                stepper(r, fonts, more, "+");
            }
        });
}

fn stepper(p: &mut ChildSpawnerCommands, fonts: &Fonts, btn: Btn, label: &str) {
    p.spawn((
        clickable(),
        Node { width: Val::Px(18.0), height: Val::Px(18.0), margin: UiRect::left(Val::Px(2.0)), justify_content: JustifyContent::Center, align_items: AlignItems::Center, border_radius: BorderRadius::all(Val::Px(BUTTON_RADIUS)), ..default() },
        BackgroundColor(CONTROL),
        btn,
    ))
    .with_children(|b| {
        b.spawn((Text::new(label), fonts.inter(), TextColor(TEXT)));
    });
}

fn change_selected(ed: &mut Ed, f: impl FnOnce(&mut Wall)) {
    let Some(id) = ed.selected else { return };
    ed.edit(|doc| {
        if let Some(w) = doc.walls.get_mut(&id) {
            f(w);
        }
    });
}

fn buttons(mut ed: ResMut<Ed>, pressed: Query<(&Interaction, &Btn), Changed<Interaction>>, all: Query<(&Interaction, &Btn)>, time: Res<Time>) {
    let ed = &mut *ed;
    let settings = ed.set;
    ed.previewing = all.iter().find_map(|(i, b)| match b {
        Btn::Fix(n) if *i != Interaction::None => Some(*n),
        _ => None,
    });
    // a size or shape pointed at in its list shows on the ground before it's picked
    ed.sculpt.peek = ed.sculpt.menu.and_then(|_| all.iter().find_map(|(i, b)| match b {
        Btn::BrushSizeTo(n) if *i != Interaction::None => Some((sculpt::SIZES[*n as usize], ed.sculpt.brush.shape)),
        Btn::BrushShape(n) if *i != Interaction::None => Some((ed.sculpt.brush.size, crate::level::terrain::Shape::ALL[*n as usize])),
        _ => None,
    }));
    for (i, btn) in &pressed {
        if *i != Interaction::Pressed {
            continue;
        }
        // pressing anything else closes a list that's dropped down
        if !matches!(*btn, Btn::Menu(_)) {
            ed.sculpt.menu = None;
        }
        match *btn {
            Btn::Draw => ed.tool = Tool::Draw,
            Btn::Lamp => ed.tool = Tool::Lamp,
            Btn::Door => ed.tool = Tool::Door,
            Btn::Window => ed.tool = Tool::Window,
            Btn::Knife => ed.tool = Tool::Knife,
            Btn::Tiles => ed.tool = Tool::Tiles,
            Btn::TilePaint(n) => {
                ed.tool = Tool::Tiles;
                ed.tiling.paint = match n {
                    0 => Some(crate::level::tiles::Kind::Room),
                    1 => Some(crate::level::tiles::Kind::Hall),
                    _ => None,
                };
            }
            Btn::Tileset(by) => ed.step_tileset(by),
            Btn::NewTileset => ed.new_tileset(),
            Btn::EditTileset => ed.open_tileset(),
            Btn::TilesetDone => ed.close_tileset(),
            Btn::Model => ed.open_model(None),
            Btn::Clay(b) => modeler::press(ed, b),
            Btn::Hair => ed.open_hair(None),
            Btn::Strand(b) => hairdo::press(ed, b),
            Btn::Terrain => ed.tool = Tool::Terrain,
            Btn::Menu(m) => ed.sculpt.menu = if ed.sculpt.menu == Some(m) { None } else { Some(m) },
            Btn::BrushSize(by) => ed.brush_size(by > 0),
            Btn::BrushSizeTo(i) => {
                ed.sculpt.brush.size = sculpt::SIZES[i as usize];
                ed.relight();
            }
            Btn::BrushShape(i) => {
                ed.sculpt.brush.shape = crate::level::terrain::Shape::ALL[i as usize];
                ed.relight();
            }
            Btn::BrushMode(i) => {
                ed.tool = Tool::Terrain;
                ed.sculpt.brush.mode = crate::level::terrain::Mode::ALL[i as usize];
            }
            Btn::BrushStrength(by) => ed.brush_strength(by),
            Btn::KnifeMode(line) => {
                ed.knife.mode = if line { KnifeMode::Line } else { KnifeMode::Lasso };
                ed.knife.preset = None;
                ed.drop_knife();
            }
            Btn::Preset(i) => {
                ed.knife.preset = if ed.knife.preset == Some(i) { None } else { Some(i) };
                ed.drop_knife();
            }
            Btn::SavePreset => ed.save_preset(),
            Btn::DeletePreset => ed.delete_preset(),
            Btn::DeleteCut => {
                if let Some(id) = ed.cut {
                    ed.edit(|doc| doc.delete_cut(id));
                }
            }
            Btn::OpeningWidth(d) => ed.change_opening(|o| o.width = step(o.width + d as f64 * OPENING_STEP, OPENING_STEP)),
            Btn::OpeningHeight(d) => ed.change_opening(|o| o.height = step(o.height + d as f64 * OPENING_STEP, OPENING_STEP)),
            Btn::OpeningSill(d) => ed.change_opening(|o| o.sill = step(o.sill + d as f64 * OPENING_STEP, OPENING_STEP).max(0.0)),
            Btn::OpeningAlong(d) => ed.change_opening(|o| o.along = step(o.along + d as f64 * OPENING_STEP, OPENING_STEP)),
            Btn::Glass => ed.change_opening(|o| o.glass = !o.glass),
            Btn::DeleteOpening => {
                if let Some(id) = ed.opening {
                    ed.edit(|doc| doc.delete_opening(id));
                }
            }
            Btn::Floor => ed.tool = Tool::Floor,
            Btn::Ceiling => ed.tool = Tool::Ceiling,
            Btn::Ceilings => ed.toggle_group(Group::Ceilings, false),
            Btn::FloorHeight(d) => ed.change_floor(|f| f.bottom = step(f.bottom + d as f64 * FLOOR_HEIGHT_STEP, FLOOR_HEIGHT_STEP)),
            Btn::FloorThickness(d) => ed.change_floor(|f| f.thickness = (f.thickness + d as f64 * FLOOR_THICKNESS_STEP).max(MIN_FLOOR_THICKNESS)),
            Btn::FloorRoughness(d) => ed.change_floor(|f| f.finish.roughness = step(f.finish.roughness + d as f64 * ROUGHNESS_STEP, ROUGHNESS_STEP).clamp(0.0, 1.0)),
            Btn::FloorMetal(d) => ed.change_floor(|f| f.finish.metallic = (f.finish.metallic + d as f64 * METAL_STEP).clamp(0.0, 1.0)),
            Btn::FloorTile(d) => ed.change_floor(|f| {
                if let Some(s) = &mut f.surface {
                    s.tile = (s.tile + d as f64 * TILE_STEP).clamp(MIN_TILE, MAX_TILE);
                }
            }),
            Btn::FloorClearTexture => ed.change_floor(|f| f.surface = None),
            Btn::DeleteFloor => {
                if let Some(id) = ed.floor {
                    ed.edit(|doc| doc.delete_floor(id));
                }
            }
            // the first press gives the level a time of its own, from noon
            Btn::Time(d) => ed.edit(|doc| doc.time = Some(doc.time.map_or(12.0, |t| (t + d as f64).rem_euclid(24.0)))),
            // weather goes round the kinds, and past the last back to the game's own
            Btn::Weather(d) => ed.edit(|doc| {
                let all = crate::sky::WEATHERS;
                let at = doc.weather.and_then(|w| all.iter().position(|x| *x == w)).map_or(-1, |i| i as i64);
                let n = all.len() as i64 + 1;
                let next = (at + 1 + d as i64).rem_euclid(n) - 1;
                doc.weather = (next >= 0).then(|| all[next as usize]);
            }),
            Btn::Select => ed.tool = Tool::Select,
            Btn::Roughness(d) => change_selected(ed, |w| w.finish.roughness = step(w.finish.roughness + d as f64 * ROUGHNESS_STEP, ROUGHNESS_STEP).clamp(0.0, 1.0)),
            Btn::Metal(d) => change_selected(ed, |w| w.finish.metallic = (w.finish.metallic + d as f64 * METAL_STEP).clamp(0.0, 1.0)),
            Btn::LampHeight(d) => ed.change_lamp(|l| l.at[1] = (l.at[1] + d as f64 * LAMP_HEIGHT_STEP).max(0.0)),
            Btn::Brightness(d) => ed.change_lamp(|l| l.brightness = (l.brightness * BRIGHTNESS_STEP.powi(d as i32)).clamp(1_000.0, 100_000_000.0)),
            Btn::Range(d) => ed.change_lamp(|l| l.range = (l.range + d as f64 * RANGE_STEP).clamp(1.0, 200.0)),
            Btn::DeleteLamp => {
                if let Some(id) = ed.lamp {
                    ed.edit(|doc| {
                        doc.lamps.remove(&id);
                    });
                }
            }
            Btn::Snap => ed.set.grid_snap = !ed.set.grid_snap,
            Btn::Connect => ed.set.connect = !ed.set.connect,
            Btn::Guides => ed.set.guides = !ed.set.guides,
            Btn::Grid => ed.set.show_grid = !ed.set.show_grid,
            Btn::Undo => ed.undo(),
            Btn::Redo => ed.redo(),
            Btn::Save => ed.save(),
            Btn::Flip => ed.flip(),
            Btn::Height(d) => change_selected(ed, |w| w.height = (w.height + d as f64 * HEIGHT_STEP).max(MIN_HEIGHT)),
            Btn::Thickness(d) => change_selected(ed, |w| w.thickness = (w.thickness + d as f64 * THICKNESS_STEP).max(MIN_THICKNESS)),
            Btn::JoinRange(d) => {
                let range = ed.set.join_range + d as f64 * JOIN_STEP;
                ed.set.join_range = ((range / JOIN_STEP).round() * JOIN_STEP).clamp(MIN_JOIN, MAX_JOIN);
            }
            Btn::Fix(n) => {
                if let Some(issue) = ed.issues.get(n).cloned() {
                    ed.edit(|doc| doc.repair(&issue.fix));
                }
            }
            Btn::Delete => {
                if let Some(id) = ed.selected {
                    ed.edit(|doc| doc.delete_wall(id));
                }
            }
            Btn::Texture(index) => {
                // a double click draws on it
                let now = time.elapsed_secs();
                if ed.thumb_click.1 == index && now - ed.thumb_click.0 < DOUBLE_CLICK {
                    ed.thumb_click = (-1.0, usize::MAX);
                    if matches!(ed.drag, Drag::Texture { .. }) {
                        ed.drag = Drag::Idle;
                    }
                    ed.draw_request = Some(ed.library.get(index).cloned());
                    continue;
                }
                ed.thumb_click = (now, index);
                // nothing can be dropped on the level while the drawer covers it
                if !ed.dragging() && !ed.drawing {
                    ed.drag = Drag::Texture { index };
                    ed.target = None;
                    ed.message.clear();
                    ed.touch();
                }
            }
            Btn::Tile(d) => change_selected(ed, |w| {
                if let Some(s) = &mut w.surface {
                    s.tile = (s.tile + d as f64 * TILE_STEP).clamp(MIN_TILE, MAX_TILE);
                }
            }),
            Btn::Fit => change_selected(ed, |w| {
                if let Some(s) = &mut w.surface {
                    s.fit = !s.fit;
                }
            }),
            Btn::ClearTexture => change_selected(ed, |w| w.surface = None),
            Btn::OpenTextures => ed.open_textures(),
            Btn::NewTexture => ed.draw_request = Some(None),
            Btn::EditTexture => {
                let on_wall = ed.selected.and_then(|id| ed.doc.walls.get(&id)).and_then(|w| w.surface.as_ref());
                let on_floor = ed.floor.and_then(|id| ed.doc.floors.get(&id)).and_then(|f| f.surface.as_ref());
                if let Some(file) = on_wall.or(on_floor).map(|x| x.file.clone()) {
                    ed.draw_request = Some(Some(file));
                }
            }
            Btn::Hotspots => ed.toggle_marking(),
        }
    }
    if ed.set != settings {
        ed.save_settings();
    }
}

fn keys(mut ed: ResMut<Ed>, input: Res<ButtonInput<KeyCode>>) {
    let ed = &mut *ed;
    // the texture drawer has the keys while it's open
    if ed.drawing {
        return;
    }
    let ctrl = input.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let shift = input.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    // the hotspot panel has the keys while it's open: Delete takes the picked one away, Esc lets go
    // of the one being drawn, or closes the panel
    if let Some(m) = &mut ed.marking {
        if input.any_just_pressed([KeyCode::Delete, KeyCode::Backspace]) {
            if let Some(i) = m.picked.take().filter(|i| *i < m.spots.rects.len()) {
                m.spots.rects.remove(i);
                m.unsaved = true;
            }
        }
        if input.just_pressed(KeyCode::Escape) {
            if m.start.take().is_none() {
                ed.marking = None;
            }
        }
        return;
    }
    if input.just_pressed(KeyCode::KeyK) && !ctrl && !ed.dragging() {
        ed.tool = Tool::Knife;
    }
    if input.just_pressed(KeyCode::KeyT) && !ctrl && !ed.dragging() {
        ed.tool = Tool::Tiles;
    }
    if input.just_pressed(KeyCode::KeyG) && !ctrl && !ed.dragging() {
        ed.tool = Tool::Terrain;
    }
    // the brush a size smaller or bigger
    if ed.tool == Tool::Terrain {
        if input.just_pressed(KeyCode::BracketLeft) {
            ed.brush_size(false);
        }
        if input.just_pressed(KeyCode::BracketRight) {
            ed.brush_size(true);
        }
    }
    // while the knife's outline is being drawn, Enter cuts it, Backspace takes the last corner
    // back and Esc lets go of it
    if ed.tool == Tool::Knife && !ed.knife.points.is_empty() {
        if input.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) && !ed.knife.drawing {
            ed.finish_knife();
        } else if input.any_just_pressed([KeyCode::Backspace, KeyCode::Delete]) && !ed.knife.drawing {
            ed.knife.points.pop();
            ed.relight();
        } else if input.just_pressed(KeyCode::Escape) {
            ed.drop_knife();
        }
        return;
    }
    if input.just_pressed(KeyCode::Tab) {
        ed.flip();
    }
    if ctrl && input.just_pressed(KeyCode::KeyS) {
        ed.save();
    }
    if ctrl && input.just_pressed(KeyCode::KeyZ) {
        if shift {
            ed.redo();
        } else {
            ed.undo();
        }
    }
    if ctrl && input.just_pressed(KeyCode::KeyY) {
        ed.redo();
    }
    if input.just_pressed(KeyCode::KeyF) && !ctrl {
        if let Some(id) = ed.selected {
            ed.frame(id);
        }
        if let Some(id) = ed.lamp {
            ed.frame_lamp(id);
        }
        if let Some(id) = ed.floor {
            ed.frame_floor(id);
        }
        if let Some(id) = ed.opening {
            ed.frame_opening(id);
        }
        if let Some(id) = ed.cut {
            ed.frame_cut(id);
        }
    }
    if input.just_pressed(KeyCode::Escape) {
        if ed.dragging() {
            ed.cancel_drag();
        } else {
            ed.select(None, None, None);
            ed.touch();
        }
    }
    if input.any_just_pressed([KeyCode::Delete, KeyCode::Backspace]) && !ed.dragging() {
        if let Some(id) = ed.selected {
            ed.edit(|doc| doc.delete_wall(id));
        }
        if let Some(id) = ed.lamp {
            ed.edit(|doc| {
                doc.lamps.remove(&id);
            });
        }
        if let Some(id) = ed.floor {
            ed.edit(|doc| doc.delete_floor(id));
        }
        if let Some(id) = ed.opening {
            ed.edit(|doc| doc.delete_opening(id));
        }
        if let Some(id) = ed.cut {
            ed.edit(|doc| doc.delete_cut(id));
        }
    }
}

/// Moving around: never touches the level.
fn navigate(
    mut ed: ResMut<Ed>,
    input: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut motion: MessageReader<MouseMotion>,
    mut wheel: MessageReader<MouseWheel>,
    time: Res<Time>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut thumbnails: Query<&mut ScrollPosition, With<BrowserList>>,
) {
    let ed = &mut *ed;
    let moved: Vec2 = motion.read().map(|m| m.delta).sum();
    let mut scroll: f32 = wheel.read().map(|w| w.y.signum()).sum();
    if ed.drawing {
        return;
    }
    let Ok(window) = windows.single() else { return };
    // over the texture browser, the wheel goes through the thumbnails
    let top_of_browser = window.height() - STATUS_HEIGHT - BROWSER_HEIGHT;
    if window.cursor_position().is_some_and(|c| c.y >= top_of_browser && c.x < window.width() - PANEL_WIDTH) {
        for mut list in &mut thumbnails {
            list.0.x -= scroll * THUMB_WIDTH;
        }
        scroll = 0.0;
    }
    if let Some(c) = window.cursor_position().filter(|c| c.x >= window.width() - PANEL_WIDTH) {
        if ed.tree_area.contains(c) {
            ed.tree_wheel += scroll;
        }
        scroll = 0.0;
    }
    match ed.view {
        View::Top => {
            let view = view_rect(window);
            let per_pixel = ed.top_zoom / view.height();
            if buttons.any_pressed([MouseButton::Right, MouseButton::Middle]) {
                ed.top_center -= moved * per_pixel;
            }
            if scroll != 0.0 {
                let zoom = (ed.top_zoom * 0.88f32.powf(scroll)).clamp(4.0, 400.0);
                // the spot under the pointer stays under the pointer
                if let Some(c) = window.cursor_position() {
                    let from_middle = (c - view.center()) * per_pixel;
                    ed.top_center += from_middle * (1.0 - zoom / ed.top_zoom);
                }
                ed.top_zoom = zoom;
            }
        }
        View::Walk => {
            if buttons.pressed(MouseButton::Right) {
                ed.yaw -= moved.x * 0.0035;
                ed.pitch = (ed.pitch - moved.y * 0.0035).clamp(-1.54, 1.54);
            }
            if scroll != 0.0 {
                ed.speed = (ed.speed * 1.2f32.powf(scroll)).clamp(1.0, 80.0);
                ed.message = format!("Move speed {:.0}", ed.speed);
            }
            // Ctrl+S is saving, not walking backwards
            if !input.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) {
                let turn = Quat::from_euler(EulerRot::YXZ, ed.yaw, ed.pitch, 0.0);
                let mut go = Vec3::ZERO;
                for (key, dir) in [(KeyCode::KeyW, Vec3::NEG_Z), (KeyCode::KeyS, Vec3::Z), (KeyCode::KeyA, Vec3::NEG_X), (KeyCode::KeyD, Vec3::X)] {
                    if input.pressed(key) {
                        go += turn * dir;
                    }
                }
                ed.eye += go.normalize_or_zero() * ed.speed * time.delta_secs();
            }
        }
    }
}

/// A selected wall's handles and where they are.
fn grips(doc: &Level, id: u64) -> Vec<(Grip, Vec3)> {
    let (Some(w), Some((a, b))) = (doc.walls.get(&id), doc.ends(id)) else { return vec![] };
    let len = doc.length(id).max(1e-9);
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let out = w.thickness / 2.0 + SIDE_GAP;
    let side = [mid[0] - (b[1] - a[1]) / len * out, mid[1] + (b[0] - a[0]) / len * out];
    let at = |p: P, y: f64| Vec3::new(p[0] as f32, y as f32, p[1] as f32);
    vec![(Grip::EndA, at(a, 0.02)), (Grip::EndB, at(b, 0.02)), (Grip::Side, at(side, 0.02))]
}

/// The corners of a selected floor, to drag. They're corners like any other, so walls joined
/// to one move along with it.
fn corner_grips(doc: &Level, id: u64) -> Vec<(Grip, Vec3)> {
    let Some(f) = doc.floors.get(&id) else { return vec![] };
    let y = (f.bottom + f.thickness) as f32 + 0.01;
    f.corners.iter().filter_map(|c| doc.verts.get(c).map(|p| (Grip::Corner(*c), Vec3::new(p[0] as f32, y, p[1] as f32)))).collect()
}

/// Where a selected wall's gizmo sits, and its unit of size.
fn gizmo_at(doc: &Level, id: u64, eye: Vec3) -> Option<(Vec3, f32)> {
    let (w, (a, b)) = (doc.walls.get(&id)?, doc.ends(id)?);
    let center = Vec3::new((a[0] + b[0]) as f32 / 2.0, w.height as f32 / 2.0, (a[1] + b[1]) as f32 / 2.0);
    Some((center, center.distance(eye) * GIZMO_SCALE))
}

/// The middle of one of the gizmo's small squares.
fn plane_center(part: Part, center: Vec3, size: f32) -> Vec3 {
    center + part.mask() * PLANE_AT * size
}

fn ring_point(center: Vec3, size: f32, angle: f32) -> Vec3 {
    center + Vec3::new(angle.cos(), 0.0, angle.sin()) * RING_RADIUS * size
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + d * t)
}

/// The piece of the gizmo under the pointer. Small squares win, then arrows, then the ring.
fn part_under(cam: &Camera, cam_at: &GlobalTransform, center: Vec3, size: f32, c: Vec2) -> Option<Part> {
    let on_screen = |p: Vec3| cam.world_to_viewport(cam_at, p).ok();
    for part in [Part::PlaneXZ, Part::PlaneXY, Part::PlaneZY] {
        if on_screen(plane_center(part, center, size)).is_some_and(|p| p.distance(c) <= PART_REACH + 3.0) {
            return Some(part);
        }
    }
    for part in [Part::X, Part::Y, Part::Z] {
        let (from, to) = (on_screen(center + part.mask() * size * 0.3), on_screen(center + part.mask() * size * ARROW_LENGTH));
        if from.zip(to).is_some_and(|(a, b)| segment_distance(c, a, b) <= PART_REACH) {
            return Some(part);
        }
    }
    const STEPS: usize = 64;
    let ring: Vec<Vec2> = (0..=STEPS).filter_map(|i| on_screen(ring_point(center, size, i as f32 / STEPS as f32 * std::f32::consts::TAU))).collect();
    ring.windows(2).any(|s| segment_distance(c, s[0], s[1]) <= PART_REACH).then_some(Part::Turn)
}

/// The world point a piece of the gizmo is being dragged to: the nearest point on its line, or
/// where the pointer meets its flat surface.
fn part_point(part: Part, center: Vec3, ray: Ray3d) -> Option<Vec3> {
    let (from, dir) = (ray.origin, *ray.direction);
    if matches!(part, Part::X | Part::Y | Part::Z) {
        let axis = part.mask();
        let (along, to_line) = (axis.dot(dir), center - from);
        let denominator = 1.0 - along * along;
        // looking straight down the arrow, the pointer can't say how far along it is
        if denominator < 1e-3 {
            return None;
        }
        let t = (along * dir.dot(to_line) - axis.dot(to_line)) / denominator;
        return Some(center + axis * t);
    }
    let normal = Vec3::ONE - part.mask();
    let facing = dir.dot(normal);
    let t = (center - from).dot(normal) / facing;
    (facing.abs() > 1e-3 && t > 0.0).then(|| from + dir * t)
}

fn angle_around(center: Vec3, p: Vec3) -> f32 {
    (p.z - center.z).atan2(p.x - center.x)
}

fn distance_to_line(p: P, a: P, b: P) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0].hypot(d[1]).max(1e-9);
    ((p[0] - a[0]) * d[1] - (p[1] - a[1]) * d[0]).abs() / len
}

fn step(x: f64, by: f64) -> f64 {
    (x / by).round() * by
}

/// Everything the left mouse button does in the viewport. The order is the input priority:
/// the camera, then handles, then walls, then empty ground.
fn mouse(
    mut ed: ResMut<Ed>,
    buttons: Res<ButtonInput<MouseButton>>,
    input: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
) {
    let ed = &mut *ed;
    if ed.marking.is_some() || ed.drawing {
        return;
    }
    let (Ok(window), Ok((cam, cam_at))) = (windows.single(), cams.single()) else { return };
    let view = view_rect(window);
    let free = input.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let rules = ed.rules(free);
    // the pointer as the camera sees it: measured from the viewport's corner
    // the pointer where the camera sees it, which is where it is in the window
    let pointer = ed.fake_pointer.or(window.cursor_position());
    let in_view = pointer.is_some_and(|c| view.contains(c));
    let per_pixel = ed.top_zoom / view.height();
    let ray = pointer.and_then(|c| cam.viewport_to_world(cam_at, c).ok());
    let ground = ray.and_then(|r| {
        let t = -r.origin.y / r.direction.y;
        (r.direction.y.abs() > 1e-5 && t > 0.0).then(|| {
            let p = r.origin + *r.direction * t;
            [p.x as f64, p.z as f64]
        })
    });
    ed.cursor = ground;
    ed.guides.clear();
    let reach = (ed.set.guides && !free).then_some(match ed.view {
        View::Top => ((GUIDE_PIXELS * per_pixel) as f64).min(GUIDE_MAX),
        View::Walk => GUIDE_3D,
    });

    // the knife, in 3D: where on a wall it's aimed, and the lasso following the pointer while
    // the button's held
    if ed.tool != Tool::Knife || ed.view != View::Walk {
        ed.drop_knife();
        if ed.knife.aim.take().is_some() {
            ed.relight();
        }
    } else {
        let line = ed.knife.mode == KnifeMode::Line && ed.knife.preset.is_none();
        let straight = line && input.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        let aim = ray.filter(|_| in_view && !buttons.pressed(MouseButton::Right)).and_then(|r| knife_point(ed, r, rules.grid && line, straight));
        if aim != ed.knife.aim {
            ed.knife.aim = aim;
            ed.relight();
        }
        if ed.knife.drawing {
            if buttons.pressed(MouseButton::Left) {
                if let (Some((p, w)), Some(c)) = (aim, pointer) {
                    let last = ed.knife.points.last().and_then(|(q, _)| cam.world_to_viewport(cam_at, *q).ok());
                    if last.is_none_or(|l| l.distance(c) >= LASSO_STEP) {
                        ed.knife.points.push((p, w));
                        ed.relight();
                    }
                }
            } else {
                ed.finish_knife();
            }
        }
    }

    // a drag in progress
    match ed.drag {
        Drag::Idle => {}
        Drag::Draw { start } => {
            if let Some(g) = ground {
                let from = ed.doc.point_of(start);
                ed.target = Some(ed.place(g, rules, &[], &[from], reach));
            }
        }
        Drag::Vertex { v, .. } => {
            if let Some(g) = ground {
                let others: Vec<P> = ed
                    .doc
                    .walls_at(v)
                    .iter()
                    .filter_map(|id| ed.doc.walls.get(id))
                    .filter_map(|w| ed.doc.verts.get(if w.a == v { &w.b } else { &w.a }).copied())
                    .collect();
                let snap = ed.place(g, rules, &[v], &others, reach);
                let p = ed.doc.point_of(snap);
                ed.doc.move_vertex(v, p);
                ed.drag = Drag::Vertex { v, snap };
                ed.target = Some(snap);
                ed.moved(&[v], &[]);
            }
        }
        Drag::Wall { id, grab, a, b } => {
            if let (Some(g), Some(w)) = (ground, ed.doc.walls.get(&id).cloned()) {
                let mut d = [g[0] - grab[0], g[1] - grab[1]];
                if rules.grid {
                    d = [(a[0] + d[0]).round() - a[0], (a[1] + d[1]).round() - a[1]];
                }
                let d = ed.line_up_move(&w, [a, b], d, rules, reach);
                ed.doc.move_vertex(w.a, [a[0] + d[0], a[1] + d[1]]);
                ed.doc.move_vertex(w.b, [b[0] + d[0], b[1] + d[1]]);
                ed.moved(&[w.a, w.b], &[]);
            }
        }
        Drag::Part { id, part, center, grab, a, b, height } => {
            let now = ray.and_then(|r| part_point(part, center, r));
            if let (Some(now), Some(w)) = (now, ed.doc.walls.get(&id).cloned()) {
                let (mask, moved) = (part.mask(), now - grab);
                let along = |i: usize, by: f32| {
                    let by = by as f64;
                    let end = if i == 0 { a[0] } else { a[1] };
                    if rules.grid { (end + by).round() - end } else { by }
                };
                let d = [if mask.x != 0.0 { along(0, moved.x) } else { 0.0 }, if mask.z != 0.0 { along(1, moved.z) } else { 0.0 }];
                let d = if part == Part::PlaneXZ { ed.line_up_move(&w, [a, b], d, rules, reach) } else { d };
                ed.doc.move_vertex(w.a, [a[0] + d[0], a[1] + d[1]]);
                ed.doc.move_vertex(w.b, [b[0] + d[0], b[1] + d[1]]);
                if mask.y != 0.0 {
                    let h = height + moved.y as f64;
                    let h = if free { h } else { step(h, HEIGHT_STEP) };
                    if let Some(w) = ed.doc.walls.get_mut(&id) {
                        w.height = h.max(MIN_HEIGHT);
                    }
                }
                ed.moved(&[w.a, w.b], &[id]);
            }
        }
        Drag::Turn { id, center, grab, a, b, .. } => {
            let now = ray.and_then(|r| part_point(Part::Turn, center, r));
            if let (Some(now), Some(w)) = (now, ed.doc.walls.get(&id).cloned()) {
                let degrees = (angle_around(center, now) - grab).to_degrees() as f64;
                let degrees = if rules.grid { step(degrees, TURN_STEP) } else { degrees };
                let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                ed.doc.move_vertex(w.a, turned(a, mid, degrees));
                ed.doc.move_vertex(w.b, turned(b, mid, degrees));
                ed.drag = Drag::Turn { id, center, grab, a, b, degrees };
                ed.moved(&[w.a, w.b], &[]);
            }
        }
        Drag::Thickness { id } => {
            if let (Some(g), Some((a, b))) = (ground, ed.doc.ends(id)) {
                let t = (distance_to_line(g, a, b) - SIDE_GAP) * 2.0;
                let t = if free { t } else { step(t, THICKNESS_STEP) };
                if let Some(w) = ed.doc.walls.get_mut(&id) {
                    w.thickness = t.max(MIN_THICKNESS);
                }
                ed.moved(&[], &[id]);
            }
        }
        Drag::Texture { .. } | Drag::FloorBox { .. } => {}
        Drag::Tiles { .. } => tiling::drag(ed, ground),
        // worked each frame by the brush itself
        Drag::Sculpt { .. } => {}
        Drag::Opening { id, grab, along } => {
            let wall = ed.doc.openings.get(&id).map(|o| o.wall);
            if let (Some(wall), Some(mut o)) = (wall, ed.doc.openings.get(&id).cloned()) {
                if let Some(now) = pointer_along(&ed.doc, wall, ed.view, ground, ray) {
                    let to = along + now - grab;
                    o.along = if rules.grid { step(to, OPENING_STEP) } else { to };
                    ed.doc.fit_opening(&mut o);
                    if ed.doc.openings.get(&id) != Some(&o) {
                        ed.doc.openings.insert(id, o);
                        ed.moved(&[], &[wall]);
                    }
                }
            }
        }
        Drag::Lamp { id, grab, at } => {
            if let Some(g) = ground {
                let mut to = [at[0] + g[0] - grab[0], at[2] + g[1] - grab[1]];
                if rules.grid {
                    to = to.map(|x| step(x, LAMP_STEP));
                }
                if let Some(l) = ed.doc.lamps.get_mut(&id) {
                    if [l.at[0], l.at[2]] != to {
                        (l.at[0], l.at[2]) = (to[0], to[1]);
                        ed.relight();
                    }
                }
            }
        }
    }

    // letting go finishes the operation as one undo step
    if buttons.just_released(MouseButton::Left) && ed.dragging() {
        let drag = std::mem::replace(&mut ed.drag, Drag::Idle);
        match drag {
            Drag::Draw { start } => {
                if let Some(end) = ed.target {
                    let added = ed.doc.add_wall(start, end, DEFAULT_HEIGHT, DEFAULT_THICKNESS);
                    // a click that drew nothing can still pick a wall
                    if added.is_none() {
                        if let Some(g) = ground {
                            ed.selected = ed.doc.pick_ground(g, (PICK_REACH * per_pixel) as f64);
                        }
                    }
                }
            }
            Drag::Vertex { v, snap } => ed.doc.attach(v, snap),
            Drag::FloorBox { start, ceiling } => {
                let end = ed.cursor.map(|g| if rules.grid { g.map(|x| x.round()) } else { g });
                let made = end.and_then(|end| ed.doc.add_floor_box(start, end, ceiling));
                ed.select(None, None, made);
                ed.message = match made {
                    Some(_) if ceiling => "Ceiling added".to_string(),
                    Some(_) => "Floor added".to_string(),
                    None => "There's no closed room there: drag to make a floor of any size".to_string(),
                };
            }
            Drag::Texture { index } => ed.drop_texture(index, in_view, input.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight])),
            Drag::Tiles { from, last, rect, erase } => tiling::release(ed, from, last, rect, erase),
            _ => {}
        }
        ed.target = None;
        if let Some(before) = ed.before.take() {
            ed.finish(before);
        }
    }

    if !ed.dragging() {
        ed.target = match (ed.view, ed.tool, ground) {
            (View::Top, Tool::Draw, Some(g)) if in_view => Some(ed.place(g, rules, &[], &[], reach)),
            _ => None,
        };
    }

    // what's under the pointer, worked out only when that could have changed
    let painting = matches!(ed.drag, Drag::Texture { .. });
    let looking = in_view && (painting || !ed.dragging()) && !buttons.pressed(MouseButton::Right);
    let spot = pointer.filter(|_| looking).map(|c| (c, ed.rev, cam_at.translation(), ed.top_zoom));
    // a click always goes by what's under the pointer right now
    if spot != ed.hover_for || buttons.just_pressed(MouseButton::Left) {
        ed.hover_for = spot;
        let (mut part, mut grip, mut wall) = (None, None, None);
        if let Some((c, ..)) = spot {
            let handles = ed.selected.filter(|_| !painting);
            let gizmo = handles.filter(|_| ed.view == View::Walk).and_then(|id| gizmo_at(&ed.doc, id, ed.eye));
            part = gizmo.and_then(|(center, size)| part_under(cam, cam_at, center, size, c));
            let floor_corners = ed.floor.filter(|_| !painting).map(|id| corner_grips(&ed.doc, id)).unwrap_or_default();
            grip = handles.filter(|_| part.is_none()).map(|id| grips(&ed.doc, id)).or((!floor_corners.is_empty()).then_some(floor_corners)).and_then(|list| {
                list
                    .into_iter()
                    .filter_map(|(g, at)| Some((g, cam.world_to_viewport(cam_at, at).ok()?.distance(c))))
                    .filter(|x| x.1 <= GRIP_REACH)
                    .min_by(|x, y| x.1.total_cmp(&y.1))
                    .map(|x| x.0)
            });
            if part.is_none() && grip.is_none() {
                wall = match ed.view {
                    _ if ed.tool == Tool::Tiles && !painting => None,
                    View::Top if ed.tool == Tool::Draw && !painting => None,
                    View::Top => ground.and_then(|g| ed.doc.pick_ground(g, (PICK_REACH * per_pixel) as f64)),
                    View::Walk => ray.and_then(|r| {
                        let (o, d) = (r.origin, *r.direction);
                        let (o, d) = ([o.x as f64, o.y as f64, o.z as f64], [d.x as f64, d.y as f64, d.z as f64]);
                        let wall = wall_in_sight(ed, o, d);
                        // a floor in front of a wall is what's pointed at
                        let floor = floor_in_sight(ed, o, d);
                        match (wall, floor) {
                            (Some(w), Some(f)) if f.1 < w.1 => None,
                            (w, _) => w.map(|x| x.0),
                        }
                    }),
                }
                // a locked wall is still in the way of what's behind it, but can't be picked
                .filter(|_| ed.picks(Group::Walls));
            }
        }
        let floor = spot.filter(|_| part.is_none() && grip.is_none() && wall.is_none() && !(ed.view == View::Top && ed.tool == Tool::Draw && !painting)).and_then(|_| match ed.view {
            View::Top => ground.and_then(|g| ed.doc.pick_floor_where(g, |f| !f.ceiling && ed.shows(Group::Floors))),
            View::Walk => ray.and_then(|r| {
                let (o, d) = (r.origin, *r.direction);
                let (o, d) = ([o.x as f64, o.y as f64, o.z as f64], [d.x as f64, d.y as f64, d.z as f64]);
                let floor = floor_in_sight(ed, o, d)?;
                // not through a wall that's in sight, locked or not
                wall_in_sight(ed, o, d).is_none_or(|w| floor.1 < w.1).then_some(floor.0)
            }),
        })
        .filter(|id| ed.doc.floors.get(id).is_some_and(|f| ed.picks(Group::of_floor(f))));
        // lamps are small, so one near the pointer comes before the walls around it
        let lamp = spot.filter(|_| !painting && ed.tool != Tool::Draw && part.is_none() && grip.is_none() && ed.picks(Group::Lamps)).and_then(|(c, ..)| {
            ed.doc
                .lamps
                .iter()
                .filter_map(|(id, l)| {
                    let y = if ed.view == View::Top { 0.01 } else { l.at[1] };
                    let on_screen = cam.world_to_viewport(cam_at, Vec3::new(l.at[0] as f32, y as f32, l.at[2] as f32)).ok()?;
                    Some((*id, on_screen.distance(c)))
                })
                .filter(|x| x.1 <= LAMP_REACH)
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .map(|x| x.0)
        });
        // a door or window comes before the wall it's in, except to the tools that make them
        let making = matches!(ed.tool, Tool::Door | Tool::Window | Tool::Knife) || (ed.view == View::Top && ed.tool == Tool::Draw);
        let opening = spot.filter(|_| !painting && !making && part.is_none() && grip.is_none() && lamp.is_none() && ed.picks(Group::Openings) && ed.picks(Group::Walls)).and_then(|_| opening_under(ed, ground, ray, per_pixel));
        // so does a shape cut in it, in 3D
        let cut = spot.filter(|_| !painting && !making && ed.view == View::Walk && part.is_none() && grip.is_none() && lamp.is_none() && opening.is_none() && ed.picks(Group::Openings) && ed.picks(Group::Walls)).and_then(|_| cut_under(ed, ray));
        let wall = if lamp.is_some() || opening.is_some() || cut.is_some() { None } else { wall };
        let floor = if lamp.is_some() || opening.is_some() || cut.is_some() { None } else { floor };
        if ed.cut_hover != cut {
            ed.cut_hover = cut;
            ed.relight();
        }
        if ed.opening_hover != opening {
            ed.opening_hover = opening;
            ed.relight();
        }
        if ed.floor_hover != floor {
            ed.floor_hover = floor;
            ed.relight();
        }
        if ed.lamp_hover != lamp {
            ed.lamp_hover = lamp;
            ed.relight();
        }
        (ed.part_hover, ed.grip_hover) = (part, grip);
        if ed.hover != wall {
            ed.hover = wall;
            ed.relight();
            ed.hover_for = spot.map(|(c, _, at, zoom)| (c, ed.rev, at, zoom));
        }
    }
    // while a texture is held, the walls it would land on show it
    let preview = match ed.hover.filter(|_| painting) {
        Some(id) if input.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) => ed.doc.region(id),
        Some(id) => vec![id],
        None => vec![],
    };
    if preview != ed.preview {
        ed.preview = preview;
        ed.relight();
    }
    ed.icon = if painting && in_view && ed.hover.is_none() && ed.floor_hover.is_none() {
        SystemCursorIcon::NotAllowed
    } else if ed.dragging() {
        SystemCursorIcon::Grabbing
    } else if !in_view {
        SystemCursorIcon::Default
    } else if ed.part_hover.is_some() || ed.grip_hover.is_some() {
        SystemCursorIcon::Grab
    } else if (ed.view == View::Top && ed.tool == Tool::Draw) || matches!(ed.tool, Tool::Lamp | Tool::Floor | Tool::Ceiling | Tool::Door | Tool::Window | Tool::Knife | Tool::Tiles | Tool::Terrain) {
        SystemCursorIcon::Crosshair
    } else if ed.cut_hover.is_some() {
        SystemCursorIcon::Pointer
    } else if ed.hover.is_some() || ed.lamp_hover.is_some() || ed.opening_hover.is_some() {
        SystemCursorIcon::Move
    } else {
        SystemCursorIcon::Default
    };

    // the square the Tiles tool would paint
    let hover = ground.filter(|_| in_view && ed.tool == Tool::Tiles && ed.tiling.editing().is_none() && !buttons.pressed(MouseButton::Right)).map(|g| ed.grid().at(g));
    if hover != ed.tiling.hover {
        ed.tiling.hover = hover;
        ed.relight();
    }

    // where the terrain brush would land
    if ed.tool == Tool::Terrain {
        let held = |keys: [KeyCode; 2]| input.any_pressed(keys);
        let looking = in_view && !buttons.pressed(MouseButton::Right);
        sculpt::aim(ed, ray, ground, looking, held([KeyCode::ControlLeft, KeyCode::ControlRight]), held([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    }

    if !buttons.just_pressed(MouseButton::Left) || !in_view || buttons.pressed(MouseButton::Right) || ed.dragging() {
        return;
    }
    // a click in the view closes a list that's dropped down
    ed.sculpt.menu = None;

    if ed.tool == Tool::Terrain {
        sculpt::press(ed);
        return;
    }

    if ed.tool == Tool::Tiles {
        if let Some(g) = ground {
            let held = |keys: [KeyCode; 2]| input.any_pressed(keys);
            tiling::press(ed, g, held([KeyCode::ShiftLeft, KeyCode::ShiftRight]), held([KeyCode::ControlLeft, KeyCode::ControlRight]));
        }
        return;
    }

    // the knife: a click cuts the picked shape, starts the lasso, or puts down a corner, and a
    // click back on the first corner cuts the outline
    if ed.tool == Tool::Knife {
        if ed.view != View::Walk {
            ed.message = "The knife cuts in 3D".to_string();
            return;
        }
        if let Some(g) = [Group::Openings, Group::Walls].into_iter().find(|g| !ed.picks(*g)) {
            ed.message = format!("{} are {}", group_title(g), if ed.shows(g) { "locked" } else { "hidden" });
            return;
        }
        let Some((p, wall)) = ed.knife.aim else {
            ed.message = "Click on a wall to cut it".to_string();
            return;
        };
        if ed.knife.preset.is_some() {
            ed.stamp(wall, p, rules.grid);
            return;
        }
        ed.message.clear();
        match ed.knife.mode {
            KnifeMode::Lasso => {
                ed.knife.points = vec![(p, wall)];
                ed.knife.drawing = true;
            }
            KnifeMode::Line => {
                let first = ed.knife.points.first().and_then(|(q, _)| cam.world_to_viewport(cam_at, *q).ok());
                if ed.knife.points.len() >= 3 && first.zip(pointer).is_some_and(|(f, c)| f.distance(c) <= KNIFE_CLOSE) {
                    ed.finish_knife();
                } else {
                    ed.knife.points.push((p, wall));
                }
            }
        }
        ed.relight();
        return;
    }

    if let (Some(part), Some(id), Some(r)) = (ed.part_hover, ed.selected, ray) {
        let (Some((center, _)), Some((a, b)), Some(w)) = (gizmo_at(&ed.doc, id, ed.eye), ed.doc.ends(id), ed.doc.walls.get(&id)) else { return };
        let height = w.height;
        let Some(grab) = part_point(part, center, r) else { return };
        ed.before = Some(ed.doc.clone());
        ed.drag = match part {
            Part::Turn => Drag::Turn { id, center, grab: angle_around(center, grab), a, b, degrees: 0.0 },
            _ => Drag::Part { id, part, center, grab, a, b, height },
        };
        ed.touch();
        return;
    }

    if let Some(Grip::Corner(v)) = ed.grip_hover {
        ed.before = Some(ed.doc.clone());
        ed.drag = Drag::Vertex { v, snap: Snap::Vertex(v) };
        ed.touch();
        return;
    }

    if let (Some(grip), Some(id)) = (ed.grip_hover, ed.selected) {
        let Some(w) = ed.doc.walls.get(&id).cloned() else { return };
        let end = |v: u64| Drag::Vertex { v, snap: Snap::Vertex(v) };
        ed.before = Some(ed.doc.clone());
        ed.drag = match grip {
            Grip::EndA => end(w.a),
            Grip::EndB => end(w.b),
            Grip::Side | Grip::Corner(_) => Drag::Thickness { id },
        };
        ed.touch();
        return;
    }

    // a tool makes nothing in a group that's out of sight or locked
    let makes: &[Group] = match ed.tool {
        Tool::Draw if ed.view == View::Top => &[Group::Walls],
        Tool::Door | Tool::Window => &[Group::Openings, Group::Walls],
        Tool::Lamp => &[Group::Lamps],
        Tool::Floor => &[Group::Floors],
        Tool::Ceiling => &[Group::Ceilings],
        _ => &[],
    };
    if let Some(g) = makes.iter().find(|g| !ed.picks(**g)) {
        ed.message = format!("{} are {}", group_title(*g), if ed.shows(*g) { "locked" } else { "hidden" });
        return;
    }

    // the door and window tools cut one into the wall clicked on, where it's clicked
    if matches!(ed.tool, Tool::Door | Tool::Window) {
        let kind = if ed.tool == Tool::Door { OpeningKind::Door } else { OpeningKind::Window };
        let name = if kind == OpeningKind::Door { "door" } else { "window" };
        let spot = ed.hover.and_then(|wall| Some((wall, wall_point(ed, wall, ground, ray)?)));
        match spot {
            Some((wall, p)) => {
                let p = match (rules.grid, ed.doc.ends(wall)) {
                    // along the wall in steps, measured from its first corner
                    (true, Some((a, b))) => {
                        let len = ((b[0] - a[0]).hypot(b[1] - a[1])).max(1e-9);
                        let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
                        let along = step((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1], OPENING_STEP * 2.0);
                        [a[0] + d[0] * along, a[1] + d[1] * along]
                    }
                    _ => p,
                };
                let mut made = None;
                ed.edit(|doc| made = doc.add_opening(wall, kind, p));
                ed.select_opening(made);
                ed.message = format!("{}{} added", name[..1].to_uppercase(), &name[1..]);
            }
            None => ed.message = format!("Click on a wall to put a {} in it", name),
        }
        return;
    }

    if let Some(id) = ed.cut_hover {
        ed.select_cut(Some(id));
        ed.message.clear();
        ed.touch();
        return;
    }

    if let Some(id) = ed.opening_hover {
        ed.select_opening(Some(id));
        ed.message.clear();
        ed.touch();
        let grab = ed.doc.openings.get(&id).and_then(|o| Some((o.along, pointer_along(&ed.doc, o.wall, ed.view, ground, ray)?)));
        if let Some((along, grab)) = grab {
            ed.before = Some(ed.doc.clone());
            ed.drag = Drag::Opening { id, grab, along };
        }
        return;
    }

    // the lamp tool puts a lamp where it's clicked, at the usual height
    if ed.tool == Tool::Lamp {
        if let Some(g) = ground {
            let g = if rules.grid { g.map(|x| step(x, LAMP_STEP)) } else { g };
            let mut made = None;
            ed.edit(|doc| made = Some(doc.add_lamp([g[0], LAMP_HEIGHT, g[1]])));
            ed.select(None, made, None);
            ed.message = "Lamp placed".to_string();
        }
        return;
    }

    // the floor and ceiling tools fill the room clicked in, or draw a box where there's none
    if matches!(ed.tool, Tool::Floor | Tool::Ceiling) {
        let ceiling = ed.tool == Tool::Ceiling;
        if let Some(g) = ground {
            let room = ed.doc.room_at(g).is_some();
            let mut made = None;
            if room {
                ed.edit(|doc| made = doc.fill_room(g, ceiling));
            }
            match made {
                Some(id) => {
                    ed.select(None, None, Some(id));
                    ed.message = if ceiling { "Ceiling added".to_string() } else { "Floor added".to_string() };
                }
                None if room => ed.message = if ceiling { "This room has a ceiling already".to_string() } else { "This room has a floor already".to_string() },
                None => {
                    let g = if rules.grid { g.map(|x| x.round()) } else { g };
                    ed.before = Some(ed.doc.clone());
                    ed.select(None, None, None);
                    ed.drag = Drag::FloorBox { start: g, ceiling };
                    ed.touch();
                }
            }
        }
        return;
    }

    if let Some(id) = ed.lamp_hover {
        ed.select(None, Some(id), None);
        ed.touch();
        if let (Some(g), Some(l)) = (ground, ed.doc.lamps.get(&id)) {
            ed.before = Some(ed.doc.clone());
            ed.drag = Drag::Lamp { id, grab: g, at: l.at };
        }
        return;
    }

    if ed.view == View::Top && ed.tool == Tool::Draw {
        if let Some(g) = ground {
            ed.before = Some(ed.doc.clone());
            ed.select(None, None, None);
            let start = ed.place(g, rules, &[], &[], reach);
            ed.target = Some(start);
            ed.drag = Drag::Draw { start };
            ed.touch();
        }
        return;
    }

    let hit = ed.hover;
    ed.select(hit, None, if hit.is_none() { ed.floor_hover } else { None });
    ed.touch();
    if let (Some(id), Some(g)) = (hit, ground) {
        if let Some((a, b)) = ed.doc.ends(id) {
            ed.before = Some(ed.doc.clone());
            ed.drag = Drag::Wall { id, grab: g, a, b };
        }
    }
}

/// How far along a wall the pointer is, from the wall's first corner: on the ground in 2D, and
/// where the pointer's ray meets the wall's middle in 3D.
fn pointer_along(doc: &Level, wall: u64, view: View, ground: Option<P>, ray: Option<Ray3d>) -> Option<f64> {
    let (a, b) = doc.ends(wall)?;
    let len = ((b[0] - a[0]).hypot(b[1] - a[1])).max(1e-9);
    let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let p = match view {
        View::Top => ground?,
        View::Walk => {
            let r = ray?;
            // the upright plane down the middle of the wall
            let n = [-d[1], d[0]];
            let (o, dir) = (r.origin, *r.direction);
            let facing = dir.x as f64 * n[0] + dir.z as f64 * n[1];
            if facing.abs() < 1e-6 {
                return None;
            }
            let t = ((a[0] - o.x as f64) * n[0] + (a[1] - o.z as f64) * n[1]) / facing;
            if t <= 0.0 {
                return None;
            }
            [o.x as f64 + dir.x as f64 * t, o.z as f64 + dir.z as f64 * t]
        }
    };
    Some((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1])
}

/// Where on the ground the pointer is on a wall: the ground point in 2D, and in 3D the point on
/// the wall's face the pointer's ray reaches.
fn wall_point(ed: &Ed, wall: u64, ground: Option<P>, ray: Option<Ray3d>) -> Option<P> {
    match ed.view {
        View::Top => ground,
        View::Walk => {
            let r = ray?;
            let (o, d) = ([r.origin.x as f64, r.origin.y as f64, r.origin.z as f64], [r.direction.x as f64, r.direction.y as f64, r.direction.z as f64]);
            let b = ed.boxes.get(&wall)?;
            let (_, t) = Level::ray_into(&BTreeMap::from([(wall, *b)]), o, d)?;
            Some([o[0] + d[0] * t, o[2] + d[2] * t])
        }
    }
}

/// A point on a wall's face: `along` it from its first corner, `up` from its bottom, and `side`
/// meters out from its middle line.
fn wall_spot(ed: &Ed, wall: u64, along: f64, up: f64, side: f64) -> Option<Vec3> {
    let ((a, _), b) = (ed.doc.ends(wall)?, ed.boxes.get(&wall)?);
    let d = wall_direction(b);
    let n = [-d[1], d[0]];
    let bottom = b.center[1] - b.size[1] / 2.0;
    Some(Vec3::new((a[0] + d[0] * along + n[0] * side) as f32, (bottom + up) as f32, (a[1] + d[1] * along + n[1] * side) as f32))
}

/// Where a point is on a wall: along it from its first corner, up from its bottom, and out from
/// its middle line.
fn on_wall(ed: &Ed, wall: u64, p: Vec3) -> Option<[f64; 3]> {
    let ((a, _), b) = (ed.doc.ends(wall)?, ed.boxes.get(&wall)?);
    let d = wall_direction(b);
    let rel = [p.x as f64 - a[0], p.z as f64 - a[1]];
    Some([rel[0] * d[0] + rel[1] * d[1], p.y as f64 - (b.center[1] - b.size[1] / 2.0), rel[1] * d[0] - rel[0] * d[1]])
}

/// Where the knife is on a wall in sight, and which wall. With `snap`, the point goes in steps
/// along the wall and up it; with `straight`, it stays level with or straight above the corner
/// before, whichever it's nearer.
fn knife_point(ed: &Ed, r: Ray3d, snap: bool, straight: bool) -> Option<(Vec3, u64)> {
    let (o, d) = ([r.origin.x as f64, r.origin.y as f64, r.origin.z as f64], [r.direction.x as f64, r.direction.y as f64, r.direction.z as f64]);
    let (wall, t) = wall_in_sight(ed, o, d)?;
    let hit = Vec3::new((o[0] + d[0] * t) as f32, (o[1] + d[1] * t) as f32, (o[2] + d[2] * t) as f32);
    let [mut along, mut up, side] = on_wall(ed, wall, hit)?;
    if snap {
        (along, up) = (step(along, KNIFE_STEP), step(up, KNIFE_STEP));
    }
    if let Some(before) = ed.knife.points.last().filter(|(_, w)| straight && *w == wall).and_then(|(q, _)| on_wall(ed, wall, *q)) {
        if (along - before[0]).abs() > (up - before[1]).abs() {
            up = before[1];
        } else {
            along = before[0];
        }
    }
    Some((wall_spot(ed, wall, along, up, side)?, wall))
}

/// The shape cut in the wall under the pointer, in 3D.
fn cut_under(ed: &Ed, ray: Option<Ray3d>) -> Option<u64> {
    let r = ray?;
    let (o, d) = ([r.origin.x as f64, r.origin.y as f64, r.origin.z as f64], [r.direction.x as f64, r.direction.y as f64, r.direction.z as f64]);
    let (wall, t) = wall_in_sight(ed, o, d)?;
    ed.doc.cut_hit(wall, ed.boxes.get(&wall)?, [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t])
}

/// The first wall in sight a ray meets, locked or not, with how far along the ray.
fn wall_in_sight(ed: &Ed, from: [f64; 3], dir: [f64; 3]) -> Option<(u64, f64)> {
    ed.shows(Group::Walls).then(|| Level::ray_into(&ed.boxes, from, dir)).flatten()
}

/// The first floor or ceiling in sight a ray meets, locked or not.
fn floor_in_sight(ed: &Ed, from: [f64; 3], dir: [f64; 3]) -> Option<(u64, f64)> {
    ed.doc.pick_floor_ray_where(from, dir, |f| ed.shows(Group::of_floor(f)))
}

/// What a group is called where the editor names it.
fn group_title(g: Group) -> &'static str {
    match g {
        Group::Walls => "Walls",
        Group::Floors => "Floors",
        Group::Ceilings => "Ceilings",
        Group::Openings => "Doors & Windows",
        Group::Lamps => "Lamps",
        Group::Terrain => "Terrain",
    }
}

/// The door or window under the pointer.
fn opening_under(ed: &Ed, ground: Option<P>, ray: Option<Ray3d>, per_pixel: f32) -> Option<u64> {
    match ed.view {
        View::Top => {
            let g = ground?;
            let reach = (PICK_REACH * per_pixel) as f64;
            ed.doc
                .openings
                .iter()
                .filter_map(|(id, o)| {
                    let ((at, d), w) = (ed.doc.opening_at(*id)?, ed.doc.walls.get(&o.wall)?);
                    let rel = [g[0] - at[0], g[1] - at[1]];
                    let along = rel[0] * d[0] + rel[1] * d[1];
                    let across = (rel[1] * d[0] - rel[0] * d[1]).abs();
                    (along.abs() <= o.width / 2.0 && across <= w.thickness / 2.0 + reach).then_some((*id, across))
                })
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .map(|x| x.0)
        }
        View::Walk => {
            let r = ray?;
            let (o, d) = ([r.origin.x as f64, r.origin.y as f64, r.origin.z as f64], [r.direction.x as f64, r.direction.y as f64, r.direction.z as f64]);
            let (wall, t) = wall_in_sight(ed, o, d)?;
            // a floor in front of it hides it
            if floor_in_sight(ed, o, d).is_some_and(|f| f.1 < t) {
                return None;
            }
            let at = [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
            ed.doc.opening_hit(wall, ed.boxes.get(&wall)?, at)
        }
    }
}

/// An undo or redo tells the picture to drop what it carried over from other frames.
fn note_jumps(ed: Res<Ed>, mut history: ResMut<crate::render::History>) {
    if history.jumps != ed.jumps {
        history.jumps = ed.jumps;
    }
}

/// Keeps the list of problems up to date. It waits for a drag to end, so a wall passing through
/// another on its way somewhere isn't called a mistake.
fn check_level(mut ed: ResMut<Ed>, mut seen: Local<Option<(u64, f64, usize)>>) {
    let now = (ed.shape_rev, ed.set.join_range, ed.broken.len());
    if ed.dragging() || *seen == Some(now) {
        return;
    }
    let range = now.1;
    ed.issues = ed.doc.check(range);
    for file in ed.doc.textures() {
        let Some(why) = ed.broken.get(&file) else { continue };
        let what = if why == THE_FILE_IS_GONE { "Missing" } else { "Bad" };
        let name: String = texture::short_name(&file).chars().take(12).collect();
        let on = ed.doc.walls.iter().find(|(_, w)| w.surface.as_ref().is_some_and(|s| s.file == file));
        let Some((a, b)) = on.and_then(|(id, _)| ed.doc.ends(*id)) else { continue };
        let at = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let issue = Issue { what: format!("{} {}", what, name), size: None, at, to: None, fix: Fix::ClearTexture(file) };
        ed.issues.push(issue);
    }
    ed.parts = ed.doc.parts();
    ed.open_ends = ed.doc.open_ends();
    *seen = Some(now);
}

/// Keeps the texture browser's list up to date, brings in pictures dropped on the window, and
/// collects the pictures that have finished being read.
fn load_textures(
    mut ed: ResMut<Ed>,
    mut library: ResMut<Library>,
    mut images: ResMut<Assets<Image>>,
    mut dropped: MessageReader<FileDragAndDrop>,
    time: Res<Time>,
    mut waited: Local<f32>,
    mut seen: Local<u64>,
) {
    let (ed, library) = (&mut *ed, &mut *library);
    *waited += time.delta_secs();
    let mut look_again = ed.library.is_empty() || *waited >= RESCAN;
    for event in dropped.read() {
        let FileDragAndDrop::DroppedFile { path_buf, .. } = event else { continue };
        let name = path_buf.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string());
        ed.message = match texture::import(path_buf, &ed.path) {
            Ok(_) => format!("Imported {}", name),
            Err(why) => format!("Couldn't import {}: {}", name, why),
        };
        look_again = true;
    }
    // the list stays put while a place in it is being dragged
    if look_again && !ed.dragging() {
        *waited = 0.0;
        let list = texture::scan(&ed.path);
        if list != ed.library {
            ed.library = list;
        }
        // a texture that was missing may have turned up
        let path = &ed.path;
        let back: Vec<String> = ed.broken.iter().filter(|(file, why)| *why == THE_FILE_IS_GONE && texture::full_path(path, file).exists()).map(|x| x.0.clone()).collect();
        // and pictures that were saved again are read again (hot reload)
        let changed = library.stamps.iter().filter(|(file, at)| **at != changed_at(&texture::full_path(path, file))).map(|x| x.0.clone());
        let back: Vec<String> = back.into_iter().chain(changed).collect();
        // and hotspots that were changed are read again
        let stale: Vec<String> = library.spots.iter().filter(|(file, (at, _))| *at != changed_at(&texture::hotspots_path(&texture::full_path(path, file)))).map(|x| x.0.clone()).collect();
        if !stale.is_empty() {
            for file in stale {
                library.spots.remove(&file);
            }
            ed.touch();
        }
        for file in back {
            ed.broken.remove(&file);
            library.pictures.remove(&file);
            library.stamps.remove(&file);
            library.materials.retain(|key, _| key.0 != file);
        }
        ed.look_at_disk();
    }
    if look_again || *seen != ed.rev {
        *seen = ed.rev;
        // what's on the walls comes first
        for file in ed.doc.textures().iter().chain(&ed.library) {
            if !library.pictures.contains_key(file) {
                library.stamps.insert(file.clone(), changed_at(&texture::full_path(&ed.path, file)));
                library.pictures.insert(file.clone(), Picture::Waiting);
                let _ = library.ask.send(file.clone());
            }
        }
    }
    let Ok(answers) = library.answers.lock() else { return };
    let arrived: Vec<_> = answers.try_iter().collect();
    drop(answers);
    for (file, picture) in arrived {
        let now = match picture {
            Ok(d) => {
                ed.average.insert(file.clone(), d.average);
                Picture::Ready { tiled: images.add(surface_image(&d, false)), fitted: None }
            }
            Err(why) => {
                ed.broken.insert(file.clone(), why);
                Picture::Broken
            }
        };
        library.pictures.insert(file, now);
        library.version += 1;
        ed.touch();
    }
}

/// The 3D view shows the level at its time of day and in its weather, the way a game will. The
/// 2D view keeps the editor's own even light, which is best for drawing.
#[allow(clippy::too_many_arguments)]
fn editor_sky(
    ed: Res<Ed>,
    mut commands: Commands,
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut suns: Query<(Entity, &mut DirectionalLight, &mut Transform), Without<drawer::BallLight>>,
    cams: Query<Entity, With<Camera3d>>,
    mut seen: Local<Option<(bool, Option<u64>, Option<crate::sky::Weather>)>>,
) {
    let on = ed.view == View::Walk && (ed.doc.time.is_some() || ed.doc.weather.is_some());
    let now = (on, ed.doc.time.map(f64::to_bits), ed.doc.weather);
    if *seen == Some(now) {
        return;
    }
    *seen = Some(now);
    if !on {
        clear.0 = Color::srgb(0.055, 0.058, 0.066);
        *ambient = GlobalAmbientLight { color: Color::WHITE, brightness: 350.0, ..default() };
        for (e, mut light, mut tf) in &mut suns {
            (light.illuminance, light.color) = (8000.0, Color::WHITE);
            *tf = Transform::from_xyz(8.0, 14.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y);
            commands.entity(e).remove::<crate::render::Sun>();
        }
        for e in &cams {
            commands.entity(e).remove::<bevy::pbr::DistanceFog>();
        }
        return;
    }
    let s = crate::sky::sky(ed.doc.time.unwrap_or(12.0), ed.doc.weather.unwrap_or(crate::sky::Weather::Clear));
    let rgb = |c: [f32; 3]| Color::srgb(c[0], c[1], c[2]);
    clear.0 = rgb(s.sky_color);
    *ambient = GlobalAmbientLight { color: rgb(s.ambient_color), brightness: s.ambient, ..default() };
    let dir = Vec3::new(s.light_dir[0], s.light_dir[1], s.light_dir[2]);
    for (e, mut light, mut tf) in &mut suns {
        (light.illuminance, light.color) = (s.light_lux, rgb(s.light_color));
        *tf = Transform::from_translation(-dir * 50.0).looking_to(dir, if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y });
        commands.entity(e).try_insert(crate::render::Sun { disc: s.disc });
    }
    for e in &cams {
        match s.fog {
            Some(f) => {
                let [r, g, b] = crate::render::fog_color(s.ambient_color, s.ambient, f.color, bevy::camera::Exposure::default().exposure());
                commands.entity(e).insert(bevy::pbr::DistanceFog { color: Color::linear_rgb(r, g, b), falloff: bevy::pbr::FogFalloff::Linear { start: f.start, end: f.end }, ..default() });
            }
            None => {
                commands.entity(e).remove::<bevy::pbr::DistanceFog>();
            }
        }
    }
}

/// Marks a floor's mesh in the view.
#[derive(Component)]
struct FloorMark;

/// The floors and ceilings in the view, rebuilt when one changes. Ceilings are left out of the
/// 2D view, which looks down on the level from above, and out of 3D when they're switched off.
#[allow(clippy::too_many_arguments)]
fn sync_floors(
    ed: Res<Ed>,
    look: Res<Look>,
    mut library: ResMut<Library>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut made: Local<HashMap<u64, (Entity, String, Handle<Mesh>)>>,
    mut finished: Local<HashMap<(AssetId<StandardMaterial>, [i64; 5]), Handle<StandardMaterial>>>,
    mut seen: Local<Option<(u64, u64)>>,
) {
    if *seen == Some((ed.rev, library.version)) {
        return;
    }
    *seen = Some((ed.rev, library.version));
    made.retain(|id, (e, ..)| {
        let keep = ed.doc.floors.contains_key(id);
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
    for (id, f) in &ed.doc.floors {
        let look_now: u8 = if ed.floor == Some(*id) { 2 } else if ed.floor_hover == Some(*id) { 1 } else { 0 };
        let shown = ed.shows(Group::of_floor(f)) && (!f.ceiling || ed.view == View::Walk);
        let key = format!("{:?} {:?} {} {} {}", ed.doc.outline(*id), f, look_now, shown, library.version);
        if made.get(id).is_some_and(|m| m.1 == key) {
            continue;
        }
        if let Some((e, _, mesh)) = made.remove(id) {
            commands.entity(e).despawn();
            meshes.remove(&mesh);
        }
        let Some(slab) = ed.doc.floor_slab(*id) else { continue };
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, slab.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, slab.normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, slab.uvs);
        mesh.insert_indices(Indices::U32(slab.indices));
        if f.surface.is_some() {
            let _ = mesh.generate_tangents();
        }
        // floors darker than walls and ceilings lighter, so which is which reads at a glance
        let plain = [if f.ceiling { &look.ceiling } else { &look.floor }, &look.lit, &look.picked][look_now as usize];
        let material = f.surface.as_ref().and_then(|s| library.material(&mut images, &mut mats, &ed.path, s, look_now)).unwrap_or_else(|| plain.clone());
        let material = with_finish(&mut mats, &mut finished, material, &f.finish, look_now);
        let mesh = meshes.add(mesh);
        let e = commands
            .spawn((Mesh3d(mesh.clone()), MeshMaterial3d(material), Transform::IDENTITY, if shown { Visibility::Inherited } else { Visibility::Hidden }, FloorMark))
            .id();
        made.insert(*id, (e, key, mesh));
    }
}

/// A material changed to match a finish, shared by everything finished alike. Something lit
/// up keeps its highlight color.
fn with_finish(
    mats: &mut Assets<StandardMaterial>,
    finished: &mut HashMap<(AssetId<StandardMaterial>, [i64; 5]), Handle<StandardMaterial>>,
    material: Handle<StandardMaterial>,
    f: &Finish,
    look_now: u8,
) -> Handle<StandardMaterial> {
    if *f == Finish::default() {
        return material;
    }
    let tint = f.color.filter(|_| look_now == 0);
    let q = |x: f64| (x * 1000.0).round() as i64;
    let key = (material.id(), [q(f.roughness), q(f.metallic), tint.map_or(-1, |c| q(c[0])), tint.map_or(-1, |c| q(c[1])), tint.map_or(-1, |c| q(c[2]))]);
    if let Some(h) = finished.get(&key) {
        return h.clone();
    }
    let Some(mut m) = mats.get(&material).cloned() else { return material };
    if m.metallic_roughness_texture.is_none() {
        m.perceptual_roughness = f.roughness as f32;
    }
    m.metallic = f.metallic as f32;
    if let Some(c) = tint {
        let base = m.base_color.to_linear();
        m.base_color = Color::LinearRgba(LinearRgba::new(base.red * c[0] as f32, base.green * c[1] as f32, base.blue * c[2] as f32, base.alpha));
    }
    let h = mats.add(m);
    finished.insert(key, h.clone());
    h
}

/// Marks the editor's own lights for the level's lamps.
#[derive(Component)]
struct LampLight(u64);

/// The lamps light the level in the editor as they will in the game.
fn sync_lamps(ed: Res<Ed>, mut commands: Commands, mut lights: Query<(Entity, &LampLight, &mut PointLight, &mut Transform)>, mut seen: Local<u64>) {
    if *seen == ed.rev {
        return;
    }
    *seen = ed.rev;
    let mut placed: HashSet<u64> = HashSet::new();
    for (e, mark, mut light, mut tf) in &mut lights {
        let Some(l) = ed.doc.lamps.get(&mark.0) else {
            commands.entity(e).despawn();
            continue;
        };
        placed.insert(mark.0);
        let at = Vec3::new(l.at[0] as f32, l.at[1] as f32, l.at[2] as f32);
        let color = Color::srgb(l.color[0] as f32, l.color[1] as f32, l.color[2] as f32);
        if tf.translation != at {
            tf.translation = at;
        }
        if light.intensity != l.brightness as f32 || light.range != l.range as f32 || light.color != color {
            (light.intensity, light.range, light.color) = (l.brightness as f32, l.range as f32, color);
        }
    }
    for (id, l) in ed.doc.lamps.iter().filter(|(id, _)| !placed.contains(id)) {
        commands.spawn((
            PointLight {
                color: Color::srgb(l.color[0] as f32, l.color[1] as f32, l.color[2] as f32),
                intensity: l.brightness as f32,
                range: l.range as f32,
                shadow_maps_enabled: true,
                ..default()
            },
            Transform::from_xyz(l.at[0] as f32, l.at[1] as f32, l.at[2] as f32),
            LampLight(*id),
        ));
    }
}

/// The hierarchy's lines: the level, then a folder for each group (walls, floors, ceilings,
/// doors and windows, lamps), always there so a group can be hidden or locked before anything
/// is in it. Walls are sorted further into parts: the walls joined to each other.
fn tree_lines(ed: &Ed) -> Vec<TreeLine> {
    let open = |item: Item| !ed.tree_closed.contains(&item);
    let name = ed.path.file_name().map_or("Level".to_string(), |n| n.to_string_lossy().to_string());
    let mut out = vec![TreeLine { depth: 0, item: Item::Level, label: name, detail: String::new(), open: Some(open(Item::Level)) }];
    if !open(Item::Level) {
        return out;
    }
    let folder = |out: &mut Vec<TreeLine>, item: Item, count: usize| {
        let label = group_of(item).map_or("", group_title).to_string();
        out.push(TreeLine { depth: 1, item, label, detail: count.to_string(), open: (count > 0).then(|| open(item)) });
        count > 0 && open(item)
    };
    if folder(&mut out, Item::Walls, ed.doc.walls.len()) {
        for (n, walls) in ed.groups.iter().enumerate() {
            let item = Item::Part(walls[0]);
            out.push(TreeLine { depth: 2, item, label: format!("Part {}", n + 1), detail: walls.len().to_string(), open: Some(open(item)) });
            if open(item) {
                for id in walls {
                    let detail = ed.doc.walls.get(id).and_then(|w| w.surface.as_ref()).map_or(String::new(), |s| texture::short_name(&s.file));
                    out.push(TreeLine { depth: 3, item: Item::Wall(*id), label: format!("Wall {}", id), detail, open: None });
                }
            }
        }
    }
    for (item, ceiling) in [(Item::Floors, false), (Item::Ceilings, true)] {
        let these: Vec<_> = ed.doc.floors.iter().filter(|(_, f)| f.ceiling == ceiling).collect();
        if folder(&mut out, item, these.len()) {
            for (id, f) in these {
                let detail = f.surface.as_ref().map_or(String::new(), |s| texture::short_name(&s.file));
                let label = format!("{} {}", if ceiling { "Ceiling" } else { "Floor" }, id);
                out.push(TreeLine { depth: 2, item: Item::Floor(*id), label, detail, open: None });
            }
        }
    }
    if folder(&mut out, Item::Openings, ed.doc.openings.len() + ed.doc.cuts.len()) {
        for (id, o) in &ed.doc.openings {
            let label = format!("{} {}", if o.kind == OpeningKind::Door { "Door" } else { "Window" }, id);
            out.push(TreeLine { depth: 2, item: Item::Opening(*id), label, detail: format!("Wall {}", o.wall), open: None });
        }
        for (id, c) in &ed.doc.cuts {
            out.push(TreeLine { depth: 2, item: Item::Cut(*id), label: format!("Cut {}", id), detail: format!("Wall {}", c.wall), open: None });
        }
    }
    if folder(&mut out, Item::Lamps, ed.doc.lamps.len()) {
        for id in ed.doc.lamps.keys() {
            out.push(TreeLine { depth: 2, item: Item::Lamp(*id), label: format!("Lamp {}", id), detail: String::new(), open: None });
        }
    }
    // the ground is one thing, however many patches it's kept in
    let area = sculpt::area(ed);
    let detail = if area > 0.0 { format!("{} m\u{b2}", area) } else { "0".to_string() };
    out.push(TreeLine { depth: 1, item: Item::Terrain, label: group_title(Group::Terrain).to_string(), detail, open: None });
    out
}

/// The walls an item in the hierarchy stands for.
fn walls_of(ed: &Ed, item: Item) -> Vec<u64> {
    match item {
        Item::Level | Item::Terrain | Item::Lamps | Item::Lamp(_) | Item::Floors | Item::Ceilings | Item::Floor(_) | Item::Openings => vec![],
        Item::Walls => ed.doc.walls.keys().copied().collect(),
        // a door or window lights up the wall it's in
        Item::Opening(id) => ed.doc.openings.get(&id).map_or(vec![], |o| vec![o.wall]),
        Item::Cut(id) => ed.doc.cuts.get(&id).map_or(vec![], |c| vec![c.wall]),
        Item::Wall(id) => vec![id],
        Item::Part(first) => ed.groups.iter().find(|g| g[0] == first).cloned().unwrap_or_default(),
    }
}

/// The hierarchy on the right: everything in the level as a tree, kept in step with both views.
/// Clicking a wall selects it, clicking a folder opens or closes it, double-clicking a wall
/// brings it into view, and pointing at a line lights up its walls.
#[allow(clippy::too_many_arguments)]
fn hierarchy(
    mut ed: ResMut<Ed>,
    fonts: Res<Fonts>,
    time: Res<Time>,
    area: Query<(&ComputedNode, &UiGlobalTransform), With<TreeArea>>,
    mut rows: Query<(&TreeRow, &Interaction, &mut Node, &mut BackgroundColor)>,
    pressed: Query<(&TreeRow, &Interaction), Changed<Interaction>>,
    toggles: Query<(&TreeToggle, &Interaction), Changed<Interaction>>,
    mut texts: Query<(&TreeText, &mut Text, &mut TextFont, &mut TextColor)>,
    mut built: Local<Option<(u64, u64)>>,
    mut opened: Local<u64>,
    mut shown: Local<Vec<String>>,
    mut followed: Local<Option<u64>>,
    mut last_click: Local<(f32, Option<Item>)>,
) {
    let ed = &mut *ed;
    let Ok((node, at)) = area.single() else { return };
    let scale = node.inverse_scale_factor();
    ed.tree_area = Rect::from_center_size(at.translation * scale, node.size() * scale);
    let fits = (((ed.tree_area.height() - PAD_Y * 2.0) / ROW).floor().max(1.0) as usize).min(TREE_ROWS);
    let rebuild = |ed: &mut Ed, built: &mut Option<(u64, u64)>, opened: u64| {
        // not while a drag reshapes the level every frame: the tree follows when it's let go
        if *built != Some((ed.shape_rev, opened)) && (!ed.dragging() || built.is_none()) {
            if built.is_none_or(|b| b.0 != ed.shape_rev) {
                ed.groups = ed.doc.groups();
            }
            ed.tree = tree_lines(ed);
            *built = Some((ed.shape_rev, opened));
            if ed.tree_pick.is_some_and(|item| !ed.tree.iter().any(|l| l.item == item)) {
                ed.tree_pick = None;
            }
        }
    };
    rebuild(ed, &mut built, *opened);

    // a wall picked in a view opens its folder and comes into sight
    if ed.selected != *followed {
        *followed = ed.selected;
        if let Some(id) = ed.selected {
            ed.tree_pick = None;
            let part = ed.groups.iter().find(|g| g.binary_search(&id).is_ok()).map(|g| Item::Part(g[0]));
            let mut changed = ed.tree_closed.remove(&Item::Level) | ed.tree_closed.remove(&Item::Walls);
            if let Some(part) = part {
                changed |= ed.tree_closed.remove(&part);
            }
            if changed {
                *opened += 1;
                rebuild(ed, &mut built, *opened);
            }
            if let Some(n) = ed.tree.iter().position(|l| l.item == Item::Wall(id)) {
                if n < ed.tree_scroll {
                    ed.tree_scroll = n;
                } else if n >= ed.tree_scroll + fits {
                    ed.tree_scroll = n + 1 - fits;
                }
            }
        }
    }

    // a group's eye and lock
    for (toggle, interaction) in &toggles {
        if *interaction != Interaction::Pressed {
            continue;
        }
        if let Some(g) = ed.tree.get(ed.tree_scroll + toggle.row).and_then(|l| group_of(l.item)) {
            ed.toggle_group(g, toggle.lock);
        }
    }

    // clicks
    for (row, interaction) in &pressed {
        if *interaction != Interaction::Pressed {
            continue;
        }
        let Some(line) = ed.tree.get(ed.tree_scroll + row.0).cloned() else { continue };
        let now = time.elapsed_secs();
        let double = last_click.1 == Some(line.item) && now - last_click.0 < DOUBLE_CLICK;
        *last_click = (now, Some(line.item));
        if let Some(g) = group_in(ed, line.item).filter(|g| group_of(line.item).is_none() && !ed.picks(*g)) {
            ed.message = format!("{} are {}", group_title(g), if ed.shows(g) { "locked" } else { "hidden" });
            continue;
        }
        match line.item {
            Item::Wall(id) => {
                ed.select(Some(id), None, None);
                *followed = ed.selected;
                ed.tree_pick = None;
                ed.tool = Tool::Select;
                if double {
                    ed.frame(id);
                }
            }
            Item::Lamp(id) => {
                ed.select(None, Some(id), None);
                *followed = None;
                ed.tree_pick = None;
                ed.tool = Tool::Select;
                if double {
                    ed.frame_lamp(id);
                }
            }
            Item::Floor(id) => {
                ed.select(None, None, Some(id));
                *followed = None;
                ed.tree_pick = None;
                ed.tool = Tool::Select;
                if double {
                    ed.frame_floor(id);
                }
            }
            Item::Opening(id) => {
                ed.select_opening(Some(id));
                *followed = None;
                ed.tree_pick = None;
                ed.tool = Tool::Select;
                if double {
                    ed.frame_opening(id);
                }
            }
            Item::Cut(id) => {
                ed.select_cut(Some(id));
                *followed = None;
                ed.tree_pick = None;
                ed.tool = Tool::Select;
                if double {
                    ed.frame_cut(id);
                }
            }
            Item::Terrain => {
                ed.tool = Tool::Terrain;
                ed.tree_pick = Some(Item::Terrain);
                ed.select(None, None, None);
                *followed = None;
            }
            item => {
                if !ed.tree_closed.remove(&item) {
                    ed.tree_closed.insert(item);
                }
                *opened += 1;
                ed.tree_pick = Some(item);
                ed.select(None, None, None);
                *followed = None;
            }
        }
        ed.relight();
    }
    rebuild(ed, &mut built, *opened);

    // the wheel
    let most = ed.tree.len().saturating_sub(fits);
    if ed.tree_wheel != 0.0 {
        ed.tree_scroll = (ed.tree_scroll as f32 - ed.tree_wheel * 3.0).max(0.0) as usize;
        ed.tree_wheel = 0.0;
    }
    ed.tree_scroll = ed.tree_scroll.min(most);

    // what lights up in the views: the line pointed at, or else the folder picked
    let pointed = rows.iter().find(|r| *r.1 != Interaction::None).and_then(|r| ed.tree.get(ed.tree_scroll + r.0 .0)).map(|l| l.item);
    let mut lit = pointed.or(ed.tree_pick).map_or(vec![], |item| walls_of(ed, item));
    lit.sort_unstable();
    if lit != ed.tree_lit {
        ed.tree_lit = lit;
        ed.relight();
    }

    // the rows on screen
    let picked = |item: Item| match item {
        Item::Wall(id) => ed.selected == Some(id),
        Item::Lamp(id) => ed.lamp == Some(id),
        Item::Floor(id) => ed.floor == Some(id),
        Item::Opening(id) => ed.opening == Some(id),
        Item::Cut(id) => ed.cut == Some(id),
        other => ed.tree_pick == Some(other),
    };
    shown.resize(TREE_ROWS, String::new());
    let mut changed = vec![false; TREE_ROWS];
    for (row, interaction, mut node, mut background) in &mut rows {
        let line = (row.0 < fits).then(|| ed.tree.get(ed.tree_scroll + row.0)).flatten();
        let color = match line {
            Some(l) if picked(l.item) => ACCENT,
            Some(_) if *interaction != Interaction::None => HOVER,
            _ => Color::NONE,
        };
        if background.0 != color {
            background.0 = color;
        }
        let state = |l: &TreeLine| group_in(ed, l.item).map(|g| (ed.shows(g), ed.picks(g)));
        let look = line.map_or(String::new(), |l| format!("{:?} {} {:?}", l, picked(l.item), state(l)));
        if shown[row.0] != look {
            shown[row.0] = look;
            changed[row.0] = true;
            node.display = if line.is_some() { Display::Flex } else { Display::None };
            if let Some(l) = line {
                node.padding.left = Val::Px(PAD_X + l.depth as f32 * INDENT);
            }
        }
    }
    if !changed.contains(&true) {
        return;
    }
    for (part, mut text, mut font, mut color) in &mut texts {
        let slot = match part {
            TreeText::Chevron(i) | TreeText::Icon(i) | TreeText::Label(i) | TreeText::Detail(i) | TreeText::Eye(i) | TreeText::Lock(i) => *i,
        };
        if !changed[slot] {
            continue;
        }
        let Some(line) = ed.tree.get(ed.tree_scroll + slot) else { continue };
        let on = picked(line.item);
        // what's in a hidden group is dimmed
        let group = group_in(ed, line.item);
        let out_of_sight = group.is_some_and(|g| !ed.shows(g));
        let ink = if on { Color::WHITE } else if out_of_sight { TEXT_DIM } else { TEXT };
        let (words, ink) = match part {
            TreeText::Chevron(_) => (
                match line.open {
                    Some(true) => icon::CHEVRON_DOWN.to_string(),
                    Some(false) => icon::CHEVRON_RIGHT.to_string(),
                    None => String::new(),
                },
                if on { Color::WHITE } else { TEXT_DIM },
            ),
            TreeText::Icon(_) => {
                let (regular, filled) = match line.item {
                    Item::Level => icon::DOCUMENT,
                    Item::Part(_) if line.open == Some(true) => icon::FOLDER_OPEN,
                    Item::Part(_) | Item::Walls | Item::Lamps | Item::Floors | Item::Ceilings | Item::Openings if line.open == Some(true) => icon::FOLDER_OPEN,
                    Item::Part(_) | Item::Walls | Item::Lamps | Item::Floors | Item::Ceilings | Item::Openings => icon::FOLDER,
                    Item::Wall(_) | Item::Opening(_) | Item::Cut(_) => icon::CUBE,
                    Item::Lamp(_) => icon::LIGHTBULB,
                    Item::Floor(_) | Item::Terrain => icon::LAYER,
                };
                *font = fonts.icon(on);
                ((if on { filled } else { regular }).to_string(), ink)
            }
            TreeText::Label(_) => (line.label.clone(), ink),
            TreeText::Detail(_) => (line.detail.clone(), if on { Color::WHITE } else { TEXT_DIM }),
            // only a group's own folder has them
            TreeText::Eye(_) => match group_of(line.item) {
                Some(g) if ed.shows(g) => (icon::EYE.to_string(), if on { Color::WHITE } else { TEXT }),
                Some(_) => (icon::EYE_OFF.to_string(), if on { Color::WHITE } else { TEXT_DIM }),
                None => (String::new(), TEXT),
            },
            TreeText::Lock(_) => match group_of(line.item) {
                Some(g) if ed.doc.locked.contains(&g) => (icon::LOCK_CLOSED.to_string(), if on { Color::WHITE } else { TEXT }),
                Some(_) => (icon::LOCK_OPEN.to_string(), if on { Color::WHITE } else { TEXT_DIM }),
                None => (String::new(), TEXT),
            },
        };
        if text.0 != words {
            text.0 = words;
        }
        color.0 = ink;
    }
}

/// Where a unit cube goes to stand where a box is.
fn box_transform(b: &WallBox) -> Transform {
    Transform {
        translation: Vec3::new(b.center[0] as f32, b.center[1] as f32, b.center[2] as f32),
        rotation: Quat::from_rotation_y((b.yaw as f32).to_radians()),
        scale: Vec3::new(b.size[0] as f32, b.size[1] as f32, b.size[2] as f32),
    }
}

/// How a texture lies on a wall: its tile size, whether it's fitted, and its hotspots.
#[derive(Clone, PartialEq, Debug)]
struct Layout {
    tile: f64,
    fit: bool,
    spots: Vec<texture::Hotspot>,
}

/// Boxes joined into one mesh where they stand, a texture laid out on each the way it would be on
/// the whole wall.
fn boxes_mesh(boxes: &[WallBox], layout: Option<&Layout>) -> Mesh {
    let mut out: Option<Mesh> = None;
    for b in boxes {
        let mut cube: Mesh = Cuboid::new(1.0, 1.0, 1.0).into();
        if let Some(l) = layout {
            set_box_uvs(&mut cube, b, l.tile, l.fit, &l.spots);
        }
        let cube = cube.transformed_by(box_transform(b));
        match &mut out {
            Some(m) => {
                let _ = m.merge(&cube);
            }
            None => out = Some(cube),
        }
    }
    out.unwrap_or_else(|| Cuboid::new(0.0, 0.0, 0.0).into())
}

/// A wall's own mesh of the pieces round its doors and windows, or of what's left of it round the
/// shapes cut through it.
fn cut_mesh(meshes: &mut Assets<Mesh>, own: &mut Option<Handle<Mesh>>, pieces: &Pieces, b: &WallBox, layout: Option<&Layout>) -> Handle<Mesh> {
    let mut mesh = match &pieces.strips {
        Some(strips) => {
            let (tile, fit, spots) = layout.map_or((DEFAULT_TILE, false, &[][..]), |l| (l.tile, l.fit, &l.spots[..]));
            let at = Transform { scale: Vec3::ONE, ..box_transform(b) };
            cut_wall_mesh(b, strips, tile, fit, spots).transformed_by(at)
        }
        None => boxes_mesh(&pieces.solid, layout),
    };
    if layout.is_some() {
        let _ = mesh.generate_tangents();
    }
    if let Some(h) = own.clone() {
        if let Some(mut m) = meshes.get_mut(&h) {
            *m = mesh;
            return h;
        }
    }
    let h = meshes.add(mesh);
    *own = Some(h.clone());
    h
}

/// A wall's windows' glass, made, changed or taken away to match `panes`. Glass casts no shadow,
/// so the sun comes through.
fn show_glass(commands: &mut Commands, meshes: &mut Assets<Mesh>, look: &Look, had: Option<Entity>, panes: &[WallBox]) -> Option<Entity> {
    if let Some(e) = had {
        commands.entity(e).despawn();
    }
    if panes.is_empty() {
        return None;
    }
    let mesh = meshes.add(boxes_mesh(panes, None));
    Some(commands.spawn((Mesh3d(mesh), MeshMaterial3d(look.glass.clone()), Transform::IDENTITY, bevy::light::NotShadowCaster, GlassMark)).id())
}

/// A wall's own cube with its texture laid out on it.
fn laid_out(meshes: &mut Assets<Mesh>, own: &mut Option<Handle<Mesh>>, b: &WallBox, l: &Layout) -> Handle<Mesh> {
    let handle = own.get_or_insert_with(|| meshes.add(Cuboid::new(1.0, 1.0, 1.0)));
    if let Some(mut mesh) = meshes.get_mut(&*handle) {
        set_box_uvs(&mut mesh, b, l.tile, l.fit, &l.spots);
        // which way across the surface the texture runs, for a drawn texture's maps
        let _ = mesh.generate_tangents();
    }
    handle.clone()
}

/// What's on screen for a wall.
struct Shown {
    entity: Entity,
    at: WallBox,
    /// how the texture lies on it, if it has one
    layout: Option<Layout>,
    material: Handle<StandardMaterial>,
    /// its own cube, if it has a texture
    mesh: Option<Handle<Mesh>>,
    /// what it's showing, to tell at a glance that nothing has changed
    look: u8,
    surface: Option<Surface>,
    finish: Finish,
    /// which pictures had arrived when it was last looked at
    version: u64,
    /// what's left of it round its doors and windows, and its windows' glass
    pieces: Pieces,
    glass: Option<Entity>,
}

/// The hotspot panel: dragging on the texture marks a hotspot, clicking one picks it (Delete takes
/// it away). Hotspots snap to a grid across the picture unless snapping is off or Alt is held,
/// and they're written beside the picture as soon as they change, so the walls behind the panel
/// show them straight away.
#[allow(clippy::too_many_arguments)]
fn mark_hotspots(
    mut ed: ResMut<Ed>,
    mut library: ResMut<Library>,
    images: Res<Assets<Image>>,
    buttons: Res<ButtonInput<MouseButton>>,
    input: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut panel: Query<&mut Node, With<HotspotPanel>>,
    mut picture: Query<(&ComputedNode, &UiGlobalTransform, &mut ImageNode, &mut Node), (With<HotspotPicture>, Without<HotspotPanel>)>,
    mut boxes: Query<(&HotspotBox, &mut Node, &mut BorderColor), (Without<HotspotPicture>, Without<HotspotPanel>)>,
    mut title: Query<&mut Text, With<HotspotTitle>>,
) {
    let ed = &mut *ed;
    let (Ok(mut panel), Ok((node, at, mut image, mut picture_node)), Ok(window)) = (panel.single_mut(), picture.single_mut(), windows.single()) else { return };
    let Some(m) = &mut ed.marking else {
        panel.display = Display::None;
        return;
    };
    // the picture has to be there to mark it
    let handle = match library.pictures.get(&m.file) {
        Some(Picture::Ready { tiled, .. }) => tiled.clone(),
        _ => {
            panel.display = Display::None;
            return;
        }
    };
    let Some(size) = images.get(&handle).map(|i| i.size()) else { return };
    if m.spots.rects.is_empty() || m.spots.size.contains(&0) {
        m.spots.size = [size.x, size.y];
    }
    if image.image != handle {
        image.image = handle;
    }
    // the panel sits in the view's top left corner, as big as fits in half of it
    let view = view_rect(window);
    let most = Vec2::new(view.width() * 0.5, view.height() - ROW - MARK_PAD * 4.0).max(Vec2::splat(32.0));
    let [w, h] = m.spots.size.map(|x| x.max(1) as f32);
    let scale = (most.x / w).min(most.y / h);
    let shown = Vec2::new(w * scale, h * scale).floor();
    panel.display = Display::Flex;
    panel.left = Val::Px(view.min.x + MARK_PAD);
    panel.top = Val::Px(view.min.y + MARK_PAD);
    if picture_node.width != Val::Px(shown.x) || picture_node.height != Val::Px(shown.y) {
        (picture_node.width, picture_node.height) = (Val::Px(shown.x), Val::Px(shown.y));
    }

    // the pointer on the picture, in its pixels, snapped
    let inverse = node.inverse_scale_factor();
    let area = Rect::from_center_size(at.translation * inverse, node.size() * inverse);
    let pointer = ed.fake_pointer.or(window.cursor_position());
    let inside = pointer.is_some_and(|p| area.contains(p));
    let free = input.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) || !ed.set.grid_snap;
    let pixel = pointer.map(|p| {
        let f = ((p - area.min) / area.size().max(Vec2::ONE)).clamp(Vec2::ZERO, Vec2::ONE);
        [0, 1].map(|i| {
            let (total, at) = (m.spots.size[i], f[i]);
            let step = if free { 1 } else { (total / MARK_STEPS).max(1) };
            let snapped = ((at * total as f32 / step as f32).round() as u32) * step;
            snapped.min(total)
        })
    });
    if let Some(px) = pixel {
        if buttons.just_pressed(MouseButton::Left) && inside {
            m.start = Some(px);
        }
        if m.start.is_some() {
            m.now = px;
        }
    }
    if buttons.just_released(MouseButton::Left) {
        if let Some(start) = m.start.take() {
            let (x0, x1) = (start[0].min(m.now[0]), start[0].max(m.now[0]));
            let (y0, y1) = (start[1].min(m.now[1]), start[1].max(m.now[1]));
            if x1 > x0 && y1 > y0 {
                if m.spots.rects.len() < MAX_HOTSPOTS {
                    m.spots.rects.push([x0, y0, x1 - x0, y1 - y0]);
                    m.picked = Some(m.spots.rects.len() - 1);
                    m.unsaved = true;
                }
            } else {
                // a click picks the smallest hotspot under it
                let p = m.now;
                m.picked = m.spots.rects.iter().enumerate().filter(|(_, r)| p[0] >= r[0] && p[0] <= r[0] + r[2] && p[1] >= r[1] && p[1] <= r[1] + r[3]).min_by_key(|(_, r)| r[2] as u64 * r[3] as u64).map(|x| x.0);
            }
        }
    }

    // written beside the picture, and the walls laid out again
    if m.unsaved {
        m.unsaved = false;
        let picture = texture::full_path(&ed.path, &m.file);
        ed.message = match texture::write_hotspots(&picture, &m.spots) {
            Ok(()) => format!("{} hotspots on {}", m.spots.rects.len(), texture::short_name(&m.file)),
            Err(why) => format!("Couldn't keep the hotspots: {}", why),
        };
        library.spots.remove(&m.file);
        ed.rev += 1;
        ed.shape_rev += 1;
        ed.moved = None;
    }

    let Some(m) = &ed.marking else { return };
    if let Ok(mut t) = title.single_mut() {
        let words = format!("Hotspots: {}", texture::short_name(&m.file));
        if t.0 != words {
            t.0 = words;
        }
    }
    let place = |r: [u32; 4], node: &mut Node| {
        let pct = |a: u32, total: u32| Val::Percent(a as f32 * 100.0 / total.max(1) as f32);
        (node.left, node.top, node.width, node.height) = (pct(r[0], m.spots.size[0]), pct(r[1], m.spots.size[1]), pct(r[2], m.spots.size[0]), pct(r[3], m.spots.size[1]));
        node.display = Display::Flex;
    };
    for (which, mut node, mut border) in &mut boxes {
        match which.0 {
            Some(i) => match m.spots.rects.get(i) {
                Some(r) => {
                    place(*r, &mut node);
                    let color = if m.picked == Some(i) { PICKED } else { SNAP_WALL };
                    if border.top != color {
                        *border = BorderColor::all(color);
                    }
                }
                None => node.display = Display::None,
            },
            None => match m.start {
                Some(s) => place([s[0].min(m.now[0]), s[1].min(m.now[1]), s[0].abs_diff(m.now[0]), s[1].abs_diff(m.now[1])], &mut node),
                None => node.display = Display::None,
            },
        }
    }
}

/// Brings the 3D walls in line with the document, touching only what changed. Swapping one
/// texture for another only swaps the material; the wall's shape is left alone.
#[allow(clippy::too_many_arguments)]
fn sync_walls(
    mut ed: ResMut<Ed>,
    look: Res<Look>,
    mut library: ResMut<Library>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut made: Local<HashMap<u64, Shown>>,
    mut lit: Local<Vec<u64>>,
    mut seen: Local<(u64, u64)>,
    mut walls: Query<(&mut Transform, &mut MeshMaterial3d<StandardMaterial>, &mut Mesh3d), With<WallMark>>,
    mut finished: Local<HashMap<(AssetId<StandardMaterial>, [i64; 5]), Handle<StandardMaterial>>>,
) {
    if seen.0 == ed.rev {
        return;
    }
    let ed = &mut *ed;
    let reshaped = seen.1 != ed.shape_rev;
    *seen = (ed.rev, ed.shape_rev);
    let following = ed.following();
    let lit_now: Vec<u64> = ed.selected.iter().chain(&ed.hover).chain(&following).chain(&ed.preview).chain(&ed.tree_lit).copied().collect();
    // when only the lighting changed, only the walls it changed on need looking at
    let mut to_check: Vec<u64> = lit_now.iter().chain(lit.iter()).copied().collect();
    match ed.moved.replace((vec![], vec![])) {
        _ if !reshaped => {}
        // a drag only reshapes the walls at the corners it moved, and their neighbours, whose
        // ends may now reach into the corner or not
        Some((corners, walls)) => {
            let near = ed.doc.reshaped_by(&corners, &walls);
            for id in &near {
                match ed.doc.wall_box(*id) {
                    Some(b) => ed.boxes.insert(*id, b),
                    None => ed.boxes.remove(id),
                };
            }
            to_check.extend(near);
        }
        None => {
            ed.boxes = ed.doc.boxes();
            made.retain(|id, shown| {
                let keep = ed.doc.walls.contains_key(id);
                if !keep {
                    commands.entity(shown.entity).despawn();
                    if let Some(g) = shown.glass {
                        commands.entity(g).despawn();
                    }
                }
                keep
            });
            to_check = ed.doc.walls.keys().copied().collect();
        }
    }
    *lit = lit_now;
    let held = match ed.drag {
        Drag::Texture { index } => ed.library.get(index),
        _ => None,
    };
    for id in &to_check {
        let (Some(wall), Some(b)) = (ed.doc.walls.get(id), ed.boxes.get(id).copied()) else { continue };
        let previewed = ed.preview.binary_search(id).is_ok();
        let look_now: u8 = if ed.selected == Some(*id) && !previewed {
            2
        } else if ed.hover == Some(*id) || following.contains(id) || previewed || ed.tree_lit.binary_search(id).is_ok() {
            1
        } else {
            0
        };
        // a texture being held shows on the walls it would land on, before it's let go
        let held_here = held.filter(|_| previewed).map(|file| {
            let (tile, fit) = wall.surface.as_ref().map_or((DEFAULT_TILE, false), |s| (s.tile, s.fit));
            Surface { file: file.clone(), tile, fit }
        });
        let surface = held_here.as_ref().or(wall.surface.as_ref());
        let pieces = ed.doc.pieces(*id, &b);
        // a wall with doors or windows is drawn as the pieces round them, all in one mesh
        let cut = pieces.solid.len() != 1 || !pieces.glass.is_empty() || pieces.strips.is_some();
        let layout = surface.map(|s| Layout { tile: s.tile, fit: s.fit, spots: library.hotspots(&ed.path, &s.file) });
        if let Some(shown) = made.get(id) {
            if shown.at == b && shown.pieces == pieces && shown.look == look_now && shown.version == library.version && shown.surface.as_ref() == surface && shown.finish == wall.finish && shown.layout == layout {
                continue;
            }
        }
        let plain = [&look.wall, &look.lit, &look.picked][look_now as usize];
        let material = surface.and_then(|s| library.material(&mut images, &mut mats, &ed.path, s, look_now)).unwrap_or_else(|| plain.clone());
        // a wall with its own finish gets the material changed to match
        let material = with_finish(&mut mats, &mut finished, material, &wall.finish, look_now);
        let at = if cut { Transform::IDENTITY } else { box_transform(&b) };
        match made.get_mut(id) {
            Some(shown) => {
                let Ok((mut tf, mut m, mut mesh)) = walls.get_mut(shown.entity) else { continue };
                if shown.at != b || shown.layout != layout || shown.pieces != pieces {
                    *tf = at;
                    mesh.0 = match &layout {
                        _ if cut => cut_mesh(&mut meshes, &mut shown.mesh, &pieces, &b, layout.as_ref()),
                        Some(l) => {
                            // a wall that had openings had its own mesh of their shape
                            if shown.pieces.solid.len() != 1 || !shown.pieces.glass.is_empty() || shown.pieces.strips.is_some() {
                                shown.mesh = None;
                            }
                            laid_out(&mut meshes, &mut shown.mesh, &b, l)
                        }
                        None => {
                            shown.mesh = None;
                            look.cube.clone()
                        }
                    };
                    shown.glass = show_glass(&mut commands, &mut meshes, &look, shown.glass, &pieces.glass);
                    shown.at = b;
                    shown.layout = layout;
                    shown.pieces = pieces.clone();
                }
                if shown.material != material {
                    m.0 = material.clone();
                    shown.material = material;
                }
                shown.look = look_now;
                shown.finish = wall.finish.clone();
                shown.surface = surface.cloned();
                shown.version = library.version;
            }
            None => {
                let mut own = None;
                let mesh = match &layout {
                    _ if cut => cut_mesh(&mut meshes, &mut own, &pieces, &b, layout.as_ref()),
                    Some(l) => laid_out(&mut meshes, &mut own, &b, l),
                    None => look.cube.clone(),
                };
                let entity = commands.spawn((Mesh3d(mesh), MeshMaterial3d(material.clone()), at, WallMark)).id();
                let glass = show_glass(&mut commands, &mut meshes, &look, None, &pieces.glass);
                made.insert(*id, Shown { entity, at: b, layout, material, mesh: own, look: look_now, surface: surface.cloned(), finish: wall.finish.clone(), version: library.version, pieces, glass });
            }
        }
    }
}

/// Marks a window's glass.
#[derive(Component)]
struct GlassMark;

/// Walls and their glass go out of sight with their group.
fn show_walls(ed: Res<Ed>, mut parts: Query<&mut Visibility, Or<(With<WallMark>, With<GlassMark>)>>) {
    let want = if ed.shows(Group::Walls) { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut parts {
        v.set_if_neq(want);
    }
}

/// Points the one camera. This is the whole flip between 2D and 3D.
fn apply_view(
    ed: Res<Ed>,
    mut cams: Query<(Entity, &mut Camera, &mut Transform, &mut Projection), With<Camera3d>>,
    mut suns: Query<&mut DirectionalLight>,
    mut shown: Local<Option<(View, f32)>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut commands: Commands,
    mut on_ball: Local<bool>,
) {
    let Ok((cam_id, mut cam, mut tf, mut projection)) = cams.single_mut() else { return };
    // while the texture drawer is open the camera looks at its ball, and only at that, framed
    // in the ball's corner of the drawer
    if let (Some(ball), true, Ok(window)) = (ed.ball_rect, ed.drawing, windows.single()) {
        let scale = window.scale_factor();
        let sub = SubCameraView {
            full_size: (ball.size() * scale).as_uvec2().max(UVec2::ONE),
            offset: -ball.min * scale,
            size: UVec2::new(window.physical_width(), window.physical_height()).max(UVec2::ONE),
        };
        if cam.sub_camera_view != Some(sub) {
            cam.sub_camera_view = Some(sub);
        }
        // or at the model, from wherever the modeler has turned it to
        *tf = match ed.clay_cam.filter(|_| ed.modeling) {
            Some(at) => at,
            None => Transform::from_translation(drawer::BALL_AT + Vec3::new(0.0, 0.0, 3.4)).looking_at(drawer::BALL_AT, Vec3::Y),
        };
        if !*on_ball {
            *on_ball = true;
            *shown = None;
            *projection = Projection::Perspective(PerspectiveProjection { near: 0.01, ..default() });
            commands.entity(cam_id).try_insert(RenderLayers::layer(if ed.modeling { modeler::CLAY_LAYER } else { drawer::BALL_LAYER }));
            commands.entity(cam_id).remove::<crate::render::Plain>();
        }
        return;
    }
    if std::mem::take(&mut *on_ball) {
        commands.entity(cam_id).remove::<RenderLayers>();
    }
    if let Ok(window) = windows.single() {
        let scale = window.scale_factor();
        // the picture is laid out as if the gap between the panels were all there is, then drawn
        // across the whole window, so the level is centered in the gap
        let view = view_rect(window);
        let sub = SubCameraView {
            full_size: (view.size() * scale).as_uvec2().max(UVec2::ONE),
            offset: -view.min * scale,
            size: UVec2::new(window.physical_width(), window.physical_height()).max(UVec2::ONE),
        };
        if cam.sub_camera_view != Some(sub) {
            cam.sub_camera_view = Some(sub);
        }
    }
    *tf = match ed.view {
        View::Top => Transform::from_xyz(ed.top_center.x, 200.0, ed.top_center.y).looking_at(Vec3::new(ed.top_center.x, 0.0, ed.top_center.y), Vec3::NEG_Z),
        View::Walk => Transform { translation: ed.eye, rotation: Quat::from_euler(EulerRot::YXZ, ed.yaw, ed.pitch, 0.0), ..default() },
    };
    if *shown == Some((ed.view, ed.top_zoom)) {
        return;
    }
    *shown = Some((ed.view, ed.top_zoom));
    *projection = match ed.view {
        View::Top => Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical { viewport_height: ed.top_zoom },
            // the camera is 200 m up; a near plane above zero keeps Bevy's sorting of lamps sound
            near: 1.0,
            far: 400.0,
            ..OrthographicProjection::default_3d()
        }),
        View::Walk => Projection::Perspective(PerspectiveProjection::default()),
    };
    for mut sun in &mut suns {
        sun.shadow_maps_enabled = ed.view == View::Walk;
    }
    // the plan is for drawing: crisp lines, no lighting effects
    match ed.view {
        View::Top => commands.entity(cam_id).try_insert(crate::render::Plain),
        View::Walk => commands.entity(cam_id).remove::<crate::render::Plain>(),
    };
}

/// A lamp's mark: a small circle with rays, flat on the ground or facing every way.
fn lamp_mark(g: &mut Gizmos<Overlay>, at: Vec3, r: f32, flat: bool, color: Color) {
    const SIDES: usize = 16;
    let around = |i: usize, radius: f32, up: bool| {
        let a = i as f32 / SIDES as f32 * std::f32::consts::TAU;
        if up {
            at + Vec3::new(a.cos() * radius, a.sin() * radius, 0.0)
        } else {
            at + Vec3::new(a.cos() * radius, 0.0, a.sin() * radius)
        }
    };
    let planes: &[bool] = if flat { &[false] } else { &[false, true] };
    for &up in planes {
        for i in 0..SIDES {
            g.line(around(i, r, up), around(i + 1, r, up), color);
        }
        for i in (0..SIDES).step_by(2) {
            g.line(around(i, r * 1.35, up), around(i, r * 1.8, up), color);
        }
    }
}

/// A thin circle on the ground.
fn ring(g: &mut Gizmos<Thin>, at: Vec3, r: f32, color: Color) {
    const SIDES: usize = 64;
    let around = |i: usize| {
        let a = i as f32 / SIDES as f32 * std::f32::consts::TAU;
        at + Vec3::new(a.cos() * r, 0.0, a.sin() * r)
    };
    for i in 0..SIDES {
        g.line(around(i), around(i + 1), color);
    }
}

fn mark(g: &mut Gizmos<Overlay>, at: Vec3, r: f32, color: Color) {
    let (x, z) = (Vec3::X * r, Vec3::Z * r);
    for (a, b) in [(x, z), (z, -x), (-x, -z), (-z, x)] {
        g.line(at + a, at + b, color);
    }
}

/// A solid-looking cone: from close up, enough lines are as good as a surface.
fn cone(g: &mut Gizmos<Overlay>, tip: Vec3, dir: Vec3, length: f32, radius: f32, color: Color) {
    let (u, v) = dir.any_orthonormal_pair();
    const LINES: usize = 40;
    for i in 0..LINES {
        let (sin, cos) = (i as f32 / LINES as f32 * std::f32::consts::TAU).sin_cos();
        g.line(tip - dir * length + (u * cos + v * sin) * radius, tip, color);
    }
}

/// A filled square, the same way.
fn square(g: &mut Gizmos<Overlay>, at: Vec3, u: Vec3, v: Vec3, half: f32, color: Color) {
    const LINES: i32 = 8;
    for i in -LINES..=LINES {
        let across = v * half * i as f32 / LINES as f32;
        g.line(at - u * half + across, at + u * half + across, color);
    }
}

/// The wall gizmo: arrows, small squares for moving on two axes, and the ring for turning.
/// While a piece is held, only that piece shows, so it's clear what's changing.
fn draw_gizmo(g: &mut Gizmos<Overlay>, thin: &mut Gizmos<Thin>, center: Vec3, size: f32, eye: Vec3, hot: Option<Part>, held: bool) {
    let shown = |part: Part| !held || hot == Some(part);
    let tint = |part: Part| if hot == Some(part) { ACTIVE } else { part.color() };
    let to_eye = (eye - center).normalize_or_zero();
    for part in [Part::X, Part::Y, Part::Z].into_iter().filter(|p| shown(*p)) {
        let (dir, color) = (part.mask(), tint(part));
        let tip = center + dir * size * ARROW_LENGTH;
        g.line(center, tip - dir * size * CONE_LENGTH, color);
        cone(g, tip, dir, size * CONE_LENGTH, size * CONE_RADIUS, color);
    }
    for (part, u, v) in [(Part::PlaneXZ, Vec3::X, Vec3::Z), (Part::PlaneXY, Vec3::X, Vec3::Y), (Part::PlaneZY, Vec3::Z, Vec3::Y)] {
        if shown(part) {
            square(g, plane_center(part, center, size), u, v, size * PLANE_HALF, tint(part));
        }
    }
    if shown(Part::Turn) {
        const STEPS: usize = 96;
        let color = tint(Part::Turn);
        for i in 0..STEPS {
            let angle = |n: usize| n as f32 / STEPS as f32 * std::f32::consts::TAU;
            let (a, b) = (ring_point(center, size, angle(i)), ring_point(center, size, angle(i + 1)));
            // the half of the ring behind the sphere fades away
            if (a - center).dot(to_eye) >= 0.0 {
                g.line(a, b, color);
            } else {
                thin.line(a, b, color.with_alpha(0.3));
            }
        }
    }
    if !held {
        let (u, v) = to_eye.any_orthonormal_pair();
        const STEPS: usize = 64;
        for i in 0..STEPS {
            let point = |n: usize| {
                let (sin, cos) = (n as f32 / STEPS as f32 * std::f32::consts::TAU).sin_cos();
                center + (u * cos + v * sin) * RING_RADIUS * size
            };
            thin.line(point(i), point(i + 1), Color::WHITE.with_alpha(0.35));
        }
    }
}

fn draw(ed: Res<Ed>, mut grid: Gizmos, mut top: Gizmos<Overlay>, mut thin: Gizmos<Thin>, windows: Query<&Window, With<PrimaryWindow>>) {
    let at = |p: P| Vec3::new(p[0] as f32, 0.01, p[1] as f32);
    let size = if ed.view == View::Top { ed.top_zoom * 0.006 } else { 0.08 };
    // lamps: a sun-like mark where they are, on the ground in 2D and in the air in 3D, with how
    // far a selected one reaches
    // a locked group is drawn faded; one out of sight isn't drawn
    let faded = |g: Group, c: Color| if ed.doc.locked.contains(&g) { c.with_alpha(0.4) } else { c };
    for (id, l) in ed.doc.lamps.iter().filter(|_| ed.shows(Group::Lamps)) {
        let color = if ed.lamp == Some(*id) {
            PICKED
        } else if ed.lamp_hover == Some(*id) {
            HOVERED_LINE
        } else {
            faded(Group::Lamps, LAMP_COLOR)
        };
        let ground = Vec3::new(l.at[0] as f32, 0.02, l.at[2] as f32);
        let center = if ed.view == View::Top { ground } else { Vec3::new(l.at[0] as f32, l.at[1] as f32, l.at[2] as f32) };
        let r = if ed.view == View::Top { size * 3.0 } else { 0.15 };
        lamp_mark(&mut top, center, r, ed.view == View::Top, color);
        if ed.view == View::Walk {
            thin.line(center, ground, color.with_alpha(0.5));
        }
        if ed.lamp == Some(*id) {
            ring(&mut thin, ground, l.range as f32, color.with_alpha(0.35));
        }
    }
    if ed.view == View::Top {
        let Ok(window) = windows.single() else { return };
        let view = view_rect(window);
        let center = ed.top_center;
        let reach = ed.top_zoom * view.width() / view.height() / 2.0 + 2.0;
        if ed.set.show_grid {
            // far out, the one-meter lines would only be noise
            let every = if reach > 70.0 { 5 } else { 1 };
            let (cx, cz, r) = (center.x.round() as i32, center.y.round() as i32, reach.ceil() as i32);
            let tone = |i: i32| if i % 5 == 0 { Color::srgb(0.25, 0.25, 0.28) } else { Color::srgb(0.16, 0.16, 0.18) };
            for i in (-r..=r).filter(|i| (cx + i) % every == 0) {
                let x = (cx + i) as f32;
                grid.line(Vec3::new(x, 0.0, center.y - reach), Vec3::new(x, 0.0, center.y + reach), tone(cx + i));
            }
            for i in (-r..=r).filter(|i| (cz + i) % every == 0) {
                let z = (cz + i) as f32;
                grid.line(Vec3::new(center.x - reach, 0.0, z), Vec3::new(center.x + reach, 0.0, z), tone(cz + i));
            }
        }
        let following = ed.following();
        for id in ed.doc.walls.keys().filter(|_| ed.shows(Group::Walls)) {
            if let Some((a, b)) = ed.doc.ends(*id) {
                let color = if ed.selected == Some(*id) {
                    PICKED
                } else if following.contains(id) || ed.preview.binary_search(id).is_ok() {
                    SNAP_WALL
                } else if ed.hover == Some(*id) || ed.tree_lit.binary_search(id).is_ok() {
                    HOVERED_LINE
                } else {
                    // tinted by its texture, so a textured plan can be read at a glance
                    let texture = ed.doc.walls[id].surface.as_ref().and_then(|s| ed.average.get(&s.file));
                    faded(Group::Walls, texture.map_or(WALL_LINE, |c| Color::srgb(0.35 + c[0] * 0.65, 0.35 + c[1] * 0.65, 0.35 + c[2] * 0.65)))
                };
                // broken where its doors and windows are, which draw themselves
                let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
                let along = |x: f64| [a[0] + (b[0] - a[0]) * x / len, a[1] + (b[1] - a[1]) * x / len];
                let mut from = 0.0;
                for o in ed.doc.openings_in(*id).iter().filter_map(|o| ed.doc.openings.get(o)) {
                    let (start, end) = ((o.along - o.width / 2.0).clamp(0.0, len), (o.along + o.width / 2.0).clamp(0.0, len));
                    if start > from {
                        top.line(at(along(from)), at(along(start)), color);
                    }
                    from = from.max(end);
                }
                if from < len {
                    top.line(at(along(from)), at(b), color);
                }
            }
        }
        // doors and windows across their walls' lines: a door as a gap with its edges marked, a
        // window as a pane between them
        for (id, o) in ed.doc.openings.iter().filter(|_| ed.shows(Group::Openings) && ed.shows(Group::Walls)) {
            let (Some((mid, d)), Some(w)) = (ed.doc.opening_at(*id), ed.doc.walls.get(&o.wall)) else { continue };
            let color = if ed.opening == Some(*id) {
                PICKED
            } else if ed.opening_hover == Some(*id) {
                HOVERED_LINE
            } else if o.kind == OpeningKind::Door {
                faded(Group::Openings, DOOR_COLOR)
            } else {
                faded(Group::Openings, WINDOW_COLOR)
            };
            // the marks across its ends stay big enough to see however far out the view is
            let (h, t) = (o.width / 2.0, (w.thickness / 2.0).max(size as f64 * 2.5));
            let p = |along: f64, side: f64| at([mid[0] + d[0] * along - d[1] * side, mid[1] + d[1] * along + d[0] * side]);
            for end in [-h, h] {
                top.line(p(end, -t), p(end, t), color);
            }
            top.line(p(-h, 0.0), p(h, 0.0), color);
            // a door shows which way it swings, the way plans draw them
            if o.kind == OpeningKind::Door {
                let r = o.width;
                let arc = |i: usize| {
                    let a = i as f64 / 12.0 * std::f64::consts::FRAC_PI_2;
                    p(-h + r * a.cos(), r * a.sin())
                };
                for i in 0..12 {
                    thin.line(arc(i), arc(i + 1), color.with_alpha(0.7));
                }
                thin.line(p(-h, 0.0), p(-h, r), color.with_alpha(0.7));
            }
        }
        for p in ed.doc.verts.values().filter(|_| ed.shows(Group::Walls)) {
            mark(&mut top, at(*p), size, faded(Group::Walls, WALL_LINE));
        }
        if !ed.dragging() {
            for issue in &ed.issues {
                mark(&mut top, at(issue.at), size * 2.0, PROBLEM);
            }
        }
    }

    // cut shapes in the plan: across their wall where they reach along it
    if ed.view == View::Top && ed.shows(Group::Openings) && ed.shows(Group::Walls) {
        for (id, c) in &ed.doc.cuts {
            let (Some(w), Some(_)) = (ed.doc.walls.get(&c.wall), ed.boxes.get(&c.wall)) else { continue };
            let color = if ed.cut == Some(*id) { PICKED } else { faded(Group::Openings, CUT_COLOR) };
            let (lo, hi) = bounds_of(&c.points);
            let (lo, hi) = (lo[0].max(0.0), hi[0].min(ed.doc.length(c.wall)));
            let t = (w.thickness / 2.0).max(size as f64 * 2.5);
            let spot = |along: f64, side: f64| wall_spot(&ed, c.wall, along, 0.0, side).map(|p| Vec3::new(p.x, 0.012, p.z));
            for (a, b) in [(spot(lo, -t), spot(lo, t)), (spot(hi, -t), spot(hi, t)), (spot(lo, 0.0), spot(hi, 0.0))] {
                if let (Some(a), Some(b)) = (a, b) {
                    top.line(a, b, color);
                }
            }
        }
    }

    // in 3D: the knife's outline as it's drawn, the shape a click would cut, and the cuts picked
    // or pointed at, outlined on both faces of their walls
    if ed.view == View::Walk && ed.tool == Tool::Knife {
        let k = &ed.knife;
        for w in k.points.windows(2) {
            top.line(w[0].0, w[1].0, CUT_COLOR);
        }
        if let Some(last) = k.points.last() {
            if let (KnifeMode::Line, Some((aim, _))) = (k.mode, k.aim) {
                top.line(last.0, aim, CUT_COLOR.with_alpha(0.6));
            }
            if k.points.len() >= 3 {
                thin.line(last.0, k.points[0].0, CUT_COLOR.with_alpha(0.4));
            }
        }
        let corner = |g: &mut Gizmos<Overlay>, p: Vec3, wall: u64, color: Color| {
            let along = ed.boxes.get(&wall).map(wall_direction).map_or(Vec3::X, |d| Vec3::new(d[0] as f32, 0.0, d[1] as f32));
            square(g, p, along, Vec3::Y, 0.03, color);
        };
        if k.mode == KnifeMode::Line && k.preset.is_none() {
            for (i, (p, w)) in k.points.iter().enumerate() {
                corner(&mut top, *p, *w, if i == 0 && k.points.len() >= 3 { ACTIVE } else { CUT_COLOR });
            }
            if let Some((p, w)) = k.aim {
                corner(&mut top, p, w, CUT_COLOR.with_alpha(0.6));
            }
        }
        if let (Some(shape), Some((p, wall))) = (k.preset.and_then(|i| k.presets.get(i)), k.aim) {
            if let (Some(at), Some(w)) = (on_wall(&ed, wall, p), ed.doc.walls.get(&wall)) {
                let along = if ed.set.grid_snap { step(at[0], KNIFE_STEP) } else { at[0] };
                let t = w.thickness / 2.0 + 0.005;
                for side in [-t, t] {
                    let outline: Vec<Vec3> = shape.points.iter().filter_map(|q| wall_spot(&ed, wall, along + q[0], q[1], side)).collect();
                    for i in 0..outline.len() {
                        top.line(outline[i], outline[(i + 1) % outline.len()], CUT_COLOR);
                    }
                }
            }
        }
    }
    if ed.view == View::Walk {
        for (id, color) in ed.cut.map(|id| (id, PICKED)).into_iter().chain(ed.cut_hover.filter(|h| Some(*h) != ed.cut).map(|id| (id, HOVERED_LINE))) {
            let Some(c) = ed.doc.cuts.get(&id) else { continue };
            let Some(w) = ed.doc.walls.get(&c.wall) else { continue };
            let t = w.thickness / 2.0 + 0.005;
            for side in [-t, t] {
                let outline: Vec<Vec3> = c.points.iter().filter_map(|q| wall_spot(&ed, c.wall, q[0], q[1], side)).collect();
                for i in 0..outline.len() {
                    top.line(outline[i], outline[(i + 1) % outline.len()], color);
                }
            }
        }
    }

    // in 3D, the door or window picked or pointed at is outlined on both faces of its wall
    if ed.view == View::Walk {
        for (id, color) in ed.opening.map(|id| (id, PICKED)).into_iter().chain(ed.opening_hover.filter(|h| Some(*h) != ed.opening).map(|id| (id, HOVERED_LINE))) {
            let (Some(o), Some((mid, d))) = (ed.doc.openings.get(&id), ed.doc.opening_at(id)) else { continue };
            let Some(w) = ed.doc.walls.get(&o.wall) else { continue };
            let t = w.thickness / 2.0 + 0.005;
            for side in [-t, t] {
                let c = |along: f64, y: f64| Vec3::new((mid[0] + d[0] * along - d[1] * side) as f32, y as f32, (mid[1] + d[1] * along + d[0] * side) as f32);
                let (h, y0, y1) = (o.width / 2.0, o.sill, o.sill + o.height);
                let corners = [c(-h, y0), c(h, y0), c(h, y1), c(-h, y1)];
                for i in 0..4 {
                    top.line(corners[i], corners[(i + 1) % 4], color);
                }
            }
        }
    }

    // what a fix would do, while the pointer is on its button
    if let Some(issue) = ed.previewing.and_then(|i| ed.issues.get(i)) {
        let r = if ed.view == View::Top { size * 3.5 } else { 0.3 };
        mark(&mut top, at(issue.at), r, ACTIVE);
        if let Some(to) = issue.to {
            top.line(at(issue.at), at(to), ACTIVE);
            mark(&mut top, at(to), r * 0.6, ACTIVE);
        }
    }

    for guide in &ed.guides {
        let (from, to) = (at(guide.from), at(guide.to));
        let dir = (to - from).normalize_or_zero();
        thin.line(from - dir * GUIDE_TAIL, to + dir * GUIDE_TAIL, GUIDE);
        if let Some((a, b)) = guide.wall.and_then(|id| ed.doc.ends(id)) {
            top.line(at(a), at(b), GUIDE);
        }
    }

    tiling::draw(&ed, &mut top, &mut thin);
    sculpt::draw(&ed, &mut top);
    if let Drag::FloorBox { start, .. } = ed.drag {
        if let Some(end) = ed.cursor {
            let end = if ed.set.grid_snap { end.map(|x| x.round()) } else { end };
            let c = [start, [end[0], start[1]], end, [start[0], end[1]]];
            for i in 0..4 {
                top.line(at(c[i]), at(c[(i + 1) % 4]), PICKED);
            }
        }
    }
    // the floor picked or pointed at, outlined where its top is
    for (id, color) in ed.floor.map(|id| (id, PICKED)).into_iter().chain(ed.floor_hover.filter(|h| Some(*h) != ed.floor).map(|id| (id, HOVERED_LINE))) {
        let (Some(f), Some(o)) = (ed.doc.floors.get(&id), ed.doc.outline(id)) else { continue };
        let y = if ed.view == View::Top { 0.02 } else { (f.bottom + f.thickness) as f32 + 0.01 };
        let lift = |p: P| Vec3::new(p[0] as f32, y, p[1] as f32);
        for i in 0..o.len() {
            top.line(lift(o[i]), lift(o[(i + 1) % o.len()]), color);
        }
    }
    if ed.floor.is_some() && !matches!(ed.drag, Drag::Vertex { .. }) {
        for (grip, p) in ed.floor.map(|id| corner_grips(&ed.doc, id)).unwrap_or_default() {
            let color = if ed.grip_hover == Some(grip) { ACTIVE } else { PICKED };
            if ed.view == View::Top {
                mark(&mut top, p, ed.top_zoom * 0.012, color);
            } else {
                let (u, v) = (ed.eye - p).normalize_or_zero().any_orthonormal_pair();
                square(&mut top, p, u, v, p.distance(ed.eye) * 0.008, color);
            }
        }
    }

    if let Drag::Draw { start } = ed.drag {
        if let Some(end) = ed.target {
            top.line(at(ed.doc.point_of(start)), at(ed.doc.point_of(end)), PICKED);
        }
    }
    if let Some(t) = ed.target {
        let color = if matches!(t, Snap::Free(_)) { Color::srgb(0.6, 0.65, 0.75) } else if matches!(t, Snap::Vertex(_)) { SNAP_VERTEX } else { SNAP_WALL };
        mark(&mut top, at(ed.doc.point_of(t)), size * 2.5, color);
    }
    if let Some(id) = ed.selected {
        if ed.view == View::Top {
            for (grip, p) in grips(&ed.doc, id) {
                mark(&mut top, p, ed.top_zoom * 0.012, if ed.grip_hover == Some(grip) { ACTIVE } else { PICKED });
            }
            return;
        }
        let (hot, held) = match ed.drag {
            Drag::Part { part, .. } => (Some(part), true),
            Drag::Turn { .. } => (Some(Part::Turn), true),
            Drag::Idle => (ed.part_hover, false),
            _ => (None, true),
        };
        if let Some((center, unit)) = gizmo_at(&ed.doc, id, ed.eye) {
            if hot.is_some() || !held {
                draw_gizmo(&mut top, &mut thin, center, unit, ed.eye, hot, held);
            }
        }
        if !held || hot.is_none() {
            for (grip, p) in grips(&ed.doc, id) {
                let (u, v) = (ed.eye - p).normalize_or_zero().any_orthonormal_pair();
                let color = if ed.grip_hover == Some(grip) { ACTIVE } else { Color::WHITE };
                square(&mut top, p, u, v, p.distance(ed.eye) * 0.008, color);
            }
        }
    }
}

/// What the status bar says the editor is doing.
fn status(ed: &Ed) -> String {
    if !ed.message.is_empty() {
        return ed.message.clone();
    }
    if ed.drawing {
        return ed.draw_status.clone();
    }
    if let Some(s) = tiling::status(ed) {
        return s;
    }
    if let Some(s) = sculpt::status(ed) {
        return s;
    }
    if ed.tool == Tool::Knife && !ed.dragging() {
        let n = ed.knife.points.len();
        return match (ed.knife.preset.and_then(|i| ed.knife.presets.get(i)), ed.knife.mode) {
            (Some(p), _) => format!("Knife - {}", p.name),
            (None, _) if n > 0 && ed.knife.mode == KnifeMode::Lasso => "Cutting".to_string(),
            (None, KnifeMode::Line) if n == 1 => "Cutting - 1 corner".to_string(),
            (None, _) if n > 0 => format!("Cutting - {} corners", n),
            (None, KnifeMode::Lasso) => "Knife - Lasso".to_string(),
            (None, KnifeMode::Line) => "Knife - Line".to_string(),
        };
    }
    let joining = match ed.target {
        Some(Snap::Vertex(_)) => " - joins the corner",
        Some(Snap::OnWall(..)) => " - joins the wall",
        _ => match ed.guides.first().map(|g| g.kind) {
            Some(GuideKind::Parallel) => " - parallel",
            Some(GuideKind::Right) => " - at 90\u{b0}",
            Some(GuideKind::Line) => " - lined up",
            None => "",
        },
    };
    let followers = ed.following().len().saturating_sub(if matches!(ed.drag, Drag::Vertex { .. }) { 1 } else { 0 });
    let following = match followers {
        0 => String::new(),
        1 => " - 1 wall follows".to_string(),
        n => format!(" - {} walls follow", n),
    };
    match ed.drag {
        Drag::Idle => format!("Ready{}", joining),
        Drag::Draw { .. } => format!("Drawing wall{}", joining),
        Drag::Vertex { .. } => format!("Moving corner{}{}", joining, following),
        Drag::Wall { .. } => format!("Moving wall{}{}", joining, following),
        Drag::Part { part: Part::Y, .. } => "Changing height".to_string(),
        Drag::Part { part: Part::PlaneXY | Part::PlaneZY, .. } => format!("Moving wall and changing height{}", following),
        Drag::Part { .. } => format!("Moving wall{}{}", joining, following),
        Drag::Turn { .. } => format!("Turning wall{}", following),
        Drag::Thickness { .. } => "Changing thickness".to_string(),
        Drag::Texture { .. } => match ed.preview.len() {
            0 if ed.floor_hover.is_some() => "Texture this floor".to_string(),
            0 => "Not over a wall".to_string(),
            1 => "Texture this wall".to_string(),
            n => format!("Texture {} walls", n),
        },
        Drag::Lamp { .. } => "Moving lamp".to_string(),
        Drag::FloorBox { ceiling: true, .. } => "Drawing ceiling".to_string(),
        Drag::FloorBox { .. } => "Drawing floor".to_string(),
        // said by the Tiles tool's own status
        Drag::Tiles { .. } | Drag::Sculpt { .. } => String::new(),
        Drag::Opening { id, .. } => match ed.doc.openings.get(&id).map(|o| o.kind) {
            Some(OpeningKind::Door) => "Moving door".to_string(),
            _ => "Moving window".to_string(),
        },
    }
}

/// The number that matters for the drag in progress.
fn measure(ed: &Ed) -> String {
    if ed.drawing {
        return ed.draw_measure.clone();
    }
    if let Some(s) = tiling::measure(ed) {
        return s;
    }
    if let Some(s) = sculpt::measure(ed) {
        return s;
    }
    // the size of the knife's outline, on the wall it was started on
    if let Some((_, wall)) = ed.knife.points.first() {
        let on: Vec<P> = ed.knife.points.iter().chain(&ed.knife.aim.filter(|_| ed.knife.mode == KnifeMode::Line)).filter_map(|(p, _)| on_wall(ed, *wall, *p)).map(|q| [q[0], q[1]]).collect();
        let (lo, hi) = bounds_of(&on);
        return format!("{:.2} x {:.2} m", hi[0] - lo[0], hi[1] - lo[1]);
    }
    let middle = |id: u64| ed.doc.ends(id).map(|(a, b)| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
    let at = |p: P| format!("x {:.2}  z {:.2}", p[0], p[1]);
    let height = |id: u64| ed.doc.walls.get(&id).map_or(0.0, |w| w.height);
    match ed.drag {
        Drag::Draw { start } => ed.target.map_or(String::new(), |end| {
            let (a, b) = (ed.doc.point_of(start), ed.doc.point_of(end));
            format!("{:.2} m", (a[0] - b[0]).hypot(a[1] - b[1]))
        }),
        Drag::Vertex { v, .. } => ed.doc.verts.get(&v).map_or(String::new(), |p| at(*p)),
        Drag::Wall { id, .. } => middle(id).map_or(String::new(), at),
        Drag::Part { id, part: Part::Y, .. } => format!("{:.2} m", height(id)),
        Drag::Part { id, part: Part::PlaneXY | Part::PlaneZY, .. } => format!("{}  height {:.2}", middle(id).map_or(String::new(), at), height(id)),
        Drag::Part { id, .. } => middle(id).map_or(String::new(), at),
        Drag::Turn { degrees, .. } => format!("{:.1}\u{b0}", degrees),
        Drag::Thickness { id } => format!("{:.2} m", ed.doc.walls.get(&id).map_or(0.0, |w| w.thickness)),
        Drag::Tiles { .. } | Drag::Sculpt { .. } => String::new(),
        Drag::Lamp { id, .. } => ed.doc.lamps.get(&id).map_or(String::new(), |l| at([l.at[0], l.at[2]])),
        Drag::FloorBox { start, .. } => ed.cursor.map_or(String::new(), |end| format!("{:.2} x {:.2} m", (end[0] - start[0]).abs(), (end[1] - start[1]).abs())),
        Drag::Opening { id, .. } => ed.doc.openings.get(&id).map_or(String::new(), |o| format!("{:.2} m along", o.along)),
        Drag::Idle | Drag::Texture { .. } => String::new(),
    }
}

fn show_text(
    ed: Res<Ed>,
    mut commands: Commands,
    mut icon: Local<Option<SystemCursorIcon>>,
    mut unsaved: Local<(u64, bool)>,
    mut fields: Query<(&Field, &mut Text)>,
    mut sections: Query<(&Show, &mut Node)>,
    mut controls: Query<(&Btn, &Children, &Interaction, &mut BackgroundColor)>,
    mut labels: Query<&mut TextColor>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
) {
    let wall = ed.selected.and_then(|id| Some((id, ed.doc.walls.get(&id)?, ed.doc.ends(id)?)));
    let point = |p: P| format!("{:.2}, {:.2}", p[0], p[1]);
    for (field, mut text) in &mut fields {
        let value = match (*field, wall) {
            (Field::Length, Some((id, ..))) => format!("{:.2} m", ed.doc.length(id)),
            (Field::Height, Some((_, w, _))) => format!("{:.2} m", w.height),
            (Field::Thickness, Some((_, w, _))) => format!("{:.2} m", w.thickness),
            (Field::Start, Some((.., ends))) => point(ends.0),
            (Field::End, Some((.., ends))) => point(ends.1),
            (Field::Texture, Some((_, w, _))) => match &w.surface {
                Some(s) if ed.broken.contains_key(&s.file) => format!("{} (can't show)", texture::short_name(&s.file)),
                Some(s) => texture::short_name(&s.file),
                None => "None".to_string(),
            },
            (Field::Roughness, Some((_, w, _))) => format!("{:.2}", w.finish.roughness),
            (Field::Metal, Some((_, w, _))) => format!("{:.2}", w.finish.metallic),
            (Field::Roughness | Field::Metal, None) => continue,
            (Field::Tile, Some((_, w, _))) => w.surface.as_ref().map_or(String::new(), |s| format!("{:.2} m", s.tile)),
            (Field::Length | Field::Height | Field::Thickness | Field::Start | Field::End | Field::Texture | Field::Tile, None) => continue,
            (Field::LampAt | Field::LampHeight | Field::Brightness | Field::Range, _) => {
                let Some(l) = ed.lamp.and_then(|id| ed.doc.lamps.get(&id)) else { continue };
                match field {
                    Field::LampAt => point([l.at[0], l.at[2]]),
                    Field::LampHeight => format!("{:.2} m", l.at[1]),
                    Field::Brightness => format!("{:.0} lm", l.brightness),
                    _ => format!("{:.1} m", l.range),
                }
            }
            (Field::FloorKind | Field::FloorHeight | Field::FloorThickness | Field::FloorArea | Field::FloorRoughness | Field::FloorMetal | Field::FloorTexture | Field::FloorTile, _) => {
                let Some((id, f)) = ed.floor.and_then(|id| Some((id, ed.doc.floors.get(&id)?))) else { continue };
                match field {
                    Field::FloorKind => if f.ceiling { "Ceiling" } else { "Floor" }.to_string(),
                    Field::FloorHeight => format!("{:.2} m", f.bottom),
                    Field::FloorThickness => format!("{:.2} m", f.thickness),
                    Field::FloorArea => ed.doc.outline(id).map_or(String::new(), |o| format!("{:.2} m\u{b2}", crate::level::shape::signed_area(&o).abs() / 2.0)),
                    Field::FloorRoughness => format!("{:.2}", f.finish.roughness),
                    Field::FloorMetal => format!("{:.2}", f.finish.metallic),
                    Field::FloorTexture => match &f.surface {
                        Some(s) if ed.broken.contains_key(&s.file) => format!("{} (can't show)", texture::short_name(&s.file)),
                        Some(s) => texture::short_name(&s.file),
                        None => "None".to_string(),
                    },
                    _ => f.surface.as_ref().map_or(String::new(), |s| format!("{:.2} m", s.tile)),
                }
            }
            (Field::OpeningKind | Field::OpeningWidth | Field::OpeningHeight | Field::OpeningSill | Field::OpeningAlong, _) => {
                let Some(o) = ed.opening.and_then(|id| ed.doc.openings.get(&id)) else { continue };
                match field {
                    Field::OpeningKind => match (o.kind, o.glass) {
                        (OpeningKind::Door, false) => "Door",
                        (OpeningKind::Door, true) => "Glass door",
                        (OpeningKind::Window, true) => "Window",
                        (OpeningKind::Window, false) => "Open window",
                    }
                    .to_string(),
                    Field::OpeningWidth => format!("{:.2} m", o.width),
                    Field::OpeningHeight => format!("{:.2} m", o.height),
                    Field::OpeningSill => format!("{:.2} m", o.sill),
                    _ => format!("{:.2} m", o.along),
                }
            }
            (Field::CutWall | Field::CutSize | Field::CutCorners, _) => {
                let Some(c) = ed.cut.and_then(|id| ed.doc.cuts.get(&id)) else { continue };
                let (lo, hi) = bounds_of(&c.points);
                match field {
                    Field::CutWall => format!("Wall {}", c.wall),
                    Field::CutSize => format!("{:.2} x {:.2} m", hi[0] - lo[0], hi[1] - lo[1]),
                    _ => c.points.len().to_string(),
                }
            }
            (Field::PresetName(i), _) => ed.knife.presets.get(i).map_or(String::new(), |p| p.name.clone()),
            (Field::Tileset, _) => ed.tiling.editing().unwrap_or(&ed.tiling.set).to_string(),
            (Field::TileSize, _) => {
                let size = if ed.tiling.editing().is_some() { ed.doc.tiles.size } else { ed.tiling.sets.get(&ed.tiling.set).map_or(crate::level::tiles::DEFAULT_SIZE, |s| s.size) };
                format!("{} m", size)
            }
            (Field::Clay(f), _) => modeler::field(&ed, f),
            (Field::Hair(f), _) => hairdo::field(&ed, f),
            (Field::BrushSize, _) => format!("{} m", ed.sculpt.brush.size),
            (Field::BrushShape, _) => ed.sculpt.brush.shape.name().to_string(),
            (Field::BrushStrength, _) => format!("{:.2} m/s", ed.sculpt.brush.strength),
            (Field::Time, _) => ed.doc.time.map_or("Default".to_string(), crate::sky::clock),
            (Field::Weather, _) => ed.doc.weather.map_or("Default".to_string(), |w| {
                let n = w.name();
                n[..1].to_uppercase() + &n[1..]
            }),
            (Field::FlipLabel, _) => if ed.view == View::Top { "3D View" } else { "2D View" }.to_string(),
            (Field::Status, _) => status(&ed),
            (Field::Measure, _) => measure(&ed),
            (Field::Walls, _) => ed.doc.walls.len().to_string(),
            (Field::Parts, _) => ed.parts.to_string(),
            (Field::OpenEnds, _) => ed.open_ends.to_string(),
            (Field::JoinRange, _) => format!("{:.2} m", ed.set.join_range),
            (Field::Issue(i), _) => ed.issues.get(i).map_or(String::new(), |x| x.what.clone()),
            (Field::IssueSize(i), _) => ed.issues.get(i).and_then(|x| x.size).map_or(String::new(), |d| format!("{:.2} m", d)),
            (Field::MoreIssues, _) => format!("{} more", ed.issues.len().saturating_sub(ISSUE_ROWS)),
            (Field::Cursor, _) if ed.hair.is_some() => "Hair".to_string(),
            (Field::Cursor, _) if ed.modeling => "Model".to_string(),
            (Field::Cursor, _) if ed.drawing => "Texture".to_string(),
            (Field::Cursor, _) => {
                let name = if ed.view == View::Top { "2D" } else { "3D" };
                match ed.cursor {
                    Some(p) => format!("x {:>7.2}  z {:>7.2}  {}", p[0], p[1], name),
                    None => name.to_string(),
                }
            }
        };
        if text.0 != value {
            text.0 = value;
        }
    }

    for (when, mut node) in &mut sections {
        let on = match *when {
            Show::Selected => wall.is_some(),
            Show::LampSelected => ed.lamp.is_some_and(|id| ed.doc.lamps.contains_key(&id)),
            Show::FloorSelected => ed.floor.is_some_and(|id| ed.doc.floors.contains_key(&id)),
            Show::FloorTextured => ed.floor.and_then(|id| ed.doc.floors.get(&id)).is_some_and(|f| f.surface.is_some()),
            Show::OpeningSelected => ed.opening.is_some_and(|id| ed.doc.openings.contains_key(&id)),
            Show::CutSelected => ed.cut.is_some_and(|id| ed.doc.cuts.contains_key(&id)),
            Show::KnifeTool => ed.tool == Tool::Knife,
            Show::Preset(i) => i < ed.knife.presets.len(),
            Show::TilesTool => ed.tool == Tool::Tiles && ed.tiling.editing().is_none(),
            Show::TilesetOpen => ed.tiling.editing().is_some(),
            Show::TerrainTool => ed.tool == Tool::Terrain,
            Show::Menu(m) => ed.tool == Tool::Terrain && ed.sculpt.menu == Some(m),
            Show::NothingSelected => wall.is_none() && ed.lamp.is_none() && ed.floor.is_none() && ed.opening.is_none() && ed.cut.is_none(),
            Show::Textured => wall.is_some_and(|(_, w, _)| w.surface.is_some()),
            Show::Problems => !ed.issues.is_empty(),
            Show::Issue(i) => i < ed.issues.len(),
            Show::MoreIssues => ed.issues.len() > ISSUE_ROWS,
        };
        let want = if on { Display::Flex } else { Display::None };
        if node.display != want {
            node.display = want;
        }
    }

    // saving changes the answer without changing the level, so that's looked for as well
    let saves = ed.saved.revision;
    if unsaved.0 != ed.shape_rev + (saves << 40) {
        *unsaved = (ed.shape_rev + (saves << 40), ed.doc != ed.saved);
    }
    let unsaved = unsaved.1;
    for (btn, children, interaction, mut bg) in &mut controls {
        let on = match btn {
            Btn::Draw => ed.tool == Tool::Draw,
            Btn::Lamp => ed.tool == Tool::Lamp,
            Btn::Door => ed.tool == Tool::Door,
            Btn::Window => ed.tool == Tool::Window,
            Btn::Knife => ed.tool == Tool::Knife,
            Btn::KnifeMode(line) => ed.knife.preset.is_none() && (ed.knife.mode == KnifeMode::Line) == *line,
            Btn::Preset(i) => ed.knife.preset == Some(*i),
            Btn::Tiles => ed.tool == Tool::Tiles,
            Btn::Clay(b) => modeler::is_on(&ed, *b),
            Btn::Strand(b) => hairdo::is_on(&ed, *b),
            Btn::Terrain => ed.tool == Tool::Terrain,
            Btn::BrushMode(n) => ed.sculpt.brush.mode as u8 == *n,
            Btn::BrushSizeTo(n) => ed.sculpt.brush.size == sculpt::SIZES[*n as usize],
            Btn::BrushShape(n) => ed.sculpt.brush.shape as u8 == *n,
            Btn::TilePaint(n) => ed.tiling.paint.map_or(2, |k| k as u8) == *n,
            Btn::Glass => ed.opening.and_then(|id| ed.doc.openings.get(&id)).is_some_and(|o| o.glass),
            Btn::Floor => ed.tool == Tool::Floor,
            Btn::Ceiling => ed.tool == Tool::Ceiling,
            Btn::Ceilings => ed.shows(Group::Ceilings),
            Btn::Select => ed.tool == Tool::Select,
            Btn::Snap => ed.set.grid_snap,
            Btn::Connect => ed.set.connect,
            Btn::Guides => ed.set.guides,
            Btn::Grid => ed.set.show_grid,
            Btn::Flip => true,
            Btn::Fit => wall.and_then(|(_, w, _)| w.surface.as_ref()).is_some_and(|s| s.fit),
            Btn::Hotspots => ed.marking.is_some(),
            Btn::Texture(i) => matches!(ed.drag, Drag::Texture { index } if index == *i),
            _ => false,
        };
        let enabled = match btn {
            Btn::Undo => !ed.undo.is_empty(),
            Btn::Redo => !ed.redo.is_empty(),
            Btn::Save => unsaved,
            Btn::Clay(b) => modeler::enabled(&ed, *b),
            Btn::Strand(b) => hairdo::enabled(&ed, *b),
            Btn::DeletePreset => ed.knife.preset.and_then(|i| ed.knife.presets.get(i)).is_some_and(|p| !p.built_in),
            _ => true,
        };
        let hovered = enabled && *interaction != Interaction::None;
        let color = match (on, hovered, btn) {
            (true, true, _) => ACCENT_HOVER,
            (true, false, _) => ACCENT,
            (false, true, _) => HOVER,
            (false, false, Btn::Height(_) | Btn::Thickness(_) | Btn::JoinRange(_) | Btn::Fix(_) | Btn::Delete | Btn::Tile(_) | Btn::Fit | Btn::ClearTexture | Btn::OpenTextures | Btn::NewTexture | Btn::EditTexture) => CONTROL,
            (false, false, Btn::LampHeight(_) | Btn::Brightness(_) | Btn::Range(_) | Btn::DeleteLamp | Btn::Roughness(_) | Btn::Metal(_)) => CONTROL,
            (false, false, Btn::Time(_) | Btn::Weather(_)) => CONTROL,
            (false, false, Btn::OpeningWidth(_) | Btn::OpeningHeight(_) | Btn::OpeningSill(_) | Btn::OpeningAlong(_) | Btn::Glass | Btn::DeleteOpening) => CONTROL,
            (false, false, Btn::KnifeMode(_) | Btn::SavePreset | Btn::DeletePreset | Btn::DeleteCut) => CONTROL,
            (false, false, Btn::Clay(modeler::CBtn::Step(_) | modeler::CBtn::Size(_) | modeler::CBtn::Strength(_) | modeler::CBtn::Detail(_) | modeler::CBtn::Copies(_) | modeler::CBtn::New | modeler::CBtn::ClearMask | modeler::CBtn::InvertMask | modeler::CBtn::Depth(_) | modeler::CBtn::Rough(_) | modeler::CBtn::Material(_) | modeler::CBtn::SaveMaterial)) => CONTROL,
            (false, false, Btn::Strand(b)) if !matches!(b, hairdo::HBtn::Shake | hairdo::HBtn::Undo | hairdo::HBtn::Redo | hairdo::HBtn::Done) => CONTROL,
            (false, false, Btn::Menu(_) | Btn::BrushSize(_) | Btn::BrushStrength(_) | Btn::BrushMode(_)) => CONTROL,
            (false, false, Btn::TilePaint(_) | Btn::Tileset(_) | Btn::NewTileset | Btn::EditTileset | Btn::TilesetDone) => CONTROL,
            (false, false, Btn::FloorHeight(_) | Btn::FloorThickness(_) | Btn::FloorRoughness(_) | Btn::FloorMetal(_) | Btn::FloorTile(_) | Btn::FloorClearTexture | Btn::DeleteFloor) => CONTROL,
            (false, false, _) => Color::NONE,
        };
        if bg.0 != color {
            bg.0 = color;
        }
        for child in children {
            if let Ok(mut label) = labels.get_mut(*child) {
                let unusable = matches!(btn, Btn::Texture(i) if ed.library.get(*i).is_some_and(|f| ed.broken.contains_key(f)));
                let want = if unusable {
                    PROBLEM
                } else if enabled {
                    TEXT
                } else {
                    TEXT_DIM
                };
                if label.0 != want {
                    label.0 = want;
                }
            }
        }
    }

    if let Ok((entity, mut window)) = windows.single_mut() {
        if *icon != Some(ed.icon) {
            *icon = Some(ed.icon);
            commands.entity(entity).insert(CursorIcon::System(ed.icon));
        }
        let title = format!("Eza Level Editor - {}{}", ed.file_name(), if unsaved { " *" } else { "" });
        if window.title != title {
            window.title = title;
        }
    }
}

/// Keeps the row of thumbnails, and the picture following the pointer, up to date.
#[allow(clippy::too_many_arguments)]
fn browser(
    ed: Res<Ed>,
    library: Res<Library>,
    fonts: Res<Fonts>,
    mut commands: Commands,
    list: Query<Entity, With<BrowserList>>,
    mut thumbs: Query<(&Thumb, &mut ImageNode), Without<Ghost>>,
    mut ghost: Query<(&mut Node, &mut ImageNode), With<Ghost>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut shown: Local<Vec<String>>,
    mut seen: Local<u64>,
) {
    let picture_of = |file: Option<&String>| match file.and_then(|f| library.pictures.get(f)) {
        Some(Picture::Ready { tiled, .. }) => Some(tiled.clone()),
        Some(Picture::Broken) => Some(library.missing.clone()),
        _ => None,
    };
    if *shown != ed.library {
        *shown = ed.library.clone();
        *seen = 0;
        let Ok(row) = list.single() else { return };
        commands.entity(row).despawn_related::<Children>().with_children(|p| {
            for (i, file) in shown.iter().enumerate() {
                p.spawn((
                    clickable(),
                    Node { width: Val::Px(THUMB_WIDTH), flex_shrink: 0.0, flex_direction: FlexDirection::Column, align_items: AlignItems::Center, padding: UiRect::top(Val::Px(PAD_Y)), border_radius: BorderRadius::all(Val::Px(BUTTON_RADIUS)), ..default() },
                    BackgroundColor(Color::NONE),
                    Btn::Texture(i),
                ))
                .with_children(|t| {
                    t.spawn((ImageNode { color: CONTROL, ..default() }, Node { width: Val::Px(THUMB), height: Val::Px(THUMB), ..default() }, Thumb(i)));
                    let name: String = texture::short_name(file).chars().take(11).collect();
                    t.spawn((Text::new(name), fonts.inter(), TextColor(TEXT), TextLayout::no_wrap()));
                });
            }
        });
        return;
    }
    if *seen != library.version {
        *seen = library.version;
        for (thumb, mut image) in &mut thumbs {
            if let Some(picture) = picture_of(ed.library.get(thumb.0)) {
                image.image = picture;
                image.color = Color::WHITE;
            }
        }
    }
    let Ok((mut node, mut image)) = ghost.single_mut() else { return };
    let held = match ed.drag {
        Drag::Texture { index } => picture_of(ed.library.get(index)),
        _ => None,
    };
    let Ok(window) = windows.single() else { return };
    let pointer = ed.fake_pointer.map(|c| c + view_rect(window).min).or(window.cursor_position());
    match held.zip(pointer) {
        Some((picture, at)) => {
            if image.image != picture {
                image.image = picture;
            }
            node.left = Val::Px(at.x - GHOST / 2.0);
            node.top = Val::Px(at.y - GHOST / 2.0);
            node.display = Display::Flex;
        }
        None if node.display != Display::None => node.display = Display::None,
        None => {}
    }
}

/// Every so often, unsaved work goes in a file next to the level, so even a crash or a power cut
/// costs at most the last half a minute. Opening the level brings it back.
fn autosave(mut ed: ResMut<Ed>, time: Res<Time>, mut waited: Local<f32>, mut kept: Local<Option<Level>>) {
    *waited += time.delta_secs();
    // a drag in progress isn't finished work
    if *waited < AUTOSAVE || ed.dragging() {
        return;
    }
    *waited = 0.0;
    if ed.doc == ed.saved {
        // undone back to the last save, so there's nothing left to bring back
        if kept.take().is_some() {
            let _ = std::fs::remove_file(history::rescue_path(&ed.path));
        }
    } else if kept.as_ref() != Some(&ed.doc) {
        match ed.rescue() {
            Ok(_) => *kept = Some(ed.doc.clone()),
            Err(e) => ed.message = format!("Couldn't autosave: {}", e),
        }
    }
}

/// Closing the window never loses work: anything unsaved goes in a file next to the level.
fn keep_unsaved_work(ed: Res<Ed>, mut closing: MessageReader<WindowCloseRequested>) {
    if closing.read().next().is_none() {
        return;
    }
    modeler::keep(&ed);
    hairdo::keep(&ed);
    // the level put aside while a tileset is open keeps its unsaved work too
    if let Some((work, path)) = ed.tiling.away.as_ref().and_then(|a| a.unsaved()) {
        match work.write(&history::rescue_path(path)) {
            Ok(()) => println!("You had unsaved changes. They're in {}", history::rescue_path(path).display()),
            Err(e) => eprintln!("couldn't keep your unsaved changes: {}", e),
        }
    }
    if ed.doc == ed.saved {
        // whatever was kept earlier has been saved or undone since
        let _ = std::fs::remove_file(history::rescue_path(&ed.path));
        return;
    }
    match ed.rescue() {
        Ok(file) => println!("You had unsaved changes. They're in {}", file.display()),
        Err(e) => eprintln!("couldn't keep your unsaved changes: {}", e),
    }
}

/// `EZA_EDIT_SHOTS=folder`: takes pictures of both views, then flips over and over and compares
/// the frames straight after a flip with ordinary ones. How the editor gets checked with nobody
/// at the mouse.
fn shots(
    mut commands: Commands,
    mut ed: ResMut<Ed>,
    mut frames: Local<u32>,
    mut times: Local<(Vec<f32>, Vec<f32>)>,
    time: Res<Time>,
    mut exit: MessageWriter<AppExit>,
) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    let Ok(dir) = std::env::var("EZA_EDIT_SHOTS") else { return };
    *frames += 1;
    let picture = |commands: &mut Commands, name: &str| {
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
    };
    // the pictures wait: Bevy readies its shaders in the background, and until it has, what
    // needs them isn't drawn
    const FIRST_FLIP: u32 = 450;
    const LAST_FRAME: u32 = 1050;
    let n = *frames;
    if n > FIRST_FLIP {
        // the renderer runs a frame behind, so the two frames after a flip are the ones it can slow
        let ms = time.delta_secs() * 1000.0;
        if matches!((n - FIRST_FLIP) % 20, 1 | 2) {
            times.1.push(ms);
        } else {
            times.0.push(ms);
        }
    }
    match n {
        200 => picture(&mut commands, "2d.png"),
        220 => {
            ed.selected = ed.doc.walls.keys().next().copied();
            ed.touch();
            ed.flip();
        }
        420 => picture(&mut commands, "3d.png"),
        LAST_FRAME => {
            let middle = |v: &mut Vec<f32>| {
                v.sort_by(f32::total_cmp);
                v[v.len() / 2]
            };
            let worst = times.1.iter().copied().fold(0.0, f32::max);
            let (normal, flip) = (middle(&mut times.0), middle(&mut times.1));
            println!("frames in ms: ordinary {:.2}, after a flip {:.2}, worst after a flip {:.2} ({} flip frames)", normal, flip, worst, times.1.len());
            exit.write(AppExit::Success);
        }
        _ if n >= FIRST_FLIP && (n - FIRST_FLIP) % 20 == 0 => ed.flip(),
        _ => {}
    }
}

/// `EZA_EDIT_BENCH=1`: works the editor on whatever level it opened and prints how long frames
/// and the big jobs take. How the editor gets measured on levels too big to draw by hand.
fn bench(
    mut ed: ResMut<Ed>,
    time: Res<Time>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut frame: Local<u32>,
    mut times: Local<Vec<f32>>,
) {
    if std::env::var("EZA_EDIT_BENCH").is_err() {
        return;
    }
    let Ok(window) = windows.single() else { return };
    const PHASES: [&str; 8] = ["2D idle", "2D hover", "2D draw tool", "2D drag corner", "3D idle", "3D hover", "3D drag wall", "flip"];
    const WARM: u32 = 120;
    const LENGTH: u32 = 150;
    let ed = &mut *ed;
    *frame += 1;
    if *frame == 1 {
        println!("first frame at {:.0} ms", time.elapsed_secs() * 1000.0);
    }
    if *frame == 2 {
        let timed = |name: &str, job: &mut dyn FnMut()| {
            let from = std::time::Instant::now();
            job();
            println!("{:<16} {:>10.2} ms", name, from.elapsed().as_secs_f64() * 1000.0);
        };
        let range = ed.set.join_range;
        let doc = &ed.doc;
        timed("copy level", &mut || {
            std::hint::black_box(doc.clone());
        });
        timed("all wall boxes", &mut || {
            std::hint::black_box(doc.boxes());
        });
        timed("problem check", &mut || {
            std::hint::black_box(doc.check(range));
        });
        timed("parts", &mut || {
            std::hint::black_box(doc.parts());
        });
        timed("open ends", &mut || {
            std::hint::black_box(doc.open_ends());
        });
        timed("write text", &mut || {
            let _ = std::hint::black_box(doc.to_text());
        });
        timed("damage check", &mut || {
            std::hint::black_box(doc.problems());
        });
        timed("snap", &mut || {
            std::hint::black_box(doc.snap([9.3, 9.2], SnapRules { grid: true, connect: true, range }, &[]));
        });
        timed("line up", &mut || {
            std::hint::black_box(doc.align([9.3, 9.2], &[[8.0, 8.0]], &[], SnapRules { grid: false, connect: true, range }, 0.2));
        });
        timed("pick by ray", &mut || {
            std::hint::black_box(doc.pick_ray([9.0, 30.0, 9.0], [0.0, -1.0, 0.0]));
        });
        timed("save", &mut || {
            let _ = std::hint::black_box(doc.save(&std::env::temp_dir().join("eza_bench.level")));
        });
    }
    if *frame < WARM {
        return;
    }
    let (phase, step) = (((*frame - WARM) / LENGTH) as usize, (*frame - WARM) % LENGTH);
    let Some(name) = PHASES.get(phase) else {
        ed.selected = None;
        ed.cancel_drag();
        ed.save_settings();
        std::process::exit(0);
    };
    if step == 0 {
        ed.tool = Tool::Select;
        ed.selected = None;
        ed.fake_pointer = None;
        match phase {
            2 => ed.tool = Tool::Draw,
            3 => {
                if let Some((v, _)) = ed.doc.verts.iter().nth(ed.doc.verts.len() / 2).map(|(v, p)| (*v, *p)) {
                    ed.before = Some(ed.doc.clone());
                    ed.drag = Drag::Vertex { v, snap: Snap::Vertex(v) };
                }
            }
            4 => {
                ed.cancel_drag();
                ed.flip();
            }
            6 => {
                if let Some((id, ends)) = ed.doc.walls.keys().nth(ed.doc.walls.len() / 2).and_then(|id| Some((*id, ed.doc.ends(*id)?))) {
                    ed.before = Some(ed.doc.clone());
                    let mid = [(ends.0[0] + ends.1[0]) / 2.0, (ends.0[1] + ends.1[1]) / 2.0];
                    ed.drag = Drag::Wall { id, grab: mid, a: ends.0, b: ends.1 };
                }
            }
            7 => ed.cancel_drag(),
            _ => {}
        }
        ed.touch();
    }
    if !matches!(phase, 0 | 4 | 7) {
        let (center, view) = (view_rect(window).center(), view_rect(window).size());
        let turn = step as f32 * 0.21;
        ed.fake_pointer = Some(center + Vec2::new(turn.sin() * view.x * 0.4, (turn * 0.7).cos() * view.y * 0.4));
    }
    if phase == 7 && step % 10 == 0 {
        ed.flip();
    }
    times.push(time.delta_secs() * 1000.0);
    if step == LENGTH - 1 {
        times.sort_by(f32::total_cmp);
        println!("{:<16} middle {:>8.2} ms   worst {:>8.2} ms", name, times[times.len() / 2], times[times.len() - 1]);
        times.clear();
    }
}

/// The buttons `EZA_EDIT_DRIVE` presses, in order. Each has to change something.
const CLICKS: [(Btn, &str); 33] = [
    (Btn::Select, "Select"),
    (Btn::Lamp, "Lamp"),
    (Btn::Draw, "Draw Wall"),
    (Btn::Snap, "Snap off"),
    (Btn::Snap, "Snap on"),
    (Btn::Connect, "Join off"),
    (Btn::Connect, "Join on"),
    (Btn::Guides, "Guides off"),
    (Btn::Guides, "Guides on"),
    (Btn::Grid, "Grid off"),
    (Btn::Grid, "Grid on"),
    (Btn::Height(1), "Height +"),
    (Btn::Height(-1), "Height -"),
    (Btn::Thickness(1), "Thickness +"),
    (Btn::Thickness(-1), "Thickness -"),
    (Btn::Roughness(1), "Roughness +"),
    (Btn::Roughness(-1), "Roughness -"),
    (Btn::Metal(1), "Metal +"),
    (Btn::Metal(-1), "Metal -"),
    (Btn::Tile(1), "Tile Size +"),
    (Btn::Tile(-1), "Tile Size -"),
    (Btn::Fit, "Fit on"),
    (Btn::Fit, "Fit off"),
    (Btn::JoinRange(1), "Join Range +"),
    (Btn::JoinRange(-1), "Join Range -"),
    (Btn::Undo, "Undo"),
    (Btn::Redo, "Redo"),
    (Btn::Flip, "3D View"),
    (Btn::Flip, "2D View"),
    (Btn::Fix(0), "Fix"),
    (Btn::ClearTexture, "Remove Texture"),
    (Btn::Save, "Save"),
    (Btn::Delete, "Delete Wall"),
];
const FIRST_CLICK: u32 = 290;
const FRAMES_PER_CLICK: u32 = 8;

/// Everything a button could change, to tell if a click did anything.
fn state(ed: &Ed) -> String {
    format!("{} {} {:?} {} {} {} {:?}", ed.view == View::Top, ed.tool as u8, ed.set, ed.undo.len(), ed.redo.len(), ed.doc == ed.saved, ed.doc)
}

/// `EZA_EDIT_DRIVE=1`: works the real editor with a pretend mouse and prints what happened,
/// starting from an empty level. Toolbar and panel buttons are pressed the way the UI marks a
/// press; texture thumbnails and the hierarchy go through real touches.
/// How the mouse handling gets checked with nobody at the mouse.
#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    mut ed: ResMut<Ed>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut keyboard: ResMut<ButtonInput<KeyCode>>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    nodes: Query<(&Btn, &UiGlobalTransform)>,
    mut press: Query<(Option<&Btn>, Option<&TreeRow>, Option<&TreeToggle>, &mut Interaction)>,
    marked: Query<(&ComputedNode, &UiGlobalTransform), With<HotspotPicture>>,
    mut files: MessageWriter<FileDragAndDrop>,
    mut closing: MessageWriter<WindowCloseRequested>,
    time: Res<Time>,
    mut frame: Local<u32>,
    mut was: Local<String>,
    mut again: Local<(u32, u32)>,
) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    let Ok(mode) = std::env::var("EZA_EDIT_DRIVE") else { return };
    let Ok((cam, cam_at)) = cams.single() else { return };
    let Ok((window_entity, mut window)) = windows.single_mut() else { return };
    // `watch`: says whenever the status line, the walls or a picture changes, for checking hot reload
    if mode == "watch" {
        let height = ed.doc.walls.values().next().map_or(0.0, |w| w.height);
        let mut pictures: Vec<_> = ed.average.iter().map(|(f, c)| format!("{}={:?}", f, c)).collect();
        pictures.sort();
        let now = format!("{} | walls {} height {} undo {} | {}", status(&ed), ed.doc.walls.len(), height, ed.undo.len(), pictures.join(" "));
        if *was != now {
            println!("{:.1}s {}", time.elapsed_secs(), now);
            *was = now;
        }
        return;
    }
    // `drawer` is worked by the drawer's own drive
    if mode == "drawer" || mode == "tiles" || mode == "terrain" || mode == "model" || mode == "hair" {
        return;
    }
    // `tree`: works the hierarchy on whatever level it opened: picks a wall in it, closes and
    // opens a folder, picks a wall in the view, double-clicks a wall to bring it into view, then
    // locks and hides the walls with their folder's buttons
    if mode == "tree" {
        if window.physical_cursor_position().is_some() {
            window.set_physical_cursor_position(None);
        }
        *frame += 1;
        let ed = &mut *ed;
        // a row is pressed the way the UI marks a press, so a real mouse over the window can't
        // take it
        let mut tap = |n: usize, phase: TouchPhase| {
            if phase == TouchPhase::Started {
                if let Some((.., mut interaction)) = press.iter_mut().find(|(_, r, ..)| r.is_some_and(|r| r.0 == n)) {
                    *interaction = Interaction::Pressed;
                }
            }
        };
        let lines = |ed: &Ed| ed.tree.iter().map(|l| format!("{}{}", "  ".repeat(l.depth as usize), l.label)).collect::<Vec<_>>().join(" | ");
        let shot = |commands: &mut Commands, name: &str| {
            if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
            }
        };
        match *frame {
            20 => println!("tree: {}", lines(ed)),
            30 => tap(4, TouchPhase::Started),
            33 => tap(4, TouchPhase::Ended),
            36 => {
                println!("clicked the second wall: selected {:?} select tool {}", ed.selected, ed.tool == Tool::Select);
                shot(&mut commands, "tree_selected.png");
            }
            40 => tap(2, TouchPhase::Started),
            43 => tap(2, TouchPhase::Ended),
            46 => {
                println!("clicked the folder: picked {:?} selected {:?} lit {} / {}", ed.tree_pick, ed.selected, ed.tree_lit.len(), lines(ed));
                shot(&mut commands, "tree_closed.png");
            }
            50 => {
                ed.selected = ed.doc.walls.keys().last().copied();
                ed.relight();
            }
            54 => println!("picked {:?} in the view: {}", ed.selected, lines(ed)),
            60 | 64 => tap(3, TouchPhase::Started),
            62 | 66 => tap(3, TouchPhase::Ended),
            58 => println!("view before the double-click: {:?}", ed.top_center),
            70 => {
                let (a, b) = ed.selected.and_then(|id| ed.doc.ends(id)).unwrap_or(([0.0; 2], [0.0; 2]));
                println!("double-clicked {:?}: view at {:?}, the wall's middle {:?}", ed.selected, ed.top_center, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                shot(&mut commands, "tree_framed.png");
            }
            // the walls' folder is row 1; its lock, then its eye
            72 | 84 => {
                let lock = *frame == 72;
                if let Some((.., mut i)) = press.iter_mut().find(|(_, _, t, _)| t.is_some_and(|t| t.row == 1 && t.lock == lock)) {
                    *i = Interaction::Pressed;
                }
            }
            76 => {
                println!("locked the walls: locked {:?} selected {:?} ({})", ed.doc.locked, ed.selected, ed.message);
                tap(3, TouchPhase::Started);
            }
            80 => println!("clicked a locked wall: selected {:?} ({})", ed.selected, ed.message),
            88 => {
                println!("hid the walls: hidden {:?} ({})", ed.doc.hidden, ed.message);
                shot(&mut commands, "tree_hidden.png");
            }
            // shown and unlocked again, so closing has nothing to keep
            90 => {
                ed.doc.hidden.clear();
                ed.doc.locked.clear();
            }
            92 => {
                closing.write(WindowCloseRequested { window: window_entity });
            }
            _ => {}
        }
        return;
    }
    // `lamp`: places a lamp, changes it in the panel, drags it, undoes, deletes it, and takes
    // pictures of it in both views
    // `floor`: fills the house with a floor and a ceiling, changes the ceiling in the panel,
    // draws a floor of its own outside, undoes, deletes, picks a floor, and takes pictures
    // `opening`: cuts a door and a window into the house, changes the window in the panel,
    // slides it along its wall, undoes, deletes, picks one in 3D, and takes pictures
    if mode == "opening" {
        if window.physical_cursor_position().is_some() {
            window.set_physical_cursor_position(None);
        }
        *frame += 1;
        let ed = &mut *ed;
        let to = |ed: &mut Ed, at: Vec3| ed.fake_pointer = cam.world_to_viewport(cam_at, at).ok();
        let shot = |commands: &mut Commands, name: &str| {
            if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
            }
        };
        let mut press_btn = |btn: Btn| {
            if let Some((.., mut interaction)) = press.iter_mut().find(|(b, ..)| *b == Some(&btn)) {
                *interaction = Interaction::Pressed;
            }
        };
        let opening = |ed: &Ed| {
            ed.opening.and_then(|id| ed.doc.openings.get(&id)).map(|o| {
                format!("{} in wall {} at {:.2}, {:.2} x {:.2}, sill {:.2}, glass {}", o.kind.name(), o.wall, o.along, o.width, o.height, o.sill, o.glass)
            })
        };
        let lines = |ed: &Ed| ed.tree.iter().map(|l| format!("{}{}", "  ".repeat(l.depth as usize), l.label)).collect::<Vec<_>>().join(" | ");
        let left = MouseButton::Left;
        let on_back = Vec3::new(-1.5, 0.0, 5.0);
        match *frame {
            10 => {
                ed.tool = Tool::Door;
                to(ed, Vec3::new(5.0, 0.0, -1.0));
            }
            12 => buttons.press(left),
            14 => buttons.release(left),
            16 => println!("door: openings {} selected {} / {} / undo steps {}", ed.doc.openings.len(), opening(ed).unwrap_or_default(), status(ed), ed.undo.len()),
            18 => {
                ed.tool = Tool::Window;
                to(ed, on_back);
            }
            20 => buttons.press(left),
            22 => buttons.release(left),
            24 => println!("window: openings {} selected {} / {}", ed.doc.openings.len(), opening(ed).unwrap_or_default(), status(ed)),
            26 => press_btn(Btn::OpeningWidth(1)),
            28 => press_btn(Btn::OpeningSill(1)),
            30 => press_btn(Btn::Glass),
            32 => println!("changed in the panel: {} / undo steps {}", opening(ed).unwrap_or_default(), ed.undo.len()),
            34 => to(ed, Vec3::new(1.0, 0.0, 0.5)),
            36 => buttons.press(left),
            38 => buttons.release(left),
            40 => println!("off any wall: openings {} / {}", ed.doc.openings.len(), status(ed)),
            42 => {
                ed.tool = Tool::Select;
                ed.select(None, None, None);
                to(ed, on_back);
            }
            44 => buttons.press(left),
            46 => to(ed, Vec3::new(-3.0, 0.0, 5.0)),
            48 => println!("dragging: {} / {}", status(ed), measure(ed)),
            50 => buttons.release(left),
            52 => println!("dragged: {}", opening(ed).unwrap_or_default()),
            54 => {
                ed.undo();
                println!("undone: {}", ed.doc.openings.values().map(|o| format!("{:.2}", o.along)).collect::<Vec<_>>().join(" "));
                ed.redo();
            }
            56 => {
                ed.select_opening(ed.doc.openings.keys().next().copied());
                keyboard.press(KeyCode::Delete);
            }
            57 => keyboard.release(KeyCode::Delete),
            58 => {
                println!("deleted: openings {}", ed.doc.openings.len());
                ed.undo();
            }
            62 => println!("hierarchy: {}", lines(ed)),
            240 => {
                ed.select(None, None, None);
                shot(&mut commands, "opening_2d.png");
            }
            242 => {
                ed.fake_pointer = None;
                ed.flip();
            }
            250 => {
                // looking at the back wall from inside the house
                ed.eye = Vec3::new(-2.0, 1.6, 0.5);
                (ed.yaw, ed.pitch) = (std::f32::consts::PI, 0.0);
            }
            300 => {
                let w = ed.doc.openings.values().find(|o| o.kind == OpeningKind::Window).cloned();
                let at = w.and_then(|w| ed.doc.openings.iter().find(|(_, o)| **o == w).map(|(id, _)| *id)).and_then(|id| ed.doc.opening_at(id));
                if let Some((p, _)) = at {
                    to(ed, Vec3::new(p[0] as f32, 1.6, p[1] as f32 - 0.1));
                }
            }
            302 => buttons.press(left),
            304 => buttons.release(left),
            306 => println!("picked in 3D: {}", opening(ed).unwrap_or_default()),
            440 => shot(&mut commands, "opening_3d.png"),
            450 => {
                closing.write(WindowCloseRequested { window: window_entity });
            }
            _ => {}
        }
        return;
    }
    if mode == "floor" {
        if window.physical_cursor_position().is_some() {
            window.set_physical_cursor_position(None);
        }
        *frame += 1;
        let ed = &mut *ed;
        let to = |ed: &mut Ed, at: Vec3| ed.fake_pointer = cam.world_to_viewport(cam_at, at).ok();
        let shot = |commands: &mut Commands, name: &str| {
            if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
            }
        };
        let mut press_btn = |btn: Btn| {
            if let Some((.., mut interaction)) = press.iter_mut().find(|(b, ..)| *b == Some(&btn)) {
                *interaction = Interaction::Pressed;
            }
        };
        let floor = |ed: &Ed| {
            ed.floor.and_then(|id| Some((ed.doc.floors.get(&id)?, ed.doc.outline(id)?))).map(|(f, o)| {
                format!("{} with {} corners, bottom {:.2} thickness {:.2}", if f.ceiling { "ceiling" } else { "floor" }, o.len(), f.bottom, f.thickness)
            })
        };
        let lines = |ed: &Ed| ed.tree.iter().map(|l| format!("{}{}", "  ".repeat(l.depth as usize), l.label)).collect::<Vec<_>>().join(" | ");
        let left = MouseButton::Left;
        let inside = Vec3::new(2.0, 0.0, -1.0);
        match *frame {
            10 => {
                ed.tool = Tool::Floor;
                to(ed, inside);
            }
            12 => buttons.press(left),
            14 => buttons.release(left),
            16 => println!("filled: floors {} selected {} / {} / undo steps {}", ed.doc.floors.len(), floor(ed).unwrap_or_default(), status(ed), ed.undo.len()),
            18 => buttons.press(left),
            20 => buttons.release(left),
            22 => println!("again: floors {} / {}", ed.doc.floors.len(), status(ed)),
            24 => ed.tool = Tool::Ceiling,
            26 => buttons.press(left),
            28 => buttons.release(left),
            30 => println!("ceiling: {} / {}", floor(ed).unwrap_or_default(), status(ed)),
            32 => press_btn(Btn::FloorHeight(1)),
            34 => press_btn(Btn::FloorThickness(1)),
            36 => println!("changed in the panel: {} / undo steps {}", floor(ed).unwrap_or_default(), ed.undo.len()),
            38 => {
                ed.tool = Tool::Floor;
                to(ed, Vec3::new(8.0, 0.0, 6.0));
            }
            40 => buttons.press(left),
            42 => to(ed, Vec3::new(11.0, 0.0, 8.0)),
            45 => println!("drawing: {} / {}", status(ed), measure(ed)),
            46 => buttons.release(left),
            48 => println!("drawn: floors {} {} / {}", ed.doc.floors.len(), floor(ed).unwrap_or_default(), status(ed)),
            50 => {
                ed.undo();
                println!("undone: floors {}", ed.doc.floors.len());
                ed.redo();
            }
            52 => {
                ed.select(None, None, ed.doc.floors.keys().last().copied());
                keyboard.press(KeyCode::Delete);
            }
            53 => keyboard.release(KeyCode::Delete),
            54 => {
                println!("deleted: floors {} corners {}", ed.doc.floors.len(), ed.doc.verts.len());
                ed.undo();
            }
            56 => {
                ed.tool = Tool::Select;
                ed.select(None, None, None);
                to(ed, inside);
            }
            58 => buttons.press(left),
            60 => buttons.release(left),
            62 => {
                println!("picked in 2D: {}", floor(ed).unwrap_or_default());
                println!("hierarchy: {}", lines(ed));
            }
            240 => shot(&mut commands, "floor_2d.png"),
            242 => {
                ed.fake_pointer = None;
                ed.flip();
            }
            440 => shot(&mut commands, "floor_3d.png"),
            442 => press_btn(Btn::Ceilings),
            640 => shot(&mut commands, "floor_3d_open.png"),
            650 => {
                closing.write(WindowCloseRequested { window: window_entity });
            }
            _ => {}
        }
        return;
    }
    // `hotspot`: on a level whose walls have a texture, opens the hotspot panel, drags out a trim
    // across the top of the picture and a panel below it, picks and takes one away, and takes
    // pictures of the walls before, during and after
    // `knife`: on two walls meeting at a corner, cuts a rectangle corner by corner with the line,
    // takes a corner back, lassoes a shape round the corner so both walls are cut, stamps a preset,
    // keeps a cut's shape as a preset of its own and deletes it, then picks a cut and deletes it
    // and undoes that
    if mode == "knife" {
        if window.physical_cursor_position().is_some() {
            window.set_physical_cursor_position(None);
        }
        *frame += 1;
        let ed = &mut *ed;
        let to = |ed: &mut Ed, at: Vec3| ed.fake_pointer = cam.world_to_viewport(cam_at, at).ok();
        let shot = |commands: &mut Commands, name: &str| {
            if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
            }
        };
        let mut press_btn = |btn: Btn| {
            if let Some((.., mut interaction)) = press.iter_mut().find(|(b, ..)| *b == Some(&btn)) {
                *interaction = Interaction::Pressed;
            }
        };
        // the cuts so far: their wall, how many corners and how big
        let cuts = |ed: &Ed| {
            ed.doc
                .cuts
                .values()
                .map(|c| {
                    let (lo, hi) = bounds_of(&c.points);
                    format!("wall {} {:.2},{:.2} to {:.2},{:.2}", c.wall, lo[0], lo[1], hi[0], hi[1])
                })
                .collect::<Vec<_>>()
                .join(" | ")
        };
        let left = MouseButton::Left;
        // on the outside face of the first wall, and of the second
        let on_a = |x: f32, y: f32| Vec3::new(x, y, -0.125);
        let on_b = |z: f32, y: f32| Vec3::new(8.125, y, z);
        let rect = [on_a(2.0, 0.5), on_a(3.5, 0.5), on_a(3.5, 2.0), on_a(2.0, 2.0)];
        // a loop round the corner: back along the first wall and out along the second
        let around: Vec<Vec3> = {
            let corners = [on_a(6.8, 1.0), on_a(6.8, 2.2), on_a(8.0, 2.2), on_b(0.2, 2.2), on_b(1.2, 2.2), on_b(1.2, 1.0), on_b(0.2, 1.0), on_a(8.0, 1.0)];
            (0..corners.len()).flat_map(|i| {
                let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
                (0..6).map(move |k| a.lerp(b, k as f32 / 6.0))
            }).collect()
        };
        match *frame {
            5 => {
                ed.flip();
                (ed.eye, ed.yaw, ed.pitch) = (Vec3::new(12.0, 1.6, -5.5), 2.51, -0.05);
                ed.relight();
            }
            20 => keyboard.press(KeyCode::KeyK),
            22 => keyboard.release(KeyCode::KeyK),
            24 => press_btn(Btn::KnifeMode(true)),
            26 => println!("knife: {} / tool knife {}", status(ed), ed.tool == Tool::Knife),
            // the rectangle, a corner at a time, then a click back on the first
            30..=59 => {
                let n = (*frame - 30) / 6;
                match (*frame - 30) % 6 {
                    0 => to(ed, rect[n as usize % 4]),
                    2 => buttons.press(left),
                    4 => buttons.release(left),
                    _ => {}
                }
                if *frame == 51 {
                    println!("four corners: {} / {}", status(ed), measure(ed));
                }
            }
            62 => println!("line cut: {} / {} / undo steps {}", cuts(ed), status(ed), ed.undo.len()),
            // two corners, one taken back, then let go of
            64..=75 => match *frame - 64 {
                0 => to(ed, on_a(5.0, 1.0)),
                2 | 8 => buttons.press(left),
                4 | 10 => buttons.release(left),
                6 => to(ed, on_a(6.0, 1.0)),
                _ => {}
            },
            76 => {
                println!("two corners: {}", status(ed));
                keyboard.press(KeyCode::Backspace);
            }
            78 => {
                keyboard.release(KeyCode::Backspace);
                println!("one taken back: {}", status(ed));
                keyboard.press(KeyCode::Escape);
            }
            80 => {
                keyboard.release(KeyCode::Escape);
                println!("let go: {} / cuts {}", status(ed), ed.doc.cuts.len());
                press_btn(Btn::KnifeMode(false));
            }
            // the lasso round the corner, held down the whole way
            84 => to(ed, around[0]),
            86 => buttons.press(left),
            87..=135 => {
                let i = (*frame - 87) as usize;
                if i < around.len() {
                    to(ed, around[i]);
                } else if i == around.len() {
                    buttons.release(left);
                }
            }
            137 => println!("lasso: {} / {}", cuts(ed), status(ed)),
            // the arched doorway, stamped
            138 => press_btn(Btn::Preset(1)),
            140 => to(ed, on_a(5.5, 1.0)),
            142 => buttons.press(left),
            144 => buttons.release(left),
            146 => {
                println!("stamped: {} / {}", ed.cut.and_then(|id| ed.doc.cuts.get(&id)).map_or(String::new(), |c| format!("{} corners", c.points.len())), status(ed));
                shot(&mut commands, "knife_cuts.png");
            }
            150 => press_btn(Btn::SavePreset),
            152 => {
                let kept = read_presets(&ed.path);
                println!("kept: {} / presets {} / in the file {:?}", status(ed), ed.knife.presets.len(), kept.iter().map(|p| p.name.clone()).collect::<Vec<_>>());
                ed.message.clear();
                press_btn(Btn::DeletePreset);
            }
            154 => {
                println!("a built-in one: {}", status(ed));
                press_btn(Btn::Preset(5));
            }
            156 => press_btn(Btn::DeletePreset),
            158 => println!("deleted: {} / presets {} / in the file {}", status(ed), ed.knife.presets.len(), read_presets(&ed.path).len()),
            // picked with the select tool, deleted, and back again
            160 => {
                ed.tool = Tool::Select;
                ed.select(None, None, None);
                ed.message.clear();
                to(ed, on_a(2.75, 1.25));
            }
            162 => buttons.press(left),
            164 => buttons.release(left),
            166 => {
                println!("picked: {}", ed.cut.and_then(|id| ed.doc.cuts.get(&id)).map_or("nothing".to_string(), |c| format!("a cut in wall {} with {} corners", c.wall, c.points.len())));
                keyboard.press(KeyCode::Delete);
            }
            168 => {
                keyboard.release(KeyCode::Delete);
                println!("deleted it: cuts {}", ed.doc.cuts.len());
                ed.undo();
                println!("undone: cuts {}", ed.doc.cuts.len());
            }
            172 => println!("in the hierarchy: {}", ed.tree.iter().filter(|l| matches!(l.item, Item::Cut(_))).map(|l| format!("{} ({})", l.label, l.detail)).collect::<Vec<_>>().join(", ")),
            180 => {
                ed.select(None, None, None);
                ed.tool = Tool::Select;
                ed.fake_pointer = None;
                ed.relight();
            }
            190 => shot(&mut commands, "knife_after.png"),
            200 => {
                closing.write(WindowCloseRequested { window: window_entity });
            }
            _ => {}
        }
        return;
    }
    if mode == "hotspot" {
        if window.physical_cursor_position().is_some() {
            window.set_physical_cursor_position(None);
        }
        *frame += 1;
        let ed = &mut *ed;
        let shot = |commands: &mut Commands, name: &str| {
            if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
            }
        };
        // a point on the texture in the panel, from 0 to 1 across it
        let on_picture = |f: Vec2| {
            marked.single().ok().map(|(node, at)| {
                let inverse = node.inverse_scale_factor();
                let area = Rect::from_center_size(at.translation * inverse, node.size() * inverse);
                area.min + area.size() * f
            })
        };
        let spots = |ed: &Ed| ed.marking.as_ref().map(|m| format!("{:?} picked {:?}", m.spots.rects, m.picked));
        let mut drag = |ed: &mut Ed, n: u32, from: Vec2, to: Vec2| match n {
            0 => {
                ed.fake_pointer = on_picture(from);
                buttons.press(MouseButton::Left);
            }
            2 => ed.fake_pointer = on_picture(to),
            4 => buttons.release(MouseButton::Left),
            _ => {}
        };
        match *frame {
            5 => {
                ed.flip();
                (ed.eye, ed.yaw, ed.pitch) = (Vec3::new(10.5, 4.5, 13.0), 0.45, -0.3);
                ed.selected = ed.doc.walls.keys().next().copied();
                ed.relight();
            }
            60 => shot(&mut commands, "hotspot_before.png"),
            70 => {
                if let Some((.., mut i)) = press.iter_mut().find(|(b, ..)| *b == Some(&Btn::Hotspots)) {
                    *i = Interaction::Pressed;
                }
            }
            80 => println!("opened: {:?}", spots(ed)),
            90..=94 => drag(ed, *frame - 90, Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.125)),
            100..=104 => drag(ed, *frame - 100, Vec2::new(0.0, 0.13), Vec2::new(0.5, 1.0)),
            110..=114 => drag(ed, *frame - 110, Vec2::new(0.51, 0.13), Vec2::new(0.74, 0.37)),
            120 => println!("marked three: {:?} / {}", spots(ed), ed.message),
            // a click on the panel picks it, and Delete takes it away
            130..=134 => drag(ed, *frame - 130, Vec2::new(0.25, 0.6), Vec2::new(0.25, 0.6)),
            140 => {
                println!("clicked the panel: {:?}", spots(ed));
                keyboard.press(KeyCode::Delete);
            }
            142 => keyboard.release(KeyCode::Delete),
            150 => {
                let kept = texture::read_hotspots(&texture::full_path(&ed.path, "textures/trim.png"));
                println!("deleted it: {:?} / file {:?}", spots(ed), kept.map(|h| h.rects));
                shot(&mut commands, "hotspot_marking.png");
            }
            160 => {
                keyboard.press(KeyCode::Escape);
            }
            162 => keyboard.release(KeyCode::Escape),
            170 => {
                println!("closed: {:?}", spots(ed));
                shot(&mut commands, "hotspot_after.png");
            }
            180 => {
                closing.write(WindowCloseRequested { window: window_entity });
            }
            _ => {}
        }
        return;
    }
    if mode == "lamp" {
        if window.physical_cursor_position().is_some() {
            window.set_physical_cursor_position(None);
        }
        *frame += 1;
        let ed = &mut *ed;
        let to = |ed: &mut Ed, at: Vec3| ed.fake_pointer = cam.world_to_viewport(cam_at, at).ok();
        let shot = |commands: &mut Commands, name: &str| {
            if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
            }
        };
        let mut press_btn = |btn: Btn| {
            if let Some((.., mut interaction)) = press.iter_mut().find(|(b, ..)| *b == Some(&btn)) {
                *interaction = Interaction::Pressed;
            }
        };
        let lamp = |ed: &Ed| ed.lamp.and_then(|id| ed.doc.lamps.get(&id)).map(|l| format!("at {:?} brightness {:.0} range {:.1}", l.at, l.brightness, l.range));
        let lines = |ed: &Ed| ed.tree.iter().map(|l| format!("{}{}", "  ".repeat(l.depth as usize), l.label)).collect::<Vec<_>>().join(" | ");
        let left = MouseButton::Left;
        match *frame {
            10 => {
                ed.tool = Tool::Lamp;
                to(ed, Vec3::new(2.2, 0.0, 1.9));
            }
            12 => buttons.press(left),
            14 => buttons.release(left),
            16 => println!("placed: lamps {} selected {} {} / {} / undo steps {}", ed.doc.lamps.len(), ed.lamp.is_some(), lamp(ed).unwrap_or_default(), status(ed), ed.undo.len()),
            18 => press_btn(Btn::LampHeight(1)),
            20 => press_btn(Btn::Brightness(1)),
            22 => press_btn(Btn::Range(-1)),
            24 => println!("changed in the panel: {} / undo steps {}", lamp(ed).unwrap_or_default(), ed.undo.len()),
            26 => {
                ed.tool = Tool::Select;
                ed.lamp = None;
                to(ed, Vec3::new(2.0, 0.0, 2.0));
            }
            28 => buttons.press(left),
            30 => to(ed, Vec3::new(4.0, 0.0, 3.0)),
            33 => println!("dragging: {} / {}", status(ed), measure(ed)),
            34 => buttons.release(left),
            36 => println!("dragged: {} / undo steps {}", lamp(ed).unwrap_or_default(), ed.undo.len()),
            38 => {
                ed.undo();
                println!("undone: {}", lamp(ed).unwrap_or_default());
                ed.redo();
            }
            // pictures wait a while: Bevy readies the shaders for a new kind of light in the background
            40 => ed.fake_pointer = None,
            240 => shot(&mut commands, "lamp_2d.png"),
            250 => ed.flip(),
            450 => shot(&mut commands, "lamp_3d.png"),
            458 => println!("hierarchy: {}", lines(ed)),
            460 => keyboard.press(KeyCode::Delete),
            461 => keyboard.release(KeyCode::Delete),
            462 => {
                println!("deleted: lamps {} selected {}", ed.doc.lamps.len(), ed.lamp.is_some());
                ed.undo();
                println!("delete undone: lamps {}", ed.doc.lamps.len());
            }
            470 => {
                closing.write(WindowCloseRequested { window: window_entity });
            }
            _ => {}
        }
        return;
    }
    // `report`: says what was found on opening, tries undo and redo, and closes
    if mode == "report" {
        *frame += 1;
        if *frame == 5 {
            let unsaved = ed.doc != ed.saved;
            println!("opened: walls {} undo {} redo {} unsaved {} revision {}", ed.doc.walls.len(), ed.undo.len(), ed.redo.len(), unsaved, ed.saved.revision);
            println!("message: {}", status(&ed));
            ed.undo();
            println!("after one undo: walls {} back at the save {}", ed.doc.walls.len(), ed.doc == ed.saved);
            ed.redo();
            closing.write(WindowCloseRequested { window: window_entity });
        }
        return;
    }
    let picture = |commands: &mut Commands, name: &str| {
        if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
        }
    };
    // `wait`: draws a little, sits idle until the timer has kept the work, then dies
    if mode == "wait" && *frame > 45 {
        if history::rescue_path(&ed.path).exists() {
            println!("the timer kept the work after {:.1} s, crashing", time.elapsed_secs());
            std::process::exit(3);
        }
        return;
    }
    // the real pointer takes no part, wherever it happens to be
    if window.physical_cursor_position().is_some() {
        window.set_physical_cursor_position(None);
    }
    *frame += 1;
    let ed = &mut *ed;
    // Shift is held for the flood all the way to the drop, even if the window loses focus
    // (which lets go of every key)
    if (190..=197).contains(&*frame) {
        keyboard.press(KeyCode::ShiftLeft);
    }
    let to = |ed: &mut Ed, at: Vec3| ed.fake_pointer = cam.world_to_viewport(cam_at, at).ok();
    let gizmo = |ed: &Ed| ed.selected.and_then(|id| gizmo_at(&ed.doc, id, ed.eye));
    let top_grip = |ed: &Ed| gizmo(ed).map(|(c, size)| c + Vec3::Y * size * ARROW_LENGTH * 0.8);
    let height = |ed: &Ed| ed.selected.and_then(|id| ed.doc.walls.get(&id)).map(|w| w.height);
    let ends = |ed: &Ed| ed.selected.and_then(|id| ed.doc.ends(id));
    let left = MouseButton::Left;
    // takes hold of a thumbnail the way a press on it would
    let scale = window.scale_factor();
    let thumb = |n: usize| nodes.iter().find(|x| *x.0 == Btn::Texture(n)).map_or(Vec2::ZERO, |x| x.1.translation / scale);
    let off_view = Some(Vec2::new(-50.0, -50.0));
    let on_walls = |ed: &Ed| {
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for w in ed.doc.walls.values() {
            *count.entry(w.surface.as_ref().map_or("none".to_string(), |s| s.file.clone())).or_default() += 1;
        }
        format!("{:?}", count)
    };
    if *frame >= FIRST_CLICK {
        // a click that did nothing is tried again, twice at most: a real mouse moving over the
        // window can still take one, but a button that doesn't work fails every time
        let (extra, tries) = &mut *again;
        let since = *frame - FIRST_CLICK - *extra;
        let (i, phase) = ((since / FRAMES_PER_CLICK) as usize, since % FRAMES_PER_CLICK);
        if let Some((btn, name)) = CLICKS.get(i) {
            // pressed the way the UI marks a press, so a real mouse over the window can't take
            // the click; the thumbnails and the hierarchy still go through real pointer input
            match phase {
                0 => {
                    *was = state(ed);
                    if let Some((.., mut interaction)) = press.iter_mut().find(|(b, ..)| *b == Some(btn)) {
                        *interaction = Interaction::Pressed;
                    }
                }
                6 if *was == state(ed) && *tries < 2 => {
                    *tries += 1;
                    *extra += phase + 1;
                }
                6 => {
                    println!("{}: {}", name, if *was == state(ed) { "NOTHING HAPPENED" } else { "ok" });
                    *tries = 0;
                }
                _ => {}
            }
        } else if i == CLICKS.len() && phase == 0 {
            println!("after clicking: walls {} problems {} undo steps {}", ed.doc.walls.len(), ed.issues.len(), ed.undo.len());
            println!("closing with {} walls unsaved", ed.doc.walls.len());
            closing.write(WindowCloseRequested { window: window_entity });
        }
        return;
    }
    match *frame {
        // plain colors to texture with, since the editor comes with no pictures of its own
        1 => {
            let folder = texture::folder(&ed.path);
            let _ = std::fs::create_dir_all(&folder);
            for (name, rgb) in [("blue", [60, 90, 200]), ("cyan", [60, 190, 200]), ("grey", [128, 128, 128]), ("red", [200, 60, 60])] {
                let _ = std::fs::write(folder.join(format!("{}.png", name)), texture::plain_png(rgb));
            }
        }
        // a wall, then one started a little off the corner, then one from the first wall's middle
        10 => {
            to(ed, Vec3::ZERO);
            buttons.press(left);
        }
        14 => to(ed, Vec3::new(4.0, 0.0, 0.0)),
        18 => buttons.release(left),
        22 => {
            to(ed, Vec3::new(4.0, 0.0, 0.3));
            buttons.press(left);
        }
        26 => to(ed, Vec3::new(4.0, 0.0, 4.0)),
        30 => {
            buttons.release(left);
        }
        32 => println!("two walls sharing a corner: walls {} corners {}", ed.doc.walls.len(), ed.doc.verts.len()),
        34 => {
            to(ed, Vec3::new(2.0, 0.0, 0.0));
            buttons.press(left);
        }
        38 => to(ed, Vec3::new(2.0, 0.0, 3.0)),
        42 => buttons.release(left),
        44 => println!("after joining a wall's middle: walls {} corners {}", ed.doc.walls.len(), ed.doc.verts.len()),
        // `crash`: keeps the work the way the timer does, then dies with no chance to tidy up
        45 if mode == "crash" => {
            println!("autosaved to {:?}, crashing with {} walls", ed.rescue(), ed.doc.walls.len());
            std::process::exit(3);
        }
        46 => {
            ed.undo();
            println!("after undo: walls {} corners {}", ed.doc.walls.len(), ed.doc.verts.len());
            ed.redo();
            println!("after redo: walls {} corners {}", ed.doc.walls.len(), ed.doc.verts.len());
        }
        // into 3D: click a wall, then drag the up arrow
        50 => ed.flip(),
        56 => {
            to(ed, Vec3::new(1.0, 1.5, 0.0));
            buttons.press(left);
        }
        60 => {
            buttons.release(left);
        }
        62 => println!("clicked a wall in 3D: selected {:?}, undo steps {}", ed.selected, ed.undo.len()),
        64 => {
            if let Some(g) = top_grip(ed) {
                to(ed, g);
                buttons.press(left);
            }
        }
        68 => {
            if let Some(g) = top_grip(ed) {
                to(ed, g + Vec3::Y * 2.0);
            }
        }
        70 => println!("height while dragging: {:?}", height(ed)),
        72 => buttons.release(left),
        74 => println!("height after letting go: {:?}", height(ed)),
        76 => {
            ed.undo();
            println!("height after undo: {:?}", height(ed));
            ed.redo();
        }
        // Esc in the middle of a drag puts it back
        78 => ed.undo(),
        80 => {
            if let Some(g) = top_grip(ed) {
                to(ed, g);
                buttons.press(left);
            }
        }
        84 => {
            if let Some(g) = top_grip(ed) {
                to(ed, g + Vec3::Y * 1.0);
            }
        }
        88 => {
            let during = height(ed);
            ed.cancel_drag();
            buttons.release(left);
            println!("height during the drag {:?}, after Esc {:?}", during, height(ed));
        }
        // the red arrow moves the wall along x and nothing else
        92 => {
            println!("wall before the gizmo: {:?}", ends(ed));
            if let Some((c, size)) = gizmo(ed) {
                to(ed, c + Vec3::X * size * ARROW_LENGTH * 0.8);
                buttons.press(left);
            }
        }
        96 => {
            if let Some((c, size)) = gizmo(ed) {
                to(ed, c + Vec3::X * (size * ARROW_LENGTH * 0.8 + 2.0));
            }
        }
        100 => buttons.release(left),
        102 => {
            println!("after the x arrow, 2 m: {:?}", ends(ed));
            ed.undo();
        }
        // the green square moves it across the ground
        106 => {
            if let Some((c, size)) = gizmo(ed) {
                to(ed, plane_center(Part::PlaneXZ, c, size));
                buttons.press(left);
            }
        }
        110 => {
            if let Some((c, size)) = gizmo(ed) {
                to(ed, plane_center(Part::PlaneXZ, c, size) + Vec3::new(1.0, 0.0, 2.0));
            }
        }
        114 => buttons.release(left),
        116 => {
            println!("after the ground square, 1 m and 2 m: {:?}", ends(ed));
            ed.undo();
        }
        // a quarter turn on the ring
        120 => {
            if let Some((c, size)) = gizmo(ed) {
                to(ed, ring_point(c, size, 135f32.to_radians()));
                buttons.press(left);
            }
        }
        124 => {
            if let Some((c, size)) = gizmo(ed) {
                to(ed, ring_point(c, size, 45f32.to_radians()));
            }
        }
        126 => {
            println!("while turning: {} / {}", status(ed), measure(ed));
            picture(&mut commands, "turn.png");
        }
        128 => buttons.release(left),
        130 => {
            println!("after a quarter turn: {:?}", ends(ed));
            ed.undo();
            println!("after undoing it: {:?}", ends(ed));
        }
        // back in 2D with snapping off: a wall from a corner lines up at 90 degrees by itself
        134 => {
            ed.flip();
            ed.set.grid_snap = false;
            ed.selected = None;
        }
        140 => {
            to(ed, Vec3::new(4.0, 0.0, 4.0));
            buttons.press(left);
        }
        144 => to(ed, Vec3::new(8.0, 0.0, 4.05)),
        146 => picture(&mut commands, "guide.png"),
        148 => {
            println!("drawing near 90 degrees: {} target {:?}", status(ed), ed.target.map(|t| ed.doc.point_of(t)));
            ed.cancel_drag();
            buttons.release(left);
            ed.set.grid_snap = true;
        }
        // a gap for the Fix button, and a wall picked for the panel's buttons
        160 => {
            let added = ed.doc.clone();
            ed.doc.add_wall(Snap::Free([4.3, 0.0]), Snap::Free([9.0, 0.0]), DEFAULT_HEIGHT, DEFAULT_THICKNESS);
            ed.finish(added);
            ed.selected = ed.doc.walls.keys().next().copied();
            ed.touch();
        }
        170 => println!("problems: {:?}", ed.issues.iter().map(|i| i.what.clone()).collect::<Vec<_>>()),
        // a texture from the browser onto a wall in 2D, while the Draw tool is on
        172 => {
            println!("textures in the browser: {:?}", ed.library);
            ed.fake_pointer = off_view;
            buttons.press(left);
            if let Some((.., mut i)) = press.iter_mut().find(|(b, ..)| *b == Some(&Btn::Texture(0))) { *i = Interaction::Pressed; }
        }
        175 => {
            let _ = thumb;
        }
        176 => to(ed, Vec3::new(1.0, 0.0, 0.0)),
        180 => {
            println!("holding it over a wall: {} / preview {:?} / undo steps {}", status(ed), ed.preview, ed.undo.len());
            picture(&mut commands, "drag.png");
        }
        182 => buttons.release(left),
        184 => println!("dropped: {} / {} / undo steps {}", status(ed), on_walls(ed), ed.undo.len()),
        // Shift: a fill from the wall at x 2, which stops at the blue wall
        186 => {
            ed.fake_pointer = off_view;
            buttons.press(left);
            if let Some((.., mut i)) = press.iter_mut().find(|(b, ..)| *b == Some(&Btn::Texture(3))) { *i = Interaction::Pressed; }
        }
        189 => {
            let _ = thumb;
        }
        190 => to(ed, Vec3::new(2.0, 0.0, 1.5)),
        194 => {
            println!("holding it with Shift: {} / preview {:?}", status(ed), ed.preview);
            picture(&mut commands, "flood.png");
        }
        196 => buttons.release(left),
        198 => {
            keyboard.release(KeyCode::ShiftLeft);
            println!("flooded: {} / {} / undo steps {}", status(ed), on_walls(ed), ed.undo.len());
            ed.undo();
            println!("flood undone in one step: {}", on_walls(ed));
            ed.redo();
        }
        // on empty ground nothing happens, and it says so
        200 => {
            ed.fake_pointer = off_view;
            buttons.press(left);
            if let Some((.., mut i)) = press.iter_mut().find(|(b, ..)| *b == Some(&Btn::Texture(1))) { *i = Interaction::Pressed; }
        }
        203 => {
            let _ = thumb;
        }
        204 => to(ed, Vec3::new(-6.0, 0.0, -6.0)),
        208 => println!("over nothing: {} / cursor {:?}", status(ed), ed.icon),
        210 => buttons.release(left),
        212 => println!("after dropping on nothing: {} / undo steps {}", status(ed), ed.undo.len()),
        // pictures dropped on the window from outside, one good and one not a picture
        214 => {
            let folder = std::env::temp_dir();
            let (good, bad) = (folder.join("eza_drive_import.png"), folder.join("eza_drive_notes.txt"));
            let _ = std::fs::write(&bad, "hello");
            let _ = std::fs::write(&good, texture::plain_png([200, 200, 210]));
            files.write(FileDragAndDrop::DroppedFile { window: window_entity, path_buf: bad });
        }
        215 => println!("after a bad import: {}", status(ed)),
        216 => {
            files.write(FileDragAndDrop::DroppedFile { window: window_entity, path_buf: std::env::temp_dir().join("eza_drive_import.png") });
        }
        218 => println!("after importing: {} / {:?}", status(ed), ed.library),
        // a texture whose file has gone is shown as missing and listed as a problem
        220 => {
            let id = ed.doc.walls.keys().last().copied();
            ed.edit(|doc| doc.paint(&id.into_iter().collect::<Vec<_>>(), "textures/gone.png"));
        }
        // the problem list needs a frame or two after the picture has been asked for
        232 => println!("problems: {:?} / broken {:?}", ed.issues.iter().map(|i| i.what.clone()).collect::<Vec<_>>(), ed.broken),
        236 => {
            ed.flip();
            let center = ed.doc.bounds().map(|(lo, hi)| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]);
            if let Some(c) = center {
                ed.selected = None;
                ed.touch();
                ed.eye = Vec3::new(c[0] as f32 - 1.0, 5.5, c[1] as f32 + 9.0);
                ed.yaw = 0.0;
                ed.pitch = -0.45;
            }
        }
        244 => picture(&mut commands, "textured3d.png"),
        // a drop in 3D lands on the wall under the pointer
        248 => {
            ed.fake_pointer = off_view;
            buttons.press(left);
            if let Some((.., mut i)) = press.iter_mut().find(|(b, ..)| *b == Some(&Btn::Texture(1))) { *i = Interaction::Pressed; }
        }
        251 => {
            let _ = thumb;
        }
        252 => to(ed, Vec3::new(1.0, 1.5, 0.1)),
        256 => println!("holding it in 3D: {} / preview {:?}", status(ed), ed.preview),
        258 => buttons.release(left),
        260 => {
            println!("dropped in 3D: {} / {}", status(ed), on_walls(ed));
            ed.undo();
        }
        // a wall made 4 m longer and 2 m taller shows more repeats, not bigger ones
        262 => {
            let (id, _) = ed.doc.walls.iter().next().map(|(id, w)| (*id, w.a)).unwrap_or_default();
            let start = ed.doc.walls.get(&id).map(|w| w.a);
            ed.edit(|doc| {
                if let Some(v) = start {
                    doc.move_vertex(v, [-4.0, 0.0]);
                }
                if let Some(w) = doc.walls.get_mut(&id) {
                    w.height = 5.0;
                }
            });
        }
        268 => picture(&mut commands, "stretched.png"),
        272 => ed.undo(),
        276 => {
            ed.flip();
            ed.selected = ed.doc.walls.keys().next().copied();
            ed.touch();
        }
        _ => {}
    }
}
