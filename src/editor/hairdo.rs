//! EZ Hair: where a kind of hair is made. It opens over the level the way the modeler does,
//! and looks the same: the hair's style in the panel on the right, and a head wearing it in the
//! middle, turned with the right mouse button. The hair is always moving: it hangs, it swings
//! when the head is dragged or shaken, and the wind blows it. What's made here is the hair
//! itself, not a hairdo: it's kept beside the level, in its `hair` folder, for the modeler's
//! brush to put on a model.
//!
//! The strands that move are few. Each leads dozens of fine hairs, and those are drawn by the
//! graphics card, as thin ribbons that face the camera, straight from the strands' points. The
//! hairs being looked at, near and toward the middle of the view, are drawn as real tubes
//! instead, flattened as the kind of hair is; a hair between the two is drawn a pixel at a time
//! by one or the other, picked by a pattern of noise, so neither pops in. Both are lit by the
//! same reckoning of where round the hair a pixel is. Far off, curls and coils too small to see
//! are drawn with fewer points and flattened, so they don't shimmer.
//!
//! Each hair is lit as what it is: a slightly flattened tube of keratin, its color the melanin
//! inside it, its surface covered in overlapping scales (the cuticle) tilted a few degrees toward
//! the root. Light comes off a hair three ways: off the scales (R, white, shifted toward the
//! root by their tilt), straight through the hair (TT, colored by the melanin, the glow of
//! backlit hair), and in, off the far side and back out (TRT, colored, shifted toward the tip,
//! and broken into glints by the hair's flattened shape). Oil near the scalp smooths the scales;
//! wear lifts and breaks them, toward the ends most of all. The light is worked out as Chiang
//! et al. do (Eurographics 2016), where on the hair each pixel is.
//!
//! No two hairs are quite as thick, from half the thickest to the thickest. A hair finer than a
//! dot of the screen is drawn a dot wide, so only as many of those are drawn as would cover as
//! much as they all do.
use super::drawer::picture;
use super::modeler::{scaled, ClayLight, CLAY_AT, CLAY_LAYER};
use super::*;
use crate::clay::V;
use crate::drawing;
use crate::hair::{Body, Capsule, Hair, Kind, Style, PRESETS};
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
/// The head the hair is tried on: a ball this far across its middle, on a neck and shoulders.
const HEAD_RADIUS: f32 = 0.5;
/// That head is about five and a half times as big as a real one (57 cm round); a hair's
/// thickness is shown as it would be on a real head, and set from there.
const LIFE_SIZE: f32 = 0.0907 / HEAD_RADIUS;
/// The thinnest and thickest a hair's thickest hairs can be set to, life size.
const MIN_WIDTH: f32 = 0.00003;
const MAX_WIDTH: f32 = 0.003;
const SKIN: [f32; 3] = [0.33, 0.3, 0.27];
/// How long a shake lasts, and how far it swings the head.
const SHAKE_TIME: f32 = 1.6;
const SHAKE_REACH: f32 = 0.22;
/// Strands are drawn in lots of this many, so the shape they're drawn with is seldom remade.
const LOT: u32 = 256;
/// How many strands' hairs can be drawn as tubes at once, and how many sides a tube has.
const TUBE_SLOTS: usize = 128;
const SIDES: u32 = 6;
/// The corners of what's drawn in a strand's slot are told apart from a ribbon's by being
/// numbered from here: its tubes', then its own ribbons'.
const TUBE: u32 = 100_000;
const SLOT_RIBBON: u32 = 200_000;

/// The color picker: how tall it is, and how wide its strip of hues.
const PICKER_HEIGHT: f32 = 96.0;
const HUE_WIDTH: f32 = 16.0;
/// Hair picked to be dyed has its melanin bleached down to this first, or the dye wouldn't show.
const BLEACHED: f32 = 0.05;

/// How flat a hair of each kind is across: the narrow side of its ellipse to the wide one.
/// Straight hair is nearly round; the tighter it curls, the flatter it is.
fn flatness(kind: Kind) -> f32 {
    match kind {
        Kind::Straight => 0.85,
        Kind::Wavy => 0.75,
        Kind::Curly => 0.6,
        Kind::Coily => 0.5,
    }
}

/// How many fine hairs each strand leads, and how many points along it each is drawn with.
fn drawn(kind: Kind) -> (u32, u32) {
    match kind {
        Kind::Straight => (48, 18),
        Kind::Wavy => (48, 24),
        Kind::Curly => (44, 44),
        Kind::Coily => (30, 48),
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
    /// the next or previous of the colors to start from
    Preset(i8),
    Melanin(i8),
    Redness(i8),
    Oil(i8),
    Damage(i8),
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
    Preset,
    Melanin,
    Redness,
    Dye,
    Oil,
    Damage,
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
    /// the dye's color picker: saturation across and brightness down, its hues, and the marks
    /// on each
    Sv,
    Hue,
    SvMark,
    HueMark,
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
    /// how strongly the inside of a hair soaks up red, green and blue light (the square root
    /// of it), and how thick the thickest hairs are
    absorb: Vec4,
    /// the kind of hair, how wide its coils are, its frizz, and how flat a hair is across
    shape: Vec4,
    /// how oily, and how worn
    fiber: Vec4,
    /// the lights: the way to each, and how bright
    key: Vec4,
    fill: Vec4,
    rim: Vec4,
}

/// What hair is drawn with: the strands' points, and the rest of what the shader's told.
/// Two of them: one for most hair, and one for the strands in focus, fading between ribbon
/// and tube. Only that one ever leaves pixels out, which costs the graphics card its quickest
/// way of not lighting hair that's hidden behind other hair.
#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub(super) struct HairMaterial {
    #[uniform(0)]
    look: HairLook,
    #[storage(1, read_only)]
    strands: Handle<ShaderBuffer>,
    /// how much each strand's hairs are tubes rather than ribbons, and which strand is drawn in
    /// its place (nearest first); then which strand each tube's slot is for
    #[storage(2, read_only)]
    focus: Handle<ShaderBuffer>,
}

/// The hair in focus: what it's drawn with is the same as other hair's.
#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub(super) struct FocusMaterial {
    #[uniform(0)]
    look: HairLook,
    #[storage(1, read_only)]
    strands: Handle<ShaderBuffer>,
    #[storage(2, read_only)]
    focus: Handle<ShaderBuffer>,
}

const HAIR_SHADER: Handle<Shader> = uuid_handle!("3c1e0f7a-58d4-4b7e-a0f3-9d2b6c41e7a5");
const FOCUS_SHADER: Handle<Shader> = uuid_handle!("6d2a9e41-7b3c-4f58-9e1d-2c8b5a7f0e36");

macro_rules! hair_material {
    ($material:ty, $shader:expr) => {
        impl Material for $material {
            fn vertex_shader() -> ShaderRef {
                ShaderRef::Handle($shader)
            }

            fn fragment_shader() -> ShaderRef {
                ShaderRef::Handle($shader)
            }

            fn enable_prepass() -> bool {
                false
            }

            fn enable_shadows() -> bool {
                false
            }

            fn specialize(_: &MaterialPipeline, descriptor: &mut RenderPipelineDescriptor, layout: &MeshVertexBufferLayoutRef, _: MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError> {
                // each corner is three numbers saying which hair it's on and where along it;
                // where it goes on screen is worked out from the strands
                descriptor.vertex.buffers = vec![layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?];
                descriptor.primitive.cull_mode = None;
                Ok(())
            }
        }
    };
}
hair_material!(HairMaterial, HAIR_SHADER);
hair_material!(FocusMaterial, FOCUS_SHADER);

/// The hair's shader. Written here rather than read from a file, so it works wherever the
/// editor is run from.
const HAIR_WGSL: &str = r#"
struct Look {
    clip: mat4x4<f32>,
    eye: vec4<f32>,
    screen: vec4<f32>,
    middle: vec4<f32>,
    absorb: vec4<f32>,
    shape: vec4<f32>,
    fiber: vec4<f32>,
    key: vec4<f32>,
    fill: vec4<f32>,
    rim: vec4<f32>,
};

@group(3) @binding(0) var<uniform> look: Look;
@group(3) @binding(1) var<storage, read> strands: array<vec4<f32>>;
@group(3) @binding(2) var<storage, read> focus: array<vec4<f32>>;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec3<f32>,
    @location(1) along: vec3<f32>,
    // how far along the hair, how much pigment this hair has, and how deep in the hair it lies
    @location(2) tone: vec3<f32>,
    // the way across the ribbon, and how far across it, -1 to 1
    @location(3) across: vec3<f32>,
    @location(4) side: f32,
    // how far along the hair, in meters
    @location(5) arc: f32,
    @location(6) @interpolate(flat) seed: u32,
    // the hair's own scales: their tilt and roughness (radians), which way it's flattened, and
    // whether it has a medulla down its middle
    @location(7) @interpolate(flat) own: vec4<f32>,
    // how much of the hair is a tube rather than a ribbon, and whether this is the tube
    @location(8) @interpolate(flat) blend: vec2<f32>,
    // a tube's way out from its middle here, and the wide way across the hair's ellipse
    @location(9) ring: vec3<f32>,
    @location(10) axis: vec3<f32>,
};

