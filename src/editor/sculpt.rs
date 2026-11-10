//! The Terrain tool: a brush that raises, lowers, smooths or flattens the ground while the button
//! is held, its outline showing where it lands and how big it is. In 3D the ground is drawn as
//! it is; in 2D it's a height map, darker low and lighter high.
use super::*;
use crate::level::terrain::{Brush, Mode, Point, Shape, PATCH, SPACING};

/// The sizes the Size list offers, in meters across.
pub(super) const SIZES: [f64; 8] = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0];
const MIN_SIZE: f64 = 0.5;
const MAX_SIZE: f64 = 256.0;
const MIN_STRENGTH: f64 = 0.25;
const MAX_STRENGTH: f64 = 20.0;
const STRENGTH_STEP: f64 = 0.25;
/// How far a line of sight is followed looking for the ground, in meters.
const SIGHT: f64 = 4000.0;
/// The ground's look in 3D, and how far under everything the 2D height map lies.
const GROUND_COLOR: Color = Color::srgb(0.34, 0.38, 0.29);
const MAP_DEPTH: f32 = -0.02;

/// A list that drops down from a property.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Menu {
    Size,
    Shape,
}

/// What the Terrain tool is set to, and where it's aimed.
pub(super) struct Sculpt {
    pub brush: Brush,
    /// the list that's open, if one is
    pub menu: Option<Menu>,
    /// a size or shape under the pointer in an open list, shown on the ground before it's picked
    pub peek: Option<(f64, Shape)>,
    /// where the brush is on the ground, and whether the pointer is over the view
    pub aim: Option<[f64; 3]>,
    pub in_view: bool,
    /// Ctrl: the other way (lower for raise), Shift: smooth
    pub ctrl: bool,
    pub shift: bool,
}

impl Sculpt {
    pub fn new() -> Sculpt {
        Sculpt { brush: Brush::default(), menu: None, peek: None, aim: None, in_view: false, ctrl: false, shift: false }
    }

    /// What a stroke would do right now, with the keys held.
    pub fn mode(&self) -> Mode {
        match (self.brush.mode, self.ctrl, self.shift) {
            (_, _, true) => Mode::Smooth,
            (Mode::Raise, true, _) => Mode::Lower,
            (Mode::Lower, true, _) => Mode::Raise,
            (m, ..) => m,
        }
    }

    /// The brush as it would land: with a size or shape from an open list in place of its own.
    fn shown(&self) -> Brush {
        let mut b = self.brush;
        if let Some((size, shape)) = self.peek {
            (b.size, b.shape) = (size, shape);
        }
        b.mode = self.mode();
        b
    }
}

/// The next size up or down: a meter at a time while small, more as it grows.
pub(super) fn next_size(size: f64, up: bool) -> f64 {
    let step = |s: f64| if s < 10.0 { 1.0 } else if s < 20.0 { 2.0 } else if s < 50.0 { 5.0 } else { 10.0 };
    let next = if up {
        let s = step(size);
        (size / s).floor() * s + s
    } else {
        let s = step(size - 1e-9);
        (size / s).ceil() * s - s
    };
    next.clamp(MIN_SIZE, MAX_SIZE)
}

impl Ed {
    pub(super) fn brush_size(&mut self, up: bool) {
        self.sculpt.brush.size = next_size(self.sculpt.brush.size, up);
        self.relight();
    }

    pub(super) fn brush_strength(&mut self, by: i8) {
        let b = &mut self.sculpt.brush;
        b.strength = (step(b.strength, STRENGTH_STEP) + by as f64 * STRENGTH_STEP).clamp(MIN_STRENGTH, MAX_STRENGTH);
    }
}

