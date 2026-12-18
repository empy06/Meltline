//! The player's side of the dropship: keys, mouse and gamepad, the chase camera, the model and the instruments.

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::{
    camera_controller::free_camera::FreeCameraState,
    input::mouse::AccumulatedMouseMotion,
    prelude::*,
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};
use meltline_sim::{
    Command, CommandLog, TICK_HZ, Tick,
    air::Aircraft,
    combat::{Projectile, ShotKind},
    requests::{RequestBoard, RequestKind, RequestState},
    terrain::Terrain,
};

use crate::{
    debrief::Sortie,
    flight::{self, BEARERS, Controls, LOADOUTS, PAD_RADIUS, Phase, SIDE, Ship, TANK, TOP_SPEED},
    helped::{self, Helped},
};

/// Where the pilot is looking.
#[derive(Resource)]
pub struct Look {
    /// False while using the free camera.
    pub flying: bool,
    /// Relative to the nose.
    yaw: f32,
    pitch: f32,
    still_for: f32,
    autopilot: bool,
}

const RESTING_PITCH: f32 = -0.18;

#[derive(Component)]
struct ShipView;
#[derive(Component)]
struct Nacelle;
#[derive(Component)]
struct PodView(usize);
#[derive(Component)]
struct ChuteView;

#[derive(Component, PartialEq, Clone, Copy)]
enum Dial {
    Gauges,
    Prompt,
    Warning,
    Crosshair,
    Goal,
    Home,
}

type Part = (Mesh3d, MeshMaterial3d<StandardMaterial>, Transform);

/// The greybox dropship, shared by the player and the AI pilots.
#[derive(Resource)]
pub struct DropshipModel {
    hull: Vec<Part>,
    nacelle: Vec<Part>,
}

impl DropshipModel {
    pub fn build(&self, parent: &mut ChildSpawnerCommands) {
        for part in &self.hull {
            parent.spawn(part.clone());
        }
        for z in [5.0, -5.0] {
            parent.spawn((Nacelle, Transform::from_xyz(0.4, 1.3, z), Visibility::default())).with_children(|n| {
                for part in &self.nacelle {
                    n.spawn(part.clone());
                }
            });
        }
    }
}

const PODS_SHOWN: usize = 12;

pub struct CockpitPlugin {
    pub autopilot: bool,
}

impl Plugin for CockpitPlugin {
    fn build(&self, app: &mut App) {
        let ship = Ship::at_base(app.world().resource::<Terrain>());
        let look = Look { flying: true, yaw: 0.0, pitch: RESTING_PITCH, still_for: 0.0, autopilot: self.autopilot };
        app.insert_resource(ship)
            .insert_resource(look)
            .init_resource::<Controls>()
            .init_resource::<Helped>()
            .add_systems(Startup, (spawn_ship, spawn_dials))
            .add_systems(FixedUpdate, flight::step.before(crate::run_sim).after(crate::send_focus))
            .add_systems(FixedUpdate, (flight::settle, helped::follow).chain().after(crate::run_sim))
            .add_systems(Update, (cursor, read_controls, chase, move_ship, move_pods, dials).chain());
    }
}

fn cursor(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut look: ResMut<Look>,
    mut free: Query<&mut FreeCameraState>,
    mut window: Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
) {
    let (focused, options) = (window.0.focused, &mut window.1);
    let mut hold = |on: bool| {
        options.visible = !on;
        options.grab_mode = if on { CursorGrabMode::Locked } else { CursorGrabMode::None };
    };
    if keys.just_pressed(KeyCode::KeyC) {
        look.flying = !look.flying;
        hold(false);
    }
    for mut f in &mut free {
        if f.enabled == look.flying {
            // A fresh state picks up the view from wherever the chase camera left it.
            *f = FreeCameraState::default();
            f.enabled = !look.flying;
        }
    }
    if look.autopilot || !look.flying {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) || !focused {
        hold(false);
    } else if mouse.just_pressed(MouseButton::Left) {
        hold(true);
    }
}