const SIDES: u32 = 6u;
const TUBE: u32 = 100000u;
const SLOT_RIBBON: u32 = 200000u;
// whether this is what draws the strands fading between ribbon and tube
const FADING: bool = false;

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

// how close together a lock's hairs are kept where the last hair was worked out, from 0 to 1
var<private> kept_together: f32;

// where hair h of strand g is, t of the way along it; its curls and coils are as wide as
// `flat_by` of what they'd be, and its kinks no finer than `finest` meters. Hair number
// `hairs to a strand` is the lock's middle, what its body is drawn along.
fn hair(g: u32, h: u32, t: f32, flat_by: f32, finest: f32) -> vec3<f32> {
    let info = strands[g * 10u + 8u];
    let more = strands[g * 10u + 9u];
    let seed = u32(more.x);
    let knot = more.z;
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
    let body = h >= u32(look.screen.z + 0.5);
    let turn = chance(seed, k) * TAU;
    let off = select(sqrt(chance(seed, k + 1u)) * look.middle.w, 0.0, body);
    let own = select(chance(seed, k + 2u) * TAU, 0.0, body);
    let kind = u32(look.shape.x + 0.5);
    let frizz = look.shape.z;
    let oil = look.fiber.x;
    let worn = look.fiber.y;
    // a hair that skips out of its coil: wider, out of step, and not drawn in
    let stray = kind == 3u && !body && chance(seed, k + 3u) < frizz * 0.7;
    // strands that grow side by side wave and curl nearly in step, so the hair falls in locks;
    // but every lock a little its own way
    let phase = info.y * 2.0 + chance(seed, 20u) * 2.0;
    let arc = t * length;
    // curls and coils wind clockwise on some strands and the other way on others, and no two
    // are quite the same size: a lock's hairs nearly alike, and locks more different
    let hand = select(-1.0, 1.0, chance(seed, 23u) < 0.5);
    let size = (0.78 + 0.44 * chance(seed, 24u)) * (0.95 + 0.1 * chance(seed, k + 14u));
    let stretch = (0.8 + 0.4 * chance(seed, 25u)) * (0.96 + 0.08 * chance(seed, k + 15u));

    var together = 1.0 - 0.35 * t;
    if (kind == 2u) {
        // a ringlet's hairs wind round together
        together = 1.0 - 0.75 * ease(t * 2.0);
    }
    if (kind == 3u && !stray) {
        // coils lock together away from the head
        together = 1.0 - 0.8 * ease(t * 1.6);
    }
    kept_together = together;
    var at = centre + (b * cos(turn) + up * sin(turn)) * off * together;

    // no two hairs lie quite alike
    at += b * sin(arc * 7.0 + own) * 0.006 * t + up * sin(arc * 5.0 + own * 1.7) * 0.006 * t;

    if (kind == 1u) {
        // waves: a lock's hairs swing together, each a little out of step
        let swing = sin(phase + own * 0.05 + arc / (0.5 * stretch) * TAU) * 0.08 * size * ease(t * 2.5);
        let sway = sin(phase * 1.7 + own * 0.04 + arc / (0.66 * stretch) * TAU) * 0.035 * size * ease(t * 2.5);
        at += b * swing + up * sway;
    } else if (kind == 2u) {
        let r = 0.045 * size * ease(t * 2.5) * flat_by;
        let a = hand * (phase + own * 0.06 + arc / (0.18 * stretch) * TAU);
        at += (b * cos(a) + up * sin(a)) * r;
    } else if (kind == 3u) {
        let radius = look.shape.y * size;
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
        var pitch = max(radius * 3.0 * stretch, 2.0 * finest);
        var r = radius * ease(t * 4.0 + 0.25) * flat_by;
        // near the head every hair coils in its own time; further out they fall into step
        var lock = ease(t * 2.0);
        if (stray) {
            pitch = pitch * 1.6;
            r = r * (1.5 + chance(seed, k + 5u));
            lock = 0.0;
        }
        let a = hand * (own * (1.0 - lock) + phase + wound / pitch * TAU);
        at += (b * cos(a) + up * sin(a)) * r;
    }
    // frizz: hairs kinked out of line, more toward their ends; worn hair frizzes more, and oil
    // weighs it down. As fine as the hair can be drawn, and flattened away with the curls far off.
    let frizzy = clamp(frizz * (0.6 + worn) * (1.0 - 0.7 * oil), 0.0, 1.0);
    if (!body && chance(seed, k + 6u) < 0.04 + 0.3 * frizzy) {
        // smooth kinks, a few points to each
        let x = arc / max(2.0 * finest, 0.07) + own;
        let bent = b * sin(x) + up * sin(x * 1.37 + own) + (b * sin(x * 2.21 + 1.0) + up * cos(x * 1.83)) * 0.35;
        at += bent * (0.003 + 0.008 * frizzy) * ease(t * 1.5) * flat_by;
        // and frizz stands off the rest of the hair
        at += normalize(out) * frizzy * 0.02 * t * chance(seed, k + 12u);
    }
    // tangled strands' hairs cross over each other, in and out of the lock
    if (knot > 0.0) {
        at += (b * sin(arc * 13.0 + own * 3.0) + up * cos(arc * 11.0 + own * 2.0)) * 0.014 * knot * ease(t * 2.0);
    }
    // flyaways: now and then a hair leaves its lock part way down and drifts off on its own,
    // in a long loose arc out from the head, more on worn, frizzy hair and fewer on oily
    let flyaways = (0.002 + 0.006 * frizzy + 0.004 * worn) * (1.0 - 0.6 * oil);
    if (!body && chance(seed, k + 7u) < flyaways) {
        let leaves = 0.1 + 0.5 * chance(seed, k + 3u);
        let gone = max(t - leaves, 0.0);
        // bending round as it goes, not straight out
        let bend = own + gone * 4.0;
        let drift = normalize(normalize(out) + (b * cos(bend) + up * sin(bend)) * 0.8);
        at += drift * 0.18 * gone * gone * length * (0.5 + chance(seed, k + 5u));
    }
    return at;
}

// a corner drawn nowhere
fn hidden() -> Out {
    var out: Out;
    out.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
    out.along = vec3<f32>(0.0, 1.0, 0.0);
    return out;
}

