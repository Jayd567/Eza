//! The modeler: sculpting a model out of clay, and painting it. It opens over the level, the
//! way the texture drawer does, with its tools along the top, its brush in the panel on the right
//! and the model in the middle, turned with the right mouse button. Models are kept beside the
//! level, in its `models` folder, and the paints saved to paint them with in its `materials`
//! folder.
use super::drawer::PALETTE;
use super::*;
use crate::clay::{Brush, Clay, Grab, Layer, Paint, Symmetry, Tool as Shaper, V, MAX_DEPTH, MIN_DEPTH};
use bevy::asset::uuid_handle;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::{Shader, ShaderRef};

/// Where the model stands, well away from the level, and the layer only it is drawn on.
pub(super) const CLAY_AT: Vec3 = Vec3::new(0.0, -2000.0, 0.0);
pub(super) const CLAY_LAYER: usize = 4;
const FOLDER: &str = "models";
const MATERIALS: &str = "materials";
const UNDO_STEPS: usize = 40;
/// A new model: a ball this many meters across its middle, its triangles halved this often.
const BALL_RADIUS: f32 = 0.5;
const BALL_STEPS: u32 = 5;
const MIN_SIZE: f32 = 0.02;
const MAX_SIZE: f32 = 4.0;
const MIN_DETAIL: f32 = 0.005;
const MAX_DETAIL: f32 = 0.5;
const MAX_COPIES: u32 = 16;
/// How dark fully masked clay is drawn.
const MASKED: f32 = 0.35;

/// The lines drawn on the model: the brush's ring, and its copies'.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub(super) struct ClayLines;

/// The modeler's buttons.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum CBtn {
    Tool(u8),
    MirrorX,
    MirrorY,
    Copies(i8),
    Size(i8),
    Strength(i8),
    Detail(i8),
    Undo,
    Redo,
    Done,
    /// the next or previous model in the folder
    Step(i8),
    New,
    ClearMask,
    InvertMask,
    /// which the paint brush puts down: 0 color, 1 depth, 2 roughness
    Channel(u8),
    /// one of the colors on offer
    Swatch(u8),
    Depth(i8),
    Rough(i8),
    /// the next or previous saved material
    Material(i8),
    SaveMaterial,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum CField {
    Name,
    Triangles,
    Copies,
    Size,
    Strength,
    Detail,
    Color,
    Depth,
    Rough,
    Material,
}

/// Parts of the modeler on screen: all of it, and the gap the model shows through.
#[derive(Component, Clone, Copy, PartialEq)]
pub(super) enum CPart {
    Root,
    View,
    /// the paint brush's rows, shown while it's the brush
    Paint,
}

/// One of the colors on offer, as a square of it.
#[derive(Component)]
pub(super) struct CSwatch;

/// What the clay's shader is told, besides the model: from where the model stands to the
/// screen, the camera, and the lights (the way to each, and how bright).
#[derive(ShaderType, Clone, Copy, Default, Debug)]
pub(super) struct ClayLook {
    clip: Mat4,
    eye: Vec4,
    key: Vec4,
    fill: Vec4,
    rim: Vec4,
}

/// What clay is drawn with: lit the way the engine lights things, but with each corner's own
/// roughness, which the engine's materials can't take from a model's corners.
#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub(super) struct ClayMaterial {
    #[uniform(0)]
    look: ClayLook,
}

const CLAY_SHADER: Handle<Shader> = uuid_handle!("8f4b2c61-3d7e-4a90-b5c8-1e6f0a2d9b47");

impl Material for ClayMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(CLAY_SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(CLAY_SHADER)
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(_: &MaterialPipeline, descriptor: &mut RenderPipelineDescriptor, layout: &MeshVertexBufferLayoutRef, _: MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0), Mesh::ATTRIBUTE_NORMAL.at_shader_location(1), Mesh::ATTRIBUTE_COLOR.at_shader_location(2)])?];
        Ok(())
    }
}

/// The clay's shader: each corner's color, and its roughness in the color's fourth number.
const CLAY_WGSL: &str = r#"
struct Look {
    clip: mat4x4<f32>,
    eye: vec4<f32>,
    key: vec4<f32>,
    fill: vec4<f32>,
    rim: vec4<f32>,
};

@group(3) @binding(0) var<uniform> look: Look;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) paint: vec4<f32>,
};

const PI: f32 = 3.14159265;

@vertex
fn vertex(@location(0) at: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) paint: vec4<f32>) -> Out {
    var out: Out;
    out.clip = look.clip * vec4<f32>(at, 1.0);
    out.at = at;
    out.normal = normal;
    out.paint = paint;
    return out;
}

// one light: the clay's own color where it faces the light, and a highlight as tight as the
// paint is glossy
fn lit(base: vec3<f32>, rough: f32, n: vec3<f32>, v: vec3<f32>, light: vec4<f32>, tint: vec3<f32>) -> vec3<f32> {
    let l = normalize(light.xyz);
    let nl = max(dot(n, l), 0.0);
    if nl <= 0.0 {
        return vec3<f32>(0.0);
    }
    let h = normalize(l + v);
    let nh = max(dot(n, h), 0.0);
    let nv = max(dot(n, v), 1e-3);
    let a = rough * rough;
    let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let ndf = a2 / (PI * d * d);
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let g = nl / (nl * (1.0 - k) + k) * nv / (nv * (1.0 - k) + k);
    let f = 0.04 + 0.96 * pow(1.0 - max(dot(h, v), 0.0), 5.0);
    let spec = ndf * g * f / (4.0 * nl * nv + 1e-4);
    return tint * light.w * nl * (base * (1.0 - f) + vec3<f32>(spec * PI));
}

@fragment
fn fragment(in: Out, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    var n = normalize(in.normal);
    if !front {
        n = -n;
    }
    let v = normalize(look.eye.xyz - in.at);
    let rough = clamp(in.paint.a, 0.08, 1.0);
    let base = in.paint.rgb;
    var color = base * 0.08;
    color += lit(base, rough, n, v, look.key, vec3<f32>(1.0, 0.97, 0.92));
    color += lit(base, rough, n, v, look.fill, vec3<f32>(1.0, 1.0, 1.0));
    color += lit(base, rough, n, v, look.rim, vec3<f32>(0.75, 0.85, 1.0));
    // the room round the model, caught at the edges of glossy paint
    let edge = 0.04 + 0.96 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
    color += vec3<f32>(0.2, 0.22, 0.26) * edge * (1.0 - rough) * (1.0 - rough);
    return vec4<f32>(color, 1.0);
}
"#;

/// Readies what clay is drawn with. For the editor's own start-up to call.
pub(super) fn plugin(app: &mut App) {
    app.world_mut().resource_mut::<Assets<Shader>>().insert(CLAY_SHADER.id(), Shader::from_wgsl(CLAY_WGSL, "eza://editor/clay.wgsl")).ok();
    app.add_plugins(MaterialPlugin::<ClayMaterial>::default());
}

/// sRGB to the light the graphics card works in.
fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// The model's shape on screen.
#[derive(Component)]
pub(super) struct ClayMark;

/// One of the model's lights, by where it shines from as the camera sees it: right, up, and
/// toward the camera.
#[derive(Component)]
pub(super) struct ClayLight(pub(super) Vec3);

