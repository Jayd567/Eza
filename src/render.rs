//! How good the 3D picture is, decided in one place for games and the editor alike.
//!
//! The graphics card is looked at once when the window opens, a quality is picked from what it is
//! and what it can do, and everything that depends on that (shadow detail, smoothed edges, how
//! many lamps cast shadows) reads it from here. `EZA_QUALITY=low|medium|high` picks one by hand.
//!
//! What the card can do is also kept: ray-traced lighting needs ray queries and arrays of
//! textures and buffers a shader can pick from freely, and this is where the choice between it
//! and the ordinary lighting is made.

/// The kinds of graphics device a computer can report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    /// its own card, with its own memory
    Discrete,
    /// built into the processor, sharing its memory
    Integrated,
    /// a virtual machine's
    Virtual,
    /// drawn by the processor in software
    Software,
    Unknown,
}

impl Device {
    /// From the name wgpu gives the kind, so this side doesn't depend on wgpu's types.
    pub fn from_name(name: &str) -> Device {
        match name {
            "DiscreteGpu" => Device::Discrete,
            "IntegratedGpu" => Device::Integrated,
            "VirtualGpu" => Device::Virtual,
            "Cpu" => Device::Software,
            _ => Device::Unknown,
        }
    }
}

/// What was found out about the graphics card.
#[derive(Clone, Debug, PartialEq)]
pub struct Gpu {
    pub name: String,
    pub device: Device,
    pub backend: String,
    /// the widest picture it can hold
    pub max_texture: u32,
    /// it has everything ray-traced lighting needs: tracing rays from a shader, and reaching any
    /// mesh's buffers and any material's textures from there
    pub ray_tracing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Low,
    Medium,
    High,
    /// light traced through the scene, bouncing off walls and floors: only when asked for, on a
    /// card that can
    RayTraced,
    /// light traced the slow, thorough way and added up frame after frame: a picture to measure
    /// the others against, not for playing
    Reference,
}

impl Tier {
    pub fn from_name(name: &str) -> Option<Tier> {
        match name.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Tier::Low),
            "medium" => Some(Tier::Medium),
            "high" => Some(Tier::High),
            "raytraced" | "ray-traced" | "ray_traced" | "rt" => Some(Tier::RayTraced),
            "reference" => Some(Tier::Reference),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tier::Low => "low",
            Tier::Medium => "medium",
            Tier::High => "high",
            Tier::RayTraced => "raytraced",
            Tier::Reference => "reference",
        }
    }
}

/// Everything the quality decides.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub tier: Tier,
    /// samples per pixel for smoothing edges: 1 is off
    pub msaa: u32,
    /// width of each of the sun's shadow pictures
    pub sun_shadow: usize,
    /// how many slices the sun's shadows are split into, finest nearest the camera
    pub sun_cascades: usize,
    /// width of each side of a lamp's shadow cube
    pub lamp_shadow: usize,
    /// at most this many lamps cast shadows at once, the ones nearest the camera
    pub shadow_lamps: usize,
    /// edges smoothed over several frames, which also steadies the effects below; without it,
    /// `msaa` smooths them, or a quick blur of the edges if that's off
    pub taa: bool,
    /// darkening in corners and where surfaces meet: 0 is off, 1 to 3 look harder for them
    pub ssao: u8,
    /// shiny and metal surfaces reflect what's on screen (the scene is then drawn deferred)
    pub ssr: bool,
    /// shadows that blur the further they fall from what casts them
    pub soft_shadows: bool,
    /// light traced through the scene in place of shadow pictures, the sky's even light, SSAO and
    /// SSR: it bounces off what it reaches, and shadows and corners darken by themselves
    pub ray_traced: bool,
}

/// The quality for a card, unless one is asked for.
pub fn pick(gpu: &Gpu, asked: Option<Tier>) -> Tier {
    // traced light only where the card can trace rays; the best of the rest otherwise
    if matches!(asked, Some(Tier::RayTraced | Tier::Reference)) && !gpu.ray_tracing {
        return Tier::High;
    }
    if let Some(t) = asked {
        return t;
    }
    match gpu.device {
        Device::Software | Device::Virtual => Tier::Low,
        Device::Integrated => Tier::Medium,
        // a small limit on pictures means an old card, whatever it says it is
        Device::Discrete | Device::Unknown if gpu.max_texture < 8192 => Tier::Medium,
        Device::Discrete => Tier::High,
        Device::Unknown => Tier::Medium,
    }
}

pub fn settings(tier: Tier) -> Settings {
    match tier {
        Tier::Low => Settings { tier, msaa: 1, sun_shadow: 1024, sun_cascades: 2, lamp_shadow: 256, shadow_lamps: 2, taa: false, ssao: 0, ssr: false, soft_shadows: false, ray_traced: false },
        Tier::Medium => Settings { tier, msaa: 4, sun_shadow: 2048, sun_cascades: 3, lamp_shadow: 512, shadow_lamps: 6, taa: true, ssao: 2, ssr: false, soft_shadows: false, ray_traced: false },
        Tier::High => Settings { tier, msaa: 4, sun_shadow: 4096, sun_cascades: 4, lamp_shadow: 1024, shadow_lamps: 16, taa: true, ssao: 3, ssr: true, soft_shadows: true, ray_traced: false },
        // the traced light makes its own shadows: the shadow pictures are left small and unused,
        // except by glass, which is drawn the ordinary way over the traced picture
        Tier::RayTraced => Settings { tier, msaa: 1, sun_shadow: 1024, sun_cascades: 1, lamp_shadow: 256, shadow_lamps: 0, taa: true, ssao: 0, ssr: false, soft_shadows: false, ray_traced: true },
        // each frame's samples land a little apart within each pixel, so edges come out smooth
        // without TAA
        Tier::Reference => Settings { tier, msaa: 1, sun_shadow: 1024, sun_cascades: 1, lamp_shadow: 256, shadow_lamps: 0, taa: false, ssao: 0, ssr: false, soft_shadows: false, ray_traced: true },
    }
}

/// The light that reaches a surface from the sky and the ground round it, coming from a direction
/// `up` (1 straight down from overhead, -1 up from the ground). Overhead it is brighter and takes
/// the sky's tint; from the ground it is darker. Averaged over every direction it is about
/// `ambient`, so a scene lit this way is as bright as one lit evenly.
pub fn sky_light(ambient: [f32; 3], sky: [f32; 3], up: f32) -> [f32; 3] {
    let most = sky[0].max(sky[1]).max(sky[2]);
    let tint = if most > 1e-3 { [sky[0] / most, sky[1] / most, sky[2] / most] } else { [1.0; 3] };
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
    let scale = |a: [f32; 3], k: f32| [a[0] * k, a[1] * k, a[2] * k];
    // the sky's tint is kept to the ambient's brightness, so it colors the light without adding any
    let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let tinted = scale(tint, lum(ambient) / lum(tint).max(1e-3));
    let overhead = scale(mix(ambient, tinted, 0.5), 1.4);
    let horizon = scale(ambient, 1.05);
    let ground = scale(ambient, 0.45);
    let up = up.clamp(-1.0, 1.0);
    if up >= 0.0 {
        mix(horizon, overhead, up.sqrt())
    } else {
        mix(horizon, ground, (-up).sqrt())
    }
}

