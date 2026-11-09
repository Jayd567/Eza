//! `scene time=18.5 weather="rain"`: the time of day and the weather light the scene. A level
//! can carry its own, which a scene's take the place of. Scripts can change either while the
//! game runs, like `change scene.time by 0.01` every frame for a day going by.
use super::*;
use crate::sky::{Fall, Weather};
use bevy::light::NotShadowCaster;
use bevy::pbr::{DistanceFog, FogFalloff};

/// The sun (or moon) the sky puts in the scene.
#[derive(Component)]
pub(super) struct SkySun;

/// The light a scene gets when it doesn't have one of its own; the sky takes its place.
#[derive(Component)]
pub(super) struct DefaultSun;

/// A raindrop or snowflake, falling round the camera.
#[derive(Component)]
pub(super) struct Drop {
    sway: f32,
}

/// How far round the camera rain and snow fall, in meters: across, and up.
const FALL_AREA: f32 = 36.0;
const FALL_HEIGHT: f32 = 22.0;
const RAINDROPS: usize = 1500;
const SNOWFLAKES: usize = 1200;

fn num_of(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Num(n)) => Some(*n),
        _ => None,
    }
}

fn text_of(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

/// The time and weather asked for: the scene's own, or else the first level's in it. `None`
/// when neither says, and the scene keeps the light it has.
pub(super) fn wanted(rt: &Runtime) -> Option<(f64, Weather)> {
    let Some(Value::Obj(scene)) = rt.it.global("scene") else { return None };
    let (mut time, mut weather) = (num_of(scene.get("time")), text_of(scene.get("weather")));
    if let Some(Value::List(ch)) = scene.get("children") {
        for c in ch.iter() {
            if let Value::Obj(o) = c {
                if o.type_name == crate::interp::LEVEL_NODE {
                    time = time.or(num_of(o.get("time")));
                    weather = weather.or(text_of(o.get("weather")));
                }
            }
        }
    }
    if time.is_none() && weather.is_none() {
        return None;
    }
    let weather = weather.and_then(|w| Weather::from_name(&w)).unwrap_or(Weather::Clear);
    Some((time.unwrap_or(12.0), weather))
}

fn color(c: [f32; 3]) -> Color {
    Color::srgb(c[0], c[1], c[2])
}

/// Lights the scene for its time and weather, whenever either changes.
#[allow(clippy::too_many_arguments)]
pub(super) fn sky_sync(
    rt: NonSend<Runtime>,
    mut commands: Commands,
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut suns: Query<(Entity, &mut DirectionalLight, &mut Transform), With<SkySun>>,
    defaults: Query<Entity, With<DefaultSun>>,
    cams: Query<Entity, With<ScriptCamera>>,
    fogged: Query<Entity, With<DistanceFog>>,
    mut last: Local<Option<(f64, Weather, usize)>>,
) {
    let want = wanted(&rt);
    let cam_count = cams.iter().count();
    let now = want.map(|(t, w)| (t, w, cam_count));
    if *last == now {
        return;
    }
    let was_on = last.is_some();
    *last = now;
    let Some((time, weather)) = want else {
        // the script stopped asking: back to how a scene starts
        if was_on {
            for (e, ..) in &suns {
                commands.entity(e).despawn();
            }
            for e in &fogged {
                commands.entity(e).remove::<DistanceFog>();
            }
            clear.0 = Color::srgb(0.08, 0.09, 0.12);
            *ambient = GlobalAmbientLight { color: Color::WHITE, brightness: 400.0, ..default() };
        }
        return;
    };
    let s = crate::sky::sky(time, weather);
    for e in &defaults {
        commands.entity(e).despawn();
    }
    let dir = Vec3::new(s.light_dir[0], s.light_dir[1], s.light_dir[2]);
    let place = Transform::from_translation(-dir * 50.0).looking_to(dir, if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y });
    let sun = crate::render::Sun { disc: s.disc };
    match suns.single_mut() {
        Ok((e, mut light, mut tf)) => {
            light.illuminance = s.light_lux;
            light.color = color(s.light_color);
            *tf = place;
            commands.entity(e).try_insert(sun);
        }
        Err(_) => {
            commands.spawn((DirectionalLight { illuminance: s.light_lux, color: color(s.light_color), shadow_maps_enabled: true, ..default() }, place, SkySun, sun));
        }
    }
    clear.0 = color(s.sky_color);
    *ambient = GlobalAmbientLight { color: color(s.ambient_color), brightness: s.ambient, ..default() };
    for e in &cams {
        match s.fog {
            Some(f) => {
                let [r, g, b] = crate::render::fog_color(s.ambient_color, s.ambient, f.color, bevy::camera::Exposure::default().exposure());
                commands.entity(e).insert(DistanceFog {
                    color: Color::linear_rgb(r, g, b),
                    falloff: FogFalloff::Linear { start: f.start, end: f.end },
                    ..default()
                });
            }
            None => {
                commands.entity(e).remove::<DistanceFog>();
            }
        }
    }
}