/// A stroke under way: the model before it, and what the Move brush is holding.
enum Stroke {
    Dab { before: Clay, other_way: bool, tool: Shaper },
    /// `from` is where it was grabbed, `facing` the way the camera looked then
    Move { before: Clay, grab: Grab, from: Vec3, facing: Vec3 },
    Paint { before: Clay, other_way: bool, smooth: bool, layer: Layer },
}

/// A model open in the modeler.
pub(super) struct Session {
    pub clay: Clay,
    pub name: String,
    pub brush: Brush,
    pub sym: Symmetry,
    pub paint: Paint,
    /// the saved material the paint was picked from, until it's changed
    pub material: Option<String>,
    /// the camera: turned round the model, tipped, how far back, and what it looks at
    yaw: f32,
    pitch: f32,
    dist: f32,
    target: Vec3,
    undo: Vec<Clay>,
    redo: Vec<Clay>,
    stroke: Option<Stroke>,
    /// where the brush is on the model
    pub aim: Option<V>,
    /// bumped whenever the shape or the mask changes, for drawing it again
    rev: u64,
    pub unsaved: bool,
    /// the gap the model shows through, on screen
    view: Rect,
    /// Ctrl and Shift, held
    ctrl: bool,
    shift: bool,
}

impl Session {
    fn new(clay: Clay, name: String) -> Session {
        Session { clay, name, brush: Brush::default(), sym: Symmetry::default(), paint: Paint::default(), material: None, yaw: 0.5, pitch: -0.3, dist: 2.6, target: Vec3::ZERO, undo: vec![], redo: vec![], stroke: None, aim: None, rev: 1, unsaved: false, view: Rect::default(), ctrl: false, shift: false }
    }

    fn camera(&self) -> Transform {
        let turn = Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0);
        let middle = CLAY_AT + self.target;
        Transform::from_translation(middle + turn * Vec3::Z * self.dist).looking_at(middle, Vec3::Y)
    }

    /// What a stroke would do right now: Shift smooths, whatever the brush. The paint brush
    /// smooths the paint instead.
    pub fn tool(&self) -> Shaper {
        if self.shift && !matches!(self.brush.tool, Shaper::Mask | Shaper::Paint) { Shaper::Smooth } else { self.brush.tool }
    }

    fn changed(&mut self, before: Clay) {
        if before != self.clay {
            self.undo.push(before);
            if self.undo.len() > UNDO_STEPS {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.unsaved = true;
        }
    }

    fn step_back(&mut self, redo: bool) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        if let Some(c) = from.pop() {
            to.push(std::mem::replace(&mut self.clay, c));
            self.rev += 1;
            self.unsaved = true;
        }
    }

    pub fn undo_steps(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}

fn folder(level: &Path) -> PathBuf {
    level.parent().unwrap_or(Path::new("")).join(FOLDER)
}

fn file(level: &Path, name: &str) -> PathBuf {
    // a plain file name, so nothing outside the folder is ever read or written
    let name = if crate::level::tiles::plain_name(name) { name } else { "Model" };
    folder(level).join(format!("{}.model", name))
}

/// The models beside the level, by name, in order.
fn names(level: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(folder(level))
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "model")).filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_string())).collect())
        .unwrap_or_default();
    found.sort();
    found
}

fn material_folder(level: &Path) -> PathBuf {
    level.parent().unwrap_or(Path::new("")).join(MATERIALS)
}

fn material_file(level: &Path, name: &str) -> PathBuf {
    let name = if crate::level::tiles::plain_name(name) { name } else { "Material" };
    material_folder(level).join(format!("{}.paint", name))
}

/// The saved materials beside the level, by name, in order.
fn material_names(level: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(material_folder(level))
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "paint")).filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_string())).collect())
        .unwrap_or_default();
    found.sort();
    found
}

/// A material as words, a line to each part of it.
fn paint_text(p: &Paint) -> String {
    let on: Vec<&str> = [(p.colors, "color"), (p.raises, "depth"), (p.roughens, "rough")].into_iter().filter(|(on, _)| *on).map(|(_, w)| w).collect();
    format!("color {:.4} {:.4} {:.4}\nrough {:.3}\ndepth {:.4}\npaints {}\n", p.color[0], p.color[1], p.color[2], p.rough, p.depth, on.join(" "))
}

fn paint_from_text(text: &str) -> Option<Paint> {
    let mut p = Paint::default();
    let mut paints = None;
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let key = words.next();
        let rest: Vec<&str> = words.collect();
        let num = |i: usize| rest.get(i).and_then(|w| w.parse::<f32>().ok()).filter(|x| x.is_finite());
        match key {
            Some("color") => p.color = [num(0)?.clamp(0.0, 1.0), num(1)?.clamp(0.0, 1.0), num(2)?.clamp(0.0, 1.0)],
            Some("rough") => p.rough = num(0)?.clamp(0.0, 1.0),
            Some("depth") => p.depth = num(0)?.clamp(MIN_DEPTH, MAX_DEPTH),
            Some("paints") => paints = Some(rest.clone()),
            _ => {}
        }
    }
    if let Some(on) = paints {
        (p.colors, p.raises, p.roughens) = (on.contains(&"color"), on.contains(&"depth"), on.contains(&"rough"));
    }
    Some(p)
}

fn fresh_name(level: &Path) -> String {
    let taken = names(level);
    (1..).map(|n| format!("Model {}", n)).find(|n| !taken.contains(n)).unwrap_or_default()
}

fn write(level: &Path, s: &Session) -> Result<(), String> {
    std::fs::create_dir_all(folder(level)).map_err(|e| e.to_string())?;
    std::fs::write(file(level, &s.name), s.clay.to_bytes()).map_err(|e| e.to_string())
}

/// Keeps an open model's unsaved work when the window closes.
pub(super) fn keep(ed: &Ed) {
    if let Some(s) = ed.model.as_ref().filter(|s| s.unsaved) {
        if let Err(e) = write(&ed.path, s) {
            eprintln!("couldn't keep the model {}: {}", s.name, e);
        }
    }
}

impl Ed {
    /// Saves the open model, if it's changed. Whether it's safe to go on.
    fn save_model(&mut self) -> bool {
        let Some(s) = self.model.as_mut().filter(|s| s.unsaved) else { return true };
        match write(&self.path, s) {
            Ok(()) => {
                s.unsaved = false;
                true
            }
            Err(e) => {
                self.message = format!("Couldn't save {}, nothing was lost: {}", s.name, e);
                false
            }
        }
    }

    /// Opens the modeler: on a model by name, or else on the first one beside the level, or on a
    /// new ball of clay if there's none yet.
    pub(super) fn open_model(&mut self, name: Option<String>) {
        if !self.save_model() {
            return;
        }
        let name = name.or_else(|| names(&self.path).into_iter().next());
        let session = match name {
            Some(name) => match std::fs::read(file(&self.path, &name)).map_err(|e| e.to_string()).and_then(|b| Clay::from_bytes(&b)) {
                Ok(clay) => Session::new(clay, name),
                Err(why) => {
                    self.message = format!("Can't open {}: {}", name, why);
                    return;
                }
            },
            None => Session::new(Clay::ball(BALL_RADIUS, BALL_STEPS), fresh_name(&self.path)),
        };
        // the brush and the mirrors carry over from the model before
        let kept = self.model.as_ref().map(|m| (m.brush, m.sym));
        self.model = Some(session);
        if let (Some((brush, sym)), Some(m)) = (kept, self.model.as_mut()) {
            (m.brush, m.sym) = (brush, sym);
        }
        self.cancel_drag();
        self.marking = None;
        self.modeling = true;
        self.drawing = true;
        self.message.clear();
    }