@vertex
fn vertex(@location(0) which: vec3<f32>) -> Out {
    var out: Out;
    let count = u32(look.screen.y);
    let h = u32(which.y + 0.5);
    var corner = u32(which.z + 0.5);
    let in_slot = corner >= TUBE;
    let tube = in_slot && corner < SLOT_RIBBON;
    var g = u32(which.x + 0.5);
    if (in_slot) {
        // a slot says which strand it's drawn for, if any
        let slot = focus[count + g];
        if (slot.y < 0.5) {
            return hidden();
        }
        g = u32(slot.x + 0.5);
        corner = corner - select(SLOT_RIBBON, TUBE, tube);
    } else if (g >= count) {
        // more room than strands: nothing to draw here
        return hidden();
    } else {
        // strands are drawn nearest first, so hair hidden behind them is never lit
        g = u32(focus[g].y + 0.5);
    }
    let fade = focus[g].x;
    // a strand in focus is drawn in its slot: wholly tubes along with other hair, or, while it's
    // fading between ribbon and tube, by what draws that, ribbons and all
    let whole = fade >= 0.999;
    // a lock's body: drawn along the middle of the lock, as wide as the hairs too fine to be
    // drawn would cover all together
    let body = h >= u32(look.screen.z + 0.5);
    var drawn = !in_slot && (fade <= 0.0 || body);
    if (FADING) {
        drawn = in_slot && !whole;
    } else if (in_slot) {
        drawn = tube && whole;
    }
    if (!drawn) {
        return hidden();
    }
    let seed = u32(strands[g * 10u + 9u].x);
    let k = 100u + h * 16u;
    // no two follicles are alike: a hair is anything from half as thick as the thickest to as
    // thick, rarely the extremes
    let thickest = look.absorb.w;
    let own_width = thickest * (0.5 + 0.25 * (chance(seed, k + 16u) + chance(seed, k + 17u)));
    // a hair finer than a dot of the screen can't be drawn finer than one: so as not to look
    // thicker than it is, only as many such hairs are drawn as would cover as much as they all do
    let away = max(length(strands[g * 10u + 4u].xyz - look.eye.xyz), 0.01);
    let covers = own_width / (away * look.screen.x * 1.1);
    if (!tube && !body && chance(seed, k + 18u) >= covers) {
        return hidden();
    }
    // the hairs not drawn: what share of the lock's breadth, all together, they'd cover
    let left_out = look.screen.z * max(1.0 - thickest * 0.75 / (away * look.screen.x * 1.1), 0.0) * thickest * 0.75 / (1.6 * look.middle.w);
    let fill = 1.0 - exp(-left_out);
    if (body && fill < 0.03) {
        return hidden();
    }
    // hairs aren't all one length: the ends of a lock are ragged, and its body stops short
    var reach = 0.72 + 0.28 * chance(seed, k + 8u);
    if (body) {
        reach = 0.8;
    }
    // far off, a curl or coil narrower than a dot of the screen can't be drawn: it's drawn with
    // fewer points, and flattened toward the line down its middle, so it doesn't shimmer
    let points = look.screen.w;
    let per_meter = 1.0 / (away * look.screen.x);
    let kind = u32(look.shape.x + 0.5);
    var used = points;
    var flat_by = 1.0;
    if (kind >= 2u) {
        let coil = select(0.04, look.shape.y, kind == 3u) * per_meter;
        flat_by = smoothstep(0.35, 1.5, coil);
        used = clamp(round(mix(8.0, points, smoothstep(0.35, 2.0, coil))), 2.0, points);
    }
    let ring_size = select(2u, SIDES, tube);
    let j = min(corner / ring_size, u32(used) - 1u);
    let t = f32(j) / (used - 1.0) * reach;
    // a kink or coil needs a few points along the hair to be drawn with
    let finest = 3.0 * strands[g * 10u + 8u].w / points;
    let at = hair(g, h, t, flat_by, finest);
    // the way along the hair, from a step further on (or back, at its tip)
    let step = select(0.02, -0.02, t > 0.98);
    let way = normalize(hair(g, h, t + step, flat_by, finest) - at) * sign(step);
    let middle = look.clip * vec4<f32>(at, 1.0);
    let across = normalize(cross(way, look.eye.xyz - at));
    let arc = t * strands[g * 10u + 8u].w;
    // scales tilted 2 to 5 degrees toward the root, and as rough along the hair as healthy
    // human hair is (0.2 to 0.3 of Chiang's scale); a third of hairs have a medulla
    let own = vec4<f32>(radians(2.0 + 3.0 * chance(seed, k + 10u)), 0.2 + 0.1 * chance(seed, k + 11u), chance(seed, k + 12u) * TAU, select(0.0, 1.0, chance(seed, k + 13u) < 0.35));

    // the hair's ellipse: turned its own way, twisting along it, the same whichever way it's
    // looked at, so a tube and a ribbon of it are lit alike
    var b = cross(way, at - look.middle.xyz);
    if (dot(b, b) < 1e-10) {
        b = cross(way, vec3<f32>(1.0, 0.0, 0.0));
    }
    b = normalize(b);
    let up = cross(way, b);
    let twist = own.z + arc * 9.0;
    let e1 = b * cos(twist) + up * sin(twist);
    let e2 = cross(way, e1);
    let squash = look.shape.w;
    // as thick as a hair, tapering to its tip; but never thinner than a dot of the screen,
    // or it would flicker in and out
    let dot_size = middle.w * look.screen.x;
    var thick = own_width * 0.5 * (1.0 - 0.6 * t * t);
    if (body) {
        thick = 0.8 * look.middle.w * kept_together * fill * (1.0 - 0.5 * t * t);
    }
    var corner_at: vec3<f32>;
    if (tube) {
        let a = f32(corner % SIDES) / f32(SIDES) * TAU;
        out.ring = e1 * cos(a) + e2 * sin(a);
        corner_at = at + (e1 * cos(a) + e2 * sin(a) * squash) * max(thick, dot_size * 0.55);
    } else {
        // as wide as the ellipse looks from here
        let wide = length(vec2<f32>(dot(e1, across), squash * dot(e2, across)));
        let side = f32(corner % 2u) * 2.0 - 1.0;
        out.side = side;
        corner_at = at + across * side * max(thick * select(wide, 1.0, body), dot_size * 0.55);
    }
    out.clip = look.clip * vec4<f32>(corner_at, 1.0);
    out.at = corner_at;
    out.along = way;
    out.across = across;
    out.arc = arc;
    out.axis = e1;
    out.blend = vec2<f32>(fade, select(select(0.0, -1.0, body), 1.0, tube));
    // no two hairs have quite the same pigment, and one in a dozen has been lightened by the sun
    let pigment = (1.25 - 0.5 * chance(seed, k + 4u)) * select(1.0, 0.45, chance(seed, k + 9u) < 0.08);
    out.tone = vec3<f32>(t, pigment, strands[g * 10u + 9u].y);
    out.seed = seed ^ ((h + 1u) * 0x9E3779B9u);
    out.own = own;
    return out;
}

// The hair's light is Chiang et al.'s (Eurographics 2016): a hair is a rough, absorbing glass
// tube, and light leaves it by p = 0 (R, off the scales), 1 (TT, through), 2 (TRT, in, off
// the far side and out), and every longer path folded into one fourth lobe. How much each
// path is tilted along the hair is d'Eon's energy-conserving longitudinal spread; how it
// spreads round the hair is a logistic, worked out where on the hair the pixel is (its h, -1
// to 1 across it), not averaged over the hair's width.
const ETA: f32 = 1.55;
const PI: f32 = 3.14159265;


// log(2 v sinh(1 / v)), what d'Eon's spread is divided by, kept from overflowing when v is small
fn mp_norm(v: f32) -> f32 {
    if (v < 0.1) {
        return 1.0 / v - 0.6931472 + log(2.0 * v);
    }
    return log(2.0 * v * sinh(1.0 / v));
}

// d'Eon's longitudinal spread, v its variance. It has the modified Bessel function I0 in it:
// Abramowitz and Stegun's 9.8.1 when that's small, and the start of its asymptotic series past
// that (within a third of a percent), its exponential folded in with the rest's
fn mp(cos_i: f32, cos_o: f32, sin_i: f32, sin_o: f32, v: f32, norm: f32) -> f32 {
    let a = cos_i * cos_o / v;
    let b = sin_i * sin_o / v;
    if (a < 3.75) {
        let t = a * a / 14.0625;
        return (1.0 + t * (3.5156229 + t * (3.0899424 + t * (1.2067492 + t * (0.2659732 + t * (0.0360768 + t * 0.0045813)))))) * exp(-b - norm);
    }
    let u = 1.0 / a;
    return exp(a - b - norm) * 0.39894228 * sqrt(u) * (1.0 + u * (0.125 + 0.0703125 * u));
}