/// Rain and snow: drops falling round the camera, wrapping round so there are always some.
#[allow(clippy::too_many_arguments)]
pub(super) fn falling(
    rt: NonSend<Runtime>,
    time: Res<Time>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    cams: Query<&GlobalTransform, With<ScriptCamera>>,
    mut drops: Query<(Entity, &mut Transform, &Drop)>,
    mut showing: Local<Option<Fall>>,
    mut seed: Local<u32>,
) {
    let fall = wanted(&rt).map_or(Fall::Nothing, |(t, w)| crate::sky::sky(t, w).fall);
    let Some(eye) = cams.iter().next().map(|t| t.translation()) else { return };
    if *showing != Some(fall) {
        for (e, ..) in &drops {
            commands.entity(e).despawn();
        }
        *showing = Some(fall);
        let (count, mesh, material) = match fall {
            Fall::Nothing => return,
            Fall::Rain => (
                RAINDROPS,
                meshes.add(Cuboid::new(0.015, 0.5, 0.015)),
                mats.add(StandardMaterial { base_color: Color::srgba(0.75, 0.8, 0.9, 0.45), unlit: true, alpha_mode: AlphaMode::Blend, ..default() }),
            ),
            Fall::Snow => (
                SNOWFLAKES,
                meshes.add(Sphere::new(0.035)),
                mats.add(StandardMaterial { base_color: Color::srgb(0.95, 0.96, 1.0), unlit: true, ..default() }),
            ),
        };
        // scattered evenly, the same way every time
        let mut next = || {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (*seed >> 8) as f32 / (1u32 << 24) as f32
        };
        for _ in 0..count {
            let at = eye + Vec3::new((next() - 0.5) * FALL_AREA, (next() - 0.3) * FALL_HEIGHT, (next() - 0.5) * FALL_AREA);
            commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Transform::from_translation(at), Drop { sway: next() * 6.28 }, NotShadowCaster));
        }
        return;
    }
    let dt = time.delta_secs().min(0.1);
    let t = time.elapsed_secs();
    for (_, mut tf, d) in &mut drops {
        let v = match fall {
            Fall::Rain => Vec3::new(1.5, -16.0, 0.4),
            _ => Vec3::new((t * 0.8 + d.sway).sin() * 0.5, -1.3, (t * 0.6 + d.sway).cos() * 0.5),
        };
        tf.translation += v * dt;
        // anything gone too far from the camera comes back round the other side
        let rel = tf.translation - eye;
        let half = FALL_AREA / 2.0;
        let wrap = |x: f32, lo: f32, hi: f32| if x < lo { x + (hi - lo) } else if x > hi { x - (hi - lo) } else { x };
        let r = Vec3::new(wrap(rel.x, -half, half), wrap(rel.y, -FALL_HEIGHT * 0.3, FALL_HEIGHT * 0.7), wrap(rel.z, -half, half));
        if r != rel {
            tf.translation = eye + r;
        }
    }
}