/// Where the brush is: on the ground under the pointer, or on the level's floor where there's
/// none yet. In 2D it's straight under the pointer.
pub(super) fn aim(ed: &mut Ed, ray: Option<Ray3d>, ground: Option<P>, in_view: bool, ctrl: bool, shift: bool) {
    let terrain = &ed.doc.terrain;
    let on = ray.and_then(|r| {
        let (o, d) = (r.origin, *r.direction);
        terrain.hit([o.x as f64, o.y as f64, o.z as f64], [d.x as f64, d.y as f64, d.z as f64], SIGHT)
    });
    let aim = match (ed.view, on, ground) {
        (View::Top, _, Some(g)) => Some([g[0], terrain.height(g).unwrap_or(0.0), g[1]]),
        (View::Walk, Some(p), _) => Some(p),
        (View::Walk, None, Some(g)) => Some([g[0], 0.0, g[1]]),
        _ => None,
    };
    // the spot the status line gives is on the hill, not on the flat ground under it
    if let Some(a) = aim.filter(|_| in_view) {
        ed.cursor = Some([a[0], a[2]]);
    }
    let s = &mut ed.sculpt;
    // kept while the pointer's away, so a size picked from the list shows where the brush was
    let aim = if in_view { aim } else { s.aim };
    if aim != s.aim || in_view != s.in_view || ctrl != s.ctrl || shift != s.shift {
        (s.aim, s.in_view, s.ctrl, s.shift) = (aim, in_view, ctrl, shift);
        ed.relight();
    }
}

/// A press with the Terrain tool starts a stroke, which works on the ground for as long as the
/// button is held.
pub(super) fn press(ed: &mut Ed) {
    if !ed.picks(Group::Terrain) {
        ed.message = format!("Terrain is {}", if ed.shows(Group::Terrain) { "locked" } else { "hidden" });
        return;
    }
    let Some(at) = ed.sculpt.aim else { return };
    ed.before = Some(ed.doc.clone());
    ed.select(None, None, None);
    ed.message.clear();
    ed.drag = Drag::Sculpt { flat: ed.doc.terrain.height([at[0], at[2]]).unwrap_or(0.0) };
}

/// Works the brush on the ground each frame the button's held, wherever it's aimed.
pub(super) fn work(mut ed: ResMut<Ed>, time: Res<Time>) {
    let Drag::Sculpt { flat } = ed.drag else { return };
    let Some(at) = ed.sculpt.aim.filter(|_| ed.sculpt.in_view) else { return };
    let brush = Brush { mode: ed.sculpt.mode(), ..ed.sculpt.brush };
    // a long frame isn't a big jump in the ground
    let seconds = time.delta_secs().min(0.1) as f64;
    let ed = &mut *ed;
    ed.doc.terrain.sculpt(&brush, [at[0], at[2]], seconds, flat);
    ed.moved(&[], &[]);
}

pub(super) fn status(ed: &Ed) -> Option<String> {
    let doing = |m: Mode| match m {
        Mode::Raise => "Raising the ground",
        Mode::Lower => "Lowering the ground",
        Mode::Smooth => "Smoothing the ground",
        Mode::Flatten => "Flattening the ground",
    };
    if let Drag::Sculpt { .. } = ed.drag {
        return Some(doing(ed.sculpt.mode()).to_string());
    }
    if ed.tool != Tool::Terrain {
        return None;
    }
    let b = &ed.sculpt.brush;
    Some(format!("Terrain - {} - {} {} m", ed.sculpt.mode().name(), b.shape.name(), b.size))
}

pub(super) fn measure(ed: &Ed) -> Option<String> {
    if ed.tool != Tool::Terrain {
        return None;
    }
    let at = ed.sculpt.aim.filter(|_| ed.sculpt.in_view)?;
    // rounded first, so it never says -0.00
    Some(format!("ground {:.2} m", (at[1] * 100.0).round() / 100.0 + 0.0))
}

