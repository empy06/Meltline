//! The Bevy game crate. It runs `meltline_sim` inside `FixedUpdate`, draws the close tier and shows the request board.
//!
//! `meltline [--infantry N] [--vehicles N] [--seed N] [--stress] [--auto-infantry] [--size WxH] [--vsync]
//!           [--bench SECONDS] [--warmup SECONDS] [--out FILE.csv] [--shots DIR] [--skip MINUTES] [--shot FILE.png] [--frames N] [--autopilot] [--debrief]`
//!
//! `--skip` plays the first minutes of the battle before the window opens. `--shot` saves one picture and quits.

mod battlefield;
mod bench;
mod board;
mod cockpit;
mod debrief;
mod flight;
mod helped;
mod infantry;
mod wing;

use bevy::{
    camera_controller::free_camera::{FreeCamera, FreeCameraPlugin},
    diagnostic::FrameTimeDiagnosticsPlugin,
    prelude::*,
    render::diagnostic::RenderDiagnosticsPlugin,
    window::{PresentMode, WindowResolution},
};
use infantry::InfantryPath;
use meltline_sim::{Command, CommandLog, SimConfig, SimTick, TICK_HZ, Tick, TickTimings, setup, tuning::Tuning};

const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The folder the game runs from: the one holding the program if it was handed out with its assets, else the workspace.
pub fn home() -> std::path::PathBuf {
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf()));
    beside.filter(|p| p.join("assets").is_dir()).unwrap_or_else(|| SOURCE.into())
}

#[derive(Resource, Clone)]
pub struct Options {
    pub infantry_path: InfantryPath,
    /// Seconds to record, if benchmarking.
    pub bench: Option<f32>,
    pub warmup: f32,
    pub out: String,
    pub shots: Option<String>,
}

fn arg<T: std::str::FromStr>(name: &str) -> Option<T> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok())
}

fn flag(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

fn main() {
    let options = Options {
        infantry_path: if flag("--auto-infantry") { InfantryPath::Auto } else { InfantryPath::Custom },
        bench: arg("--bench"),
        warmup: arg("--warmup").unwrap_or(30.0),
        out: arg("--out").unwrap_or_else(|| "bench.csv".into()),
        shots: arg("--shots"),
    };
    let config = SimConfig {
        seed: arg("--seed").unwrap_or(1),
        infantry: arg("--infantry").unwrap_or(5000),
        vehicles: arg("--vehicles").unwrap_or(300),
        stress: flag("--stress"),
    };
    let assets = home().join("assets");
    if !assets.is_dir() {
        println!("The assets folder is missing. Extract everything from the zip file into a normal folder, then start the game from there.");
        println!("Press Enter to close.");
        let _ = std::io::stdin().read_line(&mut String::new());
        return;
    }
    let tuning: Tuning = match std::fs::read_to_string(assets.join("tuning.ron")) {
        Ok(text) => ron::from_str(&text).expect("assets/tuning.ron is not valid"),
        Err(_) => Tuning::default(),
    };
    // A handed-out copy starts where the requests begin to pile up, and fills whatever screen it finds.
    let handed_out = home() != std::path::Path::new(SOURCE);
    let maximize = handed_out && arg::<String>("--size").is_none();
    let size: String = arg("--size").unwrap_or_else(|| "1920x1080".into());
    let (w, h) = size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((1920, 1080));

    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(AssetPlugin { file_path: assets.to_string_lossy().into(), ..default() })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Project Meltline".into(),
                    resolution: WindowResolution::new(w, h).with_scale_factor_override(1.0),
                    present_mode: if options.bench.is_some() && !flag("--vsync") {
                        PresentMode::AutoNoVsync
                    } else {
                        PresentMode::AutoVsync
                    },
                    decorations: options.bench.is_none(),
                    position: if options.bench.is_some() { WindowPosition::At(IVec2::ZERO) } else { default() },
                    ..default()
                }),
                ..default()
            }),
    )
    .add_plugins((FrameTimeDiagnosticsPlugin::default(), RenderDiagnosticsPlugin))
    // Keep running at full speed when the window is not focused.
    .insert_resource(bevy::winit::WinitSettings::continuous())
    .insert_resource(Time::<Fixed>::from_hz(TICK_HZ))
    .insert_resource(options.clone());

    // The sim lives in the game's own World: nothing is copied between a sim and a renderer.
    let stress = config.stress;
    setup(app.world_mut(), config, tuning);
    if !stress {
        // AI pilots work for both sides from the start.
        for faction in 0..2 {
            app.world_mut().resource_mut::<CommandLog>().push(0, Command::AutoSupport { faction, on: true });
        }
    }
    let skip: f32 = arg("--skip").unwrap_or(if handed_out { 5.0 } else { 0.0 });
    if skip > 0.0 {
        println!("Playing the first {skip} minutes of the battle. The game opens in about ten seconds.");
    }
    bevy::tasks::ComputeTaskPool::get_or_init(bevy::tasks::TaskPool::new);
    for _ in 0..(skip * 60.0 * TICK_HZ as f32) as u32 {
        run_sim(app.world_mut());
    }

    app.add_plugins((battlefield::BattlefieldPlugin, infantry::InfantryPlugin))
        .add_systems(FixedUpdate, (send_focus, run_sim).chain());
    if options.bench.is_some() {
        app.add_plugins(bench::BenchPlugin);
    } else {
        app.add_plugins(FreeCameraPlugin).add_systems(PostStartup, free_camera).add_systems(Update, (hud, shoot_once));
        if !stress {
            app.add_plugins((board::BoardPlugin, cockpit::CockpitPlugin { autopilot: flag("--autopilot") }, wing::WingPlugin));
            app.add_plugins(debrief::DebriefPlugin { auto_end: flag("--debrief") });
        }
    }
    if maximize {
        app.add_systems(Startup, |mut window: Single<&mut Window>| window.set_maximized(true));
    }
    app.run();
}

