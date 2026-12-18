//! Runs the war without a window:
//! `meltline_headless [--infantry N] [--vehicles N] [--ticks N] [--warmup N] [--seed N] [--threads N] [--stress] [--quiet]`

mod debug;
mod luck;
mod report;

use std::time::Instant;

use bevy_ecs::prelude::*;
use meltline_sim::{
    PHASES, SimConfig, SimTick, TickTimings, census, combat::ProjectilePool, setup, tuning::Tuning, world_hash,
};

fn arg<T: std::str::FromStr>(name: &str, default: T) -> T {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    sorted[((sorted.len() - 1) as f32 * p) as usize]
}

fn row(name: &str, v: &mut [f32]) {
    v.sort_by(f32::total_cmp);
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    println!(
        "{name:10} mean {mean:6.3}  p50 {:6.3}  p99 {:6.3}  max {:6.3} ms",
        percentile(v, 0.5),
        percentile(v, 0.99),
        percentile(v, 1.0)
    );
}

fn main() {
    let flag = |name: &str| std::env::args().any(|a| a == name);
    let threads = arg("--threads", std::thread::available_parallelism().map_or(4, |n| n.get()));
    bevy_tasks::ComputeTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(threads).build());

    let config = SimConfig {
        seed: arg("--seed", 1),
        infantry: arg("--infantry", 5000),
        vehicles: arg("--vehicles", 300),
        stress: flag("--stress"),
    };
    let tuning = match std::fs::read_to_string("assets/tuning.ron") {
        Ok(text) => ron::from_str(&text).expect("assets/tuning.ron is not valid"),
        Err(_) => Tuning::default(),
    };
    let runs = arg("--luck", 0);
    if runs > 0 {
        luck::play(&config, &tuning, arg("--war", 20.0), runs);
        return;
    }
    let mut world = World::new();
    let start = Instant::now();
    setup(&mut world, config.clone(), tuning);
    println!("setup {:.0} ms, {config:?}, {threads} threads", start.elapsed().as_secs_f32() * 1e3);

    if let Some(minutes) = std::env::args().skip_while(|a| a != "--war").nth(1).and_then(|m| m.parse().ok()) {
        let support = arg("--support", "none".to_string());
        report::play(&mut world, minutes, &support, flag("--log"));
        println!("world hash {:016x}", world_hash(&mut world));
        return;
    }
    let (warmup, ticks) = (arg("--warmup", 600u32), arg("--ticks", 1200u32));
    let mut totals = Vec::new();
    let mut phases = vec![Vec::new(); PHASES.len()];
    for t in 0..warmup + ticks {
        let start = Instant::now();
        world.run_schedule(SimTick);
        let ms = start.elapsed().as_secs_f32() * 1e3;
        if t >= warmup {
            totals.push(ms);
            for (v, us) in phases.iter_mut().zip(world.resource::<TickTimings>().micros) {
                v.push(us / 1e3);
            }
        }
        if !flag("--quiet") && t % 200 == 199 {
            println!("tick {:5}  {:?}", t + 1, census(&mut world));
        }
    }
    if flag("--where") {
        debug::print_distribution(&mut world);
    }
    for (name, v) in PHASES.iter().zip(&mut phases) {
        row(name, v);
    }
    row("TICK", &mut totals);
    let pool = world.resource::<ProjectilePool>();
    println!("rounds fired {}, pool starved {}", pool.fired, pool.starved);
    println!("world hash {:016x}", world_hash(&mut world));
}