#[allow(clippy::too_many_arguments)]
fn read_controls(
    time: Res<Time<Real>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    pads: Query<&Gamepad>,
    window: Single<&CursorOptions, With<PrimaryWindow>>,
    terrain: Res<Terrain>,
    board: Res<RequestBoard>,
    tick: Res<Tick>,
    mut log: ResMut<CommandLog>,
    mut ship: ResMut<Ship>,
    mut look: ResMut<Look>,
    mut controls: ResMut<Controls>,
) {
    if look.autopilot {
        if ship.task.is_none() && ship.aboard == 0 {
            let open = board.open(SIDE);
            if let Some(r) = open.iter().find(|r| r.kind == RequestKind::Medevac && r.state == RequestState::Open) {
                ship.task = Some(r.id);
                log.push(tick.0, Command::Claim { request: r.id, taken: true });
            }
        }
        let full = ship.aboard > 0 && ship.aboard == ship.stretchers();
        let goal = match ship.task.filter(|_| !full) {
            Some(id) => board.all[id as usize].report.at,
            None => ship.base.xz(),
        };
        *controls = flight::autopilot(&ship, &terrain, goal);
        return;
    }
    if !look.flying {
        // Hover on the spot while looking around.
        *controls = Controls::default();
        return;
    }
    let axis = |plus: KeyCode, minus: KeyCode| keys.pressed(plus) as i32 as f32 - keys.pressed(minus) as i32 as f32;
    let c = &mut *controls;
    c.forward = axis(KeyCode::KeyW, KeyCode::KeyS);
    c.turn = axis(KeyCode::KeyD, KeyCode::KeyA);
    c.slide = axis(KeyCode::KeyE, KeyCode::KeyQ);
    c.climb = axis(KeyCode::Space, KeyCode::ControlLeft);
    let locked = window.grab_mode == CursorGrabMode::Locked;
    c.fire = locked && mouse.pressed(MouseButton::Left);
    c.drop_pod |= keys.just_pressed(KeyCode::KeyR);
    c.decoys |= keys.just_pressed(KeyCode::KeyX);
    for (key, l) in [(KeyCode::Digit1, 0), (KeyCode::Digit2, 1), (KeyCode::Digit3, 2)] {
        if keys.just_pressed(key) {
            c.loadout = Some(l);
        }
    }
    if keys.just_pressed(KeyCode::KeyV) {
        c.half_tank = Some(!ship.half_tank);
    }

    let mut turn = if locked { motion.delta * 0.0025 } else { Vec2::ZERO };
    for pad in &pads {
        let dead = |v: f32| if v.abs() < 0.12 { 0.0 } else { v };
        let held = |b: GamepadButton| pad.get(b).unwrap_or(0.0);
        let (left, right) = (pad.left_stick(), pad.right_stick());
        c.forward += dead(left.y);
        c.turn += dead(left.x);
        c.climb += held(GamepadButton::RightTrigger2) - held(GamepadButton::LeftTrigger2);
        c.slide += held(GamepadButton::DPadRight) - held(GamepadButton::DPadLeft);
        c.fire |= pad.pressed(GamepadButton::RightTrigger);
        c.drop_pod |= pad.just_pressed(GamepadButton::South);
        c.decoys |= pad.just_pressed(GamepadButton::East);
        turn += Vec2::new(dead(right.x), -dead(right.y)) * 2.2 * time.delta_secs();
    }
    for v in [&mut c.forward, &mut c.turn, &mut c.climb, &mut c.slide] {
        *v = v.clamp(-1.0, 1.0);
    }

    look.yaw = (look.yaw - turn.x).clamp(-2.6, 2.6);
    look.pitch = (look.pitch - turn.y).clamp(-1.2, 0.6);
    look.still_for = if turn == Vec2::ZERO { look.still_for + time.delta_secs() } else { 0.0 };
    // Swing back behind the tail once the pilot stops looking around and flies on.
    if look.still_for > 1.5 && !c.fire && ship.vel.length() > 12.0 {
        let ease = 1.0 - (-1.6 * time.delta_secs()).exp();
        look.yaw -= look.yaw * ease;
        look.pitch += (RESTING_PITCH - look.pitch) * ease;
    }
}

fn chase(
    fixed: Res<Time<Fixed>>,
    terrain: Res<Terrain>,
    ship: Res<Ship>,
    look: Res<Look>,
    mut controls: ResMut<Controls>,
    mut camera: Single<&mut Transform, With<Camera3d>>,
) {
    if !look.flying {
        return;
    }
    let blend = fixed.overstep_fraction();
    let at = ship.before.pos.lerp(ship.now.pos, blend);
    let yaw = ship.before.yaw + (ship.now.yaw - ship.before.yaw) * blend;
    // A camera looks down its own -Z; the hull points along +X.
    let turn = Quat::from_rotation_y(yaw - FRAC_PI_2 + look.yaw) * Quat::from_rotation_x(look.pitch);
    let gaze = turn * Vec3::NEG_Z;
    let mut eye = at - gaze * 25.0 + Vec3::Y * 5.0;
    eye.y = eye.y.max(terrain.height(eye.xz()) + 1.5);
    **camera = Transform::from_translation(eye).with_rotation(turn);

    // The door gun shoots at whatever is under the crosshair.
    let hit = (3..120).map(|i| eye + gaze * i as f32 * 10.0).find(|p| p.y < terrain.height(p.xz()));
    controls.aim = (hit.unwrap_or(eye + gaze * 1200.0) - ship.now.pos).normalize_or(gaze);
}

