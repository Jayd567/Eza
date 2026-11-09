//! Ways of looking at a 3D scene that show one thing at a time instead of the finished picture:
//! the light alone, the colors alone, which way surfaces face, how rough or metal they are, how far
//! away they are, and the direct light and the sky's light apart. For seeing why a scene looks the
//! way it does, and for checking a renderer. F3 goes through them in games and in the editor's 3D
//! view; `EZA_VIEW=normals` starts in one.
//!
//! They work by swapping what things are made of while one is showing, and putting it back after,
//! so nothing in the game or level changes.

/// What the 3D view shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    /// the finished picture
    Lit,
    /// everything plain white, so only the light and shadow show
    Light,
    /// colors and textures as they are, with no light
    Color,
    /// which way each surface faces: x red, y green, z blue
    Normals,
    /// how rough each surface is: black is a mirror, white is chalk
    Roughness,
    /// how metal each surface is: black is paint or stone, white is bare metal
    Metal,
    /// how far away each surface is: near is dark, far is light
    Depth,
    /// light straight from the sun, moon and lamps only
    Direct,
    /// the sky's light only, with no sun, moon or lamps
    Sky,
}

pub const LOOKS: [Look; 9] = [Look::Lit, Look::Light, Look::Color, Look::Normals, Look::Roughness, Look::Metal, Look::Depth, Look::Direct, Look::Sky];

impl Look {
    pub fn name(self) -> &'static str {
        match self {
            Look::Lit => "lit",
            Look::Light => "light",
            Look::Color => "color",
            Look::Normals => "normals",
            Look::Roughness => "roughness",
            Look::Metal => "metal",
            Look::Depth => "depth",
            Look::Direct => "direct",
            Look::Sky => "sky",
        }
    }

    /// What the corner of the view says while it's showing.
    pub fn title(self) -> &'static str {
        match self {
            Look::Lit => "Lit",
            Look::Light => "Lighting only",
            Look::Color => "Base color",
            Look::Normals => "Normals",
            Look::Roughness => "Roughness",
            Look::Metal => "Metal",
            Look::Depth => "Depth",
            Look::Direct => "Direct light only",
            Look::Sky => "Sky light only",
        }
    }

    pub fn from_name(name: &str) -> Option<Look> {
        let name = name.trim().to_ascii_lowercase();
        LOOKS.iter().copied().find(|l| l.name() == name)
    }

    /// The next one along, or the one before, going round.
    pub fn step(self, by: i32) -> Look {
        let at = LOOKS.iter().position(|l| *l == self).unwrap_or(0) as i32;
        LOOKS[(at + by).rem_euclid(LOOKS.len() as i32) as usize]
    }
}

/// How far away the depth view reaches before everything is white, in meters.
pub const DEPTH_REACH: f32 = 30.0;

#[cfg(feature = "engine")]
pub use plugin::*;

#[cfg(feature = "engine")]
mod plugin {
    use super::*;
    use bevy::asset::{uuid_handle, AssetId};
    use bevy::core_pipeline::tonemapping::Tonemapping;
    use bevy::light::{AmbientLight, EnvironmentMapLight};
    use bevy::pbr::{DistanceFog, FogFalloff, Material, MaterialPlugin, ScreenSpaceReflections};
    use bevy::post_process::auto_exposure::AutoExposure;
    use bevy::post_process::bloom::Bloom;
    use bevy::solari::prelude::SolariLighting;
    use bevy::prelude::*;
    use bevy::render::render_resource::AsBindGroup;
    use bevy::shader::{Shader, ShaderRef};
    use std::collections::{HashMap, HashSet};

    /// Which way surfaces face, as colors. Written here rather than read from a file, so it works
    /// wherever a game is run from.
    const NORMALS_SHADER: Handle<Shader> = uuid_handle!("6b0c7a52-0d5e-4b1e-9a43-5be4f1d2c9e1");
    const NORMALS_WGSL: &str = r#"
struct In {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
};

@fragment
fn fragment(in: In) -> @location(0) vec4<f32> {
    return vec4<f32>(normalize(in.world_normal) * 0.5 + vec3<f32>(0.5), 1.0);
}
"#;

    #[derive(Asset, TypePath, AsBindGroup, Clone, Default)]
    pub struct NormalsMaterial {
        #[uniform(0)]
        unused: f32,
    }

