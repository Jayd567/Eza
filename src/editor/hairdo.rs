//! EZ Hair: where a kind of hair is made. It opens over the level the way the modeler does,
//! and looks the same: the hair's style in the panel on the right, and a head wearing it in the
//! middle, turned with the right mouse button. The hair is always moving: it hangs, it swings
//! when the head is dragged or shaken, and the wind blows it. What's made here is the hair
//! itself, not a hairdo: it's kept beside the level, in its `hair` folder, for the modeler's
//! brush to put on a model.
//!
//! The strands that move are few. Each leads dozens of fine hairs, and those are drawn by the
//! graphics card, as thin ribbons that face the camera, straight from the strands' points.
use super::modeler::{scaled, ClayLight, CLAY_AT, CLAY_LAYER};
use super::*;
use crate::clay::V;
use crate::hair::{Body, Capsule, Hair, Kind, Style};
use bevy::asset::uuid_handle;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::{Shader, ShaderRef};

const FOLDER: &str = "hair";
const UNDO_STEPS: usize = 40;
const MIN_WIDTH: f32 = 0.0005;
const MAX_WIDTH: f32 = 0.02;
/// The head the hair is tried on: a ball this far across its middle, on a neck and shoulders.
const HEAD_RADIUS: f32 = 0.5;
const SKIN: [f32; 3] = [0.33, 0.3, 0.27];
/// How long a shake lasts, and how far it swings the head.
const SHAKE_TIME: f32 = 1.6;
const SHAKE_REACH: f32 = 0.22;
/// Strands are drawn in lots of this many, so the shape they're drawn with is seldom remade.
const LOT: u32 = 256;

const COLORS: [(&str, [f32; 3]); 12] = [
    ("Black", [0.05, 0.045, 0.045]),
    ("Dark Brown", [0.2, 0.12, 0.08]),
    ("Brown", [0.36, 0.22, 0.13]),
    ("Auburn", [0.45, 0.18, 0.1]),
    ("Red", [0.62, 0.22, 0.1]),
    ("Blonde", [0.8, 0.62, 0.36]),
    ("Platinum", [0.88, 0.84, 0.74]),
    ("Grey", [0.5, 0.5, 0.52]),
    ("White", [0.92, 0.92, 0.92]),
    ("Blue", [0.12, 0.3, 0.75]),
    ("Pink", [0.85, 0.35, 0.6]),
    ("Green", [0.15, 0.55, 0.3]),
];

/// How many fine hairs each strand leads, and how many points along it each is drawn with.
fn drawn(kind: Kind) -> (u32, u32) {
    match kind {
        Kind::Straight => (48, 14),
        Kind::Wavy => (48, 20),
        Kind::Curly => (44, 26),
        Kind::Coily => (30, 40),
    }
}

/// The hair tool's buttons.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum HBtn {
    Shake,
    Undo,
    Redo,
    Done,
    /// the next or previous hair in the folder
    Step(i8),
    New,
    Kind(i8),
    Length(i8),
    Density(i8),
    Width(i8),
    Hold(i8),
    Color(i8),
    Tightness(i8),
    Frizz(i8),
    Wind(i8),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum HField {
    Name,
    Hairs,
    Kind,
    Length,
    Density,
    Width,
    Hold,
    Color,
    Tightness,
    Frizz,
    Wind,
}

/// Parts of the hair tool on screen: all of it, the gap the head shows through, and the rows
/// that are only for coily hair.
#[derive(Component, Clone, Copy, PartialEq)]
pub(super) enum HPart {
    Root,
    View,
    Coils,
}

/// The shapes the hair tool draws: the hair, and the pieces of the bust it's on, by where they
/// are from the middle of the head.
#[derive(Component, Clone, Copy, PartialEq)]
pub(super) enum HMark {
    Hair,
    Bust(Vec3),
}

/// What the hair's shader is told, besides the strands.
#[derive(ShaderType, Clone, Copy, Default, Debug)]
pub(super) struct HairLook {
    /// from where the head stands to the screen
    clip: Mat4,
    /// the camera, and the time
    eye: Vec4,
    /// how big a dot of the screen is a meter away; how many strands; hairs to a strand;
    /// points to a hair
    screen: Vec4,
    /// the middle of the head, and how far round its strand a hair is scattered
    middle: Vec4,
    /// the hair's color, and how thick a hair is
    color: Vec4,
    /// the kind of hair, how wide its coils are, and its frizz
    shape: Vec4,
    /// the lights: the way to each, and how bright
    key: Vec4,
    fill: Vec4,
    rim: Vec4,
}

/// What hair is drawn with: the strands' points, and the rest of what the shader's told.
#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub(super) struct HairMaterial {
    #[uniform(0)]
    look: HairLook,
    #[storage(1, read_only)]
    strands: Handle<ShaderBuffer>,
}

const HAIR_SHADER: Handle<Shader> = uuid_handle!("3c1e0f7a-58d4-4b7e-a0f3-9d2b6c41e7a5");

impl Material for HairMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(HAIR_SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(HAIR_SHADER)
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(_: &MaterialPipeline, descriptor: &mut RenderPipelineDescriptor, layout: &MeshVertexBufferLayoutRef, _: MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError> {
        // each corner is three numbers saying which hair it's on and where along it; where it
        // goes on screen is worked out from the strands
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?];
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The hair's shader. Written here rather than read from a file, so it works wherever the
/// editor is run from.
const HAIR_WGSL: &str = r#"
struct Look {
    clip: mat4x4<f32>,
    eye: vec4<f32>,
    screen: vec4<f32>,
    middle: vec4<f32>,
    color: vec4<f32>,
    shape: vec4<f32>,
    key: vec4<f32>,
    fill: vec4<f32>,
    rim: vec4<f32>,
};

@group(3) @binding(0) var<uniform> look: Look;
@group(3) @binding(1) var<storage, read> strands: array<vec4<f32>>;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec3<f32>,
    @location(1) along: vec3<f32>,
    // how far along the hair, how light this hair is, and how deep in the hair it lies
    @location(2) tone: vec3<f32>,
};

const TAU: f32 = 6.2831853;

// a number from 0 up to 1 that's always the same for the same two numbers in
fn chance(seed: u32, k: u32) -> f32 {
    var x = seed ^ (k * 0x9E3779B9u);
    x = x ^ (x >> 16u);
    x = x * 0x7FEB352Du;
    x = x ^ (x >> 15u);
    x = x * 0x846CA68Bu;
    x = x ^ (x >> 16u);
    return f32(x >> 8u) / 16777216.0;
}

fn ease(t: f32) -> f32 {
    let x = clamp(t, 0.0, 1.0);
    return x * x * (3.0 - 2.0 * x);
}

// the curve through a strand's eight points; u runs from 0 at the root to 7 at the tip
fn spot(g: u32, u: f32) -> vec3<f32> {
    let i = min(u32(max(u, 0.0)), 6u);
    let t = u - f32(i);
    let base = g * 10u;
    let a = strands[base + max(i, 1u) - 1u].xyz;
    let b = strands[base + i].xyz;
    let c = strands[base + i + 1u].xyz;
    let d = strands[base + min(i + 2u, 7u)].xyz;
    let t2 = t * t;
    let t3 = t2 * t;
    return 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (3.0 * b - a - 3.0 * c + d) * t3);
}

