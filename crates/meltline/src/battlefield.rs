//! Terrain, light, camera and greybox 3D vehicles.

use bevy::{
    asset::RenderAssetUsages,
    light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap},
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};
use meltline_sim::{
    terrain::{HEIGHT_CELL, HEIGHT_N, MAP_HALF, Terrain},
    units::{Faction, Motion, NO_TARGET, UnitId, UnitKind, UnitState, Weapon},
};

pub struct BattlefieldPlugin;

impl Plugin for BattlefieldPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ClearColor(Color::srgb(0.72, 0.60, 0.50)))
            .insert_resource(DirectionalLightShadowMap { size: 2048 })
            .add_systems(Startup, (spawn_terrain, spawn_vehicles, spawn_light_and_camera))
            .add_systems(Update, (move_hulls, aim_turrets));
    }
}

fn spawn_light_and_camera(mut commands: Commands) {
    // A low sun: this is the twilight belt.
    commands.spawn((
        DirectionalLight {
            color: Color::srgb(1.0, 0.82, 0.62),
            illuminance: 9000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            first_cascade_far_bound: 80.0,
            maximum_distance: 900.0,
            ..default()
        }
        .build(),
        Transform::default().looking_to(Vec3::new(-0.75, -0.5, 0.35), Vec3::Y),
    ));
    commands.insert_resource(GlobalAmbientLight { color: Color::srgb(0.65, 0.75, 1.0), brightness: 500.0, ..default() });
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { far: 6000.0, fov: 60f32.to_radians(), ..default() }),
        Msaa::Sample4,
        DistanceFog {
            color: Color::srgb(0.72, 0.60, 0.50),
            falloff: FogFalloff::from_visibility(5000.0),
            ..default()
        },
        Transform::from_xyz(-220.0, 90.0, 260.0).looking_at(Vec3::new(60.0, 0.0, 0.0), Vec3::Y),
    ));
}

/// 16 x 16 chunks so the frustum can cull what is off screen.
fn spawn_terrain(
    mut commands: Commands,
    terrain: Res<Terrain>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    const CHUNK: usize = 32;
    let material = materials.add(StandardMaterial { perceptual_roughness: 0.95, reflectance: 0.1, ..default() });
    let chunks = (HEIGHT_N - 1) / CHUNK;
    for cz in 0..chunks {
        for cx in 0..chunks {
            let n = CHUNK + 1;
            let (mut positions, mut normals, mut colors) = (Vec::new(), Vec::new(), Vec::new());
            for z in 0..n {
                for x in 0..n {
                    let p = Vec2::new((cx * CHUNK + x) as f32, (cz * CHUNK + z) as f32) * HEIGHT_CELL - MAP_HALF;
                    let h = terrain.height(p);
                    let slope = terrain.slope(p);
                    positions.push([p.x, h, p.y]);
                    normals.push(terrain.normal(p).to_array());
                    let sand = Vec3::new(0.46, 0.36, 0.25);
                    let rock = Vec3::new(0.30, 0.22, 0.18);
                    let scrub = Vec3::new(0.30, 0.31, 0.20);
                    let mut c = sand.lerp(scrub, ((h * 0.21 + p.x * 0.013).sin() * 0.5 + 0.5) * 0.6);
                    c = c.lerp(rock, (slope * 2.2 - 0.3).clamp(0.0, 1.0));
                    colors.push([c.x, c.y, c.z, 1.0]);
                }
            }
            let mut indices = Vec::with_capacity(CHUNK * CHUNK * 6);
            for z in 0..CHUNK as u32 {
                for x in 0..CHUNK as u32 {
                    let i = z * n as u32 + x;
                    let below = i + n as u32;
                    indices.extend([i, below, i + 1, i + 1, below, below + 1]);
                }
            }
            let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
                .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
                .with_inserted_indices(Indices::U32(indices));
            commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(material.clone())));
        }
    }
}

/// Views are separate entities that point at sim entities. The sim's own entities are never given render
/// components, so their storage, and therefore the simulation, is identical in the game and headless.
#[derive(Component)]
struct HullView(Entity);

#[derive(Component)]
struct TurretView(Entity);

fn boxes(parts: &[(Vec3, Vec3)]) -> Mesh {
    let mut parts = parts.iter().map(|(size, at)| Mesh::from(Cuboid::from_size(*size)).translated_by(*at));
    let mut mesh = parts.next().expect("at least one box");
    for part in parts {
        mesh.merge(&part).expect("boxes share a vertex layout");
    }
    mesh
}