/// The brush's outline on the ground where it's aimed, following the ground's rise and fall,
/// with a mark in its middle.
pub(super) fn draw(ed: &Ed, top: &mut Gizmos<Overlay>) {
    if ed.tool != Tool::Terrain {
        return;
    }
    let peeking = ed.sculpt.peek.is_some();
    let Some(at) = ed.sculpt.aim.filter(|_| ed.sculpt.in_view || peeking) else { return };
    let b = ed.sculpt.shown();
    let color = match b.mode {
        Mode::Lower => PROBLEM,
        Mode::Smooth | Mode::Flatten => GUIDE,
        Mode::Raise => ACTIVE,
    };
    let lift = if ed.view == View::Top { 0.03 } else { 0.06 };
    let on_ground = |p: P| {
        let h = if ed.view == View::Top { 0.0 } else { ed.doc.terrain.height(p).unwrap_or(0.0) };
        Vec3::new(p[0] as f32, (h + lift) as f32, p[1] as f32)
    };
    let corners = b.shape.outline(b.size);
    for i in 0..corners.len() {
        let (p, q) = (corners[i], corners[(i + 1) % corners.len()]);
        // a long side broken up, so it follows the ground between its ends
        let pieces = ((((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt() / (SPACING / 2.0)).ceil() as usize).max(1);
        for k in 0..pieces {
            let (s, t) = (k as f64 / pieces as f64, (k + 1) as f64 / pieces as f64);
            let a = [at[0] + p[0] + (q[0] - p[0]) * s, at[2] + p[1] + (q[1] - p[1]) * s];
            let c = [at[0] + p[0] + (q[0] - p[0]) * t, at[2] + p[1] + (q[1] - p[1]) * t];
            top.line(on_ground(a), on_ground(c), color);
        }
    }
    let middle = on_ground([at[0], at[2]]);
    let r = (b.size as f32 * 0.03).clamp(0.08, 0.5);
    top.line(middle - Vec3::X * r, middle + Vec3::X * r, color);
    top.line(middle - Vec3::Z * r, middle + Vec3::Z * r, color);
}

/// A patch of ground on screen: as it is for 3D, flat and shaded by height for 2D.
#[derive(Component)]
pub(super) struct GroundMark {
    flat: bool,
}

/// What a patch was drawn from, to tell when it needs drawing again.
pub(super) struct Drawn {
    heights: Vec<f32>,
    solid: (Entity, Handle<Mesh>),
    map: (Entity, Handle<Mesh>),
    range: (f64, f64),
}

/// The level's ground on screen, each patch drawn again when it or a neighbour changes. While
/// the ground's being sculpted the 2D shades keep the heights they started with, so a stroke
/// doesn't draw every patch again each frame.
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ed: Res<Ed>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut made: Local<HashMap<Point, Drawn>>,
    mut looks: Local<Option<(Handle<StandardMaterial>, Handle<StandardMaterial>)>>,
    mut seen: Local<Option<u64>>,
    mut parts: Query<(&GroundMark, &mut Visibility)>,
) {
    // in or out of sight with the view and the Terrain group, without being drawn again
    for (mark, mut v) in &mut parts {
        let want = if ed.shows(Group::Terrain) && mark.flat == (ed.view == View::Top) { Visibility::Inherited } else { Visibility::Hidden };
        if *v != want {
            *v = want;
        }
    }
    if *seen == Some(ed.shape_rev) {
        return;
    }
    *seen = Some(ed.shape_rev);
    let (solid_look, map_look) = looks
        .get_or_insert_with(|| {
            let solid = mats.add(StandardMaterial { base_color: GROUND_COLOR, perceptual_roughness: 0.95, ..default() });
            let map = mats.add(StandardMaterial { base_color: Color::WHITE, unlit: true, ..default() });
            (solid, map)
        })
        .clone();
    let terrain = &ed.doc.terrain;
    let sculpting = matches!(ed.drag, Drag::Sculpt { .. });
    let range = terrain.range().unwrap_or((0.0, 0.0));
    // the shades the patches already have, if they all agree, while a stroke is under way
    let range = match made.values().next() {
        Some(d) if sculpting && made.values().all(|m| m.range == d.range) => d.range,
        _ => range,
    };
    let unmake = |commands: &mut Commands, meshes: &mut Assets<Mesh>, d: Drawn| {
        for (e, mesh) in [d.solid, d.map] {
            commands.entity(e).despawn();
            meshes.remove(&mesh);
        }
    };
    let gone: Vec<Point> = made.keys().filter(|k| !terrain.patches.contains_key(k)).copied().collect();
    let mut redo: BTreeSet<Point> = BTreeSet::new();
    for k in gone {
        if let Some(d) = made.remove(&k) {
            unmake(&mut commands, &mut meshes, d);
        }
        redo.extend(around(k));
    }
    for (k, h) in &terrain.patches {
        match made.get(k) {
            Some(d) if d.heights == *h && d.range == range => {}
            Some(d) if d.range != range => {
                redo.insert(*k);
            }
            _ => redo.extend(around(*k)),
        }
    }
    let shown = |flat: bool| if ed.shows(Group::Terrain) && flat == (ed.view == View::Top) { Visibility::Inherited } else { Visibility::Hidden };
    for k in redo {
        let Some(h) = terrain.patches.get(&k) else { continue };
        if let Some(d) = made.remove(&k) {
            unmake(&mut commands, &mut meshes, d);
        }
        let piece = terrain.piece(k);
        let at = Transform::from_xyz(piece.origin[0] as f32, 0.0, piece.origin[1] as f32);
        let to_mesh = |s: crate::level::shape::Slab| {
            Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, s.positions)
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, s.normals)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, s.uvs)
                .with_inserted_indices(Indices::U32(s.indices))
        };
        let solid_mesh = meshes.add(to_mesh(piece.mesh(false)));
        let map_mesh = meshes.add(to_mesh(piece.mesh(true)).with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, piece.shades(range.0, range.1)));
        let solid = commands.spawn((Mesh3d(solid_mesh.clone()), MeshMaterial3d(solid_look.clone()), at, shown(false), GroundMark { flat: false })).id();
        let map = commands
            .spawn((Mesh3d(map_mesh.clone()), MeshMaterial3d(map_look.clone()), at.with_translation(at.translation + Vec3::Y * MAP_DEPTH), shown(true), GroundMark { flat: true }, bevy::light::NotShadowCaster))
            .id();
        made.insert(k, Drawn { heights: h.clone(), solid: (solid, solid_mesh), map: (map, map_mesh), range });
    }
}