    impl Material for NormalsMaterial {
        fn fragment_shader() -> ShaderRef {
            ShaderRef::Handle(NORMALS_SHADER)
        }
    }

    /// The view showing now.
    #[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Showing(pub Look);

    /// What something was made of before a view swapped it.
    #[derive(Component)]
    struct Kept(Handle<StandardMaterial>);

    /// How a camera was before a view changed it.
    #[derive(Component)]
    struct CameraKept {
        fog: Option<DistanceFog>,
        tonemapping: Option<Tonemapping>,
        bloom: Option<Bloom>,
        sky: Option<f32>,
        ambient: Option<AmbientLight>,
        /// screen-space reflections, which the views showing numbers take off: they tint even
        /// unlit surfaces
        reflections: Option<ScreenSpaceReflections>,
        /// traced light, which lights even unlit surfaces, and the brightness adapting to the
        /// picture: both taken off by the views showing numbers
        traced: Option<SolariLighting>,
        exposure: Option<AutoExposure>,
    }

    /// A light a view put out, and whether it was showing before.
    #[derive(Component)]
    struct LightKept(Visibility);

    /// The words in the corner saying which view is showing.
    #[derive(Component)]
    struct Label;

    /// Materials made for the views, by what they were made from and for which view.
    #[derive(Resource, Default)]
    struct Made {
        by: HashMap<(AssetId<StandardMaterial>, Look), Handle<StandardMaterial>>,
        ours: HashSet<AssetId<StandardMaterial>>,
        normals: Option<Handle<NormalsMaterial>>,
    }

    pub struct ViewsPlugin;

    impl Plugin for ViewsPlugin {
        fn build(&self, app: &mut App) {
            let start = std::env::var("EZA_VIEW").ok().map(|v| {
                Look::from_name(&v).unwrap_or_else(|| {
                    let all: Vec<_> = LOOKS.iter().map(|l| l.name()).collect();
                    eprintln!("EZA_VIEW={} isn't a view: it can be {}", v, all.join(", "));
                    Look::Lit
                })
            });
            app.world_mut().resource_mut::<Assets<Shader>>().insert(NORMALS_SHADER.id(), Shader::from_wgsl(NORMALS_WGSL, "eza://views/normals.wgsl")).ok();
            app.add_plugins(MaterialPlugin::<NormalsMaterial>::default())
                .insert_resource(Showing(start.unwrap_or(Look::Lit)))
                .init_resource::<Made>()
                .add_systems(Startup, label)
                .add_systems(PostUpdate, (pick, swap_materials, cameras, lights, show_label).chain());
        }
    }

    fn label(mut commands: Commands) {
        commands.spawn((
            Text::new(""),
            TextFont { font_size: FontSize::Px(13.0), ..default() },
            TextColor(Color::WHITE),
            Node { position_type: PositionType::Absolute, left: Val::Px(10.0), top: Val::Px(40.0), padding: UiRect::axes(Val::Px(8.0), Val::Px(3.0)), ..default() },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
            GlobalZIndex(900),
            Visibility::Hidden,
            Label,
        ));
    }

    /// F3 goes on to the next view, Shift+F3 back.
    fn pick(keys: Res<ButtonInput<KeyCode>>, mut showing: ResMut<Showing>) {
        if keys.just_pressed(KeyCode::F3) {
            let back = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
            showing.0 = showing.0.step(if back { -1 } else { 1 });
        }
    }

    fn show_label(showing: Res<Showing>, mut label: Query<(&mut Text, &mut Visibility), With<Label>>) {
        let Ok((mut text, mut vis)) = label.single_mut() else { return };
        let want = if showing.0 == Look::Lit { Visibility::Hidden } else { Visibility::Inherited };
        if *vis != want {
            *vis = want;
        }
        let words = format!("{}  (F3)", showing.0.title());
        if text.0 != words {
            text.0 = words;
        }
    }