// where hair h of strand g is, t of the way along it
fn hair(g: u32, h: u32, t: f32) -> vec3<f32> {
    let info = strands[g * 10u + 8u];
    let seed = u32(strands[g * 10u + 9u].x);
    let length = info.w;
    let u = t * 7.0;
    let centre = spot(g, u);
    let way = normalize(spot(g, min(u + 0.06, 7.0)) - spot(g, max(u - 0.06, 0.0)));
    // two ways across the strand, to scatter and curl its hairs along: round the head, and
    // out from it, so strands side by side wave the same way
    let out = centre - look.middle.xyz;
    var b = cross(way, out);
    if (dot(b, b) < 0.0001) {
        b = cross(way, info.xyz);
    }
    if (dot(b, b) < 0.000001) {
        b = cross(way, vec3<f32>(1.0, 0.0, 0.0));
    }
    b = normalize(b);
    let up = cross(way, b);

    let k = 100u + h * 16u;
    let turn = chance(seed, k) * TAU;
    let off = sqrt(chance(seed, k + 1u)) * look.middle.w;
    let own = chance(seed, k + 2u) * TAU;
    let kind = u32(look.shape.x + 0.5);
    let frizz = look.shape.z;
    // a hair that skips out of its coil: wider, out of step, and not drawn in
    let stray = kind == 3u && chance(seed, k + 3u) < frizz * 0.7;
    // strands that grow side by side wave and curl nearly in step, so the hair falls in locks
    let phase = info.y * 2.0 + chance(seed, 20u) * 0.45;
    let arc = t * length;

    var together = 1.0 - 0.35 * t;
    if (kind == 2u) {
        together = 1.0 - 0.55 * ease(t * 1.5);
    }
    if (kind == 3u && !stray) {
        // coils lock together away from the head
        together = 1.0 - 0.8 * ease(t * 1.6);
    }
    var at = centre + (b * cos(turn) + up * sin(turn)) * off * together;

    // no two hairs lie quite alike
    at += b * sin(arc * 7.0 + own) * 0.006 * t + up * sin(arc * 5.0 + own * 1.7) * 0.006 * t;

    if (kind == 1u) {
        // waves: a lock's hairs swing together, each a little out of step
        let swing = sin(phase + own * 0.05 + arc / 0.5 * TAU) * 0.08 * ease(t * 2.5);
        let sway = sin(phase * 1.7 + own * 0.04 + arc / 0.66 * TAU) * 0.035 * ease(t * 2.5);
        at += b * swing + up * sway;
    } else if (kind == 2u) {
        let r = 0.04 * ease(t * 2.5);
        let a = phase + own * 0.2 + arc / 0.18 * TAU;
        at += (b * cos(a) + up * sin(a)) * r;
    } else if (kind == 3u) {
        let radius = look.shape.y;
        // where along it a coil turns back on itself, like a telephone cord's kinks
        var turn_back = 1000.0;
        if (chance(seed, 21u) < 0.6) {
            turn_back = length * (0.35 + 0.5 * chance(seed, 22u));
        }
        var wound = arc;
        if (arc > turn_back) {
            wound = 2.0 * turn_back - arc;
        }
        // no tighter than there are points along the hair to draw it with
        var pitch = max(radius * 3.0, length * 6.0 / look.screen.w);
        var r = radius * ease(t * 4.0 + 0.25);
        // near the head every hair coils in its own time; further out they fall into step
        var lock = ease(t * 2.0);
        if (stray) {
            pitch = pitch * 1.6;
            r = r * (1.5 + chance(seed, k + 5u));
            lock = 0.0;
        }
        let a = own * (1.0 - lock) + phase + wound / pitch * TAU;
        at += (b * cos(a) + up * sin(a)) * r;
        at += (b * sin(arc * 61.0 + own) + up * sin(arc * 47.0 + own * 2.0)) * frizz * 0.008;
    }
    // a few hairs fly away from the rest, whatever the kind
    if (chance(seed, k + 7u) < 0.03) {
        at += (b * cos(own) + up * sin(own)) * 0.12 * t * t + up * sin(arc * 11.0 + own) * 0.01 * t;
    }
    return at;
}

@vertex
fn vertex(@location(0) which: vec3<f32>) -> Out {
    var out: Out;
    let g = u32(which.x + 0.5);
    let h = u32(which.y + 0.5);
    let corner = u32(which.z + 0.5);
    let j = corner / 2u;
    let side = f32(corner % 2u) * 2.0 - 1.0;
    if (f32(g) >= look.screen.y) {
        // more room than strands: nothing to draw here
        out.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
        out.at = vec3<f32>(0.0);
        out.along = vec3<f32>(0.0, 1.0, 0.0);
        out.tone = vec3<f32>(0.0);
        return out;
    }
    let seed = u32(strands[g * 10u + 9u].x);
    let k = 100u + h * 16u;
    // hairs aren't all one length: the ends of a lock are ragged
    let reach = 0.72 + 0.28 * chance(seed, k + 8u);
    let t = f32(j) / (look.screen.w - 1.0) * reach;
    let at = hair(g, h, t);
    let ahead = hair(g, h, min(t + 0.02, 1.0));
    let behind = hair(g, h, max(t - 0.02, 0.0));
    let way = normalize(ahead - behind);
    let middle = look.clip * vec4<f32>(at, 1.0);
    // as thick as a hair, tapering to its tip; but never thinner than a dot of the screen,
    // or it would flicker in and out
    let dot_size = middle.w * look.screen.x;
    let half = max(look.color.w * 0.5 * (1.0 - 0.6 * t * t), dot_size * 0.55);
    let across = normalize(cross(way, look.eye.xyz - at));
    let corner_at = at + across * side * half;
    out.clip = look.clip * vec4<f32>(corner_at, 1.0);
    out.at = corner_at;
    out.along = way;
    let light = 0.75 + 0.5 * chance(seed, k + 4u);
    // one hair in a dozen has been lightened by the sun
    let sunned = select(1.0, 1.35, chance(seed, k + 9u) < 0.08);
    out.tone = vec3<f32>(t, light * sunned, strands[g * 10u + 9u].y);
    return out;
}