fn spawn_vehicles(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    units: Query<(Entity, &UnitKind, &Faction), With<UnitId>>,
) {
    // Forward is +X.
    let tank_hull = meshes.add(boxes(&[
        (Vec3::new(6.4, 0.9, 2.2), Vec3::new(0.0, 1.0, 0.0)),
        (Vec3::new(6.0, 0.8, 0.7), Vec3::new(0.0, 0.5, 1.35)),
        (Vec3::new(6.0, 0.8, 0.7), Vec3::new(0.0, 0.5, -1.35)),
    ]));
    let tank_turret = meshes.add(boxes(&[
        (Vec3::new(2.8, 0.8, 2.1), Vec3::new(-0.2, 0.4, 0.0)),
        (Vec3::new(4.2, 0.22, 0.22), Vec3::new(3.2, 0.45, 0.0)),
    ]));
    let carrier_hull = meshes.add(boxes(&[
        (Vec3::new(6.0, 1.5, 2.5), Vec3::new(0.0, 1.3, 0.0)),
        (Vec3::new(1.0, 0.9, 2.8), Vec3::new(2.0, 0.5, 0.0)),
        (Vec3::new(1.0, 0.9, 2.8), Vec3::new(0.0, 0.5, 0.0)),
        (Vec3::new(1.0, 0.9, 2.8), Vec3::new(-2.0, 0.5, 0.0)),
    ]));
    let carrier_turret = meshes.add(boxes(&[
        (Vec3::new(1.2, 0.5, 1.2), Vec3::new(0.0, 0.25, 0.0)),
        (Vec3::new(1.6, 0.12, 0.12), Vec3::new(1.2, 0.3, 0.0)),
    ]));
    let paint = [Color::srgb(0.72, 0.30, 0.20), Color::srgb(0.28, 0.45, 0.75)]
        .map(|base_color| materials.add(StandardMaterial { base_color, perceptual_roughness: 0.8, ..default() }));

    for (entity, kind, faction) in units.iter().filter(|u| u.1.is_vehicle()) {
        let (hull, turret, ring) = match kind {
            UnitKind::Tank => (&tank_hull, &tank_turret, 1.45),
            _ => (&carrier_hull, &carrier_turret, 2.05),
        };
        let material = &paint[faction.0 as usize];
        commands.spawn((
            HullView(entity),
            Mesh3d(hull.clone()),
            MeshMaterial3d(material.clone()),
            Transform::default(),
            children![(
                TurretView(entity),
                Mesh3d(turret.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_xyz(0.0, ring, 0.0),
            )],
        ));
    }
}

fn move_hulls(
    time: Res<Time<Fixed>>,
    terrain: Res<Terrain>,
    units: Query<(&Motion, &UnitState)>,
    mut hulls: Query<(&HullView, &mut Transform)>,
) {
    let blend = time.overstep_fraction();
    hulls.par_iter_mut().for_each(|(view, mut transform)| {
        let Ok((m, state)) = units.get(view.0) else { return };
        let p = m.prev.lerp(m.pos, blend);
        let f = m.prev_facing.lerp(m.facing, blend);
        let up = terrain.normal(p.xz());
        let right = Vec3::new(f.x, 0.0, f.y).cross(up).normalize_or(Vec3::Z);
        let forward = up.cross(right);
        // Knocked-out vehicles settle and list to one side.
        let wreck = *state == UnitState::Dead;
        transform.translation = p - if wreck { up * 0.5 } else { Vec3::ZERO };
        transform.rotation = Quat::from_mat3(&Mat3::from_cols(forward, up, right))
            * if wreck { Quat::from_rotation_x(0.22) } else { Quat::IDENTITY };
    });
}

fn aim_turrets(
    time: Res<Time>,
    battle: Res<meltline_sim::Battle>,
    units: Query<(&Motion, &Weapon)>,
    mut turrets: Query<(&TurretView, &mut Transform)>,
) {
    let turn = (time.delta_secs() * 3.0).min(1.0);
    turrets.par_iter_mut().for_each(|(view, mut transform)| {
        let Ok((m, weapon)) = units.get(view.0) else { return };
        let mut yaw = 0.0;
        if weapon.target != NO_TARGET {
            let to = battle.pos[weapon.target as usize] - m.pos;
            yaw = (-to.z).atan2(to.x) - (-m.facing.y).atan2(m.facing.x);
        }
        transform.rotation = transform.rotation.slerp(Quat::from_rotation_y(yaw), turn);
    });
}