    fn new_model(&mut self) {
        if !self.save_model() {
            return;
        }
        let mut s = Session::new(Clay::ball(BALL_RADIUS, BALL_STEPS), fresh_name(&self.path));
        if let Some(m) = &self.model {
            (s.brush, s.sym) = (m.brush, m.sym);
        }
        // kept from the start, so it's there to come back to
        s.unsaved = true;
        self.model = Some(s);
        self.save_model();
    }

    fn step_model(&mut self, by: i8) {
        let Some(now) = self.model.as_ref().map(|m| m.name.clone()) else { return };
        if !self.save_model() {
            return;
        }
        let all = names(&self.path);
        if all.is_empty() {
            return;
        }
        let at = all.iter().position(|n| *n == now).unwrap_or(0) as i64;
        let next = all[(at + by as i64).rem_euclid(all.len() as i64) as usize].clone();
        if next != now {
            self.open_model(Some(next));
        }
    }

    /// Keeps the paint brush as a material, to paint with again.
    fn save_material(&mut self) {
        let Some(s) = self.model.as_mut() else { return };
        let taken = material_names(&self.path);
        let name = s.material.clone().unwrap_or_else(|| (1..).map(|n| format!("Material {}", n)).find(|n| !taken.contains(n)).unwrap_or_default());
        let saved = std::fs::create_dir_all(material_folder(&self.path)).and_then(|_| std::fs::write(material_file(&self.path, &name), paint_text(&s.paint)));
        match saved {
            Ok(()) => {
                self.message = format!("{} is in the materials", name);
                s.material = Some(name);
            }
            Err(e) => self.message = format!("Couldn't save {}: {}", name, e),
        }
    }

    /// Paints with the next or previous saved material.
    fn step_material(&mut self, by: i8) {
        let Some(s) = self.model.as_mut() else { return };
        let all = material_names(&self.path);
        if all.is_empty() {
            return;
        }
        let at = s.material.as_ref().and_then(|m| all.iter().position(|n| n == m));
        let next = match at {
            Some(i) => (i as i64 + by as i64).rem_euclid(all.len() as i64) as usize,
            None if by > 0 => 0,
            None => all.len() - 1,
        };
        let name = all[next].clone();
        match std::fs::read_to_string(material_file(&self.path, &name)).ok().as_deref().and_then(paint_from_text) {
            Some(p) => {
                s.paint = p;
                s.material = Some(name);
                s.brush.tool = Shaper::Paint;
            }
            None => self.message = format!("Can't read the material {}", name),
        }
    }

    fn close_model(&mut self) {
        if !self.save_model() {
            return;
        }
        if let Some(s) = self.model.take() {
            self.message = format!("{} is in the models", s.name);
        }
        self.modeling = false;
        self.drawing = false;
        self.ball_rect = None;
        self.clay_cam = None;
        self.touch();
    }
}

/// The next value up or down a scale that grows by a quarter each step, tidied to two figures.
pub(super) fn scaled(x: f32, up: bool, lo: f32, hi: f32) -> f32 {
    let next = if up { x * 1.25 } else { x / 1.25 };
    let digits = 10f32.powf(next.abs().log10().floor() - 1.0);
    ((next / digits).round() * digits).clamp(lo, hi)
}

pub(super) fn press(ed: &mut Ed, btn: CBtn) {
    match btn {
        CBtn::Done => return ed.close_model(),
        CBtn::Step(by) => return ed.step_model(by),
        CBtn::New => return ed.new_model(),
        _ => {}
    }
    if ed.model.as_ref().is_some_and(|s| s.stroke.is_some()) {
        return;
    }
    match btn {
        CBtn::Material(by) => return ed.step_material(by),
        CBtn::SaveMaterial => return ed.save_material(),
        _ => {}
    }
    let Some(s) = ed.model.as_mut() else { return };
    let paint = s.paint;
    match btn {
        CBtn::Tool(i) => s.brush.tool = Shaper::ALL[i as usize % Shaper::ALL.len()],
        CBtn::MirrorX => s.sym.x = !s.sym.x,
        CBtn::MirrorY => s.sym.y = !s.sym.y,
        CBtn::Copies(by) => s.sym.radial = (s.sym.radial as i64 + by as i64).clamp(1, MAX_COPIES as i64) as u32,
        CBtn::Size(by) => s.brush.size = scaled(s.brush.size, by > 0, MIN_SIZE, MAX_SIZE),
        CBtn::Strength(by) => s.brush.strength = ((s.brush.strength * 20.0).round() / 20.0 + by as f32 * 0.05).clamp(0.05, 1.0),
        CBtn::Detail(by) => s.brush.detail = scaled(s.brush.detail, by > 0, MIN_DETAIL, MAX_DETAIL),
        CBtn::Undo => s.step_back(false),
        CBtn::Redo => s.step_back(true),
        CBtn::ClearMask | CBtn::InvertMask => {
            let before = s.clay.clone();
            if btn == CBtn::ClearMask { s.clay.clear_mask() } else { s.clay.invert_mask() }
            s.rev += 1;
            s.changed(before);
        }
        CBtn::Channel(c) => {
            let p = &mut s.paint;
            let mut on = [p.colors, p.raises, p.roughens];
            on[c as usize % 3] = !on[c as usize % 3];
            // it always paints something
            if on.iter().any(|x| *x) {
                (p.colors, p.raises, p.roughens) = (on[0], on[1], on[2]);
            }
            s.brush.tool = Shaper::Paint;
        }
        CBtn::Swatch(i) => {
            s.paint.color = PALETTE[i as usize % PALETTE.len()].map(|c| c as f32 / 255.0);
            s.paint.colors = true;
            s.brush.tool = Shaper::Paint;
        }
        CBtn::Depth(by) => s.paint.depth = scaled(s.paint.depth, by > 0, MIN_DEPTH, MAX_DEPTH),
        CBtn::Rough(by) => s.paint.rough = ((s.paint.rough * 20.0).round() / 20.0 + by as f32 * 0.05).clamp(0.0, 1.0),
        CBtn::Done | CBtn::Step(_) | CBtn::New | CBtn::Material(_) | CBtn::SaveMaterial => {}
    }
    // a material changed is a material of its own, not yet saved
    if s.paint != paint {
        s.material = None;
    }
}

pub(super) fn is_on(ed: &Ed, btn: CBtn) -> bool {
    let Some(s) = &ed.model else { return false };
    match btn {
        CBtn::Tool(i) => s.brush.tool as u8 == i,
        CBtn::MirrorX => s.sym.x,
        CBtn::MirrorY => s.sym.y,
        CBtn::Channel(0) => s.paint.colors,
        CBtn::Channel(1) => s.paint.raises,
        CBtn::Channel(2) => s.paint.roughens,
        _ => false,
    }
}

