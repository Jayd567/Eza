//! How good the 3D picture is, decided in one place for games and the editor alike.
//!
//! The graphics card is looked at once when the window opens, a quality is picked from what it is
//! and what it can do, and everything that depends on that (shadow detail, smoothed edges, how
//! many lamps cast shadows) reads it from here. `EZA_QUALITY=low|medium|high` picks one by hand.
//!
//! What the card can do is also kept for later: a renderer that traces light needs ray queries,
//! and this is where the choice between it and the ordinary one will be made.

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
    /// it can trace rays through the scene from a shader
    pub ray_query: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Low,
    Medium,
    High,
}

impl Tier {
    pub fn from_name(name: &str) -> Option<Tier> {
        match name.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Tier::Low),
            "medium" => Some(Tier::Medium),
            "high" => Some(Tier::High),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tier::Low => "low",
            Tier::Medium => "medium",
            Tier::High => "high",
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
}

/// The quality for a card, unless one is asked for.
pub fn pick(gpu: &Gpu, asked: Option<Tier>) -> Tier {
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
        Tier::Low => Settings { tier, msaa: 1, sun_shadow: 1024, sun_cascades: 2, lamp_shadow: 256, shadow_lamps: 2 },
        Tier::Medium => Settings { tier, msaa: 4, sun_shadow: 2048, sun_cascades: 3, lamp_shadow: 512, shadow_lamps: 6 },
        Tier::High => Settings { tier, msaa: 4, sun_shadow: 4096, sun_cascades: 4, lamp_shadow: 1024, shadow_lamps: 16 },
    }
}

/// The quality asked for with `EZA_QUALITY`, if any. A misspelt one is said, not ignored quietly.
pub fn asked() -> Option<Tier> {
    let v = std::env::var("EZA_QUALITY").ok()?;
    let t = Tier::from_name(&v);
    if t.is_none() {
        eprintln!("EZA_QUALITY={} isn't a quality: it can be low, medium or high", v);
    }
    t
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
mod plugin {
    use super::*;
    use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap, PointLightShadowMap};
    use bevy::prelude::*;
    use bevy::render::render_resource::WgpuFeatures;
    use bevy::render::renderer::{RenderAdapterInfo, RenderDevice};

    /// The quality in use, and the card it was picked for.
    #[derive(Resource, Clone, Debug)]
    pub struct Quality {
        pub settings: Settings,
        pub gpu: Option<Gpu>,
    }

    pub struct QualityPlugin;

    impl Plugin for QualityPlugin {
        fn build(&self, app: &mut App) {
            app.add_systems(PreStartup, choose).add_systems(Update, (smooth_cameras, sun_cascades, lamp_shadows));
        }
    }

    fn choose(mut commands: Commands, info: Option<Res<RenderAdapterInfo>>, device: Option<Res<RenderDevice>>) {
        let gpu = match (info, device) {
            (Some(info), Some(device)) => Some(Gpu {
                name: info.name.clone(),
                device: Device::from_name(&format!("{:?}", info.device_type)),
                backend: format!("{:?}", info.backend),
                max_texture: device.limits().max_texture_dimension_2d,
                ray_query: device.features().contains(WgpuFeatures::EXPERIMENTAL_RAY_QUERY),
            }),
            _ => None,
        };
        let tier = match &gpu {
            Some(g) => pick(g, asked()),
            None => asked().unwrap_or(Tier::Medium),
        };
        let settings = super::settings(tier);
        match &gpu {
            Some(g) => info!("{} ({:?}, {}): {} quality", g.name, g.device, g.backend, tier.name()),
            None => info!("no graphics card found out about: {} quality", tier.name()),
        }
        commands.insert_resource(DirectionalLightShadowMap { size: settings.sun_shadow });
        commands.insert_resource(PointLightShadowMap { size: settings.lamp_shadow });
        commands.insert_resource(Quality { settings, gpu });
    }

    /// Every camera gets the same, so cameras drawing over each other agree.
    fn smooth_cameras(mut commands: Commands, quality: Res<Quality>, cams: Query<Entity, Added<Camera>>) {
        let msaa = match quality.settings.msaa {
            1 => Msaa::Off,
            2 => Msaa::Sample2,
            8 => Msaa::Sample8,
            _ => Msaa::Sample4,
        };
        for e in &cams {
            commands.entity(e).try_insert(msaa);
        }
    }

    fn sun_cascades(mut commands: Commands, quality: Res<Quality>, suns: Query<Entity, Added<DirectionalLight>>) {
        for e in &suns {
            commands.entity(e).try_insert(CascadeShadowConfigBuilder { num_cascades: quality.settings.sun_cascades, ..default() }.build());
        }
    }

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
        }
    }

    /// Whether a lamp was made to cast shadows, before the quality had its say.
    #[derive(Component)]
    pub struct Wanted(pub bool);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(device: Device, max_texture: u32) -> Gpu {
        Gpu { name: "test".into(), device, backend: "Vulkan".into(), max_texture, ray_query: false }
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
    }

    #[test]
    fn better_quality_never_draws_less() {
        let tiers = [Tier::Low, Tier::Medium, Tier::High].map(settings);
        for w in tiers.windows(2) {
            assert!(w[0].msaa <= w[1].msaa && w[0].sun_shadow <= w[1].sun_shadow && w[0].lamp_shadow <= w[1].lamp_shadow && w[0].shadow_lamps <= w[1].shadow_lamps);
        }
        for s in &tiers {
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
    fn nearest_lamps_cast_shadows() {
        let lamps = [[10.0, 0.0, 0.0], [1.0, 0.0, 0.0], [5.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        assert_eq!(shadow_casters([0.0; 3], &lamps, 2), vec![false, true, false, true]);
        assert_eq!(shadow_casters([0.0; 3], &lamps, 0), vec![false; 4]);
        assert_eq!(shadow_casters([0.0; 3], &lamps, 9), vec![true; 4]);
    }
}
