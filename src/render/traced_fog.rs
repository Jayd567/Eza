//! Fog for cameras whose light is traced.
//!
//! The ordinary lighting adds fog as it lights each surface. Traced light skips that step: it
//! writes its light straight into the picture. So for those cameras the fog goes on afterwards,
//! across the whole picture: each pixel's distance is worked out from the depth, and the fog's
//! color is laid over it by as much as the fog would. It's the same fog as the ordinary lighting
//! (same color, same falloff), so the two qualities agree. The sky is left alone, as it is there.
//!
//! The realtime tracing lights the picture before the solid things are finished, so its fog goes
//! on between those and the see-through things, which fog themselves as usual. The reference
//! tracing replaces the whole picture after that, so its fog goes on after it, before the picture
//! is turned into screen colors.

use bevy::asset::uuid_handle;
use bevy::ecs::schedule::graph::DiGraph;
use bevy::ecs::system::SystemAccess;
use bevy::ecs::schedule::{FlattenedDependencies, NodeId, ScheduleBuildError, ScheduleBuildPass, ScheduleGraph, SystemKey, SystemSetKey};
use bevy::platform::hash::FixedHasher;
use indexmap::IndexSet;
use bevy::core_pipeline::core_3d::{main_opaque_pass_3d, main_transparent_pass_3d};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::FullscreenShader;
use bevy::pbr::deferred::SkipDeferredLighting;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::render_resource::binding_types::{texture_depth_2d, uniform_buffer_sized};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{RenderApp, RenderStartup};
use bevy::shader::Shader;
use bevy::solari::pathtracer::Pathtracer;

const SHADER: Handle<Shader> = uuid_handle!("2f4a9c1e-7b3d-4e8a-b6f5-0c9d8e7a6b51");
const WGSL: &str = r#"
struct Fog {
    world_from_clip: mat4x4<f32>,
    camera: vec4<f32>,
    color: vec4<f32>,
    // falloff: kind (0 linear, 1 exponential, 2 exponential squared), then its numbers
    falloff: vec4<f32>,
    // where the picture sits in the window, and its size
    viewport: vec4<f32>,
}
@group(0) @binding(0) var<uniform> fog: Fog;
@group(0) @binding(1) var depth: texture_depth_2d;

@fragment
fn fragment(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let at = pos.xy - fog.viewport.xy;
    let d = textureLoad(depth, vec2<i32>(at), 0);
    // nothing drawn here: the sky, which fog leaves alone
    if d <= 0.0 {
        discard;
    }
    let uv = at / fog.viewport.zw;
    let clip = vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    let world = fog.world_from_clip * clip;
    let distance = length(world.xyz / world.w - fog.camera.xyz);
    var amount = 0.0;
    let kind = u32(fog.falloff.x + 0.5);
    if kind == 0u {
        amount = 1.0 - clamp((fog.falloff.z - distance) / (fog.falloff.z - fog.falloff.y), 0.0, 1.0);
    } else if kind == 1u {
        amount = 1.0 - exp(-distance * fog.falloff.y);
    } else {
        let k = distance * fog.falloff.y;
        amount = 1.0 - exp(-k * k);
    }
    return vec4(fog.color.rgb, fog.color.a * amount);
}
"#;

pub struct TracedFogPlugin;

impl Plugin for TracedFogPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().resource_mut::<Assets<Shader>>().insert(SHADER.id(), Shader::from_wgsl(WGSL, "eza://render/traced_fog.wgsl")).ok();
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, init_pipeline)
            .add_systems(Core3d, realtime_fog.after(main_opaque_pass_3d).before(main_transparent_pass_3d));
    }

    fn finish(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(Core3d, reference_fog.after(Core3dSystems::MainPass).before(tonemapping));
            render_app.world_mut().resource_mut::<Schedules>().entry(Core3d).add_build_pass(AfterReferenceTracing);
        }
    }
}

/// Puts the reference fog after the reference tracing. The tracing's step can't be named from
/// here to go after it, and both only have to come after the main pass and before the screen
/// colors. So as the steps are put in order, this finds the two by what they read: both read the
/// tracing's settings, and only the fog reads the fog (steps that read everything don't count).
#[derive(Debug)]
struct AfterReferenceTracing;

impl ScheduleBuildPass for AfterReferenceTracing {
    type EdgeOptions = ();

    fn add_dependency(&mut self, _: NodeId, _: NodeId, _: Option<&()>) {}

    fn collapse_set(&mut self, _: SystemSetKey, _: &IndexSet<SystemKey, FixedHasher>, _: &DiGraph<NodeId>) -> impl Iterator<Item = (NodeId, NodeId)> {
        std::iter::empty()
    }

    fn build(&mut self, world: &mut World, graph: &mut ScheduleGraph, mut order: FlattenedDependencies<'_>) -> Result<(), ScheduleBuildError> {
        let tracer = world.register_component::<Pathtracer>();
        let fog = world.register_component::<DistanceFog>();
        let reads = |key: SystemKey, id| matches!(graph.systems.get(key).map(|s| s.access()), Some(SystemAccess::Shared(a)) if a.combined_access().has_read(id) && !a.combined_access().has_read_all());
        let keys: Vec<SystemKey> = graph.systems.iter().map(|(k, _, _)| k).filter(|k| reads(*k, tracer)).collect();
        let tracing: Vec<_> = keys.iter().filter(|k| !reads(**k, fog)).collect();
        let fogging: Vec<_> = keys.iter().filter(|k| reads(**k, fog)).collect();
        if let ([tracing], [fogging]) = (tracing.as_slice(), fogging.as_slice()) {
            order.add_edge(**tracing, **fogging);
        } else {
            warn!("the reference fog couldn't be put after the reference tracing, so may not show");
        }
        Ok(())
    }
}