fn spawn_ship(
    mut commands: Commands,
    ship: Res<Ship>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mut paint = |r, g, b| {
        materials.add(StandardMaterial { base_color: Color::srgb(r, g, b), perceptual_roughness: 0.7, ..default() })
    };
    let hull = paint(0.30, 0.42, 0.52);
    let dark = paint(0.12, 0.13, 0.15);
    let light = paint(0.85, 0.80, 0.55);
    let slab = paint(0.34, 0.34, 0.33);
    let canvas = paint(0.80, 0.78, 0.70);
    let mut part = |size: [f32; 3], material: &Handle<StandardMaterial>, at: [f32; 3]| {
        let mesh = meshes.add(Cuboid::new(size[0], size[1], size[2]));
        (Mesh3d(mesh), MeshMaterial3d(material.clone()), Transform::from_translation(Vec3::from(at)))
    };
    let mut hulls = vec![
        part([8.0, 2.4, 2.8], &hull, [0.0, 0.2, 0.0]),
        part([2.2, 1.6, 2.2], &dark, [4.8, 0.1, 0.0]),
        part([5.0, 0.8, 0.9], &hull, [-5.6, 0.9, 0.0]),
        part([1.2, 0.2, 4.6], &hull, [-7.6, 1.2, 0.0]),
        part([1.0, 1.8, 0.2], &hull, [-7.7, 2.0, 0.0]),
        part([1.8, 0.3, 9.6], &hull, [0.4, 1.3, 0.0]),
    ];
    for (x, z) in [(2.6, 1.4), (2.6, -1.4), (-2.6, 1.4), (-2.6, -1.4)] {
        hulls.push(part([0.9, 0.9, 0.35], &dark, [x, -1.4, z]));
    }
    let model = DropshipModel {
        hull: hulls,
        nacelle: vec![part([1.7, 2.6, 1.6], &dark, [0.0, 0.0, 0.0]), part([1.1, 0.3, 1.1], &light, [0.0, -1.4, 0.0])],
    };
    commands.spawn((ShipView, Transform::default(), Visibility::default())).with_children(|p| model.build(p));
    commands.insert_resource(model);

    let pad = ship.base;
    for i in 0..10 {
        let a = i as f32 * TAU / 10.0;
        let at = pad + Vec3::new(a.cos(), 0.0, a.sin()) * PAD_RADIUS * 0.62 + Vec3::Y * 0.3;
        commands.spawn(part([0.8, 0.8, 0.8], &light, at.into()));
    }
    for (x, z, w) in [(34.0, -14.0, 16.0), (36.0, 12.0, 12.0), (14.0, 38.0, 10.0)] {
        commands.spawn(part([9.0, 6.0, w], &slab, (pad + Vec3::new(x, 2.4, z)).into()));
    }
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(PAD_RADIUS * 0.6, 1.0))),
        MeshMaterial3d(slab),
        Transform::from_translation(pad - Vec3::Y * 0.42),
    ));

    let (pod, chute) = (meshes.add(Cuboid::new(1.8, 1.4, 1.4)), meshes.add(Cone::new(3.6, 2.2)));
    for i in 0..PODS_SHOWN {
        commands
            .spawn((PodView(i), Mesh3d(pod.clone()), MeshMaterial3d(light.clone()), Visibility::Hidden))
            .with_child((
                ChuteView,
                Mesh3d(chute.clone()),
                MeshMaterial3d(canvas.clone()),
                Transform::from_xyz(0.0, 6.5, 0.0),
            ));
    }
}

pub fn shown(yes: bool) -> Visibility {
    if yes { Visibility::Inherited } else { Visibility::Hidden }
}

fn move_ship(
    fixed: Res<Time<Fixed>>,
    ship: Res<Ship>,
    view: Single<(Entity, &mut Transform, &mut Visibility), (With<ShipView>, Without<Nacelle>)>,
    mut nacelles: Query<(&mut Transform, &ChildOf), With<Nacelle>>,
) {
    let (me, mut transform, mut visible) = view.into_inner();
    let (a, b, t) = (ship.before, ship.now, fixed.overstep_fraction());
    let mix = |a: f32, b: f32| a + (b - a) * t;
    transform.translation = a.pos.lerp(b.pos, t);
    transform.rotation = Quat::from_rotation_y(mix(a.yaw, b.yaw))
        * Quat::from_rotation_z(-mix(a.pitch, b.pitch))
        * Quat::from_rotation_x(mix(a.roll, b.roll));
    visible.set_if_neq(shown(!ship.lost()));
    let along = (ship.vel.dot(ship.forward()) / TOP_SPEED).clamp(-0.3, 1.0);
    for (mut n, _) in nacelles.iter_mut().filter(|n| n.1.parent() == me) {
        n.rotation = Quat::from_rotation_z(-along * 1.1);
    }
}