/// A color as it's written: #RRGGBB.
fn hex(c: [f32; 3]) -> String {
    let b = c.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{:02X}{:02X}{:02X}", b[0], b[1], b[2])
}

pub(super) fn enabled(ed: &Ed, btn: CBtn) -> bool {
    let Some(s) = &ed.model else { return true };
    match btn {
        CBtn::Undo => !s.undo.is_empty(),
        CBtn::Redo => !s.redo.is_empty(),
        _ => true,
    }
}

pub(super) fn field(ed: &Ed, f: CField) -> String {
    let Some(s) = &ed.model else { return String::new() };
    match f {
        CField::Name => s.name.clone(),
        CField::Triangles => s.clay.tris.len().to_string(),
        CField::Copies => s.sym.radial.to_string(),
        CField::Size => format!("{:.2} m", s.brush.size),
        CField::Strength => format!("{:.0}%", s.brush.strength * 100.0),
        CField::Detail => format!("{:.1} cm", s.brush.detail * 100.0),
        CField::Color => hex(s.paint.color),
        CField::Depth => format!("{:.1} cm", s.paint.depth * 100.0),
        CField::Rough => format!("{:.0}%", s.paint.rough * 100.0),
        CField::Material => s.material.clone().unwrap_or_else(|| "None".to_string()),
    }
}

pub(super) fn setup(mut commands: Commands, fonts: Res<Fonts>, mut meshes: ResMut<Assets<Mesh>>, mut clays: ResMut<Assets<ClayMaterial>>, mut gizmos: ResMut<GizmoConfigStore>) {
    let fonts = fonts.clone();
    let lines = gizmos.config_mut::<ClayLines>().0;
    lines.render_layers = RenderLayers::layer(CLAY_LAYER);
    lines.depth_bias = -1.0;
    lines.line.width = 2.0;
    let layer = RenderLayers::layer(CLAY_LAYER);
    // the clay's color and roughness come from its corners, darker where it's masked
    let material = clays.add(ClayMaterial { look: ClayLook::default() });
    // stands in until a model is opened
    let empty = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3])
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 1.0, 0.0]; 3])
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32; 4]; 3]);
    commands.spawn((Mesh3d(meshes.add(empty)), MeshMaterial3d(material), Transform::from_translation(CLAY_AT), Visibility::Hidden, layer.clone(), NoFrustumCulling, NotShadowCaster, ClayMark));
    // lit so its shape reads from any side: a light that looks where the camera looks, one a
    // little above and to the left of that, and a cooler one from behind to pick out the edge
    let light = |illuminance: f32, color: Color| DirectionalLight { illuminance, color, shadow_maps_enabled: false, ..default() };
    commands.spawn((light(1200.0, Color::WHITE), Transform::default(), layer.clone(), ClayLight(Vec3::new(0.0, 0.0, 1.0))));
    commands.spawn((light(8000.0, Color::srgb(1.0, 0.97, 0.92)), Transform::default(), layer.clone(), ClayLight(Vec3::new(-1.0, 1.2, 0.6))));
    commands.spawn((light(2500.0, Color::srgb(0.75, 0.85, 1.0)), Transform::default(), layer, ClayLight(Vec3::new(0.9, 0.3, -1.0))));

    let row = || Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), padding: UiRect::left(Val::Px(PAD_X)), ..default() };
    commands
        .spawn((
            Node { position_type: PositionType::Absolute, left: Val::Px(0.0), right: Val::Px(0.0), top: Val::Px(0.0), bottom: Val::Px(STATUS_HEIGHT), flex_direction: FlexDirection::Column, display: Display::None, ..default() },
            GlobalZIndex(4),
            CPart::Root,
        ))
        .with_children(|root| {
            root.spawn((
                Node { height: Val::Px(TOOLBAR_HEIGHT), flex_shrink: 0.0, padding: UiRect::horizontal(Val::Px(PAD_X)), border: UiRect::bottom(Val::Px(1.0)), column_gap: Val::Px(2.0), align_items: AlignItems::Center, ..default() },
                BackgroundColor(BAR),
                BorderColor::all(EDGE),
                clickable(),
            ))
            .with_children(|b| {
                for (i, tool) in Shaper::ALL.iter().enumerate() {
                    if *tool == Shaper::Paint {
                        divider(b);
                    }
                    button(b, &fonts, Btn::Clay(CBtn::Tool(i as u8)), tool.name(), None);
                }
                divider(b);
                button(b, &fonts, Btn::Clay(CBtn::MirrorX), "Mirror X", None);
                button(b, &fonts, Btn::Clay(CBtn::MirrorY), "Mirror Y", None);
                divider(b);
                button(b, &fonts, Btn::Clay(CBtn::Undo), "Undo", None);
                button(b, &fonts, Btn::Clay(CBtn::Redo), "Redo", None);
                b.spawn(Node { flex_grow: 1.0, ..default() });
                button(b, &fonts, Btn::Clay(CBtn::Done), "Done", None);
            });
            root.spawn(Node { flex_grow: 1.0, ..default() }).with_children(|mid| {
                // the model shows through here
                mid.spawn((Node { flex_grow: 1.0, ..default() }, CPart::View));
                mid.spawn((
                    Node { width: Val::Px(PANEL_WIDTH), flex_shrink: 0.0, flex_direction: FlexDirection::Column, border: UiRect::left(Val::Px(1.0)), ..default() },
                    BackgroundColor(PANEL),
                    BorderColor::all(EDGE),
                    clickable(),
                ))
                .with_children(|p| {
                    section(p, &fonts, "Model");
                    property(p, &fonts, "Name", Field::Clay(CField::Name), Some((Btn::Clay(CBtn::Step(-1)), Btn::Clay(CBtn::Step(1)))));
                    property(p, &fonts, "Triangles", Field::Clay(CField::Triangles), None);
                    p.spawn(row()).with_children(|r| {
                        button(r, &fonts, Btn::Clay(CBtn::New), "New Model", None);
                    });
                    section(p, &fonts, "Brush");
                    property(p, &fonts, "Size", Field::Clay(CField::Size), Some((Btn::Clay(CBtn::Size(-1)), Btn::Clay(CBtn::Size(1)))));
                    property(p, &fonts, "Strength", Field::Clay(CField::Strength), Some((Btn::Clay(CBtn::Strength(-1)), Btn::Clay(CBtn::Strength(1)))));
                    property(p, &fonts, "Detail", Field::Clay(CField::Detail), Some((Btn::Clay(CBtn::Detail(-1)), Btn::Clay(CBtn::Detail(1)))));
                    p.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, CPart::Paint)).with_children(|c| {
                        section(c, &fonts, "Paint");
                        c.spawn(row()).with_children(|r| {
                            for (i, name) in ["Color", "Depth", "Rough"].iter().enumerate() {
                                button(r, &fonts, Btn::Clay(CBtn::Channel(i as u8)), name, None);
                            }
                        });
                        c.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: Val::Px(2.0), row_gap: Val::Px(2.0), padding: UiRect::horizontal(Val::Px(PAD_X)), margin: UiRect::vertical(Val::Px(4.0)), flex_shrink: 0.0, ..default() }).with_children(|r| {
                            for (i, c) in PALETTE.iter().enumerate() {
                                r.spawn((
                                    clickable(),
                                    Node { width: Val::Px(18.0), height: Val::Px(18.0), border: UiRect::all(Val::Px(1.0)), flex_shrink: 0.0, ..default() },
                                    BackgroundColor(Color::srgb_u8(c[0], c[1], c[2])),
                                    BorderColor::all(EDGE),
                                    Btn::Clay(CBtn::Swatch(i as u8)),
                                    CSwatch,
                                ));
                            }
                        });
                        property(c, &fonts, "Color", Field::Clay(CField::Color), None);
                        property(c, &fonts, "Depth", Field::Clay(CField::Depth), Some((Btn::Clay(CBtn::Depth(-1)), Btn::Clay(CBtn::Depth(1)))));
                        property(c, &fonts, "Roughness", Field::Clay(CField::Rough), Some((Btn::Clay(CBtn::Rough(-1)), Btn::Clay(CBtn::Rough(1)))));
                        property(c, &fonts, "Material", Field::Clay(CField::Material), Some((Btn::Clay(CBtn::Material(-1)), Btn::Clay(CBtn::Material(1)))));
                        c.spawn(row()).with_children(|r| {
                            button(r, &fonts, Btn::Clay(CBtn::SaveMaterial), "Save Material", None);
                        });
                    });
                    section(p, &fonts, "Symmetry");
                    property(p, &fonts, "Copies", Field::Clay(CField::Copies), Some((Btn::Clay(CBtn::Copies(-1)), Btn::Clay(CBtn::Copies(1)))));
                    section(p, &fonts, "Mask");
                    p.spawn(row()).with_children(|r| {
                        button(r, &fonts, Btn::Clay(CBtn::ClearMask), "Clear", None);
                        button(r, &fonts, Btn::Clay(CBtn::InvertMask), "Invert", None);
                    });
                });
            });
        });
}

