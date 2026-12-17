//! Infantry, tracers and bursts, drawn as camera-facing quads that read a storage buffer.
//!
//! Infantry can be drawn two ways, because M1 has to measure one against the other:
//! `Custom` puts every soldier in one mesh and one draw call; `Auto` gives each soldier an entity
//! and lets Bevy batch them.

use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    light::NotShadowCaster,
    mesh::{Indices, MeshTag, PrimitiveTopology},
    prelude::*,
    render::{render_resource::AsBindGroup, storage::ShaderBuffer},
    shader::ShaderRef,
};
use meltline_sim::{
    SimConfig,
    combat::{Bursts, POOL, Projectile, ShotKind},
    units::{Faction, Motion, UnitId, UnitKind, UnitState, Vitals},
};

use crate::Options;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InfantryPath {
    Custom,
    Auto,
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct SoldierMaterial {
    #[storage(0, read_only)]
    soldiers: Handle<ShaderBuffer>,
    #[texture(1)]
    #[sampler(2)]
    atlas: Handle<Image>,
}

impl Material for SoldierMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/soldier.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/soldier.wesl".into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct SparkMaterial {
    #[storage(0, read_only)]
    sparks: Handle<ShaderBuffer>,
}

impl Material for SparkMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/spark.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/spark.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
}

#[derive(Resource)]
struct Buffers {
    soldiers: Handle<ShaderBuffer>,
    sparks: Handle<ShaderBuffer>,
}

/// One soldier drawn by Bevy's automatic batching.
#[derive(Component)]
struct SoldierView(Entity);

/// Recent shell bursts: position and age in seconds.
#[derive(Resource, Default)]
struct BurstTrail(Vec<(Vec3, f32)>);

const MAX_BURSTS: usize = 1024;
const MAX_SPARKS: usize = POOL + MAX_BURSTS;

pub struct InfantryPlugin;

impl Plugin for InfantryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((MaterialPlugin::<SoldierMaterial>::default(), MaterialPlugin::<SparkMaterial>::default()))
            .init_resource::<BurstTrail>()
            .add_systems(Startup, setup)
            .add_systems(FixedUpdate, collect_bursts.after(crate::run_sim))
            .add_systems(Update, (write_soldiers, move_soldier_views, write_sparks));
    }
}

/// `count` quads in one mesh. Corner in xy, quad index in z.
fn quad_sheet(count: usize) -> Mesh {
    let mut positions = Vec::with_capacity(count * 4);
    let mut indices = Vec::with_capacity(count * 6);
    for i in 0..count as u32 {
        for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            positions.push([x, y, i as f32]);
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|k| i * 4 + k));
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_indices(Indices::U32(indices))
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    options: Res<Options>,
    config: Res<SimConfig>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut soldier_materials: ResMut<Assets<SoldierMaterial>>,
    mut spark_materials: ResMut<Assets<SparkMaterial>>,
    units: Query<(Entity, &UnitId, &UnitKind)>,
) {
    let count = config.infantry as usize;
    let soldiers = buffers.add(ShaderBuffer::new(vec![[0u32; 4]; count.max(1)], RenderAssetUsages::default()));
    let sparks = buffers.add(ShaderBuffer::new(vec![[0f32; 8]; MAX_SPARKS], RenderAssetUsages::default()));
    let material = soldier_materials
        .add(SoldierMaterial { soldiers: soldiers.clone(), atlas: assets.load("sprites/soldier.png") });

    match options.infantry_path {
        InfantryPath::Custom => {
            commands.spawn((
                Mesh3d(meshes.add(quad_sheet(count))),
                MeshMaterial3d(material),
                NoFrustumCulling,
                NotShadowCaster,
            ));
        }
        InfantryPath::Auto => {
            let quad = meshes.add(quad_sheet(1));
            for (entity, id, _) in units.iter().filter(|(_, _, kind)| !kind.is_vehicle()) {
                commands.spawn((
                    SoldierView(entity),
                    Mesh3d(quad.clone()),
                    MeshMaterial3d(material.clone()),
                    MeshTag::new(id.0),
                    NotShadowCaster,
                ));
            }
        }
    }
    commands.spawn((
        Mesh3d(meshes.add(quad_sheet(MAX_SPARKS))),
        MeshMaterial3d(spark_materials.add(SparkMaterial { sparks: sparks.clone() })),
        NoFrustumCulling,
        NotShadowCaster,
    ));
    commands.insert_resource(Buffers { soldiers, sparks });
}

