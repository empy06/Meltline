//! `--luck RUNS`: how much the same battle varies when only something irrelevant changes, here where the player looks.
//! Any effect claimed for the player has to be bigger than this.

use bevy_ecs::prelude::*;
use glam::Vec2;
use meltline_sim::{
    Command, CommandLog, SimConfig, SimTick, TICK_HZ, Tick,
    hq::{Hq, WarEvent, WarLog},
    setup,
    tuning::Tuning,
    units::{Faction, UnitState},
};

pub fn play(config: &SimConfig, tuning: &Tuning, minutes: f32, runs: u32) {
    for run in 0..runs {
        let mut world = World::new();
        setup(&mut world, config.clone(), tuning.clone());
        let mut log = world.resource_mut::<CommandLog>();
        for faction in 0..2 {
            log.push(0, Command::AutoSupport { faction, on: true });
        }
        // From five minutes in, when the player would take over.
        log.push(6000, Command::SetFocus(Vec2::new(1700.0 - 400.0 * run as f32, 60.0 * run as f32)));
        let mut line = format!("seed {} run {run}:", config.seed);
        for at in [10.0, 15.0, 20.0, 30.0].into_iter().filter(|&m| m <= minutes) {
            while world.resource::<Tick>().0 < (at * 60.0 * TICK_HZ as f32) as u32 {
                world.run_schedule(SimTick);
            }
            let mut dead = [0; 2];
            for (f, s) in world.query::<(&Faction, &UnitState)>().iter(&world) {
                dead[f.0 as usize] += (*s == UnitState::Dead) as u32;
            }
            let hq = world.resource::<Hq>();
            let fell = world.resource::<WarLog>().0.iter().filter(
                |(_, e)| matches!(e, WarEvent::Withdrew { company, .. } if hq.companies[*company as usize].faction == 1),
            );
            line += &format!("  {at:.0} min: red {} blue {} fell back {}", dead[0], dead[1], fell.count());
        }
        println!("{line}");
    }
}