// the logistic, trimmed to once round the hair (`whole` is how much of it that is, times s)
fn np(phi: f32, p: f32, s: f32, whole: f32, gamma_o: f32, gamma_t: f32) -> f32 {
    var d = phi - (2.0 * p * gamma_t - 2.0 * gamma_o + p * PI);
    d = d - TAU * round(d / TAU);
    let e = exp(-abs(d) / s);
    return e / ((1.0 + e) * (1.0 + e) * whole);
}

// how much light a hair's surface reflects, coming in at this angle to it
fn fresnel(cos_i: f32) -> f32 {
    let c = clamp(cos_i, 0.0, 1.0);
    let sin_t2 = (1.0 - c * c) / (ETA * ETA);
    if (sin_t2 >= 1.0) {
        return 1.0;
    }
    let cos_t = sqrt(1.0 - sin_t2);
    let par = (ETA * c - cos_t) / (ETA * c + cos_t);
    let perp = (c - ETA * cos_t) / (c + ETA * cos_t);
    return 0.5 * (par * par + perp * perp);
}

// noise that's the same at a pixel from frame to frame, different from pixel to pixel and from
// hair to hair: what picks whether a pixel of a hair half way to a tube is tube or ribbon
fn dither(pixel: vec2<f32>, seed: u32) -> f32 {
    let gradient = fract(52.9829189 * fract(dot(floor(pixel), vec2<f32>(0.06711056, 0.00583715))));
    return fract(gradient + chance(seed, 7u));
}

// smooth noise along a hair
fn wobble(seed: u32, x: f32) -> f32 {
    let i = floor(x);
    let f = x - i;
    let n = u32(i32(i) + 65536);
    return mix(chance(seed, n), chance(seed, n + 1u), f * f * (3.0 - 2.0 * f));
}

// a hair as the eye sees it at one pixel: what's the same for every light
struct Seen {
    // the hair's way, and its two ways round: across it, and toward the eye
    t: vec3<f32>,
    x: vec3<f32>,
    z: vec3<f32>,
    sin_o: f32,
    cos_o: f32,
    gamma_o: f32,
    gamma_t: f32,
    // the eye's angle along the hair, tilted by the scales, for R, TT and TRT
    sin_p: vec3<f32>,
    cos_p: vec3<f32>,
    // each lobe's longitudinal variance, and the logistic's scale round the hair
    v: vec4<f32>,
    norm: vec4<f32>,
    s: f32,
    whole: f32,
    // how much of the light each lobe carries
    a0: vec3<f32>,
    a1: vec3<f32>,
    a2: vec3<f32>,
    a3: vec3<f32>,
    // the light a mass of this hair passes on from hair to hair, and how much of it
    albedo: vec3<f32>,
    soft: f32,
};

// sigma: how strongly the hair's inside soaks up light, per its width. beta_m, beta_n: how
// rough its surface is along and round the hair, 0 to 1. alpha: how far its scales are tilted
// toward the root. h: how far across the hair the pixel is.
struct Rough {
    lobe: vec4<f32>,
    round: vec4<f32>,
};

// beta_m, beta_n: how rough a hair's surface is along and round it, 0 to 1, as Chiang et al.
// set them out (their eqs. 7 and 8); and from there, what the light is worked out with
fn roughness(beta_m: f32, beta_n: f32) -> Rough {
    let m2 = beta_m * beta_m;
    let m4 = m2 * m2;
    let m = 0.726 * beta_m + 0.812 * m2 + 3.7 * m4 * m4 * m4 * m4 * m4;
    let v0 = m * m;
    let n2 = beta_n * beta_n;
    let n4 = n2 * n2;
    let s = 0.62665707 * (0.265 * beta_n + 1.194 * n2 + 5.372 * n4 * n4 * n4 * n4 * n4 * n2);
    let whole = s * tanh(0.5 * PI / s);
    // the color of a mass of hair lit all round, from the paper's fit (its eq. 9, turned round)
    let fit = 5.969 + beta_n * (-0.215 + beta_n * (2.532 + beta_n * (-10.73 + beta_n * (5.574 + beta_n * 0.245))));
    var r: Rough;
    r.lobe = vec4<f32>(v0, mp_norm(v0), mp_norm(0.25 * v0), mp_norm(4.0 * v0));
    r.round = vec4<f32>(s, whole, fit, beta_n);
    return r;
}

// (dense: the square root of sigma)
fn seen(t: vec3<f32>, x: vec3<f32>, v: vec3<f32>, h: f32, dense: vec3<f32>, lobe: vec4<f32>, round: vec4<f32>, alpha: f32) -> Seen {
    var e: Seen;
    e.t = t;
    e.x = x;
    e.sin_o = clamp(dot(v, t), -0.9999, 0.9999);
    e.cos_o = sqrt(1.0 - e.sin_o * e.sin_o);
    e.z = normalize(v - t * e.sin_o + cross(t, x) * 1e-4);
    e.gamma_o = asin(clamp(h, -0.9999, 0.9999));

    e.v = vec4<f32>(lobe.x, 0.25 * lobe.x, 4.0 * lobe.x, 4.0 * lobe.x);
    e.norm = vec4<f32>(lobe.yzw, 0.0);
    e.s = round.x;
    e.whole = round.y;

    // the scales tilt R toward the root by twice their angle, TT away by one, TRT by four
    let s0 = sin(alpha);
    let c0 = cos(alpha);
    let s1 = 2.0 * c0 * s0;
    let c1 = c0 * c0 - s0 * s0;
    let s2 = 2.0 * c1 * s1;
    let c2 = c1 * c1 - s1 * s1;
    e.sin_p = vec3<f32>(e.sin_o * c1 - e.cos_o * s1, e.sin_o * c0 + e.cos_o * s0, e.sin_o * c2 + e.cos_o * s2);
    e.cos_p = abs(vec3<f32>(e.cos_o * c1 + e.sin_o * s1, e.cos_o * c0 - e.sin_o * s0, e.cos_o * c2 - e.sin_o * s2));

    // into the hair: bent by its index of refraction, along and round it
    let sin_t = e.sin_o / ETA;
    let cos_t = sqrt(max(1.0 - sin_t * sin_t, 1e-4));
    let etap = sqrt(max(ETA * ETA - e.sin_o * e.sin_o, 1e-4)) / e.cos_o;
    let sin_gt = clamp(h / etap, -0.9999, 0.9999);
    let cos_gt = sqrt(1.0 - sin_gt * sin_gt);
    e.gamma_t = asin(sin_gt);
    let through = exp(-dense * dense * (2.0 * cos_gt / cos_t));
    let f = fresnel(e.cos_o * sqrt(max(1.0 - h * h, 0.0)));
    e.a0 = vec3<f32>(f);
    e.a1 = (1.0 - f) * (1.0 - f) * through;
    e.a2 = e.a1 * through * f;
    e.a3 = e.a2 * through * f / (1.0 - through * f);

    e.albedo = exp(-dense * round.z);
    e.soft = 0.3 + 0.6 * round.w;
    return e;
}

// one light on the hair: R, TT, TRT and the rest, as Chiang's; the glints and the shine are
// what the hair's flattened shape and its scales add to TRT and R
fn chiang(e: Seen, light: vec4<f32>, shine: f32, glint: f32) -> vec3<f32> {
    let l = normalize(light.xyz);
    let sin_i = clamp(dot(l, e.t), -0.9999, 0.9999);
    let cos_i = sqrt(1.0 - sin_i * sin_i);
    let phi = atan2(dot(l, e.z), dot(l, e.x)) - 0.5 * PI;
    // a lobe's spread along the hair is only worked out where its spread round the hair
    // leaves anything of it (more than a two-hundred-and-fiftieth of its peak)
    let tiny = 0.001 / e.whole;
    var sum = vec3<f32>(0.0);
    let n_r = np(phi, 0.0, e.s, e.whole, e.gamma_o, e.gamma_t);
    if (n_r > tiny) {
        sum += mp(cos_i, e.cos_p.x, sin_i, e.sin_p.x, e.v.x, e.norm.x) * n_r * e.a0 * shine;
    }
    let n_tt = np(phi, 1.0, e.s, e.whole, e.gamma_o, e.gamma_t);
    if (n_tt > tiny) {
        sum += mp(cos_i, e.cos_p.y, sin_i, e.sin_p.y, e.v.y, e.norm.y) * n_tt * e.a1;
    }
    // the fourth lobe spreads along the hair as TRT does (the same variance; only the scales'
    // tilt is left out of it, a few degrees in a spread of twenty-five), and evenly round it
    let m_trt = mp(cos_i, e.cos_p.z, sin_i, e.sin_p.z, e.v.z, e.norm.z);
    sum += m_trt * (np(phi, 2.0, e.s, e.whole, e.gamma_o, e.gamma_t) * e.a2 * glint + e.a3 / TAU);
    return sum * light.w;
}