// light on a hair: bright across it, dark along it, with two sheens that run round the head
fn lit(base: vec3<f32>, along: vec3<f32>, face: vec3<f32>, see: vec3<f32>, light: vec4<f32>, tint: vec3<f32>) -> vec3<f32> {
    let to = normalize(light.xyz);
    // the side of the head away from the light is in the head's own shade
    let side = clamp(dot(face, to) * 0.6 + 0.4, 0.0, 1.0);
    let down = dot(along, to);
    let spread = sqrt(max(1.0 - down * down, 0.0));
    let half_way = normalize(to + see);
    let first = normalize(along - face * 0.12);
    let second = normalize(along + face * 0.2);
    let a = dot(first, half_way);
    let b = dot(second, half_way);
    let sheen = pow(sqrt(max(1.0 - a * a, 0.0)), 110.0) * 0.12;
    let glow = pow(sqrt(max(1.0 - b * b, 0.0)), 16.0) * 1.3;
    return tint * light.w * side * (base * (0.25 + 0.75 * spread) + mix(base * 3.0, vec3<f32>(1.0), 0.35) * sheen + base * glow);
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    let along = normalize(in.along);
    let see = normalize(look.eye.xyz - in.at);
    let face = normalize(in.at - look.middle.xyz);
    let t = in.tone.x;
    // darker at the roots, and darker the deeper in the hair a strand lies
    let depth = (0.4 + 0.6 * smoothstep(0.0, 0.3, t)) * (0.7 + 0.3 * in.tone.z);
    let base = look.color.rgb * in.tone.y * depth;
    var color = base * 0.1;
    color += lit(base, along, face, see, look.key, vec3<f32>(1.0, 0.95, 0.86));
    color += lit(base, along, face, see, look.fill, vec3<f32>(1.0, 1.0, 1.0));
    color += lit(base, along, face, see, look.rim, vec3<f32>(0.8, 0.9, 1.0));
    return vec4<f32>(color, 1.0);
}
"#;

/// Readies what hair is drawn with. For the editor's own start-up to call.
pub(super) fn plugin(app: &mut App) {
    app.world_mut().resource_mut::<Assets<Shader>>().insert(HAIR_SHADER.id(), Shader::from_wgsl(HAIR_WGSL, "eza://editor/hair.wgsl")).ok();
    app.add_plugins(MaterialPlugin::<HairMaterial>::default());
}

/// What the hair's drawn with, kept to be changed as the hair does.
#[derive(Resource)]
pub(super) struct HairGpu {
    material: Handle<HairMaterial>,
    strands: Handle<ShaderBuffer>,
    mesh: Handle<Mesh>,
}

/// The shape hair is drawn with: for every hair of every strand, a ribbon of corners. A corner
/// only says which strand, which hair, and which corner along the ribbon it is.
fn ribbons(strands: u32, hairs: u32, points: u32) -> Mesh {
    let count = (strands * hairs * points * 2) as usize;
    let mut which: Vec<[f32; 3]> = Vec::with_capacity(count);
    let mut index: Vec<u32> = Vec::with_capacity((strands * hairs * (points - 1) * 6) as usize);
    for g in 0..strands {
        for h in 0..hairs {
            let first = which.len() as u32;
            for j in 0..points {
                which.push([g as f32, h as f32, (j * 2) as f32]);
                which.push([g as f32, h as f32, (j * 2 + 1) as f32]);
                if j > 0 {
                    let v = first + j * 2;
                    index.extend_from_slice(&[v - 2, v - 1, v, v, v - 1, v + 1]);
                }
            }
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD).with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, which).with_inserted_indices(Indices::U32(index))
}

/// A kind of hair open in the hair tool, on the head it's tried on.
pub(super) struct Session {
    pub hair: Hair,
    pub name: String,
    body: Body,
    pub wind: f32,
    /// seconds of shaking left, the time since it was opened, and time not yet stepped through
    shake: f32,
    clock: f32,
    owed: f32,
    /// how far the head's been dragged from where it stands, and whether it's held
    pull: Vec3,
    held: bool,
    yaw: f32,
    pitch: f32,
    dist: f32,
    target: Vec3,
    undo: Vec<Style>,
    redo: Vec<Style>,
    last: Option<Vec2>,
    /// bumped whenever the hair moves
    rev: u64,
    pub unsaved: bool,
    view: Rect,
}

fn v3(p: V) -> Vec3 {
    Vec3::from_array(p)
}

/// The head hair is tried on, and the capsules round its head, neck and shoulders.
fn bust() -> Body {
    let capsules = vec![
        Capsule { a: [0.0; 3], b: [0.0; 3], r: HEAD_RADIUS },
        Capsule { a: [0.0, -0.4, -0.03], b: [0.0, -0.85, -0.03], r: 0.2 },
        Capsule { a: [-0.6, -1.0, -0.03], b: [0.6, -1.0, -0.03], r: 0.26 },
    ];
    Body { capsules, shell: None }
}

/// A full head of a kind of hair, hanging the way it falls. Straight and wavy hair is parted
/// down the middle and falls to each side and back; curls stand off the head more, and coils
/// stand right out from it.
fn grown(style: Style, body: &Body) -> Hair {
    let mut hair = Hair::new(style, String::new());
    let (out, firm) = match style.kind {
        Kind::Straight | Kind::Wavy => (0.0, 0.0),
        Kind::Curly => (0.5, 0.35),
        Kind::Coily => (1.0, 0.8),
    };
    // roots laid evenly over the head, a spacing apart, winding down it from the crown
    // curls and coils take up a hair's length: it reaches less far than it's long
    hair.style.length = style.length * match style.kind {
        Kind::Straight | Kind::Wavy => 1.0,
        Kind::Curly => 0.8,
        Kind::Coily => 0.45,
    };
    let room = style.spacing();
    let all = (4.0 * std::f32::consts::PI * HEAD_RADIUS * HEAD_RADIUS / (0.866 * room * room)) as usize;
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    for i in 0..all {
        let y = 1.0 - 2.0 * (i as f32 + 0.5) / all as f32;
        let (ring, turn) = ((1.0 - y * y).max(0.0).sqrt(), golden * i as f32);
        let n = [ring * turn.cos(), y, ring * turn.sin()];
        // above a hairline that's higher at the front (+z) than at the back
        let line = if n[2] > 0.0 { 0.1 + 0.5 * n[2] } else { 0.1 + 0.4 * n[2] };
        if n[1] <= line {
            continue;
        }
        let fall = [n[0] + 0.5 * n[0].signum(), n[1] - 0.5, n[2] - 0.1 - 0.6 * n[2].max(0.0)];
        hair.plant(n.map(|x| x * HEAD_RADIUS), n, std::array::from_fn(|k| fall[k] + (n[k] - fall[k]) * out));
    }
    // it falls the way that kind of hair does, and that's how it's styled from then on
    hair.style.hold = firm;
    hair.settle(body, 160);
    hair.pose_to_rest();
    hair.style = style;
    hair.wake();
    hair
}