    /// What a material becomes in a view, if the view changes it.
    fn made_for(m: &StandardMaterial, look: Look) -> Option<StandardMaterial> {
        let grey = |x: f32| Color::linear_rgb(x, x, x);
        // rough and unreflective too, so screen-space reflections leave the numbers alone
        let flat = |c: Color| StandardMaterial { base_color: c, unlit: true, alpha_mode: m.alpha_mode, perceptual_roughness: 1.0, reflectance: 0.0, ..default() };
        Some(match look {
            Look::Light => StandardMaterial {
                base_color: Color::linear_rgba(0.8, 0.8, 0.8, m.base_color.alpha()),
                base_color_texture: None,
                emissive: LinearRgba::BLACK,
                emissive_texture: None,
                metallic: 0.0,
                ..m.clone()
            },
            Look::Color => StandardMaterial { unlit: true, perceptual_roughness: 1.0, reflectance: 0.0, metallic: 0.0, ..m.clone() },
            Look::Roughness => flat(grey(m.perceptual_roughness)),
            Look::Metal => flat(grey(m.metallic)),
            // black, with fog for the distance
            Look::Depth => flat(Color::BLACK),
            Look::Lit | Look::Normals | Look::Direct | Look::Sky => return None,
        })
    }

    /// Swaps what things are made of to suit the view, and back.
    #[allow(clippy::type_complexity)]
    fn swap_materials(
        showing: Res<Showing>,
        mut made: ResMut<Made>,
        mut mats: ResMut<Assets<StandardMaterial>>,
        mut normals: ResMut<Assets<NormalsMaterial>>,
        mut commands: Commands,
        plain: Query<(Entity, &MeshMaterial3d<StandardMaterial>, Option<&Kept>)>,
        shown_normals: Query<(Entity, &Kept), (With<MeshMaterial3d<NormalsMaterial>>, Without<MeshMaterial3d<StandardMaterial>>)>,
        mut last: Local<Option<Look>>,
    ) {
        let look = showing.0;
        let changed = *last != Some(look);
        *last = Some(look);
        if look == Look::Lit && !changed {
            return;
        }
        // back from normals: the surfaces get their own materials again
        if look != Look::Normals {
            for (e, kept) in &shown_normals {
                commands.entity(e).remove::<(MeshMaterial3d<NormalsMaterial>, Kept)>().insert(MeshMaterial3d(kept.0.clone()));
            }
        }
        for (e, m, kept) in &plain {
            let ours = made.ours.contains(&m.0.id());
            // something changed what it's made of while a view was showing: that's its own now
            let own = if ours { kept.map(|k| k.0.clone()) } else { Some(m.0.clone()) };
            let Some(own) = own else { continue };
            match look {
                Look::Lit => {
                    if ours {
                        commands.entity(e).insert(MeshMaterial3d(own)).remove::<Kept>();
                    } else if kept.is_some() {
                        commands.entity(e).remove::<Kept>();
                    }
                }
                Look::Normals => {
                    let n = made.normals.get_or_insert_with(|| normals.add(NormalsMaterial::default())).clone();
                    commands.entity(e).remove::<MeshMaterial3d<StandardMaterial>>().insert((MeshMaterial3d(n), Kept(own)));
                }
                _ => {
                    let key = (own.id(), look);
                    let handle = match made.by.get(&key) {
                        Some(h) => Some(h.clone()),
                        None => match mats.get(&own).and_then(|m| made_for(m, look)) {
                            Some(m) => {
                                let h = mats.add(m);
                                made.ours.insert(h.id());
                                made.by.insert(key, h.clone());
                                Some(h)
                            }
                            None => None,
                        },
                    };
                    match handle {
                        Some(h) if h.id() != m.0.id() => {
                            commands.entity(e).insert((MeshMaterial3d(h), Kept(own)));
                        }
                        Some(_) => {}
                        // this view doesn't change materials: put back any another view swapped
                        None if ours => {
                            commands.entity(e).insert(MeshMaterial3d(own)).remove::<Kept>();
                        }
                        None => {}
                    }
                }
            }
        }
    }