fn move_pods(
    fixed: Res<Time<Fixed>>,
    ship: Res<Ship>,
    mut pods: Query<(&PodView, &mut Transform, &mut Visibility, &Children)>,
    mut chutes: Query<&mut Visibility, (With<ChuteView>, Without<PodView>)>,
) {
    for (view, mut transform, mut visible, children) in &mut pods {
        let pod = ship.falling.get(view.0);
        visible.set_if_neq(shown(pod.is_some()));
        let Some(pod) = pod else { continue };
        transform.translation = pod.prev.lerp(pod.pos, fixed.overstep_fraction());
        for child in children {
            if let Ok(mut v) = chutes.get_mut(*child) {
                v.set_if_neq(shown(pod.chute));
            }
        }
    }
}

fn spawn_dials(mut commands: Commands) {
    let mut line = |dial: Dial, size: f32, node: Node, color: Color| {
        let font = TextFont::from_font_size(FontSize::Px(size));
        commands.spawn((dial, Text::default(), font, TextColor(color), TextShadow { offset: Vec2::splat(1.5), ..default() }, node));
    };
    let at = |left: Val, top: Val| Node { position_type: PositionType::Absolute, left, top, ..default() };
    let white = Color::srgb(0.95, 0.94, 0.90);
    let corner = Node { position_type: PositionType::Absolute, left: px(16), bottom: px(14), ..default() };
    line(Dial::Gauges, 18.0, corner, white);
    line(Dial::Prompt, 18.0, at(percent(36), percent(82)), white);
    line(Dial::Warning, 26.0, at(percent(42), percent(24)), Color::srgb(1.0, 0.35, 0.25));
    line(Dial::Crosshair, 22.0, at(percent(49.6), percent(48.8)), white);
    line(Dial::Goal, 16.0, at(px(0), px(0)), Color::srgb(1.0, 0.9, 0.4));
    line(Dial::Home, 16.0, at(px(0), px(0)), Color::srgb(0.6, 0.85, 1.0));
}

/// Where a label for a point in the world goes on screen. Points behind the camera are pinned to the side they are on.
fn on_screen(world: Vec3, camera: &Transform, size: Vec2) -> Vec2 {
    let local = camera.rotation.inverse() * (world - camera.translation);
    let scale = size.y * 0.5 / 30f32.to_radians().tan();
    let p = if local.z < -0.1 {
        size * 0.5 + Vec2::new(local.x, -local.y) / -local.z * scale
    } else {
        Vec2::new(if local.x > 0.0 { size.x } else { 0.0 }, size.y * 0.6)
    };
    p.clamp(Vec2::new(10.0, 90.0), size - Vec2::new(190.0, 220.0))
}

#[allow(clippy::too_many_arguments)]
fn dials(
    tick: Res<Tick>,
    ship: Res<Ship>,
    sortie: Res<Sortie>,
    look: Res<Look>,
    air: Res<Aircraft>,
    board: Res<RequestBoard>,
    terrain: Res<Terrain>,
    rounds: Query<&Projectile>,
    camera: Single<(&Camera, &Transform), With<Camera3d>>,
    mut gizmos: Gizmos,
    mut lines: Query<(&Dial, &mut Text, &mut Node)>,
) {
    for d in &air.decoys {
        gizmos.sphere(Isometry3d::from_translation(d.pos), 0.8, Color::srgb(1.0, 0.95, 0.7));
    }
    if ship.phase == Phase::Landed && !ship.on_pad() && ship.stretchers() > 0 {
        let level = Quat::from_rotation_x(FRAC_PI_2);
        gizmos.circle(Isometry3d::new(ship.now.pos - Vec3::Y, level), BEARERS, Color::srgb(0.45, 0.95, 0.65));
    }
    let missile = rounds
        .iter()
        .filter(|p| p.live && p.kind == ShotKind::Missile && p.faction != SIDE)
        .map(|p| p.pos.distance(ship.now.pos))
        .min_by(f32::total_cmp);
    let task = ship.task.map(|id| &board.all[id as usize]);
    let size = camera.0.logical_viewport_size().unwrap_or(Vec2::new(1920.0, 1080.0));

    for (dial, mut text, mut node) in &mut lines {
        let mut place = |world: Vec3, what: &str| {
            let p = on_screen(world, camera.1, size);
            (node.left, node.top) = (px(p.x), px(p.y));
            format!("[{what} {:.0} m]", world.distance(ship.now.pos))
        };
        let new = match dial {
            _ if !look.flying => String::new(),
            Dial::Prompt => prompt(&ship, tick.0, task.map(|r| r.kind), sortie.can_look()),
            _ if ship.lost() => String::new(),
            Dial::Gauges => gauges(&ship, &terrain),
            Dial::Warning => match missile {
                _ if ship.about_to_crash(&terrain) => "GROUND! CLIMB".into(),
                Some(d) => format!("MISSILE {d:.0} m   press X"),
                None => String::new(),
            },
            Dial::Crosshair => "+".into(),
            Dial::Goal => task.map_or(String::new(), |r| {
                let p = r.report.at;
                let what = if r.kind == RequestKind::Resupply { "AMMO" } else { "WOUNDED" };
                place(Vec3::new(p.x, terrain.height(p) + 12.0, p.y), what)
            }),
            Dial::Home if ship.on_pad() => String::new(),
            Dial::Home => place(ship.base + Vec3::Y * 12.0, "BASE"),
        };
        if text.0 != new {
            text.0 = new;
        }
    }
}