impl Session {
    fn new(style: Style, name: String) -> Session {
        let body = bust();
        let hair = grown(style, &body);
        Session { hair, name, body, wind: 0.0, shake: 0.0, clock: 0.0, owed: 0.0, pull: Vec3::ZERO, held: false, yaw: 2.5, pitch: -0.15, dist: 3.8, target: Vec3::new(0.0, -0.45, 0.0), undo: vec![], redo: vec![], last: None, rev: 1, unsaved: false, view: Rect::default() }
    }

    fn camera(&self) -> Transform {
        let turn = Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0);
        let middle = CLAY_AT + self.target;
        Transform::from_translation(middle + turn * Vec3::Z * self.dist).looking_at(middle, Vec3::Y)
    }

    /// Where the head is from where it stands: where it's been dragged to, and swung from side
    /// to side while it's shaken.
    fn offset(&self) -> Vec3 {
        if self.shake <= 0.0 {
            return self.pull;
        }
        let into = SHAKE_TIME - self.shake;
        self.pull + Vec3::X * SHAKE_REACH * (into * 11.0).sin() * (self.shake / SHAKE_TIME).min(1.0)
    }

    pub fn shaking(&self) -> bool {
        self.shake > 0.0
    }

    /// The hair grown again, after a change to what it's like that moves its strands.
    fn regrow(&mut self) {
        self.hair = grown(self.hair.style, &self.body);
        self.hair.reset(self.offset().to_array());
        self.rev += 1;
    }

    fn changed(&mut self, before: Style) {
        if before != self.hair.style {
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
        if let Some(style) = from.pop() {
            to.push(std::mem::replace(&mut self.hair.style, style));
            self.unsaved = true;
            self.regrow();
        }
    }

    pub fn undo_steps(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// How many hairs are drawn.
    pub fn hairs(&self) -> usize {
        self.hair.strands() * drawn(self.hair.style.kind).0 as usize
    }
}

fn folder(level: &Path) -> PathBuf {
    level.parent().unwrap_or(Path::new("")).join(FOLDER)
}

fn file(level: &Path, name: &str) -> PathBuf {
    // a plain file name, so nothing outside the folder is ever read or written
    let name = if crate::level::tiles::plain_name(name) { name } else { "Hair" };
    folder(level).join(format!("{}.hair", name))
}

/// The hair beside the level, by name, in order.
fn names(level: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(folder(level))
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "hair")).filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_string())).collect())
        .unwrap_or_default();
    found.sort();
    found
}

fn fresh_name(level: &Path) -> String {
    let taken = names(level);
    (1..).map(|n| format!("Hair {}", n)).find(|n| !taken.contains(n)).unwrap_or_default()
}

/// What a kind of hair kept beside the level is like.
fn read(level: &Path, name: &str) -> Result<Style, String> {
    std::fs::read(file(level, name)).map_err(|e| e.to_string()).and_then(|b| Hair::from_bytes(&b)).map(|h| h.style)
}

/// A kind of hair is kept as what it's like, with no strands: those are grown wherever it's
/// put.
fn write(level: &Path, s: &Session) -> Result<(), String> {
    std::fs::create_dir_all(folder(level)).map_err(|e| e.to_string())?;
    std::fs::write(file(level, &s.name), Hair::new(s.hair.style, String::new()).to_bytes()).map_err(|e| e.to_string())
}

/// Keeps open hair's unsaved work when the window closes.
pub(super) fn keep(ed: &Ed) {
    if let Some(s) = ed.hair.as_ref().filter(|s| s.unsaved) {
        if let Err(e) = write(&ed.path, s) {
            eprintln!("couldn't keep the hair {}: {}", s.name, e);
        }
    }
}