// a broad light, the fill and the rim: lit the same way, but its highlights along the hair are
// as wide as such a light makes them, about the width of TRT's, so all four lobes share that
fn chiang_broad(e: Seen, light: vec4<f32>, shine: f32, glint: f32) -> vec3<f32> {
    let l = normalize(light.xyz);
    let sin_i = clamp(dot(l, e.t), -0.9999, 0.9999);
    let cos_i = sqrt(1.0 - sin_i * sin_i);
    let phi = atan2(dot(l, e.z), dot(l, e.x)) - 0.5 * PI;
    let round = np(phi, 0.0, e.s, e.whole, e.gamma_o, e.gamma_t) * e.a0 * shine + np(phi, 1.0, e.s, e.whole, e.gamma_o, e.gamma_t) * e.a1 + np(phi, 2.0, e.s, e.whole, e.gamma_o, e.gamma_t) * e.a2 * glint + e.a3 / TAU;
    return mp(cos_i, e.cos_o, sin_i, e.sin_o, e.v.z, e.norm.z) * round * light.w;
}

// what a path tracer would have found bouncing between hairs, which this can't follow: light
// passed on through the mass of hair, the color the paper's fit says it comes out. Softer,
// and reaching further round, the rougher the hair is round its width.
fn passed_on(e: Seen, light: vec4<f32>, face: vec3<f32>) -> vec3<f32> {
    let l = normalize(light.xyz);
    let wrap = clamp((dot(face, l) + e.soft) / (1.0 + e.soft), 0.0, 1.0);
    let spread = sqrt(max(1.0 - dot(l, e.t) * dot(l, e.t), 0.0));
    return e.albedo * wrap * (0.5 + 0.5 * spread) * 0.6 * light.w;
}

// the side of the head away from a light is in the head's own shade
fn shaded(face: vec3<f32>, light: vec4<f32>) -> f32 {
    return clamp(dot(face, normalize(light.xyz)) * 0.6 + 0.4, 0.0, 1.0);
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    let along = normalize(in.along);
    let see = normalize(look.eye.xyz - in.at);
    let face = normalize(in.at - look.middle.xyz);
    let t = in.tone.x;

    let tube = in.blend.y > 0.5;
    //FADE

    // where across the hair this pixel is: a tube says, and a ribbon works it out from how far
    // across it the pixel is
    let x = normalize(in.across - along * dot(in.across, along));
    var y = cross(x, along);
    y = y * select(-1.0, 1.0, dot(y, see) >= 0.0);
    var p: vec3<f32>;
    if (tube) {
        p = normalize(in.ring - along * dot(in.ring, along) + y * 1e-5);
    } else {
        let s = clamp(in.side, -1.0, 1.0);
        p = x * s + y * sqrt(max(1.0 - s * s, 0.0));
    }
    var h = clamp(dot(p, x), -1.0, 1.0);
    var pigment = in.tone.y;
    var rough = 1.0;
    let body = in.blend.y < -0.5;
    if (body) {
        // the hairs side by side across a lock's body, each with its own pigment, a little
        // out of line with the next; and, as Chiang et al. do for an undercoat, rougher
        let u = (in.side * 0.5 + 0.5) * 14.0 + 0.6 * wobble(in.seed ^ 0x33u, in.arc * 6.0);
        h = fract(u) * 2.0 - 1.0;
        pigment = pigment * (0.85 + 0.3 * chance(in.seed, u32(floor(u)) + 40u));
        rough = 1.15;
    }
    let squash = look.shape.w;
    let twist = in.own.z + in.arc * 9.0;

    // oil comes from the scalp and thins out down the hair
    let oil = look.fiber.x * mix(1.0, 0.15, smoothstep(0.0, 0.6, t));
    // wear: worse toward the ends, and in patches where scales have lifted or broken off
    let lifted = wobble(in.seed, in.arc * 45.0);
    let worn = clamp(look.fiber.y * (0.45 + 0.9 * t) + (lifted - 0.6) * 0.8 * look.fiber.y, 0.0, 1.0);
    // and no scale is laid quite like the next
    let uneven = wobble(in.seed ^ 0x51u, in.arc * 140.0) - 0.5;
    // where the flattened hair turns side-on, the light inside it gathers into a glint
    let side_on = cos(2.0 * twist) * cos(2.0 * twist);
    let side_on4 = side_on * side_on;
    let caustic = side_on4 * side_on4 * (1.0 - squash) * 4.0;
    let glitter = wobble(in.seed ^ 0x77u, in.arc * 30.0);
    let glitter2 = glitter * glitter;
    let sparkle = glitter2 * glitter2 * glitter2 * glitter2 * 2.0;

    // the hair's own roughness, along it (shine) and round it (softness): oil smooths it,
    // wear roughens it, and a medulla scatters light round the hair
    let beta_m = clamp(in.own.y * rough * (1.0 + 0.8 * worn) * (1.0 - 0.35 * oil), 0.08, 0.95);
    let beta_n = clamp(0.3 * rough * (1.0 + 0.6 * worn + 0.4 * in.own.w) * (1.0 - 0.2 * oil), 0.1, 0.95);
    let alpha = (in.own.x + radians(0.8) * uneven) * (1.0 - worn);
    // the shader is told the square root of how strongly the hair soaks light up (sigma)
    let dense = look.absorb.rgb * pigment;
    let rough_is = roughness(beta_m, beta_n);
    let e = seen(along, x, see, h, dense, rough_is.lobe, rough_is.round, alpha);
    let shine = (1.0 + 1.0 * oil) * (1.0 - 0.4 * worn) * (1.0 + 0.4 * uneven);
    let glint = (1.0 + caustic + sparkle) * (1.0 - 0.7 * worn) * (1.0 - 0.4 * oil);

    // darker at the roots, and darker the deeper in the hair a strand lies
    // (a lock's body lies inside it, in its hairs' shade)
    let depth = (0.45 + 0.55 * smoothstep(0.0, 0.3, t)) * (0.7 + 0.3 * in.tone.z) * select(1.0, 0.75, body);
    var color = e.albedo * 0.04;
    color += (chiang(e, look.key, shine, glint) + passed_on(e, look.key, face)) * vec3<f32>(1.0, 0.95, 0.86) * shaded(face, look.key);
    color += (chiang_broad(e, look.fill, shine, glint) + passed_on(e, look.fill, face)) * shaded(face, look.fill);
    color += (chiang_broad(e, look.rim, shine, glint) + passed_on(e, look.rim, face)) * vec3<f32>(0.8, 0.9, 1.0) * shaded(face, look.rim);
    return vec4<f32>(color * depth, 1.0);
}
"#;

/// Readies what hair is drawn with. For the editor's own start-up to call.
pub(super) fn plugin(app: &mut App) {
    // hair in focus: a hair half way between ribbon and tube has each pixel drawn by one or
    // the other
    let fading = HAIR_WGSL.replace("const FADING: bool = false;", "const FADING: bool = true;").replace("//FADE", "if (tube == (dither(in.clip.xy, in.seed) >= in.blend.x)) {\n        discard;\n    }");
    let mut shaders = app.world_mut().resource_mut::<Assets<Shader>>();
    shaders.insert(HAIR_SHADER.id(), Shader::from_wgsl(HAIR_WGSL, "eza://editor/hair.wgsl")).ok();
    shaders.insert(FOCUS_SHADER.id(), Shader::from_wgsl(fading, "eza://editor/hair_focus.wgsl")).ok();
    app.add_plugins((MaterialPlugin::<HairMaterial>::default(), MaterialPlugin::<FocusMaterial>::default()));
}