    /// Cameras: fog for the depth view, no light from round about for the direct view, and plain
    /// colors (no tonemapping or glow) for the views that show numbers.
    #[allow(clippy::type_complexity)]
    fn cameras(
        showing: Res<Showing>,
        mut commands: Commands,
        mut cams: Query<(Entity, Option<&DistanceFog>, Option<&Tonemapping>, Option<&Bloom>, Option<&mut EnvironmentMapLight>, Option<&AmbientLight>, Option<&ScreenSpaceReflections>, (Option<&SolariLighting>, Option<&AutoExposure>), Option<&CameraKept>), With<Camera3d>>,
        mut last: Local<Option<Look>>,
    ) {
        let look = showing.0;
        let fresh = cams.iter().any(|c| c.8.is_none()) && look != Look::Lit;
        if *last == Some(look) && !fresh {
            return;
        }
        *last = Some(look);
        for (e, fog, tone, bloom, mut env, ambient, reflections, (traced, exposure), kept) in &mut cams {
            // first put the camera back as it was
            if let Some(k) = kept {
                let mut c = commands.entity(e);
                match &k.fog {
                    Some(f) => c.insert(f.clone()),
                    None => c.remove::<DistanceFog>(),
                };
                match k.tonemapping {
                    Some(t) => c.insert(t),
                    None => c.remove::<Tonemapping>(),
                };
                match &k.bloom {
                    Some(b) => c.insert(b.clone()),
                    None => c.remove::<Bloom>(),
                };
                match &k.ambient {
                    Some(a) => c.insert(a.clone()),
                    None => c.remove::<AmbientLight>(),
                };
                if let (Some(env), Some(sky)) = (env.as_deref_mut(), k.sky) {
                    env.intensity = sky;
                }
                // only ever taken off when it was on, so only put back then
                if let Some(r) = &k.reflections {
                    c.insert(r.clone());
                }
                if let Some(t) = &k.traced {
                    c.insert(t.clone());
                }
                if let Some(x) = &k.exposure {
                    c.insert(x.clone());
                }
                c.remove::<CameraKept>();
            }
            if look == Look::Lit {
                continue;
            }
            let k = match kept {
                Some(k) => CameraKept { fog: k.fog.clone(), tonemapping: k.tonemapping, bloom: k.bloom.clone(), sky: k.sky, ambient: k.ambient.clone(), reflections: k.reflections.clone(), traced: k.traced.clone(), exposure: k.exposure.clone() },
                None => CameraKept {
                    fog: fog.cloned(),
                    tonemapping: tone.copied(),
                    bloom: bloom.cloned(),
                    sky: env.as_deref().map(|e| e.intensity),
                    ambient: ambient.cloned(),
                    reflections: reflections.cloned(),
                    traced: traced.cloned(),
                    exposure: exposure.cloned(),
                },
            };
            let mut c = commands.entity(e);
            let numbers = matches!(look, Look::Color | Look::Normals | Look::Roughness | Look::Metal | Look::Depth);
            if numbers {
                c.insert(Tonemapping::None).remove::<(Bloom, ScreenSpaceReflections, SolariLighting, AutoExposure)>();
            }
            match look {
                Look::Depth => {
                    c.insert(DistanceFog { color: Color::WHITE, falloff: FogFalloff::Linear { start: 0.0, end: DEPTH_REACH }, ..default() });
                }
                Look::Direct => {
                    if let Some(env) = env.as_deref_mut() {
                        env.intensity = 0.0;
                    }
                    c.insert(AmbientLight { brightness: 0.0, ..default() });
                }
                _ => {}
            }
            c.insert(k);
        }
    }

    /// Puts the sun, moon and lamps out for the sky view, and back on after.
    #[allow(clippy::type_complexity)]
    fn lights(
        showing: Res<Showing>,
        mut commands: Commands,
        mut on: Query<(Entity, &mut Visibility), (Or<(With<DirectionalLight>, With<PointLight>, With<SpotLight>)>, Without<LightKept>)>,
        mut off: Query<(Entity, &mut Visibility, &LightKept)>,
    ) {
        if showing.0 == Look::Sky {
            for (e, mut vis) in &mut on {
                commands.entity(e).insert(LightKept(*vis));
                *vis = Visibility::Hidden;
            }
        } else {
            for (e, mut vis, kept) in &mut off {
                *vis = kept.0;
                commands.entity(e).remove::<LightKept>();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_go_round_and_have_names() {
        assert_eq!(Look::Lit.step(1), Look::Light);
        assert_eq!(Look::Lit.step(-1), Look::Sky);
        assert_eq!(Look::Sky.step(1), Look::Lit);
        for l in LOOKS {
            assert_eq!(Look::from_name(l.name()), Some(l));
            assert!(!l.title().is_empty());
        }
        assert_eq!(Look::from_name(" Normals "), Some(Look::Normals));
        assert_eq!(Look::from_name("wireframe"), None);
    }
}