impl Ed {
    /// Saves the open hair, if it's changed. Whether it's safe to go on.
    fn save_hair(&mut self) -> bool {
        let Some(s) = self.hair.as_mut().filter(|s| s.unsaved) else { return true };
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

    /// Puts a session up in place of whatever was open, looking at it the same way as before.
    fn show_hair(&mut self, mut session: Session) {
        if let Some(was) = &self.hair {
            (session.wind, session.yaw, session.pitch, session.dist, session.target) = (was.wind, was.yaw, was.pitch, was.dist, was.target);
        }
        self.hair = Some(session);
        self.cancel_drag();
        self.marking = None;
        self.modeling = true;
        self.drawing = true;
        self.message.clear();
    }

    /// Opens the hair tool: on hair by name, or else on the first one beside the level, or on
    /// new hair if there's none yet.
    pub(super) fn open_hair(&mut self, name: Option<String>) {
        if !self.save_hair() {
            return;
        }
        let Some(name) = name.or_else(|| names(&self.path).into_iter().next()) else { return self.new_hair() };
        match read(&self.path, &name) {
            Ok(style) => self.show_hair(Session::new(style, name)),
            Err(why) => self.message = format!("Can't open {}: {}", name, why),
        }
    }

    fn new_hair(&mut self) {
        if !self.save_hair() {
            return;
        }
        let mut s = Session::new(Style::default(), fresh_name(&self.path));
        // kept from the start, so it's there to come back to
        s.unsaved = true;
        self.show_hair(s);
        self.save_hair();
    }

    fn step_hair(&mut self, by: i8) {
        let Some(now) = self.hair.as_ref().map(|s| s.name.clone()) else { return };
        if !self.save_hair() {
            return;
        }
        let all = names(&self.path);
        if all.is_empty() {
            return;
        }
        let at = all.iter().position(|n| *n == now).unwrap_or(0) as i64;
        let next = all[(at + by as i64).rem_euclid(all.len() as i64) as usize].clone();
        if next != now {
            self.open_hair(Some(next));
        }
    }

    fn close_hair(&mut self) {
        if !self.save_hair() {
            return;
        }
        if let Some(s) = self.hair.take() {
            self.message = format!("{} is kept with the level", s.name);
        }
        self.modeling = false;
        self.drawing = false;
        self.ball_rect = None;
        self.clay_cam = None;
        self.touch();
    }
}

fn color_at(c: [f32; 3]) -> usize {
    let far = |i: usize| (0..3).map(|k| (COLORS[i].1[k] - c[k]).powi(2)).sum::<f32>();
    (0..COLORS.len()).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(0)
}

/// A share from 0 to 1, a twentieth more or less.
fn share(x: f32, by: i8) -> f32 {
    ((x * 20.0).round() / 20.0 + by as f32 * 0.05).clamp(0.0, 1.0)
}

pub(super) fn press(ed: &mut Ed, btn: HBtn) {
    match btn {
        HBtn::Done => return ed.close_hair(),
        HBtn::Step(by) => return ed.step_hair(by),
        HBtn::New => return ed.new_hair(),
        _ => {}
    }
    let Some(s) = ed.hair.as_mut() else { return };
    let before = s.hair.style;
    let style = &mut s.hair.style;
    match btn {
        HBtn::Shake => s.shake = SHAKE_TIME,
        HBtn::Undo => return s.step_back(false),
        HBtn::Redo => return s.step_back(true),
        HBtn::Kind(by) => {
            let at = Kind::ALL.iter().position(|k| *k == style.kind).unwrap_or(0) as i64;
            style.kind = Kind::ALL[(at + by as i64).rem_euclid(Kind::ALL.len() as i64) as usize];
            // each kind holds its shape its own way, to begin with
            style.hold = style.kind.hold();
        }
        HBtn::Length(by) => style.length = scaled(style.length, by > 0, crate::hair::MIN_LENGTH, crate::hair::MAX_LENGTH),
        HBtn::Density(by) => style.density = share(style.density, by),
        HBtn::Width(by) => style.width = scaled(style.width, by > 0, MIN_WIDTH, MAX_WIDTH),
        HBtn::Hold(by) => style.hold = share(style.hold, by),
        HBtn::Color(by) => style.color = COLORS[(color_at(style.color) as i64 + by as i64).rem_euclid(COLORS.len() as i64) as usize].1,
        HBtn::Tightness(by) => style.tightness = share(style.tightness, by),
        HBtn::Frizz(by) => style.frizz = share(style.frizz, by),
        HBtn::Wind(by) => s.wind = ((s.wind * 10.0).round() / 10.0 + by as f32 * 0.1).clamp(0.0, 1.0),
        HBtn::Done | HBtn::Step(_) | HBtn::New => {}
    }
    let now = s.hair.style;
    // more hair, longer hair or another kind of it is grown again; the rest only changes how
    // the hair that's there looks and moves
    if (now.kind, now.length, now.density) != (before.kind, before.length, before.density) {
        s.regrow();
    }
    s.hair.wake();
    s.rev += 1;
    s.changed(before);
}

pub(super) fn is_on(ed: &Ed, btn: HBtn) -> bool {
    ed.hair.as_ref().is_some_and(|s| btn == HBtn::Shake && s.shaking())
}

pub(super) fn enabled(ed: &Ed, btn: HBtn) -> bool {
    let Some(s) = &ed.hair else { return true };
    match btn {
        HBtn::Undo => !s.undo.is_empty(),
        HBtn::Redo => !s.redo.is_empty(),
        _ => true,
    }
}

pub(super) fn field(ed: &Ed, f: HField) -> String {
    let Some(s) = &ed.hair else { return String::new() };
    let st = &s.hair.style;
    let percent = |x: f32| format!("{:.0}%", x * 100.0);
    match f {
        HField::Name => s.name.clone(),
        HField::Hairs => s.hairs().to_string(),
        HField::Kind => st.kind.name().to_string(),
        HField::Length => format!("{:.2} m", st.length),
        HField::Density => percent(st.density),
        HField::Width => format!("{:.1} mm", st.width * 1000.0),
        HField::Hold => percent(st.hold),
        HField::Color => COLORS[color_at(st.color)].0.to_string(),
        HField::Tightness => percent(st.tightness),
        HField::Frizz => percent(st.frizz),
        HField::Wind => percent(s.wind),
    }
}

pub(super) fn setup(mut commands: Commands, fonts: Res<Fonts>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, mut hairs: ResMut<Assets<HairMaterial>>, mut buffers: ResMut<Assets<ShaderBuffer>>) {
    let fonts = fonts.clone();
    let layer = RenderLayers::layer(CLAY_LAYER);
    let skin = mats.add(StandardMaterial { base_color: Color::srgb(SKIN[0], SKIN[1], SKIN[2]), perceptual_roughness: 0.7, ..default() });
    let hidden = Visibility::Hidden;
    // the hair: one strand's worth of nothing, until some is opened
    let strands = buffers.add(ShaderBuffer::from(vec![[0.0f32; 4]; 10]));
    let material = hairs.add(HairMaterial { look: HairLook::default(), strands: strands.clone() });
    let mesh = meshes.add(ribbons(1, 1, 2));
    commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Transform::default(), hidden, layer.clone(), NoFrustumCulling, NotShadowCaster, HMark::Hair));
    commands.insert_resource(HairGpu { material, strands, mesh });
    // the bust the hair is tried on: a head, a neck, shoulders, and a nose to tell the front by
    commands.spawn((Mesh3d(meshes.add(Sphere::new(HEAD_RADIUS).mesh().ico(6).expect("a ball this fine can be made"))), MeshMaterial3d(skin.clone()), Transform::from_translation(CLAY_AT), hidden, layer.clone(), HMark::Bust(Vec3::ZERO)));
    let neck = Vec3::new(0.0, -0.625, -0.03);
    commands.spawn((Mesh3d(meshes.add(Capsule3d::new(0.2, 0.45))), MeshMaterial3d(skin.clone()), Transform::from_translation(CLAY_AT + neck), hidden, layer.clone(), HMark::Bust(neck)));
    let shoulders = Vec3::new(0.0, -1.0, -0.03);
    commands.spawn((Mesh3d(meshes.add(Capsule3d::new(0.26, 1.2))), MeshMaterial3d(skin.clone()), Transform::from_translation(CLAY_AT + shoulders).with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)), hidden, layer.clone(), HMark::Bust(shoulders)));
    let nose = Vec3::new(0.0, -0.08, HEAD_RADIUS);
    commands.spawn((Mesh3d(meshes.add(Sphere::new(0.07))), MeshMaterial3d(skin), Transform::from_translation(CLAY_AT + nose), hidden, layer, HMark::Bust(nose)));

    let row = || Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), padding: UiRect::left(Val::Px(PAD_X)), ..default() };
    let steps = |less: HBtn, more: HBtn| Some((Btn::Strand(less), Btn::Strand(more)));
    commands
        .spawn((
            Node { position_type: PositionType::Absolute, left: Val::Px(0.0), right: Val::Px(0.0), top: Val::Px(0.0), bottom: Val::Px(STATUS_HEIGHT), flex_direction: FlexDirection::Column, display: Display::None, ..default() },
            GlobalZIndex(4),
            HPart::Root,
        ))
        .with_children(|root| {
            root.spawn((
                Node { height: Val::Px(TOOLBAR_HEIGHT), flex_shrink: 0.0, padding: UiRect::horizontal(Val::Px(PAD_X)), border: UiRect::bottom(Val::Px(1.0)), column_gap: Val::Px(2.0), align_items: AlignItems::Center, ..default() },
                BackgroundColor(BAR),
                BorderColor::all(EDGE),
                clickable(),
            ))
            .with_children(|b| {
                button(b, &fonts, Btn::Strand(HBtn::Shake), "Shake", None);
                divider(b);
                button(b, &fonts, Btn::Strand(HBtn::Undo), "Undo", None);
                button(b, &fonts, Btn::Strand(HBtn::Redo), "Redo", None);
                b.spawn(Node { flex_grow: 1.0, ..default() });
                button(b, &fonts, Btn::Strand(HBtn::Done), "Done", None);
            });
            root.spawn(Node { flex_grow: 1.0, ..default() }).with_children(|mid| {
                // the head shows through here
                mid.spawn((Node { flex_grow: 1.0, ..default() }, HPart::View));
                mid.spawn((
                    Node { width: Val::Px(PANEL_WIDTH), flex_shrink: 0.0, flex_direction: FlexDirection::Column, border: UiRect::left(Val::Px(1.0)), ..default() },
                    BackgroundColor(PANEL),
                    BorderColor::all(EDGE),
                    clickable(),
                ))
                .with_children(|p| {
                    section(p, &fonts, "Hair");
                    property(p, &fonts, "Name", Field::Hair(HField::Name), steps(HBtn::Step(-1), HBtn::Step(1)));
                    property(p, &fonts, "Hairs", Field::Hair(HField::Hairs), None);
                    p.spawn(row()).with_children(|r| {
                        button(r, &fonts, Btn::Strand(HBtn::New), "New Hair", None);
                    });
                    section(p, &fonts, "Style");
                    property(p, &fonts, "Type", Field::Hair(HField::Kind), steps(HBtn::Kind(-1), HBtn::Kind(1)));
                    property(p, &fonts, "Length", Field::Hair(HField::Length), steps(HBtn::Length(-1), HBtn::Length(1)));
                    property(p, &fonts, "Density", Field::Hair(HField::Density), steps(HBtn::Density(-1), HBtn::Density(1)));
                    property(p, &fonts, "Thickness", Field::Hair(HField::Width), steps(HBtn::Width(-1), HBtn::Width(1)));
                    property(p, &fonts, "Hold", Field::Hair(HField::Hold), steps(HBtn::Hold(-1), HBtn::Hold(1)));
                    property(p, &fonts, "Color", Field::Hair(HField::Color), steps(HBtn::Color(-1), HBtn::Color(1)));
                    // only there for coily hair
                    p.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, HPart::Coils)).with_children(|c| {
                        section(c, &fonts, "Coils");
                        property(c, &fonts, "Tightness", Field::Hair(HField::Tightness), steps(HBtn::Tightness(-1), HBtn::Tightness(1)));
                        property(c, &fonts, "Frizz", Field::Hair(HField::Frizz), steps(HBtn::Frizz(-1), HBtn::Frizz(1)));
                    });
                    section(p, &fonts, "Air");
                    property(p, &fonts, "Wind", Field::Hair(HField::Wind), steps(HBtn::Wind(-1), HBtn::Wind(1)));
                });
            });
        });
}