/// What the hair's drawn with, kept to be changed as the hair does.
#[derive(Resource)]
pub(super) struct HairGpu {
    material: Handle<HairMaterial>,
    in_focus: Handle<FocusMaterial>,
    strands: Handle<ShaderBuffer>,
    focus: Handle<ShaderBuffer>,
    mesh: Handle<Mesh>,
    tubes: Handle<Mesh>,
    /// the color picker's square
    sv: Handle<Image>,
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

/// The shape the hairs in focus are drawn with: for every slot, every hair of a strand as a tube
/// of six sides, and as a ribbon too, to fade between. A corner says which slot, which hair, and
/// which corner of which ring (or of the ribbon) it is.
fn tubes(slots: u32, hairs: u32, points: u32) -> Mesh {
    let mut which: Vec<[f32; 3]> = Vec::with_capacity((slots * hairs * points * (SIDES + 2)) as usize);
    let mut index: Vec<u32> = Vec::with_capacity((slots * hairs * (points - 1) * (SIDES + 1) * 6) as usize);
    for k in 0..slots {
        for h in 0..hairs {
            let first = which.len() as u32;
            for j in 0..points {
                for s in 0..SIDES {
                    which.push([k as f32, h as f32, (TUBE + j * SIDES + s) as f32]);
                }
                if j > 0 {
                    for s in 0..SIDES {
                        let (a, b) = (first + (j - 1) * SIDES + s, first + (j - 1) * SIDES + (s + 1) % SIDES);
                        index.extend_from_slice(&[a, b, a + SIDES, a + SIDES, b, b + SIDES]);
                    }
                }
            }
            let first = which.len() as u32;
            for j in 0..points {
                which.push([k as f32, h as f32, (SLOT_RIBBON + j * 2) as f32]);
                which.push([k as f32, h as f32, (SLOT_RIBBON + j * 2 + 1) as f32]);
                if j > 0 {
                    let v = first + j * 2;
                    index.extend_from_slice(&[v - 2, v - 1, v, v, v - 1, v + 1]);
                }
            }
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD).with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, which).with_inserted_indices(Indices::U32(index))
}

fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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
    /// the dye's color in the picker, as hue, saturation and brightness
    hsv: (f32, f32, f32),
    /// the picker being dragged in: its square (or else its hues), and the style before
    picking: Option<(bool, Style)>,
    sv_rect: Rect,
    hue_rect: Rect,
    /// how many strands' hairs are being drawn as tubes
    pub tubes: usize,
}