/// What fog fades to: the sky at the horizon as the camera takes it in, so faraway things fade
/// into the sky seen behind them. The ambient light's color is as given (sRGB) with its
/// brightness, the sky's color likewise, and `exposure` is the camera's.
pub fn fog_color(ambient: [f32; 3], brightness: f32, sky: [f32; 3], exposure: f32) -> [f32; 3] {
    let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let a = ambient.map(|c| linear(c) * brightness);
    sky_light(a, sky.map(linear), 0.0).map(|c| c * exposure)
}

/// Which way a texel of a cube's face looks, faces in the order +x, -x, +y, -y, +z, -z and
/// `u`, `v` from -1 to 1 across and down the face.
pub fn cube_direction(face: usize, u: f32, v: f32) -> [f32; 3] {
    let d = match face {
        0 => [1.0, -v, -u],
        1 => [-1.0, -v, u],
        2 => [u, 1.0, v],
        3 => [u, -1.0, -v],
        4 => [u, -v, 1.0],
        _ => [-u, -v, -1.0],
    };
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    [d[0] / l, d[1] / l, d[2] / l]
}

/// A cube of `size` texels a side of the light from round about, face after face.
pub fn sky_cube(ambient: [f32; 3], sky: [f32; 3], size: usize) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(6 * size * size);
    for face in 0..6 {
        for y in 0..size {
            for x in 0..size {
                out.push(sky_light(ambient, sky, cube_direction(face, across(x, size), across(y, size))[1]));
            }
        }
    }
    out
}

/// Where texel `i` of a cube face `size` across sits, from -1 to 1.
fn across(i: usize, size: usize) -> f32 {
    (i as f32 + 0.5) / size as f32 * 2.0 - 1.0
}

/// The light a surface facing each way gets from a cube of light all round (`size` across), as a
/// cube `out` across: what lights rough surfaces.
pub fn irradiance(src: &[[f32; 3]], size: usize, out: usize) -> Vec<[f32; 3]> {
    // each texel of the light, which way it is and how much of the sphere it covers
    let mut lights = Vec::with_capacity(src.len());
    for face in 0..6 {
        for y in 0..size {
            for x in 0..size {
                let (u, v) = (across(x, size), across(y, size));
                let share = (2.0 / size as f32).powi(2) / (1.0 + u * u + v * v).powf(1.5);
                lights.push((cube_direction(face, u, v), src[(face * size + y) * size + x], share));
            }
        }
    }
    let mut result = Vec::with_capacity(6 * out * out);
    for face in 0..6 {
        for y in 0..out {
            for x in 0..out {
                let n = cube_direction(face, across(x, out), across(y, out));
                let mut sum = [0.0f32; 3];
                for (d, c, share) in &lights {
                    let k = (n[0] * d[0] + n[1] * d[1] + n[2] * d[2]).max(0.0) * share;
                    for i in 0..3 {
                        sum[i] += c[i] * k;
                    }
                }
                let pi = std::f32::consts::PI;
                result.push([sum[0] / pi, sum[1] / pi, sum[2] / pi]);
            }
        }
    }
    result
}

/// A cube made smaller and smaller by halves, down to one texel a face: blurrier copies for
/// rougher surfaces to reflect. Each comes with its size.
pub fn halvings(src: &[[f32; 3]], size: usize) -> Vec<(usize, Vec<[f32; 3]>)> {
    let mut chain = vec![(size, src.to_vec())];
    while chain.last().unwrap().0 > 1 {
        let (n, prev) = chain.last().unwrap();
        let (n, h) = (*n, *n / 2);
        let mut next = Vec::with_capacity(6 * h * h);
        for face in 0..6 {
            for y in 0..h {
                for x in 0..h {
                    let at = |dx: usize, dy: usize| prev[(face * n + y * 2 + dy) * n + x * 2 + dx];
                    let q = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                    next.push([0, 1, 2].map(|i| (q[0][i] + q[1][i] + q[2][i] + q[3][i]) / 4.0));
                }
            }
        }
        chain.push((h, next));
    }
    chain
}

/// A number as a half-size float, the way graphics cards keep light: positive and no bigger than
/// a half can hold.
pub fn half(x: f32) -> u16 {
    let x = x.clamp(0.0, 65504.0);
    let bits = x.to_bits();
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if exp <= 0 {
        // too small to matter for light
        return 0;
    }
    let mant = bits & 0x7f_ffff;
    // rounded to the nearest
    let h = ((exp as u32) << 10 | (mant >> 13)) + ((mant >> 12) & 1);
    h.min(0x7bff) as u16
}

/// The quality asked for with `EZA_QUALITY`, if any. A misspelt one is said, not ignored quietly.
pub fn asked() -> Option<Tier> {
    let v = std::env::var("EZA_QUALITY").ok()?;
    let t = Tier::from_name(&v);
    if t.is_none() {
        eprintln!("EZA_QUALITY={} isn't a quality: it can be low, medium, high, raytraced or reference", v);
    }
    t
}

/// How bright the surface of a round bulb `radius` across has to be to give out `lumens`: in
/// candela a square meter, what a glowing material's color is measured in. Each bit of a glowing
/// surface sends out pi times its brightness, and a ball has 4 pi r squared of surface.
pub fn bulb_brightness(lumens: f32, radius: f32) -> f32 {
    let pi = std::f32::consts::PI;
    lumens / (4.0 * pi * pi * radius * radius).max(1e-9)
}

/// Which lamps cast shadows: the `n` nearest `eye`, by index into `lamps`.
pub fn shadow_casters(eye: [f32; 3], lamps: &[[f32; 3]], n: usize) -> Vec<bool> {
    let d = |p: &[f32; 3]| (p[0] - eye[0]).powi(2) + (p[1] - eye[1]).powi(2) + (p[2] - eye[2]).powi(2);
    let mut order: Vec<usize> = (0..lamps.len()).collect();
    order.sort_by(|&a, &b| d(&lamps[a]).total_cmp(&d(&lamps[b])).then(a.cmp(&b)));
    let mut on = vec![false; lamps.len()];
    for &i in order.iter().take(n) {
        on[i] = true;
    }
    on
}

/// How long frames took, in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Frames {
    pub count: usize,
    pub mean: f32,
    pub median: f32,
    /// 95 frames in 100 were this quick or quicker
    pub p95: f32,
    pub p99: f32,
    pub worst: f32,
}

pub fn frames(ms: &[f32]) -> Frames {
    if ms.is_empty() {
        return Frames { count: 0, mean: 0.0, median: 0.0, p95: 0.0, p99: 0.0, worst: 0.0 };
    }
    let mut s = ms.to_vec();
    s.sort_by(f32::total_cmp);
    let at = |p: f32| s[(((s.len() - 1) as f32) * p).round() as usize];
    Frames { count: s.len(), mean: s.iter().sum::<f32>() / s.len() as f32, median: at(0.5), p95: at(0.95), p99: at(0.99), worst: s[s.len() - 1] }
}

impl std::fmt::Display for Frames {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let fps = if self.mean > 0.0 { 1000.0 / self.mean } else { 0.0 };
        write!(
            f,
            "{} frames, {:.0} a second: mean {:.2} ms, median {:.2}, 95% {:.2}, 99% {:.2}, worst {:.2}",
            self.count, fps, self.mean, self.median, self.p95, self.p99, self.worst
        )
    }
}

/// How far apart two pictures of the same size are.
#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    /// the share of pixels that changed by more than a little, 0 to 1
    pub changed: f64,
    /// the average change of a color channel, 0 to 255
    pub mean: f64,
}

/// A pixel changed if any of its colors moved by more than this: less is noise between runs.
const CHANGED_BY: u8 = 24;

