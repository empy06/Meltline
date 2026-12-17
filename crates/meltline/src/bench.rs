//! Scripted benchmark: waits for the battle to develop, flies a fixed camera path, records every frame, writes a CSV and quits.

use std::{collections::BTreeMap, fmt::Write as _, time::Instant};

use bevy::{
    diagnostic::{DiagnosticsStore, FrameCount},
    prelude::*,
    render::{
        renderer::RenderAdapterInfo,
        view::screenshot::{Screenshot, save_to_disk},
    },
};
use meltline_sim::{Census, SimConfig, Tick, TickTimings, census, combat::ProjectilePool, terrain::Terrain};

use crate::Options;

pub struct BenchPlugin;

impl Plugin for BenchPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Recorder::default())
            .add_systems(Update, fly_path)
            .add_systems(Last, record);
    }
}

struct Frame {
    at: f32,
    ms: f32,
    ticks: u32,
    sim_ms: f32,
    gpu_ms: f32,
}

#[derive(Resource, Default)]
struct Recorder {
    started: Option<Instant>,
    last: Option<Instant>,
    last_tick: u32,
    frames: Vec<Frame>,
    gpu: BTreeMap<String, (f64, u32)>,
    censuses: Vec<Census>,
    shots_taken: usize,
}

/// Seconds into the recording, or `None` while warming up.
fn recording_time(recorder: &Recorder, options: &Options) -> Option<f32> {
    let t = recorder.started?.elapsed().as_secs_f32() - options.warmup;
    (t >= 0.0).then_some(t)
}

/// Three legs of equal length: ground level among the infantry, landing height along the front,
/// then high up with the whole battle in view.
fn fly_path(
    recorder: Res<Recorder>,
    options: Res<Options>,
    terrain: Res<Terrain>,
    mut camera: Single<&mut Transform, With<Camera3d>>,
) {
    let length = options.bench.unwrap_or(60.0);
    let f = recording_time(&recorder, &options).unwrap_or(0.0) / length;
    let leg = ((f * 3.0) as u32).min(2);
    let u = (f * 3.0 - leg as f32).clamp(0.0, 1.0);
    let along = |z: f32, x: f32, up: f32| {
        let p = Vec2::new(x, z);
        Vec3::new(x, terrain.height(p) + up, z)
    };
    let (eye, look) = match leg {
        0 => {
            let z = -350.0 + 700.0 * u;
            (along(z, -150.0, 3.0), along(z + 60.0, 60.0, 2.0))
        }
        1 => {
            let z = 900.0 - 1800.0 * u;
            (along(z, -190.0, 45.0), along(z - 220.0, 30.0, 0.0))
        }
        _ => {
            let a = u * 1.6 - 0.8;
            (Vec3::new(-1500.0 * a.cos(), 800.0, 1500.0 * a.sin()), Vec3::new(0.0, 60.0, 0.0))
        }
    };
    **camera = Transform::from_translation(eye).looking_at(look, Vec3::Y);
}

fn record(world: &mut World) {
    let now = Instant::now();
    let options = world.resource::<Options>().clone();
    let tick = world.resource::<Tick>().0;
    let sim_ms = world.resource::<TickTimings>().micros.iter().sum::<f32>() / 1000.0;
    let mut recorder = world.remove_resource::<Recorder>().expect("inserted by the plugin");

    // Start the clock after the first frames, when shaders and the atlas have loaded.
    if recorder.started.is_none() && world.resource::<FrameCount>().0 > 30 {
        recorder.started = Some(now);
    }
    if let Some(t) = recording_time(&recorder, &options) {
        let ms = recorder.last.map_or(0.0, |l| (now - l).as_secs_f32() * 1e3);
        let mut gpu_ms = 0.0;
        for d in world.resource::<DiagnosticsStore>().iter().filter(|d| d.path().as_str().ends_with("elapsed_gpu")) {
            if let Some(v) = d.value() {
                let e = recorder.gpu.entry(d.path().as_str().to_owned()).or_default();
                e.0 += v;
                e.1 += 1;
                gpu_ms += v as f32;
            }
        }
        let ticks = tick - recorder.last_tick;
        if recorder.last.is_some() {
            recorder.frames.push(Frame { at: t, ms, ticks, sim_ms: if ticks > 0 { sim_ms } else { 0.0 }, gpu_ms });
        }
        if t as usize >= recorder.censuses.len() {
            let c = census(world);
            recorder.censuses.push(c);
        }
        let length = options.bench.unwrap_or(60.0);
        if let Some(dir) = &options.shots {
            let moments = [0.05, 0.2, 0.4, 0.55, 0.72, 0.9];
            if recorder.shots_taken < moments.len() && t > moments[recorder.shots_taken] * length {
                let path = format!("{dir}/shot{}.png", recorder.shots_taken);
                world.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
                recorder.shots_taken += 1;
            }
        }
        if t > length {
            report(world, &recorder, &options);
            world.write_message(AppExit::Success);
        }
        // Time spent in here is not the game's.
        recorder.last = Some(Instant::now());
        if options.shots.is_none() {
            recorder.last = Some(now);
        }
    }
    recorder.last_tick = tick;
    world.insert_resource(recorder);
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    sorted[((sorted.len() - 1) as f32 * p) as usize]
}