/// A color as the picker shows it.
fn hsv_of(c: [f32; 3]) -> (f32, f32, f32) {
    drawing::to_hsv(c.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8))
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
        Session { hair, name, body, wind: 0.0, shake: 0.0, clock: 0.0, owed: 0.0, pull: Vec3::ZERO, held: false, yaw: 2.5, pitch: -0.15, dist: 3.8, target: Vec3::new(0.0, -0.45, 0.0), undo: vec![], redo: vec![], last: None, rev: 1, unsaved: false, view: Rect::default(), hsv: hsv_of(style.dye), picking: None, sv_rect: Rect::default(), hue_rect: Rect::default(), tubes: 0 }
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
            self.hsv = hsv_of(style.dye);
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
        HBtn::Width(by) => style.width = scaled(style.width * LIFE_SIZE, by > 0, MIN_WIDTH, MAX_WIDTH) / LIFE_SIZE,
        HBtn::Hold(by) => style.hold = share(style.hold, by),
        HBtn::Preset(by) => {
            let next = match style.preset() {
                Some(i) => (i as i64 + by as i64).rem_euclid(PRESETS.len() as i64) as usize,
                None => 0,
            };
            (_, style.melanin, style.redness, style.dye) = PRESETS[next];
        }
        HBtn::Melanin(by) => style.melanin = share(style.melanin, by),
        HBtn::Redness(by) => style.redness = share(style.redness, by),
        HBtn::Oil(by) => style.oiliness = share(style.oiliness, by),
        HBtn::Damage(by) => style.damage = share(style.damage, by),
        HBtn::Tightness(by) => style.tightness = share(style.tightness, by),
        HBtn::Frizz(by) => style.frizz = share(style.frizz, by),
        HBtn::Wind(by) => s.wind = ((s.wind * 10.0).round() / 10.0 + by as f32 * 0.1).clamp(0.0, 1.0),
        HBtn::Done | HBtn::Step(_) | HBtn::New => {}
    }
    let now = s.hair.style;
    if now.dye != before.dye {
        s.hsv = hsv_of(now.dye);
    }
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
        HField::Width => {
            let mm = st.width * LIFE_SIZE * 1000.0;
            format!("{:.2}–{:.2} mm", mm * 0.5, mm)
        }
        HField::Hold => percent(st.hold),
        HField::Preset => st.preset().map_or("Custom", |i| PRESETS[i].0).to_string(),
        HField::Melanin => percent(st.melanin),
        HField::Redness => percent(st.redness),
        HField::Dye => drawing::to_hex(st.dye.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8)),
        HField::Oil => percent(st.oiliness),
        HField::Damage => percent(st.damage),
        HField::Tightness => percent(st.tightness),
        HField::Frizz => percent(st.frizz),
        HField::Wind => percent(s.wind),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn setup(mut commands: Commands, fonts: Res<Fonts>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, mut hairs: ResMut<Assets<HairMaterial>>, mut focused: ResMut<Assets<FocusMaterial>>, mut buffers: ResMut<Assets<ShaderBuffer>>, mut images: ResMut<Assets<Image>>) {
    let fonts = fonts.clone();
    // the dye's picker: its square is drawn for the hue picked, its strip of hues just once
    let sv = images.add(picture(1, 1, vec![255; 4], false));
    let hues = images.add(picture(1, 64, (0..64).flat_map(|y| {
        let [r, g, b] = drawing::from_hsv(y as f32 / 64.0 * 360.0, 1.0, 1.0);
        [r, g, b, 255]
    }).collect(), false));
    let layer = RenderLayers::layer(CLAY_LAYER);
    let skin = mats.add(StandardMaterial { base_color: Color::srgb(SKIN[0], SKIN[1], SKIN[2]), perceptual_roughness: 0.7, ..default() });
    let hidden = Visibility::Hidden;
    // the hair: one strand's worth of nothing, until some is opened
    let strands = buffers.add(ShaderBuffer::from(vec![[0.0f32; 4]; 10]));
    let focus = buffers.add(ShaderBuffer::from(vec![[0.0f32; 4]; 1 + TUBE_SLOTS]));
    let material = hairs.add(HairMaterial { look: HairLook::default(), strands: strands.clone(), focus: focus.clone() });
    let mesh = meshes.add(ribbons(1, 1, 2));
    commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Transform::default(), hidden, layer.clone(), NoFrustumCulling, NotShadowCaster, HMark::Hair));
    let in_focus = focused.add(FocusMaterial { look: HairLook::default(), strands: strands.clone(), focus: focus.clone() });
    let tube_mesh = meshes.add(tubes(1, 1, 2));
    commands.spawn((Mesh3d(tube_mesh.clone()), MeshMaterial3d(in_focus.clone()), Transform::default(), hidden, layer.clone(), NoFrustumCulling, NotShadowCaster, HMark::Hair));
    commands.spawn((Mesh3d(tube_mesh.clone()), MeshMaterial3d(material.clone()), Transform::default(), hidden, layer.clone(), NoFrustumCulling, NotShadowCaster, HMark::Hair));
    commands.insert_resource(HairGpu { material, in_focus, strands, focus, mesh, tubes: tube_mesh, sv: sv.clone() });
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
                    section(p, &fonts, "Color");
                    property(p, &fonts, "Preset", Field::Hair(HField::Preset), steps(HBtn::Preset(-1), HBtn::Preset(1)));
                    property(p, &fonts, "Melanin", Field::Hair(HField::Melanin), steps(HBtn::Melanin(-1), HBtn::Melanin(1)));
                    property(p, &fonts, "Redness", Field::Hair(HField::Redness), steps(HBtn::Redness(-1), HBtn::Redness(1)));
                    property(p, &fonts, "Dye", Field::Hair(HField::Dye), None);
                    p.spawn(Node { column_gap: Val::Px(6.0), flex_shrink: 0.0, padding: UiRect::horizontal(Val::Px(PAD_X)), margin: UiRect::vertical(Val::Px(4.0)), ..default() }).with_children(|r| {
                        r.spawn((ImageNode { image: sv, image_mode: NodeImageMode::Stretch, ..default() }, Node { width: Val::Px(PANEL_WIDTH - PAD_X * 2.0 - HUE_WIDTH - 7.0), height: Val::Px(PICKER_HEIGHT), ..default() }, clickable(), HPart::Sv)).with_children(|m| {
                            m.spawn((Node { position_type: PositionType::Absolute, width: Val::Px(10.0), height: Val::Px(10.0), margin: UiRect { left: Val::Px(-5.0), top: Val::Px(-5.0), ..default() }, border: UiRect::all(Val::Px(2.0)), border_radius: BorderRadius::all(Val::Px(5.0)), ..default() }, BorderColor::all(Color::WHITE), HPart::SvMark));
                        });
                        r.spawn((ImageNode { image: hues, image_mode: NodeImageMode::Stretch, ..default() }, Node { width: Val::Px(HUE_WIDTH), height: Val::Px(PICKER_HEIGHT), ..default() }, clickable(), HPart::Hue)).with_children(|m| {
                            m.spawn((Node { position_type: PositionType::Absolute, left: Val::Px(-2.0), width: Val::Px(HUE_WIDTH + 4.0), height: Val::Px(3.0), margin: UiRect::top(Val::Px(-1.5)), border: UiRect::all(Val::Px(1.0)), ..default() }, BackgroundColor(Color::WHITE), BorderColor::all(EDGE), HPart::HueMark));
                        });
                    });
                    section(p, &fonts, "Fiber");
                    property(p, &fonts, "Oiliness", Field::Hair(HField::Oil), steps(HBtn::Oil(-1), HBtn::Oil(1)));
                    property(p, &fonts, "Cuticle Damage", Field::Hair(HField::Damage), steps(HBtn::Damage(-1), HBtn::Damage(1)));
                    property(p, &fonts, "Frizz", Field::Hair(HField::Frizz), steps(HBtn::Frizz(-1), HBtn::Frizz(1)));
                    // only there for coily hair
                    p.spawn((Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }, HPart::Coils)).with_children(|c| {
                        section(c, &fonts, "Coils");
                        property(c, &fonts, "Tightness", Field::Hair(HField::Tightness), steps(HBtn::Tightness(-1), HBtn::Tightness(1)));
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

    // the dye picked by dragging in the picker; hair picked to be dyed is bleached first
    if buttons.just_pressed(MouseButton::Left) && s.picking.is_none() {
        let on = |r: Rect| pointer.is_some_and(|p| r.width() > 1.0 && r.contains(p));
        if on(s.sv_rect) || on(s.hue_rect) {
            s.picking = Some((on(s.sv_rect), s.hair.style));
            s.hair.style.melanin = s.hair.style.melanin.min(BLEACHED);
        }
    }
    if let (Some((square, _)), Some(p)) = (s.picking, pointer) {
        if square {
            let f = ((p - s.sv_rect.min) / s.sv_rect.size().max(Vec2::ONE)).clamp(Vec2::ZERO, Vec2::ONE);
            (s.hsv.1, s.hsv.2) = (f.x, 1.0 - f.y);
        } else {
            s.hsv.0 = ((p.y - s.hue_rect.min.y) / s.hue_rect.height().max(1.0)).clamp(0.0, 0.9999) * 360.0;
        }
        s.hair.style.dye = drawing::from_hsv(s.hsv.0, s.hsv.1, s.hsv.2).map(|c| c as f32 / 255.0);
    }
    if !buttons.pressed(MouseButton::Left) {
        if let Some((_, before)) = s.picking.take() {
            s.changed(before);
        }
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
    mut focused: ResMut<Assets<FocusMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    gpu: Res<HairGpu>,
    cams: Query<&Camera, With<Camera3d>>,
    mut lights: Query<(&ClayLight, &mut Transform), Without<HMark>>,
    mut drawn_as: Local<(u64, String, (u32, u32, u32))>,
    mut images: ResMut<Assets<Image>>,
    mut hue_drawn: Local<Option<u32>>,
) {
    let open = ed.hair.is_some();
    let coily = ed.hair.as_ref().is_some_and(|s| s.hair.style.kind == Kind::Coily);
    let hsv = ed.hair.as_ref().map_or((0.0, 0.0, 1.0), |s| s.hsv);
    let (mut view, mut sv_rect, mut hue_rect) = (None, None, None);
    for (part, mut node, computed, at) in &mut parts {
        let inverse = computed.inverse_scale_factor();
        let rect = Rect::from_center_size(at.translation * inverse, computed.size() * inverse);
        let want = match part {
            HPart::Root => if open { Display::Flex } else { Display::None },
            HPart::Coils => if coily { Display::Flex } else { Display::None },
            HPart::View => {
                view = Some(rect);
                continue;
            }
            HPart::Sv => {
                sv_rect = Some(rect);
                continue;
            }
            HPart::Hue => {
                hue_rect = Some(rect);
                continue;
            }
            HPart::SvMark => {
                let want = (Val::Percent(hsv.1 * 100.0), Val::Percent((1.0 - hsv.2) * 100.0));
                if (node.left, node.top) != want {
                    (node.left, node.top) = want;
                }
                continue;
            }
            HPart::HueMark => {
                let want = Val::Percent(hsv.0 / 360.0 * 100.0);
                if node.top != want {
                    node.top = want;
                }
                continue;
            }
        };
        if node.display != want {
            node.display = want;
        }
    }
    // the picker's square, for the hue picked
    let hue_key = (hsv.0 * 10.0) as u32;
    if open && *hue_drawn != Some(hue_key) {
        *hue_drawn = Some(hue_key);
        const N: u32 = 48;
        let data = (0..N * N).flat_map(|i| {
            let (x, y) = (i % N, i / N);
            let [r, g, b] = drawing::from_hsv(hsv.0, x as f32 / (N - 1) as f32, 1.0 - y as f32 / (N - 1) as f32);
            [r, g, b, 255]
        });
        let _ = images.insert(gpu.sv.id(), picture(N, N, data.collect(), false));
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
    (s.sv_rect, s.hue_rect) = (sv_rect.unwrap_or_default(), hue_rect.unwrap_or_default());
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
    let room = (strands.div_ceil(LOT).max(1) * LOT, per + 1, points);
    if drawn_as.2 != room {
        let _ = meshes.insert(&gpu.mesh, ribbons(room.0, room.1, room.2));
        if (drawn_as.2 .1, drawn_as.2 .2) != (per + 1, points) {
            let _ = meshes.insert(&gpu.tubes, tubes(TUBE_SLOTS as u32, per, points));
        }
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
    // the shader works with density: the square root of how strongly the hair soaks light up
    let absorb = style.absorption().map(f32::sqrt);
    material.look = HairLook {
        clip: project * from_stage,
        eye: eye.extend(s.clock),
        screen: Vec4::new(2.0 / (project.y_axis.y.abs().max(1e-6) * tall), strands as f32, per as f32, points as f32),
        middle: offset.extend(style.spacing()),
        absorb: Vec4::new(absorb[0], absorb[1], absorb[2], style.width),
        shape: Vec4::new(Kind::ALL.iter().position(|k| *k == style.kind).unwrap_or(0) as f32, style.coil_radius(), style.frizz, flatness(style.kind)),
        fiber: Vec4::new(style.oiliness, style.damage, 0.0, 0.0),
        key: way(Vec3::new(-1.0, 1.2, 0.6), 1.8),
        fill: way(Vec3::new(0.3, 0.0, 1.0), 0.6),
        rim: way(Vec3::new(0.9, 0.3, -1.0), 0.9),
    };
    if let Some(mut m) = focused.get_mut(&gpu.in_focus) {
        m.look = material.look;
    }

    // the strands in focus: near enough that a hair's wider than a dot of the screen, and
    // toward the middle of the view. Their hairs are tubes, faded in from ribbons, and only as
    // many strands as there are slots for: the rest fade out to make room.
    let dot = 2.0 / (project.y_axis.y.abs().max(1e-6) * tall);
    let clip = project * from_stage;
    let points_each = crate::hair::POINTS;
    // (by whichever of its points is most so: hairs this fine are only wider than a dot very
    // near, so it's seldom a whole strand)
    let want: Vec<f32> = (0..strands as usize)
        .map(|g| {
            (0..points_each)
                .map(|i| {
                    let at = v3(s.hair.pos[g * points_each + i]);
                    let c = clip * at.extend(1.0);
                    if c.w <= 1e-4 {
                        return 0.0;
                    }
                    let middling = 1.0 - smooth(0.35, 0.85, (Vec2::new(c.x, c.y) / c.w).length());
                    let wide = style.width / ((at - eye).length().max(1e-3) * dot);
                    smooth(1.0, 2.5, wide) * middling
                })
                .fold(0.0, f32::max)
        })
        .collect();
    let mut keen: Vec<f32> = want.iter().copied().filter(|f| *f > 0.0).collect();
    let floor = if keen.len() > TUBE_SLOTS {
        keen.sort_by(|a, b| b.total_cmp(a));
        keen[TUBE_SLOTS]
    } else {
        0.0
    };
    let fade: Vec<f32> = want.iter().map(|f| if *f <= floor { 0.0 } else { smooth(floor, floor + 0.15, *f) }).collect();
    // nearest first: what's drawn first hides what's behind it before that's lit, and lighting
    // hair as Chiang does costs too much to light hair no one sees
    let away: Vec<f32> = (0..strands as usize).map(|g| v3(s.hair.pos[g * points_each + points_each / 2]).distance_squared(eye)).collect();
    let mut order: Vec<usize> = (0..strands as usize).collect();
    order.sort_unstable_by(|a, b| away[*a].total_cmp(&away[*b]));
    let chosen: Vec<usize> = (0..fade.len()).filter(|g| fade[*g] > 0.0).take(TUBE_SLOTS).collect();
    s.tubes = chosen.len();
    if let Some(mut buffer) = buffers.get_mut(&gpu.focus) {
        buffer.clear();
        buffer.extend(fade.iter().zip(&order).map(|(f, g)| [*f, *g as f32, 0.0, 0.0]));
        buffer.extend((0..TUBE_SLOTS).map(|k| chosen.get(k).map_or([0.0; 4], |g| [*g as f32, 1.0, 0.0, 0.0])));
    }
}

/// `EZA_EDIT_DRIVE=hair`: opens the hair tool on new hair, shakes it, drags the head, makes
/// it longer, thinner, coily and another color, undoes and redoes, sets its melanin, dyes it with
/// the picker, makes it oily and worn, starts a second hair, and closes it, then reads the hair
/// back. Prints what happened after each step.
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
    mut timing: Local<[(u32, f32); 2]>,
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
        60 | 74 | 88 | 92 => 1.0,
        93 | 96 => 0.6,
        _ => 0.0,
    };
    if *waiting < wait {
        *waiting += time.delta_secs();
        // how long a frame takes to draw: new hair hanging still, and close up, with tubes
        let at = match *frame {
            16 if *waiting > 1.0 => Some(0),
            93 if *waiting > 0.2 => Some(1),
            _ => None,
        };
        if let Some(i) = at {
            timing[i] = (timing[i].0 + 1, timing[i].1 + time.delta_secs());
        }
        return;
    }
    for (i, when, what) in [(0, 17, "hair"), (1, 94, "close up")] {
        if *frame == when && timing[i].0 > 0 {
            eprintln!("{} frames: {:.2} ms", what, timing[i].1 / timing[i].0 as f32 * 1000.0);
        }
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
        58 => press_btn(Btn::Strand(HBtn::Preset(-1))),
        60 => {
            let h = &open(ed).hair;
            let low = h.pos.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
            println!("set: tightness {} / frizz {} / color {} / stands out {}", field(ed, HField::Tightness), field(ed, HField::Frizz), field(ed, HField::Preset), low > -0.9);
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
        // colors: a preset, then melanin and redness of its own
        76 => press_btn(Btn::Strand(HBtn::Preset(1))),
        77 => println!("preset: {} / melanin {} / redness {}", field(ed, HField::Preset), field(ed, HField::Melanin), field(ed, HField::Redness)),
        78 => press_btn(Btn::Strand(HBtn::Melanin(-1))),
        79 => press_btn(Btn::Strand(HBtn::Redness(1))),
        80 => {
            println!("custom: {} / melanin {} / redness {}", field(ed, HField::Preset), field(ed, HField::Melanin), field(ed, HField::Redness));
            was.0 = open(ed).undo_steps().0;
        }
        // dyed blue with the picker: a hue, then a strong bright color of it
        81 => {
            let r = open(ed).hue_rect;
            ed.fake_pointer = Some(Vec2::new(r.center().x, r.min.y + r.height() * 0.6));
        }
        82 => buttons.press(left),
        83 => buttons.release(left),
        84 => {
            let r = open(ed).sv_rect;
            ed.fake_pointer = Some(r.min + r.size() * Vec2::new(0.8, 0.1));
        }
        85 => buttons.press(left),
        86 => buttons.release(left),
        88 => {
            ed.fake_pointer = None;
            let st = open(ed).hair.style;
            println!("dyed: {} / blue {} / bleached {} / steps {}", field(ed, HField::Preset), st.dye[2] > 0.8 && st.dye[0] < 0.4, field(ed, HField::Melanin), open(ed).undo_steps().0 - was.0);
            shot(&mut commands, "hair_dyed.png");
        }
        // oily and worn
        89 => press_btn(Btn::Strand(HBtn::Oil(1))),
        90 => press_btn(Btn::Strand(HBtn::Damage(1))),
        92 => println!("fiber: oiliness {} / damage {}", field(ed, HField::Oil), field(ed, HField::Damage)),
        // close up, the hairs in the middle of the view are tubes (hairs this fine are wider
        // than a dot of the screen only very near); far off, none are, and the curls are
        // flattened
        93 => {
            let s = ed.hair.as_mut().expect("the hair tool is open");
            (s.target, s.dist, s.wind) = (Vec3::new(0.0, 0.25, 0.75), 0.45, 0.0);
        }
        95 => {
            println!("close: tubes {}", open(ed).tubes > 0);
            shot(&mut commands, "hair_close.png");
        }
        96 => ed.hair.as_mut().expect("the hair tool is open").dist = 30.0,
        97 => {
            println!("far: tubes {}", open(ed).tubes);
            shot(&mut commands, "hair_far.png");
        }
        // a second hair, then back to the first
        98 => {
            let s = ed.hair.as_mut().expect("the hair tool is open");
            (s.target, s.dist, s.wind) = (Vec3::new(0.0, -0.45, 0.0), 3.8, 0.2);
            press_btn(Btn::Strand(HBtn::New));
        }
        102 => {
            println!("new: {} / {} / length {}", open(ed).name, field(ed, HField::Kind), field(ed, HField::Length));
            press_btn(Btn::Strand(HBtn::Step(-1)));
        }
        106 => {
            println!("back: {} / {} / dye {}", open(ed).name, field(ed, HField::Kind), field(ed, HField::Dye));
            press_btn(Btn::Strand(HBtn::Done));
        }
        110 => {
            let kept = read(&ed.path, "Hair 1");
            println!("done: {} / open {} / kept {}", ed.message, shown(HPart::Root) || ed.modeling, kept.is_ok_and(|st| st.kind == Kind::Curly && st.length > 1.2 && st.dye[2] > 0.8 && st.oiliness > 0.25));
        }
        114 => {
            closing.write(WindowCloseRequested { window: window_entity });
        }
        _ => {}
    }
}