/// Compares two RGBA pictures. `None` if they aren't the same size.
pub fn compare(a: &[u8], a_size: (u32, u32), b: &[u8], b_size: (u32, u32)) -> Option<Difference> {
    let n = (a_size.0 * a_size.1) as usize;
    if a_size != b_size || a.len() < n * 4 || b.len() < n * 4 || n == 0 {
        return None;
    }
    let (mut changed, mut total) = (0usize, 0u64);
    for (p, q) in a[..n * 4].chunks_exact(4).zip(b[..n * 4].chunks_exact(4)) {
        let d = (0..3).map(|i| p[i].abs_diff(q[i])).max().unwrap_or(0);
        total += (0..3).map(|i| p[i].abs_diff(q[i]) as u64).sum::<u64>();
        if d > CHANGED_BY {
            changed += 1;
        }
    }
    Some(Difference { changed: changed as f64 / n as f64, mean: total as f64 / (n * 3) as f64 })
}

/// How alike two pictures are, the ways the lighting doc asks for them to be measured.
#[derive(Clone, Debug, PartialEq)]
pub struct Likeness {
    /// peak signal to noise, from the mean squared error over every color: higher is closer, 99
    /// for the same picture. 30 and up is hard to tell apart; under 20 is plainly different
    pub psnr: f64,
    /// structural similarity of brightness, 8 by 8 pixels at a time: 1 is the same, and it drops
    /// for changes the eye notices (lost detail, shifted edges, grain) more than for small even
    /// shifts in brightness
    pub ssim: f64,
}

/// How alike two RGBA pictures of the same size are. `None` if they aren't the same size.
pub fn likeness(a: &[u8], a_size: (u32, u32), b: &[u8], b_size: (u32, u32)) -> Option<Likeness> {
    let (w, h) = a_size;
    let n = (w * h) as usize;
    if a_size != b_size || n == 0 || a.len() < n * 4 || b.len() < n * 4 {
        return None;
    }
    let mut squared = 0.0f64;
    for (p, q) in a[..n * 4].chunks_exact(4).zip(b[..n * 4].chunks_exact(4)) {
        for i in 0..3 {
            let d = p[i] as f64 - q[i] as f64;
            squared += d * d;
        }
    }
    let mse = squared / (n * 3) as f64;
    let psnr = if mse <= 1e-12 { 99.0 } else { (10.0 * (255.0f64 * 255.0 / mse).log10()).min(99.0) };
    let luma = |px: &[u8], i: usize| 0.2126 * px[i * 4] as f64 + 0.7152 * px[i * 4 + 1] as f64 + 0.0722 * px[i * 4 + 2] as f64;
    let (c1, c2) = ((0.01f64 * 255.0).powi(2), (0.03f64 * 255.0).powi(2));
    let (mut total, mut windows) = (0.0, 0usize);
    let step = 8u32;
    let mut y = 0;
    while y + step <= h {
        let mut x = 0;
        while x + step <= w {
            let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for yy in y..y + step {
                for xx in x..x + step {
                    let i = (yy * w + xx) as usize;
                    let (p, q) = (luma(a, i), luma(b, i));
                    sa += p;
                    sb += q;
                    saa += p * p;
                    sbb += q * q;
                    sab += p * q;
                }
            }
            let k = (step * step) as f64;
            let (ma, mb) = (sa / k, sb / k);
            let (va, vb, cov) = (saa / k - ma * ma, sbb / k - mb * mb, sab / k - ma * mb);
            total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            windows += 1;
            x += step;
        }
        y += step;
    }
    let ssim = if windows == 0 { 1.0 } else { total / windows as f64 };
    Some(Likeness { psnr, ssim })
}

/// An RGBA picture made `n` times smaller each way, each pixel the average of the block it
/// covers: traced light leaves a fine grain that differs every run, and this evens it out while
/// keeping anything big enough to matter.
pub fn blocks(rgba: &[u8], size: (u32, u32), n: u32) -> (Vec<u8>, (u32, u32)) {
    let n = n.max(1);
    let (w, h) = (size.0 / n, size.1 / n);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for by in 0..h {
        for bx in 0..w {
            let mut sum = [0u32; 4];
            for y in by * n..(by + 1) * n {
                for x in bx * n..(bx + 1) * n {
                    let i = ((y * size.0 + x) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += rgba.get(i + c).copied().unwrap_or(0) as u32;
                    }
                }
            }
            out.extend(sum.map(|v| (v / (n * n)) as u8));
        }
    }
    (out, (w, h))
}

impl Difference {
    /// Close enough to call the same: a few stray pixels or a slight shift in shading pass,
    /// a missing wall or a light gone out don't.
    pub fn same(&self) -> bool {
        self.changed < 0.005 && self.mean < 2.0
    }
}

#[cfg(feature = "engine")]
pub use plugin::*;

#[cfg(feature = "engine")]
mod traced_fog;