/// Where a line of sight crosses the flat sheet that faces the camera through a spot.
fn on_sheet(ray: Ray3d, through: Vec3, facing: Vec3) -> Option<Vec3> {
    let along = ray.direction.dot(facing);
    (along.abs() > 1e-6).then(|| ray.origin + *ray.direction * ((through - ray.origin).dot(facing) / along))
}

/// The hair tool's mouse and keys: turning the view, dragging the head about by the left
/// button to see the hair follow, and the hair moving all the while.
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
    let Some(s) = ed.hair.as_mut() else {
        motion.clear();
        wheel.clear();
        return;
    };
    let (Ok(window), Ok((cam, cam_at))) = (windows.single(), cams.single()) else { return };
    let pointer = fake.or(window.cursor_position());
    let in_view = pointer.is_some_and(|c| s.view.contains(c));
    let (ctrl, shift) = (keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]), keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));

    // turning with the right button, sliding with the middle one or Shift, the wheel for closer
    let moved: Vec2 = motion.read().map(|m| m.delta).sum();
    let rolled: f32 = wheel.read().map(|w| w.y).sum();
    let sliding = buttons.pressed(MouseButton::Middle) || (buttons.pressed(MouseButton::Right) && shift);
    if sliding {
        let turn = Quat::from_euler(EulerRot::YXZ, s.yaw, s.pitch, 0.0);
        let per_pixel = s.dist * 0.0012;
        s.target += turn * Vec3::new(-moved.x, moved.y, 0.0) * per_pixel;
    } else if buttons.pressed(MouseButton::Right) {
        s.yaw -= moved.x * 0.006;
        s.pitch = (s.pitch - moved.y * 0.006).clamp(-1.5, 1.5);
    }
    if rolled != 0.0 && in_view {
        s.dist = (s.dist * 0.9f32.powf(rolled)).clamp(0.3, 60.0);
    }
    if ctrl && keys.just_pressed(KeyCode::KeyZ) {
        s.step_back(shift);
    }
    if ctrl && keys.just_pressed(KeyCode::KeyY) {
        s.step_back(true);
    }

    // the head goes where it's dragged, on the sheet facing the camera, and back when let go
    let seconds = time.delta_secs().min(0.1);
    let facing = *cam_at.forward();
    let through = CLAY_AT + s.target;
    let sheet = |at: Vec2| cam.viewport_to_world(cam_at, at).ok().and_then(|r| on_sheet(r, through, facing));
    if buttons.just_pressed(MouseButton::Left) && in_view && !buttons.pressed(MouseButton::Right) {
        s.held = true;
    }
    if !buttons.pressed(MouseButton::Left) {
        s.held = false;
    }
    if s.held {
        if let (Some(now), Some(was)) = (pointer, s.last) {
            if let (Some(a), Some(b)) = (sheet(now), sheet(was)) {
                s.pull = (s.pull + a - b).clamp_length_max(1.5);
                s.hair.wake();
            }
        }
    } else if s.pull != Vec3::ZERO {
        s.pull *= (-8.0 * seconds).exp();
        if s.pull.length() < 1e-4 {
            s.pull = Vec3::ZERO;
        }
        s.hair.wake();
    }
    s.last = pointer;

    // the hair moving: falling, springing back, blown about, swung by the head
    s.clock += seconds;
    if s.shake > 0.0 {
        s.shake = (s.shake - seconds).max(0.0);
        s.hair.wake();
    }
    if s.hair.moving() || s.wind > 0.0 {
        s.owed += seconds;
        let mut done = 0;
        while s.owed >= crate::hair::STEP && done < 2 {
            s.hair.step(&s.body, s.offset().to_array(), s.wind, s.clock);
            s.owed -= crate::hair::STEP;
            done += 1;
        }
        s.owed = s.owed.min(crate::hair::STEP);
        s.rev += 1;
    }

    let doing = if s.held {
        "Moving the head".to_string()
    } else if s.shaking() {
        "Shaking the head".to_string()
    } else {
        format!("{} - {}", s.name, s.hair.style.kind.name())
    };
    let count = format!("{} hairs", s.hairs());
    if ed.draw_status != doing || ed.draw_measure != count {
        (ed.draw_status, ed.draw_measure) = (doing, count);
    }
}

