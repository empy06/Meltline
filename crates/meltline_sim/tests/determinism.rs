use bevy_ecs::prelude::*;
use glam::Vec2;
use meltline_sim::{
    Command, CommandLog, SimConfig, SimTick, Tick,
    requests::{RequestBoard, RequestState},
    setup,
    tuning::Tuning,
    world_hash,
};

fn world(seed: u64, stress: bool) -> World {
    bevy_tasks::ComputeTaskPool::get_or_init(bevy_tasks::TaskPool::new);
    bevy_tasks::AsyncComputeTaskPool::get_or_init(bevy_tasks::TaskPool::new);
    let mut world = World::new();
    setup(&mut world, SimConfig { seed, infantry: 1500, vehicles: 100, stress }, Tuning::default());
    world
}

fn hashes(seed: u64, stress: bool, ticks: u32) -> Vec<u64> {
    let mut world = world(seed, stress);
    let mut log = world.resource_mut::<CommandLog>();
    // Red is looked after by AI pilots. Blue gets one pilot now and then, as if a player were choosing.
    log.push(0, Command::AutoSupport { faction: 0, on: true });
    for t in (0..ticks).step_by(20) {
        log.push(t, Command::SetFocus(Vec2::new(t as f32 * 0.1, -(t as f32 * 0.1))));
        log.push(t, Command::Dispatch { request: t / 400 });
    }
    (0..ticks)
        .map(|_| {
            world.run_schedule(SimTick);
            world_hash(&mut world)
        })
        .collect()
}

#[test]
fn same_seed_same_stress_test() {
    assert_eq!(hashes(7, true, 800), hashes(7, true, 800));
}

/// Nine minutes: long enough for requests, flights, withdrawals and orders that build flow fields in the background.
#[test]
fn same_seed_same_war() {
    assert_eq!(hashes(7, false, 10_800), hashes(7, false, 10_800));
}

#[test]
fn different_seed_different_war() {
    assert_ne!(hashes(7, false, 60).last(), hashes(8, false, 60).last());
}

/// A request only a pilot can answer: dispatched ones are answered, and nothing is answered unasked.
#[test]
fn only_dispatched_requests_are_answered() {
    let mut world = world(7, false);
    let mut sent = None;
    for _ in 0..12_000 {
        world.run_schedule(SimTick);
        if sent.is_none() {
            sent = world.resource::<RequestBoard>().all.iter().find(|r| r.state == RequestState::Open).map(|r| r.id);
            if let Some(request) = sent {
                let tick = world.resource::<Tick>().0;
                world.resource_mut::<CommandLog>().push(tick, Command::Dispatch { request });
            }
        }
    }
    let sent = sent.expect("ten minutes of fighting puts a request on the board");
    let board = world.resource::<RequestBoard>();
    assert!(matches!(board.all[sent as usize].state, RequestState::Delivered | RequestState::Missed));
    assert!(board.all.iter().all(|r| r.id == sent || r.state != RequestState::Delivered));
}