fn v3(p: V) -> Vec3 {
    Vec3::from_array(p)
}

/// The modeler's mouse and keys: turning the view, and working the brush on the clay for as
/// long as the button's held.
#[allow(clippy::too_many_arguments)]
pub(super) fn input(
    mut ed: ResMut<Ed>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut motion: MessageReader<MouseMotion>,
    mut wheel: MessageReader<MouseWheel>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    time: Res<Time>,
) {
    let ed = &mut *ed;
    let fake = ed.fake_pointer;
    let Some(s) = ed.model.as_mut() else {
        motion.clear();
        wheel.clear();
        return;
    };
    let (Ok(window), Ok((cam, cam_at))) = (windows.single(), cams.single()) else { return };
    let pointer = fake.or(window.cursor_position());
    let in_view = pointer.is_some_and(|c| s.view.contains(c));
    (s.ctrl, s.shift) = (keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]), keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);

    // turning with the right button, sliding with the middle one or Shift, the wheel for closer
    let moved: Vec2 = motion.read().map(|m| m.delta).sum();
    let rolled: f32 = wheel.read().map(|w| w.y).sum();
    let sliding = buttons.pressed(MouseButton::Middle) || (buttons.pressed(MouseButton::Right) && s.shift);
    if sliding {
        let turn = Quat::from_euler(EulerRot::YXZ, s.yaw, s.pitch, 0.0);
        let per_pixel = s.dist * 0.0012;
        s.target += turn * Vec3::new(-moved.x, moved.y, 0.0) * per_pixel;
    } else if buttons.pressed(MouseButton::Right) {
        s.yaw -= moved.x * 0.006;
        s.pitch = (s.pitch - moved.y * 0.006).clamp(-1.5, 1.5);
    }
    if rolled != 0.0 && in_view {
        s.dist = (s.dist * 0.9f32.powf(rolled)).clamp(0.05, 60.0);
    }

    if s.stroke.is_none() {
        if keys.just_pressed(KeyCode::BracketLeft) {
            s.brush.size = scaled(s.brush.size, false, MIN_SIZE, MAX_SIZE);
        }
        if keys.just_pressed(KeyCode::BracketRight) {
            s.brush.size = scaled(s.brush.size, true, MIN_SIZE, MAX_SIZE);
        }
        if s.ctrl && keys.just_pressed(KeyCode::KeyZ) {
            s.step_back(s.shift);
        }
        if s.ctrl && keys.just_pressed(KeyCode::KeyY) {
            s.step_back(true);
        }
    }

    // where the pointer's line of sight meets the clay
    let ray = pointer.filter(|_| in_view).and_then(|c| cam.viewport_to_world(cam_at, c).ok());
    let sight = ray.map(|r| ((r.origin - CLAY_AT).to_array(), r.direction.to_array()));
    let hit = sight.and_then(|(from, dir)| s.clay.hit(from, dir)).map(|h| h.0);
    if s.stroke.is_none() || !matches!(s.stroke, Some(Stroke::Move { .. })) {
        s.aim = hit;
    }

    // Esc lets go of a stroke as if it never happened
    if keys.just_pressed(KeyCode::Escape) {
        match s.stroke.take() {
            Some(Stroke::Dab { before, .. }) | Some(Stroke::Move { before, .. }) | Some(Stroke::Paint { before, .. }) => {
                s.clay = before;
                s.rev += 1;
            }
            None => {}
        }
    }

    // Alt-click takes the paint off the model, to paint more of the same
    if buttons.just_pressed(MouseButton::Left) && s.stroke.is_none() && alt {
        if let Some((color, rough)) = hit.and_then(|at| s.clay.paint_at(at)) {
            let was = s.paint;
            (s.paint.color, s.paint.rough) = (color, rough);
            if s.paint != was {
                s.material = None;
            }
            s.brush.tool = Shaper::Paint;
        }
    } else if buttons.just_pressed(MouseButton::Left) && s.stroke.is_none() && !buttons.pressed(MouseButton::Right) {
        if let Some(at) = hit {
            let tool = s.tool();
            s.stroke = Some(match tool {
                Shaper::Move => Stroke::Move { before: s.clay.clone(), grab: s.clay.grab(&s.brush, &s.sym, at), from: v3(at), facing: *cam_at.forward() },
                Shaper::Paint => Stroke::Paint { before: s.clay.clone(), other_way: s.ctrl, smooth: s.shift, layer: s.clay.layer() },
                _ => Stroke::Dab { before: s.clay.clone(), other_way: s.ctrl, tool },
            });
        }
    }
    let seconds = time.delta_secs().min(0.1);
    let detail = s.brush.detail;
    match &mut s.stroke {
        Some(Stroke::Dab { other_way, tool, .. }) => {
            if let Some(at) = hit {
                let brush = Brush { tool: *tool, ..s.brush };
                s.clay.dab(&brush, &s.sym, at, seconds, *other_way);
                s.rev += 1;
            }
        }
        Some(Stroke::Paint { other_way, smooth, layer, .. }) => {
            if let Some(at) = hit {
                s.clay.paint(&s.paint, &s.brush, &s.sym, at, seconds, *other_way, *smooth, layer);
                s.rev += 1;
            }
        }
        Some(Stroke::Move { grab, from, facing, .. }) => {
            // the pointer on the flat sheet facing the camera, through where the clay was grabbed
            let on_sheet = ray.and_then(|r| {
                let along = r.direction.dot(*facing);
                (along.abs() > 1e-6).then(|| (r.origin - CLAY_AT) + *r.direction * ((*from - (r.origin - CLAY_AT)).dot(*facing) / along))
            });
            if let Some(p) = on_sheet {
                s.clay.pull(grab, (p - *from).to_array(), detail);
                s.aim = Some(p.to_array());
                s.rev += 1;
            }
        }
        None => {}
    }
    if !buttons.pressed(MouseButton::Left) {
        match s.stroke.take() {
            Some(Stroke::Dab { before, .. }) | Some(Stroke::Move { before, .. }) | Some(Stroke::Paint { before, .. }) => s.changed(before),
            None => {}
        }
    }

    let doing = match (&s.stroke, s.tool()) {
        (Some(Stroke::Move { .. }), _) => "Pulling the clay".to_string(),
        (Some(Stroke::Dab { tool, other_way, .. }), _) => match (tool, other_way) {
            (Shaper::Clay, false) => "Building up clay",
            (Shaper::Clay, true) => "Digging into the clay",
            (Shaper::Smooth, _) => "Smoothing the clay",
            (Shaper::Crease, false) => "Cutting a crease",
            (Shaper::Crease, true) => "Raising a ridge",
            (Shaper::Flatten, _) => "Flattening the clay",
            (Shaper::Mask, false) => "Masking the clay",
            (Shaper::Mask, true) => "Rubbing the mask out",
            (Shaper::Move, _) => "Pulling the clay",
            (Shaper::Paint, _) => "Painting",
        }
        .to_string(),
        (Some(Stroke::Paint { other_way, smooth, .. }), _) => match (*smooth, *other_way, s.paint.colors || s.paint.roughens) {
            (true, _, _) => "Blending the paint",
            (false, false, true) => "Painting",
            (false, true, true) => "Rubbing the paint off",
            (false, false, false) => "Raising the clay",
            (false, true, false) => "Carving into the clay",
        }
        .to_string(),
        (None, tool) => format!("{} - {}", s.name, tool.name()),
    };
    let size = format!("{:.2} m", s.brush.size);
    if ed.draw_status != doing || ed.draw_measure != size {
        (ed.draw_status, ed.draw_measure) = (doing, size);
    }
}