#[cfg(feature = "engine")]
mod plugin {
    use super::*;
    use bevy::anti_alias::{fxaa::Fxaa, taa::TemporalAntiAliasing};
    use bevy::asset::RenderAssetUsages;
    use bevy::camera::Hdr;
    use bevy::core_pipeline::prepass::{DeferredPrepass, DepthPrepass, MotionVectorPrepass, NormalPrepass};
    use bevy::light::{AmbientLight, CascadeShadowConfigBuilder, DirectionalLightShadowMap, EnvironmentMapLight, NotShadowCaster, PointLightShadowMap, ShadowFilteringMethod, Skybox};
    use bevy::pbr::{DefaultOpaqueRendererMethod, ScreenSpaceAmbientOcclusion, ScreenSpaceAmbientOcclusionQualityLevel, ScreenSpaceReflections};
    use bevy::post_process::bloom::Bloom;
    use bevy::prelude::*;
    use bevy::render::camera::{MipBias, TemporalJitter};
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension};
    use bevy::render::renderer::{RenderAdapterInfo, RenderDevice};
    use bevy::camera::CameraMainTextureUsages;
    use bevy::render::render_resource::TextureUsages;
    use bevy::post_process::auto_exposure::{AutoExposure, AutoExposureCompensationCurve, AutoExposurePlugin};
    use bevy::curve::cubic_splines::LinearSpline;
    use bevy::solari::pathtracer::{Pathtracer, PathtracingPlugin};
    use bevy::solari::prelude::{RaytracingMesh3d, SolariLighting, SolariPlugins};
    use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
    use std::collections::HashSet;

    /// The quality in use, and the card it was picked for.
    #[derive(Resource, Clone, Debug)]
    pub struct Quality {
        pub settings: Settings,
        pub gpu: Option<Gpu>,
    }

    /// A 3D camera drawn without the lighting effects: the editor's flat plan, where crisp lines
    /// matter more than light.
    #[derive(Component)]
    pub struct Plain;

    /// The sky's sun (or moon). `disc` is how plainly it shows in the sky: 1 on a clear day, less
    /// through cloud, 0 when it can't be seen.
    #[derive(Component, Clone, Copy)]
    pub struct Sun {
        pub disc: f32,
    }

    /// Whether a camera has the effects on, as they were last put on it.
    #[derive(Component, PartialEq)]
    struct Effects(bool);

    /// The disc drawn in the sky where the sun is.
    #[derive(Component)]
    struct SunDisc;

    /// A lamp's glowing bulb.
    #[derive(Component)]
    struct Bulb;

    /// The light from round about, as pictures all round: kept in step with the sky's color and
    /// the ambient light, and lighting every camera with the effects on. Worked out here rather
    /// than on the card, since it's small and only changes with the sky.
    #[derive(Resource)]
    struct SkyCube {
        /// what lights rough surfaces, from every way
        diffuse: Handle<Image>,
        /// what shiny surfaces reflect, blurrier at each smaller size for rougher ones
        specular: Handle<Image>,
    }

    const SKY_CUBE: usize = 32;
    const SKY_DIFFUSE: usize = 8;
    /// how far off the sun's disc is drawn, inside the camera's farthest reach
    const SUN_DISTANCE: f32 = 800.0;

    pub struct QualityPlugin;

    impl Plugin for QualityPlugin {
        fn build(&self, app: &mut App) {
            // the tracing is only set up when asked for: it makes everything solid draw deferred,
            // and sets meshes up to be traced, both of which cost the other qualities
            if matches!(asked(), Some(Tier::RayTraced | Tier::Reference)) {
                app.add_plugins((SolariPlugins, AutoExposurePlugin)).add_systems(PostUpdate, traced_meshes);
            }
            if asked() == Some(Tier::Reference) {
                app.add_plugins(PathtracingPlugin);
            }
            if matches!(asked(), Some(Tier::RayTraced | Tier::Reference)) {
                app.add_plugins(super::traced_fog::TracedFogPlugin);
            }
            app.init_resource::<History>().add_systems(Update, flush_history);
            app.add_systems(PreStartup, choose)
                // cameras get their sky light before it can change, so a change reaches them
                .add_systems(Update, (camera_effects, match_msaa).chain().before(SkyLight))
                .add_systems(Update, (sky_cube, sun_cascades, lamp_shadows, lamp_bulbs).in_set(SkyLight))
                .add_systems(PostUpdate, sun_disc.after(TransformSystems::Propagate));
        }
    }

    fn choose(mut commands: Commands, info: Option<Res<RenderAdapterInfo>>, device: Option<Res<RenderDevice>>, mut images: ResMut<Assets<Image>>) {
        let gpu = match (info, device) {
            (Some(info), Some(device)) => Some(Gpu {
                name: info.name.clone(),
                device: Device::from_name(&format!("{:?}", info.device_type)),
                backend: format!("{:?}", info.backend),
                max_texture: device.limits().max_texture_dimension_2d,
                ray_tracing: device.features().contains(bevy::solari::SolariPlugins::required_wgpu_features()),
            }),
            _ => None,
        };
        let tier = match &gpu {
            Some(g) => pick(g, asked()),
            None => asked().unwrap_or(Tier::Medium),
        };
        let mut settings = super::settings(tier);
        // developer switch for telling effects apart: EZA_EFFECTS_OFF=ssr,soft,ssao,taa (and sky,
        // bloom, restir, exposure for the cameras)
        let off = std::env::var("EZA_EFFECTS_OFF").unwrap_or_default();
        for name in off.split(',').map(str::trim) {
            match name {
                "ssr" => settings.ssr = false,
                "soft" => settings.soft_shadows = false,
                "ssao" => settings.ssao = 0,
                "taa" => settings.taa = false,
                _ => {}
            }
        }
        if matches!(asked(), Some(Tier::RayTraced | Tier::Reference)) && !settings.ray_traced {
            eprintln!("this graphics card can't trace light: {} quality instead", tier.name());
        }
        match &gpu {
            Some(g) => info!("{} ({:?}, {}): {} quality", g.name, g.device, g.backend, tier.name()),
            None => info!("no graphics card found out about: {} quality", tier.name()),
        }
        commands.insert_resource(DirectionalLightShadowMap { size: settings.sun_shadow });
        commands.insert_resource(PointLightShadowMap { size: settings.lamp_shadow });
        if settings.ssr {
            // reflections are worked out from what deferred drawing leaves behind
            commands.insert_resource(DefaultOpaqueRendererMethod::deferred());
        }
        let mips = SKY_CUBE.trailing_zeros() + 1;
        commands.insert_resource(SkyCube { diffuse: images.add(empty_cube(SKY_DIFFUSE, 1, None)), specular: images.add(empty_cube(SKY_CUBE, mips, None)) });
        commands.insert_resource(Quality { settings, gpu });
    }

    /// How dark a picture can be and still be measured, in stops: anything darker is left out of
    /// the measuring rather than counted as the darkest there is.
    const EYE_RANGE: std::ops::RangeInclusive<f32> = -14.0..=6.0;

    /// How the picture adapts to what's in view, as an eye does. In daylight it adapts fully, so a
    /// sunlit scene and a room lit through its window both look as they should. In dimmer light it
    /// adapts less and less, so dusk and night look darker than day rather than being brightened
    /// to match it. Along: how bright the picture is (stops from where daylight is); up: how much
    /// brighter or darker it is shown than fully adapting would (stops).
    fn eye_curve() -> AutoExposureCompensationCurve {
        AutoExposureCompensationCurve::from_curve(LinearSpline::new([
            Vec2::new(-14.0, -3.5),
            Vec2::new(-9.0, -2.5),
            Vec2::new(-2.5, 0.0),
            Vec2::new(6.0, 0.0),
        ]))
        .expect("the points go from left to right")
    }

    /// Puts the lighting effects the quality allows on each 3D camera, or takes them off one made
    /// plain.
    fn camera_effects(
        mut commands: Commands,
        quality: Res<Quality>,
        sky: Res<SkyCube>,
        cams: Query<(Entity, Has<Plain>, Option<&Effects>), With<Camera3d>>,
        mut curves: Option<ResMut<Assets<AutoExposureCompensationCurve>>>,
        mut eye: Local<Option<Handle<AutoExposureCompensationCurve>>>,
    ) {
        let s = &quality.settings;
        for (e, plain, had) in &cams {
            let on = !plain;
            if had == Some(&Effects(on)) {
                continue;
            }
            let mut c = commands.entity(e);
            c.try_insert(Effects(on));
            if on {
                c.try_insert((
                    Hdr,
                    Bloom { intensity: 0.12, ..Bloom::NATURAL },
                    EnvironmentMapLight { diffuse_map: sky.diffuse.clone(), specular_map: sky.specular.clone(), intensity: 1.0, ..default() },
                    // the sky's light takes the place of the even ambient light
                    AmbientLight { brightness: 0.0, ..default() },
                    // what's seen of the sky is the same cube that lights the scene, so the two
                    // always agree
                    Skybox { image: Some(sky.specular.clone()), brightness: 1.0, ..default() },
                ));
                let off = std::env::var("EZA_EFFECTS_OFF").unwrap_or_default();
                if off.contains("sky") {
                    c.remove::<(EnvironmentMapLight, AmbientLight, Skybox)>();
                }
                if off.contains("bloom") {
                    c.remove::<Bloom>();
                }
                if s.taa {
                    c.remove::<Fxaa>().try_insert((TemporalAntiAliasing::default(), ShadowFilteringMethod::Temporal));
                } else if (s.msaa == 1 || s.ssr) && s.tier != Tier::Reference {
                    c.try_insert(Fxaa::default());
                }
                if s.ssao > 0 {
                    let quality_level = match s.ssao {
                        1 => ScreenSpaceAmbientOcclusionQualityLevel::Low,
                        2 => ScreenSpaceAmbientOcclusionQualityLevel::Medium,
                        _ => ScreenSpaceAmbientOcclusionQualityLevel::High,
                    };
                    c.try_insert(ScreenSpaceAmbientOcclusion { quality_level, ..default() });
                }
                if s.ssr {
                    // only fairly smooth surfaces: rougher ones show the sky's blurred light instead,
                    // which is steadier than tracing blurry reflections on screen
                    c.try_insert(ScreenSpaceReflections { max_perceptual_roughness: 0.35..0.45, edge_fadeout: 0.0..0.08, ..default() });
                }
                if s.ray_traced {
                    // the tracing writes its light straight into the picture; the sky's light comes
                    // from the same cube as the other qualities
                    c.try_insert(CameraMainTextureUsages::default().with(TextureUsages::STORAGE_BINDING));
                    if s.tier == Tier::Reference {
                        // the depth is for the fog, which goes on after the tracing; everything solid
                        // is drawn deferred, so the depth comes with that pass
                        c.try_insert((Pathtracer::default(), DepthPrepass, DeferredPrepass));
                    } else {
                        c.try_insert(SolariLighting { restir: !std::env::var("EZA_EFFECTS_OFF").unwrap_or_default().contains("restir"), ..default() });
                    }
                    // with light found honestly, a room lit through a window is far darker than
                    // the sunlit floor in it, as it is to a camera: the picture adapts to what's
                    // in view the way an eye does
                    if !off.contains("exposure") {
                        if eye.is_none() {
                            *eye = curves.as_deref_mut().map(|curves| curves.add(eye_curve()));
                        }
                        c.try_insert(AutoExposure { range: EYE_RANGE, compensation_curve: eye.clone().unwrap_or_default(), ..default() });
                    }
                }
            } else {
                c.remove::<(Hdr, Bloom, EnvironmentMapLight, AmbientLight, SolariLighting, AutoExposure, CameraMainTextureUsages)>();
                c.remove::<(Pathtracer, Skybox)>();
                c.remove::<(TemporalAntiAliasing, TemporalJitter, MipBias, ShadowFilteringMethod, MotionVectorPrepass)>();
                c.remove::<(ScreenSpaceAmbientOcclusion, NormalPrepass, ScreenSpaceReflections)>();
                if s.ssr || s.ray_traced {
                    // everything solid is drawn deferred, so the camera still needs that pass
                    // and can't smooth edges with samples: a quick blur of them instead
                    c.try_insert((DepthPrepass, DeferredPrepass, Fxaa::default()));
                } else {
                    c.remove::<(DepthPrepass, DeferredPrepass, Fxaa)>();
                }
            }
        }
    }

    /// Every camera gets the same smoothing and the same kind of picture as the 3D one, so cameras
    /// drawing over each other draw into the same picture: a 2D camera on top of a 3D one that
    /// isn't alike would cover it.
    fn match_msaa(
        quality: Res<Quality>,
        mut cams: Query<(Option<&Effects>, &mut Msaa)>,
        others: Query<(Entity, Has<Hdr>, Option<&CameraMainTextureUsages>), (With<Camera>, Without<Camera3d>)>,
        mut commands: Commands,
    ) {
        let s = &quality.settings;
        let lead = cams.iter().find_map(|(e, _)| e.map(|e| e.0));
        let effects = lead.unwrap_or(true);
        // with no 3D camera, 2D ones are left as they are
        let hdr = lead == Some(true);
        let want = if (effects && s.taa) || s.ssr || s.ray_traced {
            Msaa::Off
        } else {
            match s.msaa {
                1 => Msaa::Off,
                2 => Msaa::Sample2,
                8 => Msaa::Sample8,
                _ => Msaa::Sample4,
            }
        };
        for (_, mut m) in &mut cams {
            if *m != want {
                *m = want;
            }
        }
        for (e, has, usage) in &others {
            if has != hdr {
                if hdr {
                    commands.entity(e).try_insert(Hdr);
                } else {
                    commands.entity(e).remove::<Hdr>();
                }
            }
            // traced light is written into the picture as storage, which the 3D camera's picture
            // allows; these share it, so they ask the same of it. Only a picture with room for
            // bright light can be used that way, so it changes along with that
            if s.ray_traced && lead.is_some() {
                let want = if hdr { CameraMainTextureUsages::default().with(TextureUsages::STORAGE_BINDING) } else { CameraMainTextureUsages::default() };
                if usage.map_or(CameraMainTextureUsages::default().0, |u| u.0) != want.0 {
                    commands.entity(e).try_insert(want);
                }
            }
        }
    }

    /// Everything solid is traced as well as drawn, once its mesh is in the form tracing needs.
    /// Glass is left out, so light comes in through windows, and so is the sun's disc, which isn't
    /// really there.
    #[allow(clippy::type_complexity)]
    fn traced_meshes(
        mut commands: Commands,
        quality: Res<Quality>,
        mut meshes: ResMut<Assets<Mesh>>,
        mats: Res<Assets<StandardMaterial>>,
        things: Query<
            (Entity, &Mesh3d, &MeshMaterial3d<StandardMaterial>, Option<&RaytracingMesh3d>),
            (Without<SunDisc>, Or<(Changed<Mesh3d>, Changed<MeshMaterial3d<StandardMaterial>>, Without<Traced>)>),
        >,
        mut ready: Local<HashSet<AssetId<Mesh>>>,
        mut unfit: Local<HashSet<AssetId<Mesh>>>,
    ) {
        if !quality.settings.ray_traced {
            return;
        }
        for (e, mesh, mat, traced) in &things {
            let Some(m) = mats.get(&mat.0) else { continue };
            let solid = matches!(m.alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_));
            let id = mesh.0.id();
            if solid && !ready.contains(&id) && !unfit.contains(&id) {
                let Some(mut asset) = meshes.get_mut(&mesh.0) else { continue };
                if traceable(&mut asset) {
                    ready.insert(id);
                } else {
                    unfit.insert(id);
                }
            }
            let want = solid && ready.contains(&id);
            let mut c = commands.entity(e);
            match (want, traced) {
                (true, Some(t)) if t.0 == mesh.0 => {}
                (true, _) => {
                    c.try_insert(RaytracingMesh3d(mesh.0.clone()));
                }
                (false, Some(_)) => {
                    c.remove::<RaytracingMesh3d>();
                }
                (false, None) => {}
            }
            c.try_insert(Traced);
        }
    }

    /// The systems that follow the sky, the sun and the lamps. Whatever sets those runs before
    /// them, so a frame's light is worked out from that frame's sky.
    #[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
    pub struct SkyLight;

    /// Jumps back (or forward) in time: the game's time travel and `rewind`, and the editor's undo
    /// and redo. Whatever is shown after a jump must not be built from frames that came before
    /// it, which may now be in the future, so each jump throws away what the picture carries over
    /// from frame to frame: the smoothing's past frames, the traced light's reused samples and
    /// cache, and the reference picture's sum. They rebuild over the next frames. `flushes` counts
    /// how often, so the cost can be seen.
    #[derive(Resource, Default)]
    pub struct History {
        /// bumped by whatever jumps
        pub jumps: u64,
        seen: u64,
        pub flushes: u64,
    }

    fn flush_history(
        mut history: ResMut<History>,
        mut smoothing: Query<&mut TemporalAntiAliasing>,
        mut traced: Query<&mut SolariLighting>,
        mut summed: Query<&mut Pathtracer>,
        mut clear_next: Local<bool>,
    ) {
        // the reference picture's flag isn't put back by itself
        if *clear_next {
            for mut p in &mut summed {
                p.reset = false;
            }
            *clear_next = false;
        }
        if history.jumps == history.seen {
            return;
        }
        history.seen = history.jumps;
        history.flushes += 1;
        for mut t in &mut smoothing {
            t.reset = true;
        }
        for mut t in &mut traced {
            t.reset = true;
        }
        for mut p in &mut summed {
            p.reset = true;
            *clear_next = true;
        }
        info!("a jump in time: the picture's history thrown away ({} so far)", history.flushes);
    }

    /// Something that has been looked at for tracing, whether or not it is traced.
    #[derive(Component)]
    struct Traced;

    /// Puts a mesh in the form tracing needs, if it can be: triangles, numbered with 32 bits, with
    /// positions, normals, texture coordinates and tangents and nothing else.
    fn traceable(mesh: &mut Mesh) -> bool {
        if mesh.primitive_topology() != PrimitiveTopology::TriangleList || mesh.attribute(Mesh::ATTRIBUTE_NORMAL).is_none() {
            return false;
        }
        if mesh.attribute(Mesh::ATTRIBUTE_UV_0).is_none() {
            let n = mesh.count_vertices();
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, VertexAttributeValues::Float32x2(vec![[0.0, 0.0]; n]));
        }
        let wanted = [Mesh::ATTRIBUTE_POSITION.id, Mesh::ATTRIBUTE_NORMAL.id, Mesh::ATTRIBUTE_UV_0.id, Mesh::ATTRIBUTE_TANGENT.id];
        let extra: Vec<_> = mesh.attributes().map(|(a, _)| a.id).filter(|id| !wanted.contains(id)).collect();
        for id in extra {
            mesh.remove_attribute(id);
        }
        if mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_none() && mesh.generate_tangents().is_err() {
            return false;
        }
        let wide = match mesh.indices() {
            Some(Indices::U32(_)) => None,
            Some(Indices::U16(v)) => Some(v.iter().map(|&i| i as u32).collect()),
            None => Some((0..mesh.count_vertices() as u32).collect()),
        };
        if let Some(v) = wide {
            mesh.insert_indices(Indices::U32(v));
        }
        mesh.enable_raytracing = true;
        true
    }

    /// The light from round about follows the sky's color and the ambient light, whoever sets them.
    /// A cube of light `size` texels a side with `mips` sizes of it, from its texels.
    fn empty_cube(size: usize, mips: u32, data: Option<Vec<u8>>) -> Image {
        let mut c = Image::new_fill(
            Extent3d { width: size as u32, height: size as u32, depth_or_array_layers: 6 },
            TextureDimension::D2,
            &[0; 8],
            TextureFormat::Rgba16Float,
            RenderAssetUsages::all(),
        );
        c.texture_descriptor.mip_level_count = mips;
        c.data = data;
        c.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), mip_level_count: Some(mips), ..default() });
        c
    }

    /// Each time the sky changes, its light is made as new pictures, and every camera lit by the
    /// old ones moves to them. Changing the pictures in place doesn't reach the graphics card in
    /// full once it has them: the blurrier sizes kept the old sky, so rough surfaces went on
    /// reflecting it.
    fn sky_cube(
        mut sky: ResMut<SkyCube>,
        clear: Res<ClearColor>,
        ambient: Res<GlobalAmbientLight>,
        mut images: ResMut<Assets<Image>>,
        mut lit: Query<&mut EnvironmentMapLight>,
        mut skies: Query<&mut Skybox>,
        mut done: Local<Option<[f32; 7]>>,
    ) {
        let a = ambient.color.to_linear();
        let c = clear.0.to_linear();
        let key = [a.red, a.green, a.blue, ambient.brightness, c.red, c.green, c.blue];
        if *done == Some(key) {
            return;
        }
        let b = ambient.brightness;
        let light = super::sky_cube([a.red * b, a.green * b, a.blue * b], [c.red, c.green, c.blue], SKY_CUBE);
        let chain = halvings(&light, SKY_CUBE);
        // the card wants each face whole, every size of it, before the next face
        let texels = |out: &mut Vec<u8>, t: &[[f32; 3]]| {
            for t in t {
                for v in [t[0], t[1], t[2], 1.0] {
                    out.extend_from_slice(&half(v).to_le_bytes());
                }
            }
        };
        let mut specular = Vec::new();
        for face in 0..6 {
            for (n, mip) in &chain {
                texels(&mut specular, &mip[face * n * n..(face + 1) * n * n]);
            }
        }
        // the diffuse light is worked out from a smaller copy: it's a blur of it anyway
        let (n16, small) = chain.iter().find(|(n, _)| *n <= 16).unwrap();
        let mut diffuse = Vec::new();
        texels(&mut diffuse, &irradiance(small, *n16, SKY_DIFFUSE));
        let (old_diffuse, old_specular) = (sky.diffuse.clone(), sky.specular.clone());
        sky.specular = images.add(empty_cube(SKY_CUBE, SKY_CUBE.trailing_zeros() + 1, Some(specular)));
        sky.diffuse = images.add(empty_cube(SKY_DIFFUSE, 1, Some(diffuse)));
        for mut env in &mut lit {
            if env.diffuse_map == old_diffuse || env.specular_map == old_specular {
                env.diffuse_map = sky.diffuse.clone();
                env.specular_map = sky.specular.clone();
            }
        }
        for mut seen in &mut skies {
            if seen.image.as_ref() == Some(&old_specular) {
                seen.image = Some(sky.specular.clone());
            }
        }
        images.remove(&old_diffuse);
        images.remove(&old_specular);
        *done = Some(key);
    }

    fn sun_cascades(mut commands: Commands, quality: Res<Quality>, mut suns: Query<(Entity, &mut DirectionalLight), Added<DirectionalLight>>) {
        for (e, mut light) in &mut suns {
            if quality.settings.ray_traced {
                // the traced light finds its own shadows
                light.shadow_maps_enabled = false;
            }
            commands.entity(e).try_insert(CascadeShadowConfigBuilder { num_cascades: quality.settings.sun_cascades, ..default() }.build());
            if quality.settings.soft_shadows {
                light.soft_shadow_size = Some(SUN_SOFTNESS);
            }
        }
    }

    /// How soft the sun's shadows are: the bigger, the more they blur away from what casts them.
    const SUN_SOFTNESS: f32 = 2.0;

    /// Lamp shadows are the dearest thing to draw, so only the nearest few cast them. Lamps the
    /// script or level turned shadows off for stay off.
    fn lamp_shadows(
        quality: Res<Quality>,
        time: Res<Time>,
        mut wait: Local<f32>,
        cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
        mut lamps: Query<(&GlobalTransform, &mut PointLight, &mut Wanted)>,
        added: Query<(Entity, &PointLight), Without<Wanted>>,
        mut commands: Commands,
    ) {
        for (e, l) in &added {
            commands.entity(e).try_insert(Wanted(l.shadow_maps_enabled));
        }
        *wait -= time.delta_secs();
        if *wait > 0.0 {
            return;
        }
        *wait = 0.25;
        let Some(eye) = cams.iter().filter(|(c, _)| c.is_active).max_by_key(|(c, _)| c.order).map(|(_, t)| t.translation()) else {
            return;
        };
        let wanting: Vec<_> = lamps.iter().filter(|(_, _, w)| w.0).map(|(t, _, _)| t.translation().to_array()).collect();
        let on = shadow_casters(eye.to_array(), &wanting, quality.settings.shadow_lamps);
        let mut i = 0;
        for (_, mut light, w) in &mut lamps {
            let cast = w.0 && {
                i += 1;
                on[i - 1]
            };
            if light.shadow_maps_enabled != cast {
                light.shadow_maps_enabled = cast;
            }
            let soft = cast && quality.settings.soft_shadows;
            if light.soft_shadows_enabled != soft {
                light.soft_shadows_enabled = soft;
                // a lamp's shadows soften with the size of its bulb
                light.radius = light.radius.max(BULB / 2.0);
            }
        }
    }

    /// Whether a lamp was made to cast shadows, before the quality had its say.
    #[derive(Component)]
    pub struct Wanted(pub bool);

    /// The size of a lamp's bulb, in meters across.
    const BULB: f32 = 0.12;

    /// How bright a lamp's bulb looks, from its light: kept within what glows nicely rather than
    /// what a real bulb that size would be, which would wash the picture out.
    ///
    /// When light is traced, the lamp's own light isn't drawn: the bulb is the light, as bright
    /// as it takes to give out the lamp's light.
    fn bulb_glow(light: &PointLight, traced: bool) -> LinearRgba {
        let c = light.color.to_linear();
        let k = if traced {
            bulb_brightness(light.intensity, BULB / 2.0)
        } else {
            (light.intensity / 300_000.0).sqrt().clamp(0.05, 3.0) * 60_000.0
        };
        LinearRgba::rgb(c.red * k, c.green * k, c.blue * k)
    }

    /// Each lamp shows as a small glowing bulb, so it has something to glow round. The bulb lets
    /// its own lamp's light through.
    fn lamp_bulbs(
        quality: Res<Quality>,
        mut commands: Commands,
        mut meshes: ResMut<Assets<Mesh>>,
        mut mats: ResMut<Assets<StandardMaterial>>,
        lamps: Query<(Entity, &PointLight, Option<&Children>), Changed<PointLight>>,
        bulbs: Query<&MeshMaterial3d<StandardMaterial>, With<Bulb>>,
        mut mesh: Local<Option<Handle<Mesh>>>,
    ) {
        for (e, light, kids) in &lamps {
            let glow = bulb_glow(light, quality.settings.ray_traced);
            match kids.and_then(|k| k.iter().find_map(|c| bulbs.get(c).ok())) {
                Some(m) => {
                    if mats.get(&m.0).is_some_and(|mat| mat.emissive != glow) {
                        if let Some(mut mat) = mats.get_mut(&m.0) {
                            mat.emissive = glow;
                        }
                    }
                }
                None => {
                    let mesh = mesh.get_or_insert_with(|| meshes.add(Sphere::new(BULB / 2.0).mesh().ico(2).unwrap())).clone();
                    let mat = mats.add(StandardMaterial { base_color: Color::BLACK, emissive: glow, ..default() });
                    commands.entity(e).with_child((Mesh3d(mesh), MeshMaterial3d(mat), NotShadowCaster, Bulb));
                }
            }
        }
    }

    /// The sun's disc in the sky, kept far off in its direction from the camera. The bloom makes
    /// it glow.
    #[allow(clippy::type_complexity)]
    fn sun_disc(
        mut commands: Commands,
        mut meshes: ResMut<Assets<Mesh>>,
        mut mats: ResMut<Assets<StandardMaterial>>,
        suns: Query<(&DirectionalLight, &GlobalTransform, &Sun)>,
        cams: Query<(&Camera, &GlobalTransform, Has<Plain>), With<Camera3d>>,
        mut discs: Query<(&mut Transform, &mut GlobalTransform, &MeshMaterial3d<StandardMaterial>, &mut Visibility), (With<SunDisc>, Without<Camera3d>, Without<Sun>)>,
    ) {
        let sun = suns.iter().next();
        let eye = cams.iter().filter(|(c, ..)| c.is_active).max_by_key(|(c, ..)| c.order).map(|(_, t, plain)| (t.translation(), plain));
        let Ok((mut tf, mut global, mat, mut vis)) = discs.single_mut() else {
            if sun.is_some() {
                let mesh = meshes.add(Sphere::new(1.0).mesh().ico(3).unwrap());
                let mat = mats.add(StandardMaterial { base_color: Color::BLACK, ..default() });
                commands.spawn((Mesh3d(mesh), MeshMaterial3d(mat), Transform::default(), Visibility::Hidden, NotShadowCaster, SunDisc));
            }
            return;
        };
        let hide = |vis: &mut Visibility| {
            if *vis != Visibility::Hidden {
                *vis = Visibility::Hidden;
            }
        };
        let (Some((light, place, sun)), Some((eye, false))) = (sun, eye) else {
            return hide(&mut vis);
        };
        let toward = -place.forward().as_vec3();
        if sun.disc <= 0.0 || toward.y < -0.05 {
            return hide(&mut vis);
        }
        // placed after the camera has moved this frame, so it doesn't lag behind it
        let at = Transform::from_translation(eye + toward * SUN_DISTANCE).with_scale(Vec3::splat(SUN_DISTANCE * 0.02));
        if *tf != at {
            *tf = at;
            *global = GlobalTransform::from(at);
        }
        if *vis != Visibility::Visible {
            *vis = Visibility::Visible;
        }
        let c = light.color.to_linear();
        let k = sun.disc * 60_000.0 * (light.illuminance / 10_000.0).clamp(0.02, 1.0);
        let glow = LinearRgba::rgb(c.red * k, c.green * k, c.blue * k);
        if mats.get(&mat.0).is_some_and(|m| m.emissive != glow) {
            if let Some(mut m) = mats.get_mut(&mat.0) {
                m.emissive = glow;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(device: Device, max_texture: u32) -> Gpu {
        Gpu { name: "test".into(), device, backend: "Vulkan".into(), max_texture, ray_tracing: false }
    }

    #[test]
    fn quality_follows_the_card() {
        assert_eq!(pick(&gpu(Device::Discrete, 16384), None), Tier::High);
        assert_eq!(pick(&gpu(Device::Discrete, 4096), None), Tier::Medium);
        assert_eq!(pick(&gpu(Device::Integrated, 16384), None), Tier::Medium);
        assert_eq!(pick(&gpu(Device::Software, 16384), None), Tier::Low);
        assert_eq!(pick(&gpu(Device::Software, 16384), Some(Tier::High)), Tier::High);
        assert_eq!(Device::from_name("DiscreteGpu"), Device::Discrete);
        assert_eq!(Device::from_name("something new"), Device::Unknown);
        assert_eq!(Tier::from_name(" High "), Some(Tier::High));
        assert_eq!(Tier::from_name("ultra"), None);
        assert_eq!(Tier::from_name("RayTraced"), Some(Tier::RayTraced));
    }

    #[test]
    fn likeness_measures_how_far_apart() {
        let size = (16, 16);
        let grey: Vec<u8> = (0..256).flat_map(|i| { let v = (i % 16 * 8 + i / 16 * 4) as u8; [v, v, v, 255] }).collect();
        let same = likeness(&grey, size, &grey, size).unwrap();
        assert_eq!(same.psnr, 99.0);
        assert!((same.ssim - 1.0).abs() < 1e-9);
        // a little grain is closer than a lot of it, and both are closer than the opposite picture
        let grain = |amount: i32| -> Vec<u8> { grey.iter().enumerate().map(|(i, &v)| if i % 4 == 3 { v } else { (v as i32 + if i % 7 < 3 { amount } else { -amount }).clamp(0, 255) as u8 }).collect() };
        let (a, b) = (likeness(&grey, size, &grain(4), size).unwrap(), likeness(&grey, size, &grain(30), size).unwrap());
        let opposite: Vec<u8> = grey.iter().enumerate().map(|(i, &v)| if i % 4 == 3 { v } else { 255 - v }).collect();
        let c = likeness(&grey, size, &opposite, size).unwrap();
        assert!(a.psnr > b.psnr && b.psnr > c.psnr);
        assert!(a.ssim > b.ssim && b.ssim > c.ssim);
        assert!(likeness(&grey, size, &grey, (8, 32)).is_none());
    }

    #[test]
    fn blocks_even_out_grain() {
        // a checkerboard of black and white averages to grey, a flat picture stays as it is
        let size = (4, 4);
        let checker: Vec<u8> = (0..16).flat_map(|i| { let v = if (i % 4 + i / 4) % 2 == 0 { 0 } else { 200 }; [v, v, v, 255] }).collect();
        let (small, s) = blocks(&checker, size, 2);
        assert_eq!(s, (2, 2));
        assert!(small.chunks(4).all(|p| p == [100, 100, 100, 255]));
        let flat = vec![7u8; 64];
        assert_eq!(blocks(&flat, size, 1).0, flat);
    }

    #[test]
    fn traced_light_only_where_the_card_can() {
        let mut g = gpu(Device::Discrete, 16384);
        // never picked unasked, even on a card that could
        g.ray_tracing = true;
        assert_eq!(pick(&g, None), Tier::High);
        assert_eq!(pick(&g, Some(Tier::RayTraced)), Tier::RayTraced);
        g.ray_tracing = false;
        assert_eq!(pick(&g, Some(Tier::RayTraced)), Tier::High);
        assert_eq!(pick(&g, Some(Tier::Reference)), Tier::High);
    }

    #[test]
    fn a_bulb_gives_out_its_lamps_light() {
        // a ball glowing evenly gives out pi times its brightness from each bit of its surface
        let (lumens, r) = (800.0, 0.06);
        let given = bulb_brightness(lumens, r) * std::f32::consts::PI * 4.0 * std::f32::consts::PI * r * r;
        assert!((given - lumens).abs() < 0.01);
        assert!(bulb_brightness(800.0, 0.03) > bulb_brightness(800.0, 0.06));
    }

    #[test]
    fn better_quality_never_draws_less() {
        let tiers = [Tier::Low, Tier::Medium, Tier::High].map(settings);
        assert!(tiers.iter().all(|s| !s.ray_traced) && settings(Tier::RayTraced).ray_traced);
        for w in tiers.windows(2) {
            assert!(w[0].msaa <= w[1].msaa && w[0].sun_shadow <= w[1].sun_shadow && w[0].lamp_shadow <= w[1].lamp_shadow && w[0].shadow_lamps <= w[1].shadow_lamps);
        }
        for w in tiers.windows(2) {
            assert!(w[0].taa <= w[1].taa && w[0].ssao <= w[1].ssao && w[0].ssr <= w[1].ssr && w[0].soft_shadows <= w[1].soft_shadows);
        }
        for s in &tiers {
            // reflections need the effects TAA steadies, and SSAO is noisy without it
            assert!(!(s.ssr || s.ssao > 0) || s.taa);
            assert!(s.sun_shadow.is_power_of_two() && s.lamp_shadow.is_power_of_two() && [1, 2, 4, 8].contains(&s.msaa));
        }
    }

    #[test]
    fn frame_times_sum_up() {
        let f = frames(&[2.0, 1.0, 3.0, 10.0]);
        assert_eq!((f.count, f.mean, f.worst), (4, 4.0, 10.0));
        assert_eq!(f.median, 3.0);
        assert_eq!(frames(&[]).count, 0);
    }

    #[test]
    fn pictures_compare() {
        let a = vec![100u8; 10 * 10 * 4];
        let mut b = a.clone();
        assert_eq!(compare(&a, (10, 10), &b, (10, 10)).unwrap(), Difference { changed: 0.0, mean: 0.0 });
        // noise passes
        b[0] = 110;
        assert!(compare(&a, (10, 10), &b, (10, 10)).unwrap().same());
        // a changed patch doesn't
        for px in 0..5 {
            b[px * 4] = 250;
        }
        let d = compare(&a, (10, 10), &b, (10, 10)).unwrap();
        assert_eq!(d.changed, 0.05);
        assert!(!d.same());
        assert_eq!(compare(&a, (10, 10), &b, (5, 20)), None);
    }

    #[test]
    fn sky_light_is_brighter_overhead() {
        let (ambient, sky) = ([0.5, 0.6, 1.0], [0.42, 0.62, 0.95]);
        let lum = |c: [f32; 3]| c[0] + c[1] + c[2];
        assert!(lum(sky_light(ambient, sky, 1.0)) > lum(sky_light(ambient, sky, 0.0)));
        assert!(lum(sky_light(ambient, sky, 0.0)) > lum(sky_light(ambient, sky, -1.0)));
        // over the whole cube it is about as bright as the ambient it stands for
        let cube = sky_cube(ambient, sky, 16);
        assert_eq!(cube.len(), 6 * 16 * 16);
        let mean = cube.iter().map(|c| lum(*c)).sum::<f32>() / cube.len() as f32;
        assert!((mean / lum(ambient) - 1.0).abs() < 0.2, "{}", mean / lum(ambient));
        // a black sky leaves the light white rather than dark
        assert!(sky_light([1.0; 3], [0.0; 3], 1.0).iter().all(|c| *c > 1.0));
        // the top face looks up, the bottom one down
        assert!(cube_direction(2, 0.0, 0.0)[1] > 0.99 && cube_direction(3, 0.3, -0.2)[1] < -0.8);
    }

    #[test]
    fn even_light_stays_even() {
        let even = vec![[2.0, 1.0, 0.5]; 6 * 8 * 8];
        for c in irradiance(&even, 8, 4) {
            assert!((c[0] - 2.0).abs() < 0.05 && (c[2] - 0.5).abs() < 0.02, "{:?}", c);
        }
        let chain = halvings(&even, 8);
        assert_eq!(chain.iter().map(|(n, c)| (*n, c.len())).collect::<Vec<_>>(), vec![(8, 384), (4, 96), (2, 24), (1, 6)]);
        // light from overhead lights what faces up more than what faces down
        let sky = sky_cube([1.0; 3], [0.4, 0.6, 1.0], 8);
        let lit = irradiance(&sky, 8, 2);
        let sum = |c: [f32; 3]| c[0] + c[1] + c[2];
        assert!(sum(lit[2 * 4]) > sum(lit[3 * 4]));
    }

    #[test]
    fn halves() {
        assert_eq!(half(1.0), 0x3c00);
        assert_eq!(half(0.5), 0x3800);
        assert_eq!(half(2.0), 0x4000);
        assert_eq!(half(0.0), 0);
        assert_eq!(half(-3.0), 0);
        assert_eq!(half(1e9), 0x7bff);
        assert_eq!(half(400.0), 0x5e40);
    }

    #[test]
    fn nearest_lamps_cast_shadows() {
        let lamps = [[10.0, 0.0, 0.0], [1.0, 0.0, 0.0], [5.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        assert_eq!(shadow_casters([0.0; 3], &lamps, 2), vec![false, true, false, true]);
        assert_eq!(shadow_casters([0.0; 3], &lamps, 0), vec![false; 4]);
        assert_eq!(shadow_casters([0.0; 3], &lamps, 9), vec![true; 4]);
    }
}
