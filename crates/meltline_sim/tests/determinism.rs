use bevy_ecs::prelude::*;
use glam::Vec2;
use meltline_sim::{Command, CommandLog, SimConfig, SimTick, setup, tuning::Tuning, world_hash};

fn hashes(seed: u64, ticks: u32) -> Vec<u64> {
    bevy_tasks::ComputeTaskPool::get_or_init(bevy_tasks::TaskPool::new);
    let mut world = World::new();
    setup(&mut world, SimConfig { seed, infantry: 1500, vehicles: 100, reinforce: true }, Tuning::default());
    let mut log = world.resource_mut::<CommandLog>();
    for t in (0..ticks).step_by(20) {
        log.push(t, Command::SetFocus(Vec2::new(t as f32, -(t as f32))));
    }
    (0..ticks)
        .map(|_| {
            world.run_schedule(SimTick);
            world_hash(&mut world)
        })
        .collect()
}

#[test]
fn same_seed_same_war() {
    assert_eq!(hashes(7, 800), hashes(7, 800));
}

#[test]
fn different_seed_different_war() {
    assert_ne!(hashes(7, 60).last(), hashes(8, 60).last());
}