/// A patch and the eight round it, whose edges it shares.
fn around(k: Point) -> impl Iterator<Item = Point> {
    (-1..=1).flat_map(move |dz| (-1..=1).map(move |dx| (k.0 + dx, k.1 + dz)))
}

/// How many square meters of ground there are, for the hierarchy.
pub(super) fn area(ed: &Ed) -> f64 {
    ed.doc.terrain.patches.len() as f64 * (PATCH as f64 * SPACING).powi(2)
}

/// `EZA_EDIT_DRIVE=terrain`: picks a size and shape from their lists, raises a hill holding the
/// button, lowers and smooths with the keys held, undoes, looks at it in 3D, saves, and reads it
/// back. Prints what happened after each step.
#[allow(clippy::too_many_arguments)]
pub(super) fn drive(
    mut commands: Commands,
    mut ed: ResMut<Ed>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut keyboard: ResMut<ButtonInput<KeyCode>>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut press: Query<(&Btn, &mut Interaction)>,
    menus: Query<(&Show, &Node)>,
    grounds: Query<(&GroundMark, &Visibility)>,
    mut closing: MessageWriter<WindowCloseRequested>,
    time: Res<Time>,
    mut frame: Local<u32>,
    mut waiting: Local<f32>,
    mut held_for: Local<f32>,
    mut was: Local<f64>,
) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    if std::env::var("EZA_EDIT_DRIVE").as_deref() != Ok("terrain") {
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
    // a hill held for a set time, whatever the frames take
    let hold = if *frame == 34 { 1.5 } else { 0.5 };
    if (*frame == 34 || *frame == 52) && *held_for < hold {
        *held_for += time.delta_secs();
        return;
    }
    if *frame == 35 || *frame == 53 {
        *held_for = 0.0;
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
        if let Some((_, mut interaction)) = press.iter_mut().find(|(b, _)| **b == btn) {
            *interaction = Interaction::Pressed;
        }
    };
    let open = |m: Menu| menus.iter().any(|(s, n)| matches!(s, Show::Menu(x) if *x == m) && n.display != Display::None);
    fn t(ed: &Ed) -> &crate::level::terrain::Terrain {
        &ed.doc.terrain
    }
    let middle = |ed: &Ed| t(ed).point((0, 0));
    let left = MouseButton::Left;
    match *frame {
        5 => {
            ed.top_center = Vec2::new(0.0, 0.0);
            ed.top_zoom = 40.0;
            ed.relight();
        }
        10 => keyboard.press(KeyCode::KeyG),
        12 => keyboard.release(KeyCode::KeyG),
        14 => println!("tool: {} / {}", super::status(ed), ed.tool == Tool::Terrain),
        // a size and a shape from their lists
        16 => press_btn(Btn::Menu(Menu::Size)),
        19 => {
            println!("size list open: {}", open(Menu::Size));
            press_btn(Btn::BrushSizeTo(4));
        }
        22 => {
            println!("size: {} / list open: {}", ed.sculpt.brush.size, open(Menu::Size));
            press_btn(Btn::Menu(Menu::Shape));
        }
        25 => press_btn(Btn::BrushShape(0)),
        28 => {
            println!("shape: {} / {}", ed.sculpt.brush.shape.name(), super::status(ed));
            to(ed, Vec3::ZERO);
        }
        // held a second and a half: the middle goes up three meters, at two meters a second
        30 => println!("aim: {}", measure(ed).unwrap_or_default()),
        32 => buttons.press(left),
        33 => println!("held: {}", super::status(ed)),
        36 => buttons.release(left),
        38 => {
            *was = middle(ed);
            println!("raised: middle about three meters {} / patches {} / undo {}", (2.8..3.8).contains(&*was), t(ed).patches.len(), ed.undo.len());
        }
        // Ctrl lowers it again, a little, held a moment
        40 => keyboard.press(KeyCode::ControlLeft),
        42 => println!("with ctrl: {}", ed.sculpt.mode().name()),
        44 => buttons.press(left),
        46 => buttons.release(left),
        48 => {
            keyboard.release(KeyCode::ControlLeft);
            println!("lowered: lower {} / undo {}", middle(ed) < *was, ed.undo.len());
        }
        // Shift smooths it, held half a second
        50 => keyboard.press(KeyCode::ShiftLeft),
        51 => buttons.press(left),
        54 => buttons.release(left),
        56 => {
            keyboard.release(KeyCode::ShiftLeft);
            println!("smoothed: undo {}", ed.undo.len());
            press_btn(Btn::Undo);
        }
        58 => {
            println!("undone: undo {}", ed.undo.len());
            press_btn(Btn::Undo);
        }
        59 => press_btn(Btn::Undo),
        60 => {
            println!("all undone: patches {} / undo {}", t(ed).patches.len(), ed.undo.len());
            press_btn(Btn::Redo);
        }
        62 => println!("redone: middle as raised {} / undo {}", (middle(ed) - *was).abs() < 1e-6, ed.undo.len()),
        // a second, square, hill beside it, as big as the ] key makes it
        64 => {
            press_btn(Btn::Menu(Menu::Shape));
        }
        66 => press_btn(Btn::BrushShape(1)),
        68 => keyboard.press(KeyCode::BracketRight),
        70 => {
            keyboard.release(KeyCode::BracketRight);
            println!("square: {} / {}", ed.sculpt.brush.shape.name(), ed.sculpt.brush.size);
            to(ed, Vec3::new(12.0, 0.0, 0.0));
        }
        72 => buttons.press(left),
        76 => buttons.release(left),
        78 => println!("second hill: up {} / patches {}", t(ed).point((12, 0)) > 0.0, t(ed).patches.len()),
        82 => {
            let flat = grounds.iter().filter(|(g, v)| g.flat && **v != Visibility::Hidden).count();
            println!("2D height map: patches shown {}", flat);
            shot(&mut commands, "terrain_2d.png");
        }
        86 => {
            ed.fake_pointer = None;
            ed.relight();
        }
        90 => {
            ed.flip();
            (ed.eye, ed.yaw, ed.pitch) = (Vec3::new(4.0, 8.0, 16.0), 0.0, -0.45);
            ed.relight();
        }
        104 => {
            let solid = grounds.iter().filter(|(g, v)| !g.flat && **v != Visibility::Hidden).count();
            println!("3D ground: patches shown {}", solid);
            shot(&mut commands, "terrain_3d.png");
        }
        // in 3D the brush lands on the hill, not under it
        106 => to(ed, Vec3::new(0.0, t(ed).point((0, 0)) as f32, 0.0)),
        108 => shot(&mut commands, "terrain_brush_3d.png"),
        112 => {
            let on = ed.sculpt.aim.is_some_and(|a| (a[1] - t(ed).point((0, 0))).abs() < 0.2);
            println!("aimed on the hill: {}", on);
            ed.fake_pointer = None;
            ed.flip();
        }
        114 => press_btn(Btn::Save),
        118 => {
            let back = Level::load(&ed.path).map(|l| format!("patches {} same {}", l.terrain.patches.len(), l.terrain == ed.doc.terrain)).unwrap_or_else(|e| e);
            println!("saved: {} / {}", back, ed.message);
        }
        120 => {
            closing.write(WindowCloseRequested { window: window_entity });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_step_finely_while_small() {
        assert_eq!(next_size(8.0, true), 9.0);
        assert_eq!(next_size(8.0, false), 7.0);
        assert_eq!(next_size(10.0, true), 12.0);
        assert_eq!(next_size(10.0, false), 9.0);
        assert_eq!(next_size(50.0, false), 45.0);
        assert_eq!(next_size(8.5, true), 9.0);
        assert_eq!(next_size(256.0, true), 256.0);
        assert_eq!(next_size(1.0, false), 0.5);
    }
}