/// The hair tool on screen: its panels, the camera on the head, and the hair's strands and
/// look handed to the graphics card.
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    mut ed: ResMut<Ed>,
    mut parts: Query<(&HPart, &mut Node, &ComputedNode, &UiGlobalTransform)>,
    mut marks: Query<(&HMark, &mut Visibility, &mut Transform), Without<ClayLight>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut hairs: ResMut<Assets<HairMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    gpu: Res<HairGpu>,
    cams: Query<&Camera, With<Camera3d>>,
    mut lights: Query<(&ClayLight, &mut Transform), Without<HMark>>,
    mut drawn_as: Local<(u64, String, (u32, u32, u32))>,
) {
    let open = ed.hair.is_some();
    let coily = ed.hair.as_ref().is_some_and(|s| s.hair.style.kind == Kind::Coily);
    let mut view = None;
    for (part, mut node, computed, at) in &mut parts {
        let want = match part {
            HPart::Root => if open { Display::Flex } else { Display::None },
            HPart::Coils => if coily { Display::Flex } else { Display::None },
            HPart::View => {
                let inverse = computed.inverse_scale_factor();
                view = Some(Rect::from_center_size(at.translation * inverse, computed.size() * inverse));
                continue;
            }
        };
        if node.display != want {
            node.display = want;
        }
    }
    let ed = &mut *ed;
    let offset = ed.hair.as_ref().map_or(Vec3::ZERO, |s| s.offset());
    for (mark, mut visible, mut at) in &mut marks {
        let want = if open { Visibility::Inherited } else { Visibility::Hidden };
        if *visible != want {
            *visible = want;
        }
        // the hair's corners are put where they go by its shader, wherever the hair is
        if let HMark::Bust(from) = mark {
            let want = CLAY_AT + offset + *from;
            if at.translation != want {
                at.translation = want;
            }
        }
    }
    let Some(s) = ed.hair.as_mut() else { return };
    if let Some(v) = view.filter(|v| v.width() > 1.0) {
        s.view = v;
        ed.ball_rect = Some(v);
    }
    let camera = s.camera();
    ed.clay_cam = Some(camera);
    // the lights turn with the camera, so the side being looked at is never in the dark
    for (from, mut at) in &mut lights {
        let middle = CLAY_AT + s.target;
        *at = Transform::from_translation(middle + camera.rotation * from.0 * 5.0).looking_at(middle, Vec3::Y);
    }

    // the strands, whenever they've moved; and room to draw them, whenever there's not enough
    let style = s.hair.style;
    let (per, points) = drawn(style.kind);
    let strands = s.hair.strands() as u32;
    let room = (strands.div_ceil(LOT).max(1) * LOT, per, points);
    if drawn_as.2 != room {
        let _ = meshes.insert(&gpu.mesh, ribbons(room.0, room.1, room.2));
        drawn_as.2 = room;
    }
    if (drawn_as.0, &drawn_as.1) != (s.rev, &s.name) {
        (drawn_as.0, drawn_as.1) = (s.rev, s.name.clone());
        if let Some(mut buffer) = buffers.get_mut(&gpu.strands) {
            let mut packed = s.hair.packed();
            if packed.is_empty() {
                packed = vec![[0.0f32; 4]; 10];
            }
            buffer.clear();
            buffer.extend(packed);
        }
    }
    let (Some(mut material), Ok(cam)) = (hairs.get_mut(&gpu.material), cams.single()) else { return };
    // everything's worked out from where the head stands, not from the middle of the world,
    // which is too far off for numbers this fine
    let eye = camera.translation - CLAY_AT;
    let project = cam.clip_from_view();
    let from_stage = Transform { translation: eye, ..camera }.to_matrix().inverse();
    let tall = cam.physical_viewport_size().map_or(900.0, |v| v.y as f32).max(1.0);
    let way = |from: Vec3, bright: f32| (camera.rotation * from.normalize()).extend(bright);
    let color = style.color.map(|c| c.max(0.0).powf(2.2));
    material.look = HairLook {
        clip: project * from_stage,
        eye: eye.extend(s.clock),
        screen: Vec4::new(2.0 / (project.y_axis.y.abs().max(1e-6) * tall), strands as f32, per as f32, points as f32),
        middle: offset.extend(style.spacing()),
        color: Vec4::new(color[0], color[1], color[2], style.width),
        shape: Vec4::new(Kind::ALL.iter().position(|k| *k == style.kind).unwrap_or(0) as f32, style.coil_radius(), style.frizz, 0.0),
        key: way(Vec3::new(-1.0, 1.2, 0.6), 1.8),
        fill: way(Vec3::new(0.3, 0.0, 1.0), 0.6),
        rim: way(Vec3::new(0.9, 0.3, -1.0), 0.9),
    };
}