fn pose(state: UnitState, vitals: &Vitals, speed: f32, id: u32, seconds: f32) -> u32 {
    match state {
        UnitState::Dead => 7,
        UnitState::Suppressed | UnitState::Wounded => 6,
        _ if speed > 0.6 => 1 + ((seconds * 7.0) as u32 + id) % 4,
        UnitState::Engaging => 5,
        // Idle troops under some fire take a firing stance.
        _ if vitals.suppression > 0.3 => 5,
        _ => 0,
    }
}

fn write_soldiers(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    handles: Res<Buffers>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    units: Query<(&UnitId, &UnitKind, &Faction, &UnitState, &Vitals, &Motion)>,
) {
    let Some(mut buffer) = buffers.get_mut(&handles.soldiers) else { return };
    let blend = fixed.overstep_fraction();
    let seconds = time.elapsed_secs();
    buffer.clear();
    // Units iterate in id order, so element `i` of the buffer is soldier `i`.
    buffer.extend(units.iter().filter(|u| !u.1.is_vehicle()).map(|(id, _, faction, state, vitals, m)| {
        let mut p = m.prev.lerp(m.pos, blend);
        if *state == UnitState::Evacuated {
            p.y = -1000.0;
        }
        let f = m.prev_facing.lerp(m.facing, blend);
        let yaw = (-f.y).atan2(f.x).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
        let facing = (yaw * 256.0) as u32 & 255;
        let row = pose(*state, vitals, m.vel.length(), id.0, seconds);
        [p.x.to_bits(), p.y.to_bits(), p.z.to_bits(), facing | row << 8 | (faction.0 as u32) << 12 | 1 << 13]
    }));
}

fn move_soldier_views(
    fixed: Res<Time<Fixed>>,
    units: Query<&Motion>,
    mut views: Query<(&SoldierView, &mut Transform)>,
) {
    let blend = fixed.overstep_fraction();
    views.par_iter_mut().for_each(|(view, mut transform)| {
        if let Ok(m) = units.get(view.0) {
            transform.translation = m.prev.lerp(m.pos, blend);
        }
    });
}

fn collect_bursts(bursts: Res<Bursts>, mut trail: ResMut<BurstTrail>) {
    trail.0.extend(bursts.0.iter().map(|&p| (p, 0.0)));
}

fn write_sparks(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    handles: Res<Buffers>,
    mut trail: ResMut<BurstTrail>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    rounds: Query<&Projectile>,
    mut scratch: Local<Vec<[f32; 8]>>,
) {
    const BURST_LIFE: f32 = 0.6;
    let Some(mut buffer) = buffers.get_mut(&handles.sparks) else { return };
    let blend = fixed.overstep_fraction();
    scratch.clear();
    for p in rounds.iter().filter(|p| p.live) {
        let head = p.prev.lerp(p.pos, blend);
        let (width, length) = if p.kind == ShotKind::Shell { (0.35, 9.0) } else { (0.07, 7.0) };
        let tail = head - p.vel.normalize_or_zero() * length;
        scratch.push([tail.x, tail.y, tail.z, width, head.x, head.y, head.z, p.faction as f32]);
    }
    trail.0.retain_mut(|(_, age)| {
        *age += time.delta_secs();
        *age < BURST_LIFE
    });
    for &(p, age) in trail.0.iter().take(MAX_BURSTS) {
        let t = age / BURST_LIFE;
        let y = p.y + 1.0 + 2.0 * t;
        scratch.push([p.x, y, p.z, 5.0 + 9.0 * t, p.x, y, p.z, 2.0 + t * 0.999]);
    }
    // Width 0 collapses a quad, which hides the unused ones.
    scratch.resize(MAX_SPARKS, [0.0; 8]);
    buffer.clear();
    buffer.extend_from_slice(&scratch);
}