#[derive(Resource)]
struct FogPipeline {
    layout: BindGroupLayoutDescriptor,
    pipeline: CachedRenderPipelineId,
}

const FOG_BYTES: u64 = 4 * 32;

fn init_pipeline(mut commands: Commands, cache: Res<PipelineCache>, fullscreen: Res<FullscreenShader>) {
    let layout = BindGroupLayoutDescriptor::new(
        "traced_fog",
        &BindGroupLayoutEntries::sequential(ShaderStages::FRAGMENT, (uniform_buffer_sized(false, std::num::NonZeroU64::new(FOG_BYTES)), texture_depth_2d())),
    );
    let pipeline = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("traced_fog".into()),
        layout: vec![layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: SHADER,
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::Rgba16Float,
                // over what's there by the fog's amount, leaving the picture's alpha as it was
                blend: Some(BlendState {
                    color: BlendComponent { src_factor: BlendFactor::SrcAlpha, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
                    alpha: BlendComponent { src_factor: BlendFactor::Zero, dst_factor: BlendFactor::One, operation: BlendOperation::Add },
                }),
                write_mask: ColorWrites::COLOR,
            })],
            ..default()
        }),
        ..default()
    });
    commands.insert_resource(FogPipeline { layout, pipeline });
}

type FogView = (&'static DistanceFog, &'static ExtractedView, &'static ExtractedCamera, &'static ViewTarget, &'static ViewPrepassTextures);

/// Cameras whose surfaces aren't lit the ordinary way, so get no fog from it: the realtime
/// tracing's.
fn realtime_fog(view: ViewQuery<FogView, With<SkipDeferredLighting>>, pipeline: Option<Res<FogPipeline>>, cache: Res<PipelineCache>, ctx: RenderContext) {
    draw(view.into_inner(), pipeline, &cache, ctx);
}

/// The reference tracing draws over whatever fog the ordinary lighting put on.
fn reference_fog(view: ViewQuery<(FogView, &Pathtracer)>, pipeline: Option<Res<FogPipeline>>, cache: Res<PipelineCache>, ctx: RenderContext) {
    draw(view.into_inner().0, pipeline, &cache, ctx);
}

fn draw(
    (fog, view, camera, target, prepass): (&DistanceFog, &ExtractedView, &ExtractedCamera, &ViewTarget, &ViewPrepassTextures),
    pipeline: Option<Res<FogPipeline>>,
    cache: &PipelineCache,
    mut ctx: RenderContext,
) {
    let Some(pipeline) = pipeline else { return };
    let Some(render_pipeline) = cache.get_render_pipeline(pipeline.pipeline) else { return };
    let Some(depth) = prepass.depth_only_view() else { return };
    if target.main_texture_format() != TextureFormat::Rgba16Float {
        return;
    }
    let falloff = match fog.falloff {
        FogFalloff::Linear { start, end } => [0.0, start, end, 0.0],
        FogFalloff::Exponential { density } => [1.0, density, 0.0, 0.0],
        FogFalloff::ExponentialSquared { density } => [2.0, density, 0.0, 0.0],
        // the atmospheric kind isn't used here
        FogFalloff::Atmospheric { .. } => return,
    };
    let clip_from_world = view.clip_from_world.unwrap_or_else(|| view.clip_from_view * view.world_from_view.affine().inverse());
    let color = fog.color.to_linear();
    let camera_at = view.world_from_view.translation();
    let mut data = Vec::with_capacity(32);
    data.extend_from_slice(&clip_from_world.inverse().to_cols_array());
    data.extend_from_slice(&[camera_at.x, camera_at.y, camera_at.z, 0.0]);
    data.extend_from_slice(&[color.red, color.green, color.blue, color.alpha]);
    data.extend_from_slice(&falloff);
    let v = view.viewport;
    data.extend_from_slice(&[v.x as f32, v.y as f32, v.z as f32, v.w as f32]);
    let bytes: Vec<u8> = data.iter().flat_map(|f| f.to_le_bytes()).collect();
    let device = ctx.render_device();
    let buffer = device.create_buffer_with_data(&BufferInitDescriptor { label: Some("traced_fog"), contents: &bytes, usage: BufferUsages::UNIFORM });
    let bind_group = device.create_bind_group(Some("traced_fog"), &cache.get_bind_group_layout(&pipeline.layout), &BindGroupEntries::sequential((buffer.as_entire_binding(), depth)));
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("traced_fog"),
        color_attachments: &[Some(RenderPassColorAttachment { view: target.main_texture_view(), depth_slice: None, resolve_target: None, ops: Operations { load: LoadOp::Load, store: StoreOp::Store } })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    if let Some(viewport) = camera.viewport.as_ref() {
        pass.set_camera_viewport(viewport);
    }
    pass.set_render_pipeline(render_pipeline);
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
}