/// `EZA_EDIT_DRIVE=hair`: opens the hair tool on new hair, shakes it, drags the head, makes
/// it longer, thinner, coily and another color, undoes and redoes, starts a second hair, and
/// closes it, then reads the hair back. Prints what happened after each step.
#[allow(clippy::too_many_arguments)]
pub(super) fn drive(
    mut commands: Commands,
    mut ed: ResMut<Ed>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut press: Query<(&Btn, &mut Interaction)>,
    roots: Query<(&HPart, &Node)>,
    mut closing: MessageWriter<WindowCloseRequested>,
    time: Res<Time>,
    mut frame: Local<u32>,
    mut waiting: Local<f32>,
    mut was: Local<(usize, f32)>,
) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    if std::env::var("EZA_EDIT_DRIVE").as_deref() != Ok("hair") {
        return;
    }
    let (Ok((cam, cam_at)), Ok((window_entity, mut window))) = (cams.single(), windows.single_mut()) else { return };
    if window.physical_cursor_position().is_some() {
        window.set_physical_cursor_position(None);
    }
    // waits: for Bevy to ready the shaders the first picture needs, and for the hair to move
    let wait = match *frame {
        16 => 4.0,
        24 | 34 => 0.4,
        26 => 4.5,
        60 | 74 => 1.0,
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
    let mut press_btn = |btn: Btn| {
        if let Some((_, mut interaction)) = press.iter_mut().find(|(b, _)| **b == btn) {
            *interaction = Interaction::Pressed;
        }
    };
    fn open(ed: &Ed) -> &Session {
        ed.hair.as_ref().expect("the hair tool is open")
    }
    // how far the hair is from where it hangs, at the most
    let swing = |ed: &Ed| {
        let s = open(ed);
        s.hair.pos.iter().zip(&s.hair.rest).map(|(a, b)| (v3(*a) - s.offset()).distance(v3(*b))).fold(0.0, f32::max)
    };
    let shown = |part: HPart| roots.iter().any(|(p, n)| *p == part && n.display != Display::None);
    let left = MouseButton::Left;
    match *frame {
        5 => press_btn(Btn::Hair),
        12 => {
            let s = open(ed);
            was.0 = s.hairs();
            println!("open: {} / {} / {} / hairs {} / strands {} / coils rows {}", shown(HPart::Root), super::status(ed), field(ed, HField::Kind), s.hairs() > 40_000, s.hair.strands() > 500, shown(HPart::Coils));
        }
        18 => {
            let h = &open(ed).hair;
            let low = h.pos.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
            println!("hanging: at rest {} / past the chin {} / off the head {}", !h.moving(), low < -0.6, h.pos.iter().all(|p| v3(*p).length() > HEAD_RADIUS - 0.001));
            shot(&mut commands, "hair_wavy.png");
        }
        // shaken: the hair swings, then comes to rest
        22 => press_btn(Btn::Strand(HBtn::Shake)),
        25 => {
            println!("shaking: {} / {} / swinging {}", open(ed).shaking(), super::status(ed), swing(ed) > 0.03);
            shot(&mut commands, "hair_shake.png");
        }
        28 => println!("shaken: still shaking {} / at rest {}", open(ed).shaking(), !open(ed).hair.moving()),
        // the head dragged to one side: the hair trails after it
        30 => to(ed, Vec3::new(0.0, 0.0, 0.0)),
        32 => buttons.press(left),
        33 => to(ed, Vec3::new(0.3, 0.0, 0.0)),
        34 => to(ed, Vec3::new(0.6, 0.0, 0.0)),
        36 => println!("dragging: {} / head moved {} / swinging {}", super::status(ed), open(ed).offset().length() > 0.3, swing(ed) > 0.03),
        38 => {
            buttons.release(left);
            ed.fake_pointer = None;
        }
        // longer, thinner, less of it
        40 => press_btn(Btn::Strand(HBtn::Length(1))),
        42 => press_btn(Btn::Strand(HBtn::Width(-1))),
        44 => press_btn(Btn::Strand(HBtn::Density(-1))),
        46 => println!("set: length {} / thickness {} / density {} / fewer hairs {} / undo {:?}", field(ed, HField::Length), field(ed, HField::Width), field(ed, HField::Density), open(ed).hairs() < was.0, open(ed).undo_steps()),
        // coily hair: its own rows, and it holds its shape more
        50 => press_btn(Btn::Strand(HBtn::Kind(1))),
        52 => press_btn(Btn::Strand(HBtn::Kind(1))),
        54 => {
            println!("coily: {} / hold {} / coils rows {} / tightness {} / frizz {}", field(ed, HField::Kind), field(ed, HField::Hold), shown(HPart::Coils), field(ed, HField::Tightness), field(ed, HField::Frizz));
            press_btn(Btn::Strand(HBtn::Frizz(1)));
        }
        56 => press_btn(Btn::Strand(HBtn::Tightness(-1))),
        58 => press_btn(Btn::Strand(HBtn::Color(-1))),
        60 => {
            let h = &open(ed).hair;
            let low = h.pos.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
            println!("set: tightness {} / frizz {} / color {} / stands out {}", field(ed, HField::Tightness), field(ed, HField::Frizz), field(ed, HField::Color), low > -0.9);
        }
        62 => shot(&mut commands, "hair_coily.png"),
        // undone back to curly
        64 => press_btn(Btn::Strand(HBtn::Undo)),
        65 => press_btn(Btn::Strand(HBtn::Undo)),
        66 => press_btn(Btn::Strand(HBtn::Undo)),
        67 => press_btn(Btn::Strand(HBtn::Undo)),
        70 => {
            println!("undone: {} / steps {:?}", field(ed, HField::Kind), open(ed).undo_steps());
            press_btn(Btn::Strand(HBtn::Wind(1)));
        }
        72 => press_btn(Btn::Strand(HBtn::Wind(1))),
        75 => {
            println!("wind: {} / moving {}", field(ed, HField::Wind), open(ed).hair.moving());
            shot(&mut commands, "hair_curly.png");
        }
        // a second hair, then back to the first
        78 => press_btn(Btn::Strand(HBtn::New)),
        82 => {
            println!("new: {} / {} / length {}", open(ed).name, field(ed, HField::Kind), field(ed, HField::Length));
            press_btn(Btn::Strand(HBtn::Step(-1)));
        }
        86 => {
            println!("back: {} / {}", open(ed).name, field(ed, HField::Kind));
            press_btn(Btn::Strand(HBtn::Done));
        }
        90 => {
            let kept = read(&ed.path, "Hair 1");
            println!("done: {} / open {} / kept {}", ed.message, shown(HPart::Root) || ed.modeling, kept.is_ok_and(|st| st.kind == Kind::Curly && st.length > 1.2));
        }
        94 => {
            closing.write(WindowCloseRequested { window: window_entity });
        }
        _ => {}
    }
}