fn gauges(ship: &Ship, terrain: &Terrain) -> String {
    let moving = match ship.vel.y {
        _ if ship.phase == Phase::Landed => "on the ground".into(),
        v if v < -0.5 => format!("sinking {:.0} m/s", -v),
        v if v > 0.5 => format!("climbing {v:.0} m/s"),
        _ => "level".into(),
    };
    format!(
        "hull {:.0}%   fuel {:.0}%{}   spare lift {:.0}%\nspeed {:.0} m/s   height {:.0} m   {moving}\npods {}   wounded aboard {}/{}   decoys {}",
        ship.hull.max(1.0),
        ship.fuel / TANK * 100.0,
        if ship.fuel < TANK * 0.2 { " LOW" } else { "" },
        ship.spare_lift() * 100.0,
        ship.vel.length(),
        ship.altitude(terrain).max(0.0),
        ship.pods,
        ship.aboard,
        ship.stretchers(),
        ship.decoys,
    )
}

/// What just happened, and what to do next.
fn prompt(ship: &Ship, tick: u32, task: Option<RequestKind>, can_look: bool) -> String {
    let recent = !ship.message.0.is_empty() && ship.message.1 + 7 * TICK_HZ as u32 > tick;
    let news = if recent { format!("{}\n", ship.message.0) } else { String::new() };
    let now = match ship.phase {
        Phase::Ejected { until } => {
            format!("A new dropship will be ready in {} s.", until.saturating_sub(tick) / TICK_HZ as u32 + 1)
        }
        Phase::Landed if ship.on_pad() => {
            let (l, t) = (LOADOUTS[ship.loadout], ship.tally);
            format!(
                "AT BASE. {} load: {} pods, {} stretchers, {} tank\n\
                 1 supply   2 mixed   3 MEDEVAC   V full or half tank\n\
                 Up/Down and Enter to take a request. Hold Space to lift off.{}\n\
                 So far: {} pods delivered, {} wounded home, {} dropships lost",
                l.name,
                l.pods,
                l.stretchers,
                if ship.half_tank { "half" } else { "full" },
                if can_look { "\nH shows everything you have changed so far." } else { "" },
                t.pods_landed,
                t.brought_home,
                t.ships_lost
            )
        }
        Phase::Landed if ship.stretchers() == 0 => "No stretchers on this load. R drops a pod. Space to lift off.".into(),
        Phase::Landed if ship.aboard < ship.stretchers() => {
            format!("Loading wounded: {} of {} stretchers. Space to lift off.", ship.aboard, ship.stretchers())
        }
        Phase::Landed => "Full. Space to lift off.".into(),
        Phase::Flying => match task {
            None if ship.aboard > 0 => "Take the wounded to base, or take another request (Up/Down, Enter).",
            None => "Take a request with Up/Down and Enter.",
            Some(RequestKind::Resupply) if ship.pods == 0 => "No pods left. Go back to base for more.",
            Some(RequestKind::Resupply) => "R drops a pod. Low and slow is accurate; from higher up the parachute drifts.",
            Some(_) if ship.stretchers() == 0 => "This load has no stretchers. Change it at base.",
            Some(_) => "Land near the marker and stay down while the wounded are carried in.",
        }
        .into(),
    };
    news + &now
}