pub fn run_sim(world: &mut World) {
    world.run_schedule(SimTick);
}

/// Once a second, tells the sim where the player is looking from.
fn send_focus(tick: Res<Tick>, mut log: ResMut<CommandLog>, camera: Single<&Transform, With<Camera3d>>) {
    if tick.0.is_multiple_of(20) {
        log.push(tick.0, Command::SetFocus(Vec2::new(camera.translation.x, camera.translation.z).round()));
    }
}

#[derive(Component)]
struct Hud;

fn free_camera(mut commands: Commands, camera: Single<Entity, With<Camera3d>>) {
    commands.entity(*camera).insert(FreeCamera { walk_speed: 40.0, run_speed: 250.0, ..default() });
    commands.spawn((Text::default(), Hud, Node { position_type: PositionType::Absolute, left: px(12), top: px(8), ..default() }));
}

fn hud(
    mut text: Single<&mut Text, With<Hud>>,
    diagnostics: Res<bevy::diagnostic::DiagnosticsStore>,
    timings: Res<TickTimings>,
    look: Option<Res<cockpit::Look>>,
    units: Query<&meltline_sim::units::UnitState>,
) {
    let fps = diagnostics.get(&FrameTimeDiagnosticsPlugin::FPS).and_then(|d| d.smoothed()).unwrap_or(0.0);
    let alive = units.iter().filter(|s| !s.is_down()).count();
    let help = if look.is_some_and(|l| l.flying) {
        "W/S forward, back   A/D turn   Q/E slide   Space/Ctrl up, down\nMouse look (click first, Esc to let go)   Left mouse door gun\nR drop a pod   X decoys   C free camera"
    } else {
        "WASD + E/Q to move the camera, Shift to go faster, hold left mouse to look   C back to the dropship"
    };
    let tick = timings.micros.iter().sum::<f32>() / 1000.0;
    text.0 = format!("{fps:.0} fps   sim tick {tick:.1} ms   {alive} units fit to fight\n{help}");
}

/// `--shot FILE.png`: waits for everything to load, saves the window and quits.
fn shoot_once(mut commands: Commands, mut frames: Local<u32>, mut exit: MessageWriter<AppExit>) {
    let Some(path) = arg::<String>("--shot") else { return };
    *frames += 1;
    let wait = arg("--frames").unwrap_or(180);
    if *frames == wait {
        commands
            .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
            .observe(bevy::render::view::screenshot::save_to_disk(path));
    }
    if *frames == wait + 120 {
        exit.write(AppExit::Success);
    }
}