/// The modeler on screen: its panels, the camera on the model, the model's shape kept up to
/// date, and the brush's ring where it would land.
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    mut ed: ResMut<Ed>,
    mut parts: Query<(&CPart, &mut Node, &ComputedNode, &UiGlobalTransform)>,
    mut hidden: Query<&mut Node, (With<BrowserRoot>, Without<CPart>)>,
    mut clays: Query<(&Mesh3d, &MeshMaterial3d<ClayMaterial>, &mut Visibility), With<ClayMark>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut looks: ResMut<Assets<ClayMaterial>>,
    cams: Query<&Camera, With<Camera3d>>,
    mut swatches: Query<(&Btn, &Interaction, &mut BorderColor), With<CSwatch>>,
    mut lines: Gizmos<ClayLines>,
    mut lights: Query<(&ClayLight, &mut Transform)>,
    mut drawn: Local<(u64, String)>,
) {
    let open = ed.model.is_some();
    let mut view = None;
    for (part, mut node, computed, at) in &mut parts {
        match part {
            CPart::Root => {
                let want = if open { Display::Flex } else { Display::None };
                if node.display != want {
                    node.display = want;
                }
            }
            CPart::View => {
                let inverse = computed.inverse_scale_factor();
                view = Some(Rect::from_center_size(at.translation * inverse, computed.size() * inverse));
            }
            CPart::Paint => {
                let want = if ed.model.as_ref().is_some_and(|s| s.brush.tool == Shaper::Paint) { Display::Flex } else { Display::None };
                if node.display != want {
                    node.display = want;
                }
            }
        }
    }
    // the texture browser would show through the gap the model's in, or the hair tool's head
    for mut node in &mut hidden {
        let want = if ed.modeling { Display::None } else { Display::Flex };
        if node.display != want {
            node.display = want;
        }
    }
    let Ok((mesh, material, mut visible)) = clays.single_mut() else { return };
    let want = if open { Visibility::Inherited } else { Visibility::Hidden };
    if *visible != want {
        *visible = want;
    }
    let ed = &mut *ed;
    let Some(s) = ed.model.as_mut() else { return };
    if let Some(v) = view.filter(|v| v.width() > 1.0) {
        s.view = v;
        ed.ball_rect = Some(v);
    }
    let camera = s.camera();
    ed.clay_cam = Some(camera);
    // the lights turn with the camera, so the side being worked on is never in the dark
    for (from, mut at) in &mut lights {
        let middle = CLAY_AT + s.target;
        *at = Transform::from_translation(middle + camera.rotation * from.0 * 5.0).looking_at(middle, Vec3::Y);
    }

    // the color on offer that's being painted with is outlined
    let current = s.paint.color.map(|c| (c * 255.0).round() as u8);
    for (btn, interaction, mut border) in &mut swatches {
        let want = match *btn {
            _ if *interaction != Interaction::None => Color::WHITE,
            Btn::Clay(CBtn::Swatch(i)) if PALETTE[i as usize % PALETTE.len()] == current => ACCENT_HOVER,
            _ => EDGE,
        };
        if border.top != want {
            *border = BorderColor::all(want);
        }
    }
    if let (Some(mut m), Ok(cam)) = (looks.get_mut(&material.0), cams.single()) {
        // worked out from where the model stands, which is far from the middle of the world
        let eye = camera.translation - CLAY_AT;
        let from_stage = Transform { translation: eye, ..camera }.to_matrix().inverse();
        let way = |from: Vec3, bright: f32| (camera.rotation * from.normalize()).extend(bright);
        m.look = ClayLook { clip: cam.clip_from_view() * from_stage, eye: eye.extend(0.0), key: way(Vec3::new(-1.0, 1.2, 0.6), 2.5), fill: way(Vec3::new(0.0, 0.0, 1.0), 0.4), rim: way(Vec3::new(0.9, 0.3, -1.0), 0.8) };
    }

    if *drawn != (s.rev, s.name.clone()) {
        *drawn = (s.rev, s.name.clone());
        let colors: Vec<[f32; 4]> = s.clay.mask.iter().zip(&s.clay.color).zip(&s.clay.rough).map(|((m, c), r)| {
            let shade = 1.0 - (1.0 - MASKED) * m;
            [linear(c[0]) * shade, linear(c[1]) * shade, linear(c[2]) * shade, *r]
        }).collect();
        let shape = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, s.clay.pos.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, s.clay.normals.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
            .with_inserted_indices(Indices::U32(s.clay.tris.iter().flatten().copied().collect()));
        let _ = meshes.insert(&mesh.0, shape);
    }

    // the brush's ring, facing the camera, and a fainter one at each copy
    if let Some(at) = s.aim {
        let facing = camera.rotation;
        let color = match (s.tool(), s.ctrl) {
            (Shaper::Paint, false) if s.shift => GUIDE,
            (Shaper::Paint, false) if s.paint.colors => Color::srgb(s.paint.color[0], s.paint.color[1], s.paint.color[2]),
            (Shaper::Smooth | Shaper::Flatten, _) => GUIDE,
            (Shaper::Mask, false) => TEXT,
            (_, true) => PROBLEM,
            _ => ACTIVE,
        };
        for (i, turn) in s.sym.copies().iter().enumerate() {
            let p = CLAY_AT + v3(crate::clay::turned(turn, at));
            let ink = if i == 0 { color } else { color.with_alpha(0.45) };
            lines.circle(Isometry3d::new(p, facing), s.brush.size / 2.0, ink).resolution(48);
        }
    }
}