fn report(world: &mut World, recorder: &Recorder, options: &Options) {
    let config = world.resource::<SimConfig>().clone();
    let window = world.query::<&Window>().single(world).map(|w| (w.physical_width(), w.physical_height(), w.present_mode));
    let adapter = world.get_resource::<RenderAdapterInfo>().map(|a| format!("{} ({:?})", a.name, a.backend));
    let pool = world.resource::<ProjectilePool>();
    println!("--- {:?} {config:?}", options.infantry_path);
    println!("window {window:?}, adapter {adapter:?}");
    let line = |name: &str, frames: &mut dyn Iterator<Item = &Frame>| {
        let mut ms: Vec<f32> = frames.map(|f| f.ms).collect();
        if ms.is_empty() {
            return;
        }
        ms.sort_by(f32::total_cmp);
        let mean = ms.iter().sum::<f32>() / ms.len() as f32;
        let over = ms.iter().filter(|&&m| m > 16.67).count();
        println!(
            "{name:14} {:6} frames  avg {:6.1} fps  mean {mean:6.2}  p50 {:6.2}  p95 {:6.2}  p99 {:6.2}  p99.9 {:6.2}  max {:6.2} ms  over 16.67 ms: {over} ({:.2}%)",
            ms.len(), 1000.0 / mean, percentile(&ms, 0.5), percentile(&ms, 0.95), percentile(&ms, 0.99),
            percentile(&ms, 0.999), percentile(&ms, 1.0), over as f32 / ms.len() as f32 * 100.0
        );
    };
    let frames = &recorder.frames;
    let length = options.bench.unwrap_or(60.0);
    line("all", &mut frames.iter());
    line("ground level", &mut frames.iter().filter(|f| f.at < length / 3.0));
    line("landing height", &mut frames.iter().filter(|f| f.at >= length / 3.0 && f.at < length * 2.0 / 3.0));
    line("whole battle", &mut frames.iter().filter(|f| f.at >= length * 2.0 / 3.0));
    line("frames w/ tick", &mut frames.iter().filter(|f| f.ticks > 0));
    line("frames w/o", &mut frames.iter().filter(|f| f.ticks == 0));
    let mut sim: Vec<f32> = frames.iter().filter(|f| f.ticks > 0).map(|f| f.sim_ms).collect();
    sim.sort_by(f32::total_cmp);
    println!("sim tick       p50 {:.2}  p99 {:.2}  max {:.2} ms", percentile(&sim, 0.5), percentile(&sim, 0.99), percentile(&sim, 1.0));
    let mut gpu_total = 0.0;
    for (path, (sum, n)) in &recorder.gpu {
        let mean = sum / *n as f64;
        gpu_total += mean;
        println!("gpu {path:55} {mean:6.3} ms");
    }
    println!("gpu passes total {gpu_total:.2} ms");
    let c = &recorder.censuses;
    let n = c.len().max(1) as f32;
    let avg = |f: fn(&Census) -> u32| c.iter().map(f).sum::<u32>() as f32 / n;
    let low = |f: fn(&Census) -> u32| c.iter().map(f).min().unwrap_or(0);
    println!(
        "alive infantry avg {:.0} min {}, alive vehicles avg {:.0} min {}, with a target avg {:.0}, rounds in the air avg {:.0}",
        avg(|c| c.alive_infantry), low(|c| c.alive_infantry), avg(|c| c.alive_vehicles), low(|c| c.alive_vehicles),
        avg(|c| c.with_target), avg(|c| c.live_rounds)
    );
    println!("states (idle moving engaging suppressed retreating routed wounded evacuated dead): {:?}", c.last().map(|c| c.states));
    println!("rounds fired {}, pool starved {}", pool.fired, pool.starved);

    let mut csv = String::from("seconds,frame_ms,ticks,sim_ms,gpu_ms\n");
    for f in frames {
        let _ = writeln!(csv, "{:.4},{:.3},{},{:.3},{:.3}", f.at, f.ms, f.ticks, f.sim_ms, f.gpu_ms);
    }
    if let Err(e) = std::fs::write(&options.out, csv) {
        eprintln!("could not write {}: {e}", options.out);
    }
}