/// `EZA_EDIT_DRIVE=model`: opens the modeler on a new ball, builds clay up holding the button,
/// mirrored, pulls a spike out with the Move brush, masks, smooths, undoes and redoes, paints
/// color, depth and roughness, saves a material and picks it again, picks paint off the model,
/// and closes it, then reads the model back. Prints what happened after each step.
#[allow(clippy::too_many_arguments)]
pub(super) fn drive(
    mut commands: Commands,
    mut ed: ResMut<Ed>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut keyboard: ResMut<ButtonInput<KeyCode>>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut press: Query<(&Btn, &mut Interaction)>,
    roots: Query<(&CPart, &Node)>,
    mut closing: MessageWriter<WindowCloseRequested>,
    time: Res<Time>,
    mut frame: Local<u32>,
    mut waiting: Local<f32>,
    mut was: Local<(usize, f32)>,
    mut raised: Local<f32>,
) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    if std::env::var("EZA_EDIT_DRIVE").as_deref() != Ok("model") {
        return;
    }
    let (Ok((cam, cam_at)), Ok((window_entity, mut window))) = (cams.single(), windows.single_mut()) else { return };
    if window.physical_cursor_position().is_some() {
        window.set_physical_cursor_position(None);
    }
    // waits: for Bevy to ready the shaders the first picture needs, and while the button's held
    let wait = match *frame {
        20 => 4.0,
        34 | 54 | 76 | 115 | 125 | 133 | 146 => 0.5,
        _ => 0.0,
    };
    if *waiting < wait {
        *waiting += time.delta_secs();
        return;
    }
    *waiting = 0.0;
    *frame += 1;
    let ed = &mut *ed;
    let to = |ed: &mut Ed, at: Vec3| ed.fake_pointer = cam.world_to_viewport(cam_at, CLAY_AT + at).ok();
    let shot = |commands: &mut Commands, name: &str| {
        if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
        }
    };
    let mut press_btn = |btn: CBtn| {
        if let Some((_, mut interaction)) = press.iter_mut().find(|(b, _)| **b == Btn::Clay(btn)) {
            *interaction = Interaction::Pressed;
        }
    };
    fn clay(ed: &Ed) -> &Clay {
        &ed.model.as_ref().expect("the modeler is open").clay
    }
    // how far out the clay reaches along a line from the middle
    let out = |ed: &Ed, dir: Vec3| clay(ed).hit((dir * 10.0).to_array(), (-dir).to_array()).map_or(0.0, |h| v3(h.0).length());
    let left = MouseButton::Left;
    let front = Vec3::new(0.0, 0.0, BALL_RADIUS);
    let side = Vec3::new(0.35, 0.0, 0.35);
    // the paint where a line from the front meets the clay
    let paint_on = |ed: &Ed, dir: Vec3| {
        let c = clay(ed);
        c.hit((dir * 10.0).to_array(), (-dir).to_array()).and_then(|h| c.paint_at(h.0)).unwrap_or(([0.0; 3], 0.0))
    };
    let blue = PALETTE[20].map(|c| c as f32 / 255.0);
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 0.03);
    let undo_len = |ed: &Ed| ed.model.as_ref().map_or(0, |s| s.undo_steps().0);
    let shown = |part: CPart| roots.iter().any(|(p, n)| *p == part && n.display != Display::None);
    match *frame {
        5 => {
            if let Some((_, mut interaction)) = press.iter_mut().find(|(b, _)| **b == Btn::Model) {
                *interaction = Interaction::Pressed;
            }
        }
        10 => {
            if let Some(s) = ed.model.as_mut() {
                (s.yaw, s.pitch) = (0.0, 0.0);
            }
        }
        14 => {
            let s = ed.model.as_ref();
            println!("open: {} / {} / triangles {} / {}", shown(CPart::Root), super::status(ed), s.map_or(0, |s| s.clay.tris.len()), ed.modeling);
        }
        // clay built up on the front, mirrored left to right, held half a second
        16 => press_btn(CBtn::MirrorX),
        18 => to(ed, Vec3::new(0.25, 0.0, 0.43)),
        30 => println!("aimed: {} / mirror {}", ed.model.as_ref().is_some_and(|s| s.aim.is_some()), ed.model.as_ref().is_some_and(|s| s.sym.x)),
        32 => buttons.press(left),
        34 => println!("held: {}", super::status(ed)),
        36 => buttons.release(left),
        38 => {
            let (a, b) = (out(ed, Vec3::new(0.5, 0.0, 0.86)), out(ed, Vec3::new(-0.5, 0.0, 0.86)));
            *was = (clay(ed).tris.len(), a);
            println!("built: out {} / mirrored {} / undo {:?}", a > BALL_RADIUS + 0.02, (a - b).abs() < 0.005, ed.model.as_ref().map(|s| s.undo_steps()));
            shot(&mut commands, "model_clay.png");
        }
        // Ctrl digs it back in
        40 => keyboard.press(KeyCode::ControlLeft),
        42 => buttons.press(left),
        46 => buttons.release(left),
        48 => {
            keyboard.release(KeyCode::ControlLeft);
            println!("dug: lower {}", out(ed, Vec3::new(0.5, 0.0, 0.86)) < was.1);
            press_btn(CBtn::MirrorX);
        }
        // a spike pulled out of the top with the Move brush: new triangles all along it
        50 => press_btn(CBtn::Tool(0)),
        51 => to(ed, Vec3::new(0.0, 0.45, 0.2)),
        53 => buttons.press(left),
        54 => to(ed, Vec3::new(0.0, 0.7, 0.2)),
        56 => to(ed, Vec3::new(0.0, 0.9, 0.2)),
        58 => println!("pulling: {}", super::status(ed)),
        60 => buttons.release(left),
        62 => {
            let top = clay(ed).bounds().1[1];
            println!("pulled: taller {} / more triangles {} / undo {:?}", top > 0.8, clay(ed).tris.len() > was.0 + 500, ed.model.as_ref().map(|s| s.undo_steps()));
            ed.fake_pointer = None;
        }
        66 => shot(&mut commands, "model_spike.png"),
        // masked clay stays put under the Clay brush
        70 => press_btn(CBtn::Tool(5)),
        72 => to(ed, front),
        74 => buttons.press(left),
        80 => buttons.release(left),
        82 => press_btn(CBtn::Tool(1)),
        84 => {
            was.1 = out(ed, Vec3::Z);
            buttons.press(left);
        }
        88 => buttons.release(left),
        90 => {
            let masked = clay(ed).mask.iter().filter(|m| **m > 0.5).count();
            println!("masked: corners {} / held still {}", masked > 10, (out(ed, Vec3::Z) - was.1).abs() < 0.01);
            press_btn(CBtn::ClearMask);
        }
        // Shift smooths, whatever the brush
        92 => {
            println!("mask cleared: {}", clay(ed).mask.iter().all(|m| *m == 0.0));
            keyboard.press(KeyCode::ShiftLeft);
        }
        94 => println!("with shift: {}", ed.model.as_ref().map_or("", |s| s.tool().name())),
        96 => keyboard.release(KeyCode::ShiftLeft),
        98 => {
            was.0 = clay(ed).tris.len();
            press_btn(CBtn::Undo);
        }
        100 => press_btn(CBtn::Undo),
        101 => press_btn(CBtn::Undo),
        102 => press_btn(CBtn::Undo),
        104 => {
            // everything since the spike undone, and then the spike
            let (back, ahead) = ed.model.as_ref().map_or((0, 0), |s| s.undo_steps());
            println!("undone: spike gone {} / steps left {} / all kept {}", clay(ed).bounds().1[1] < 0.6, back, back + ahead >= 5);
            press_btn(CBtn::Redo);
        }
        106 => println!("redone: spike back {}", clay(ed).bounds().1[1] > 0.8),
        // painted blue on the front, holding the button
        107 => press_btn(CBtn::Tool(6)),
        109 => println!("paint: {} / rows {} / {}", ed.model.as_ref().map_or("", |s| s.tool().name()), shown(CPart::Paint), field(ed, CField::Color)),
        110 => press_btn(CBtn::Swatch(20)),
        112 => {
            was.0 = undo_len(ed);
            to(ed, front);
        }
        114 => buttons.press(left),
        117 => buttons.release(left),
        119 => {
            println!("painted: {} / blue {} / back bare {} / undo {}", field(ed, CField::Color), near(paint_on(ed, Vec3::Z).0, blue), near(paint_on(ed, -Vec3::Z).0, crate::clay::BARE), undo_len(ed) == was.0 + 1);
            shot(&mut commands, "model_paint.png");
        }
        // raised, then carved back with Ctrl, and the color left alone
        121 => press_btn(CBtn::Channel(1)),
        122 => press_btn(CBtn::Channel(0)),
        124 => {
            was.1 = out(ed, Vec3::Z);
            buttons.press(left);
        }
        127 => buttons.release(left),
        129 => {
            *raised = out(ed, Vec3::Z);
            let up = *raised - was.1;
            println!("raised: {} / up {} / no more than the depth {} / still blue {}", super::status(ed), up > 0.01, up < 0.02 + 0.003, near(paint_on(ed, Vec3::Z).0, blue));
        }
        131 => keyboard.press(KeyCode::ControlLeft),
        132 => buttons.press(left),
        134 => println!("holding: {}", super::status(ed)),
        135 => buttons.release(left),
        136 => keyboard.release(KeyCode::ControlLeft),
        138 => println!("carved: back in {} / still blue {}", out(ed, Vec3::Z) < *raised - 0.01, near(paint_on(ed, Vec3::Z).0, blue)),
        // glossy paint on the side, and nothing else
        140 => press_btn(CBtn::Channel(2)),
        141 => press_btn(CBtn::Channel(1)),
        142 => press_btn(CBtn::Rough(-1)),
        143 => to(ed, side),
        145 => buttons.press(left),
        148 => buttons.release(left),
        150 => {
            let (color, rough) = paint_on(ed, side.normalize());
            println!("glossy: roughness {} / glossier {} / color kept {}", field(ed, CField::Rough), rough < 0.45, near(color, crate::clay::BARE));
            shot(&mut commands, "model_gloss.png");
        }
        // kept as a material, and picked again after the paint's changed
        152 => press_btn(CBtn::SaveMaterial),
        154 => println!("saved: {} / {} / kept {}", ed.message, field(ed, CField::Material), material_file(&ed.path, "Material 1").exists()),
        155 => press_btn(CBtn::Swatch(5)),
        157 => println!("changed: {} / {}", field(ed, CField::Material), field(ed, CField::Color)),
        158 => press_btn(CBtn::Material(1)),
        160 => {
            let p = ed.model.as_ref().map(|s| s.paint);
            println!("picked: {} / blue {} / {} / paints rough only {}", field(ed, CField::Material), p.is_some_and(|p| near(p.color, blue)), field(ed, CField::Rough), p.is_some_and(|p| p.roughens && !p.colors && !p.raises));
        }
        // Alt-click takes the paint off the model, without painting
        161 => press_btn(CBtn::Swatch(7)),
        162 => {
            was.0 = undo_len(ed);
            keyboard.press(KeyCode::AltLeft);
            to(ed, front);
        }
        164 => buttons.press(left),
        166 => {
            buttons.release(left);
            keyboard.release(KeyCode::AltLeft);
        }
        168 => {
            println!("picked off the model: blue {} / no stroke {}", ed.model.as_ref().is_some_and(|s| near(s.paint.color, blue)), undo_len(ed) == was.0);
            press_btn(CBtn::Undo);
        }
        170 => println!("undone: gloss gone {}", (paint_on(ed, side.normalize()).1 - crate::clay::BARE_ROUGH).abs() < 0.01),
        // a second model, then back to the first
        208 => press_btn(CBtn::New),
        212 => {
            println!("new: {} / triangles {}", ed.model.as_ref().map_or("", |s| s.name.as_str()), clay(ed).tris.len());
            press_btn(CBtn::Step(1));
        }
        216 => {
            println!("back: {} / spike {} / paint {}", ed.model.as_ref().map_or("", |s| s.name.as_str()), clay(ed).bounds().1[1] > 0.8, near(paint_on(ed, Vec3::Z).0, blue));
            press_btn(CBtn::Done);
        }
        220 => {
            let open = shown(CPart::Root);
            let kept = std::fs::read(file(&ed.path, "Model 1")).map_err(|e| e.to_string()).and_then(|b| Clay::from_bytes(&b));
            let painted = kept.as_ref().ok().and_then(|c| c.hit([0.0, 0.0, 10.0], [0.0, 0.0, -1.0]).and_then(|h| c.paint_at(h.0))).is_some_and(|p| near(p.0, blue));
            println!("done: {} / open {} / kept {} / painted {}", ed.message, open || ed.modeling, kept.is_ok_and(|c| c.bounds().1[1] > 0.8), painted);
        }
        224 => {
            closing.write(WindowCloseRequested { window: window_entity });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_go_up_and_down_a_scale() {
        let up = scaled(0.3, true, MIN_SIZE, MAX_SIZE);
        assert!((up - 0.375).abs() < 0.006, "{}", up);
        assert!((scaled(up, false, MIN_SIZE, MAX_SIZE) - 0.3).abs() < 0.006);
        assert_eq!(scaled(4.0, true, MIN_SIZE, MAX_SIZE), 4.0);
        assert_eq!(scaled(0.02, false, MIN_SIZE, MAX_SIZE), 0.02);
    }
}
